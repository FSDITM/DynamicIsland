use crate::config::Options;
use serde_json::Value;
#[derive(Default, Clone, Copy)]
struct Spring {
    pos: f32,
    velocity: f32,
    prev: f32,
}
impl Spring {
    fn step(&mut self, goal: f32, dt: f32, f: f32, z: f32) -> bool {
        let tau = std::f32::consts::TAU * f;
        let a = 2. * z / tau;
        let b = (1. / tau.powi(2)).max(dt * (dt + a) / 2.).max(dt * a);
        let delta = (goal - self.prev) / dt;
        self.prev = goal;
        self.pos += self.velocity * dt;
        self.velocity += (goal + delta * 0.1 * z / tau - self.pos - a * self.velocity) * dt / b;
        if (self.pos - goal).abs() < 0.05 && self.velocity.abs() < 0.05 {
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
            s.pos = x;
            s.prev = x
        }
        m
    }
    pub fn step(&mut self, c: &Value, mode: Mode, dt: f32, rest: (f32, f32), flush: bool) -> ([f32; 4], bool) {
        // Челка растёт прямо из края экрана, без отступа.
        let offset = if flush { 0. } else { c.n("topOffset") };
        let goal = match mode {
            Mode::Hidden => [
                c.n("notchWidth"),
                c.n("notchHeight"),
                -3. * c.n("notchHeight"),
                0.,
            ],
            Mode::Notch => [c.n("notchWidth"), c.n("notchHeight"), 0., 1.],
            Mode::Rest => [rest.0, rest.1, offset, 1.],
            Mode::Player => [
                c.n("expandedWidth"),
                c.n("expandedHeight").max(124.),
                offset,
                1.,
            ],
            Mode::Panel => [c.n("panelWidth"), c.n("panelHeight"), offset, 1.],
            Mode::Card => [c.n("expandedWidth").max(355.), 100., offset, 1.],
        };
        let mut active = false;
        for (i, (s, x)) in self.axes.iter_mut().zip(goal).enumerate() {
            let (f, z) = if i == 3 {
                (4., 1.)
            } else if i < 2 && matches!(mode, Mode::Player | Mode::Panel | Mode::Card) {
                (2.5, 0.6)
            } else {
                (3., 0.9)
            };
            active |= s.step(x, dt.clamp(0.001, 0.04), f * c.n("animationSpeed"), z);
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
