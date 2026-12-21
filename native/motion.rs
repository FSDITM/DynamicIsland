use crate::config::Options;
use serde_json::Value;
// Нулевая скорость и ускорение на концах. Сдвиг задаёт, какая ось идёт впереди.
fn ease(t: f32, bias: f32) -> f32 {
    let u = t + bias * t * (1. - t);
    let v = u.min(1. - u);
    let value = v * v * v * (10. + v * (6. * v - 15.));
    if u < 0.5 {
        value
    } else {
        1. - value
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Hidden,
    Notch,
    Rest,
    Player,
    Panel(u16),
    Card(u16, u16),
}
/// Размер пилюли в покое: под музыку она шире, а мини-плеер ещё и выше.
pub fn rest_size(cfg: &Value, state: &di_services::State) -> (f32, f32) {
    let (w, h) = (cfg.n("restWidth"), cfg.n("restHeight"));
    if !state.playing || state.title.is_empty() {
        return (w, h);
    }
    match cfg.str("pillMusic") {
        "Wide" => (w.max(340.), h),
        "Mini" => (w.max(400.), h.max(46.)),
        _ => (w, h),
    }
}

impl Mode {
    pub fn size(self, cfg: &Value, rest: (f32, f32)) -> (f32, f32) {
        match self {
            Self::Hidden | Self::Notch => (cfg.n("notchWidth"), cfg.n("notchHeight")),
            Self::Rest => rest,
            Self::Player => (cfg.n("expandedWidth"), cfg.n("expandedHeight").max(124.)),
            Self::Panel(height) => (cfg.n("panelWidth"), height as f32),
            Self::Card(w, h) => (w as f32, h as f32),
        }
    }
}
// Ширина, высота, отступ от края, непрозрачность, степень раскрытия.
// Последняя координата независима от высоты конкретной вкладки и размера часов.
type Frame = [f32; 5];

pub struct Motion {
    start: Frame,
    current: Frame,
    target: Frame,
    elapsed: f32,
    duration: f32,
    opening: bool,
}

impl Motion {
    pub fn start(c: &Value) -> Self {
        let initial = [
            c.n("restWidth"),
            c.n("restHeight"),
            c.n("topOffset"),
            1.,
            0.,
        ];
        Self {
            start: initial,
            current: initial,
            target: initial,
            elapsed: 0.,
            duration: 0.,
            opening: false,
        }
    }

    pub fn closing(&self) -> bool {
        self.target[4] == 0. && self.current[4] > 0.
    }

    pub fn step(
        &mut self,
        c: &Value,
        mode: Mode,
        dt: f32,
        rest: (f32, f32),
        flush: bool,
    ) -> (Frame, bool) {
        let offset = if flush { 0. } else { c.n("topOffset") };
        let (w, h) = mode.size(c, rest);
        let goal = match mode {
            Mode::Hidden => [w, h, -3. * h, 0., 0.],
            Mode::Notch => [w, h, 0., 1., 0.],
            Mode::Rest => [w, h, offset, 1., 0.],
            _ => [w, h, offset, 1., 1.],
        };
        if goal != self.target {
            if flush && mode != Mode::Hidden && self.current[2] > 0. {
                self.current[2] = 0.;
            }
            self.start = self.current;
            self.target = goal;
            self.elapsed = 0.;
            let delta = goal[4] - self.start[4];
            self.opening = delta > 0. || (delta == 0. && h > self.start[1]);
            let speed = c.n("animationSpeed").clamp(0.3, 3.).cbrt();
            let seconds = if self.opening { 0.302 } else { 0.238 };
            // При развороте на полпути не растягиваем остаток на полный переход.
            let distance = if delta == 0. {
                1.
            } else {
                delta.abs().sqrt().max(0.36)
            };
            let factor = match c.str("motionStyle") {
                "Fast" => 0.68,
                "None" => 0.,
                _ => 1.,
            };
            self.duration = seconds * distance / speed * factor;
        }
        if self.current == goal {
            return (goal, false);
        }
        self.elapsed += dt.clamp(0., 0.08);
        if self.elapsed >= self.duration {
            self.current = goal;
            return (goal, false);
        }
        let t = self.elapsed / self.duration;
        let (wide, tall) = if self.opening {
            (0.56, 0.30)
        } else {
            (0.28, 0.56)
        };
        let body = ease(t, 0.40);
        let factors = [ease(t, wide), ease(t, tall), body, body, body];
        for (i, factor) in factors.into_iter().enumerate() {
            self.current[i] = self.start[i] + (goal[i] - self.start[i]) * factor;
        }
        (self.current, self.current != goal)
    }
}
pub fn interval(active: bool, moving_lyrics: bool, music: bool) -> u32 {
    if active || moving_lyrics {
        // Без таймера: темп задаёт Present(1), то есть частота монитора.
        0
    } else if music {
        // Два тика системного таймера (15,6 мс): эквалайзер ровно ~32 кадра.
        31
    } else {
        330
    }
}
#[test]
fn player_size_matches_the_full_settings_range() {
    let mut cfg = crate::config::defaults();
    let (min, max, step) = crate::config::range("expandedHeight").unwrap();
    let mut h = min;
    while h <= max {
        cfg["expandedHeight"] = serde_json::json!(h);
        assert_eq!(Mode::Player.size(&cfg, (185., 38.)).1, h);
        h += step;
    }
}

#[test]
fn settles() {
    let mut cfg = crate::config::defaults();
    for speed in [0.3, 1., 3.] {
        cfg["animationSpeed"] = serde_json::json!(speed);
        let mut m = Motion::start(&cfg);
        for mode in [
            Mode::Panel(310),
            Mode::Player,
            Mode::Card(288, 64),
            Mode::Hidden,
            Mode::Notch,
            Mode::Rest,
        ] {
            for _ in 0..600 {
                m.step(&cfg, mode, 1. / 60., (250., 38.), false);
            }
            for _ in 0..600 {
                assert!(!m.step(&cfg, mode, 1. / 60., (250., 38.), false).1);
            }
        }
    }
}

#[test]
fn notch_opens_without_overshoot_and_reverses_immediately() {
    let mut cfg = crate::config::defaults();
    cfg["restWidth"] = serde_json::json!(185);
    cfg["animationSpeed"] = serde_json::json!(0.4);
    for fps in [30., 60., 120., 144.] {
        let mut m = Motion::start(&cfg);
        let mut width = 185.;
        for (mode, frames) in [
            (Mode::Player, 4),
            (Mode::Rest, 2),
            (Mode::Player, 160),
            (Mode::Rest, 160),
        ] {
            for _ in 0..frames {
                let ([w, h, y, _, _], _) = m.step(&cfg, mode, 1. / fps, (185., 38.), true);
                assert_eq!(y, 0.);
                assert!((38.0..=132.).contains(&h));
                assert!((185.0..=450.).contains(&w));
                assert!(if mode == Mode::Player {
                    w >= width
                } else {
                    w <= width
                });
                width = w;
            }
        }
        assert_eq!(width, 185.);
    }
}

#[test]
fn equal_distance_at_equal_time_across_monitors() {
    let cfg = crate::config::defaults();
    let at = |fps: u32| {
        let mut m = Motion::start(&cfg);
        for _ in 0..fps / 10 {
            m.step(&cfg, Mode::Player, 1. / fps as f32, (250., 38.), true);
        }
        m.current
    };
    for fps in [30, 60, 120, 240] {
        for (a, b) in at(fps).into_iter().zip(at(60)) {
            assert!((a - b).abs() < 0.001);
        }
    }
}

#[test]
fn returning_cursor_reverses_partial_close_without_jump() {
    let cfg = crate::config::defaults();
    let mut m = Motion::start(&cfg);
    let rest = (250., 38.);
    for _ in 0..60 {
        m.step(&cfg, Mode::Player, 1. / 60., rest, true);
    }
    let expanded = m.current;
    m.step(&cfg, Mode::Rest, 0.08, rest, true);
    assert!(m.closing());
    let partial = m.current;
    assert_eq!(m.step(&cfg, Mode::Player, 0., rest, true).0, partial);
    assert!(!m.closing());
    for _ in 0..16 {
        m.step(&cfg, Mode::Player, 1. / 60., rest, true);
    }
    assert_eq!(m.current, expanded);
}

#[test]
fn width_leads_opening_and_height_leads_closing() {
    let mut cfg = crate::config::defaults();
    cfg["animationSpeed"] = serde_json::json!(0.4);
    cfg["restWidth"] = serde_json::json!(185);
    let mut m = Motion::start(&cfg);
    for mode in [Mode::Player, Mode::Rest] {
        let mut frames = 0;
        loop {
            let ([w, h, _, _, reveal], active) = m.step(&cfg, mode, 1. / 60., (185., 38.), true);
            assert!((0.0..=1.).contains(&reveal));
            if frames == 6 {
                assert!((w - 185.) / 265. > (h - 38.) / 94.);
            }
            frames += 1;
            if !active {
                break;
            }
            assert!(frames < 30);
        }
        assert_eq!(frames, if mode == Mode::Player { 25 } else { 20 });
    }
}

#[test]
fn no_motion_reaches_the_final_size_on_first_frame() {
    let mut cfg = crate::config::defaults();
    cfg["motionStyle"] = serde_json::json!("None");
    let mut motion = Motion::start(&cfg);
    let (frame, active) = motion.step(&cfg, Mode::Player, 0., (185., 38.), true);
    assert_eq!(frame, [450., 132., 0., 1., 1.]);
    assert!(!active);
}
