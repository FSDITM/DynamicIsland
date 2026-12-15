use crate::config::Options;
use serde_json::Value;
#[derive(Default, Clone, Copy)]
struct Spring {
    pos: f32,
    velocity: f32,
}

impl Spring {
    // Точное решение для критического затухания. Длительность не зависит от герцовки.
    fn step(&mut self, goal: f32, dt: f32, rate: f32) -> bool {
        let delta = self.pos - goal;
        if delta == 0. {
            self.velocity = 0.;
            return false;
        }
        // При развороте гасим движение от новой цели, при близкой цели не перелетаем её.
        let speed = (-self.velocity / delta).clamp(0., rate);
        let slope = (rate - speed) * delta;
        let decay = (-rate * dt).exp();
        let remaining = (delta + slope * dt) * decay;
        self.velocity = slope * decay - rate * remaining;
        self.pos = goal + remaining;
        if remaining.abs() < 0.02 {
            self.pos = goal;
            self.velocity = 0.;
            false
        } else {
            true
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Hidden,
    Notch,
    Rest,
    Player,
    Panel,
    Card,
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
            Self::Panel => (cfg.n("panelWidth"), cfg.n("panelHeight")),
            Self::Card => (cfg.n("expandedWidth").max(355.), 100.),
        }
    }
}
#[derive(Default)]
pub struct Motion {
    axes: [Spring; 4],
}
impl Motion {
    pub fn start(c: &Value) -> Self {
        let mut m = Self::default();
        for (s, x) in
            m.axes
                .iter_mut()
                .zip([c.n("restWidth"), c.n("restHeight"), c.n("topOffset"), 1.])
        {
            s.pos = x
        }
        m
    }
    pub fn step(
        &mut self,
        c: &Value,
        mode: Mode,
        dt: f32,
        rest: (f32, f32),
        flush: bool,
    ) -> ([f32; 4], bool) {
        // Челка растёт прямо из края экрана, без отступа.
        let offset = if flush { 0. } else { c.n("topOffset") };
        let (w, h) = mode.size(c, rest);
        let goal = match mode {
            Mode::Hidden => [w, h, -3. * h, 0.],
            Mode::Notch => [w, h, 0., 1.],
            _ => [w, h, offset, 1.],
        };
        let mut active = false;
        let speed = c.n("animationSpeed").clamp(0.3, 3.).sqrt();
        let opening = matches!(mode, Mode::Player | Mode::Panel | Mode::Card);
        let rate = if opening { 30. } else { 35. } * speed;
        if flush && mode != Mode::Hidden && self.axes[2].pos > 0. {
            self.axes[2] = Spring::default();
        }
        for (s, x) in self.axes.iter_mut().zip(goal) {
            active |= s.step(x, dt.clamp(0., 0.08), rate);
        }
        (self.axes.map(|s| s.pos), active)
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
fn settles() {
    let mut cfg = crate::config::defaults();
    for speed in [0.3, 1., 3.] {
        cfg["animationSpeed"] = serde_json::json!(speed);
        let mut m = Motion::start(&cfg);
        for mode in [
            Mode::Panel,
            Mode::Player,
            Mode::Card,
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
                let ([w, h, y, _], _) = m.step(&cfg, mode, 1. / fps, (185., 38.), true);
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
    let at = |fps: u32| {
        let mut s = Spring::default();
        for _ in 0..fps / 10 {
            s.step(450., 1. / fps as f32, 19.);
        }
        s.pos
    };
    assert!((at(30) - at(120)).abs() < 0.001);
    assert!((at(60) - at(240)).abs() < 0.001);
}
