//! Hover transitions belong to controls, not rectangles. A moving or resizing
//! player can therefore use the same timeline throughout the transition.
use super::{smooth, Options, Value};

#[derive(Default)]
pub(crate) struct Feedback {
    live: Vec<Pulse>,
    skip: Option<Skip>,
    time: f32,
    duration: f32,
    moving: bool,
}

struct Skip {
    id: &'static str,
    start: Option<f32>,
}

struct Pulse {
    id: String,
    from: f32,
    to: f32,
    start: f32,
    seen: bool,
}

impl Pulse {
    fn sample(&self, time: f32, duration: f32) -> f32 {
        let t = (time - self.start) / duration;
        self.from + (self.to - self.from) * smooth(t)
    }
}

impl Feedback {
    pub fn press_skip(&mut self, id: &str) {
        let id = match id {
            "prev" => "prev",
            "next" => "next",
            _ => return,
        };
        self.skip = Some(Skip { id, start: None });
    }

    pub fn begin(&mut self, time: f32, cfg: &Value) {
        self.time = time;
        self.duration = match cfg.str("motionStyle") {
            "None" => 0.,
            "Fast" => 0.075,
            _ => 0.115,
        } / cfg.n("animationSpeed").clamp(0.3, 3.).cbrt();
        self.moving = false;
        if let Some(skip) = &mut self.skip {
            // На паузе предыдущий кадр мог быть отрисован несколько минут назад.
            let start = *skip.start.get_or_insert(time);
            if self.duration == 0. || time - start >= SKIP_DURATION {
                self.skip = None;
            }
        }
        for pulse in &mut self.live {
            pulse.seen = false;
        }
    }

    pub fn skip_amount(&mut self, id: &str) -> f32 {
        let Some(skip) = self.skip.as_ref().filter(|s| s.id == id) else {
            return 0.;
        };
        let Some(start) = skip.start else {
            return 0.;
        };
        self.moving = true;
        // Видимый отклик уже в первом кадре, затем мягкий возврат.
        let t = (self.time - start) / SKIP_DURATION;
        if t < 0.2 {
            0.6 + 0.4 * smooth(t / 0.2)
        } else {
            1. - smooth((t - 0.2) / 0.8)
        }
    }

    pub fn level(&mut self, id: &str, over: bool) -> f32 {
        let target = if over { 1. } else { 0. };
        if self.duration == 0. {
            return target;
        }
        let Some(pulse) = self.live.iter_mut().find(|p| p.id == id) else {
            if over {
                self.live.push(Pulse {
                    id: id.into(),
                    from: 0.,
                    to: 1.,
                    start: self.time,
                    seen: true,
                });
                self.moving = true;
            }
            return 0.;
        };
        pulse.seen = true;
        let value = pulse.sample(self.time, self.duration);
        if pulse.to != target {
            pulse.start = self.time;
            pulse.from = value;
            pulse.to = target;
        }
        self.moving |= (value - target).abs() > 0.0001;
        value
    }

    pub fn finish(&mut self) {
        self.live
            .retain(|p| p.seen && (p.to > 0. || self.time - p.start < self.duration));
    }

    pub fn moving(&self) -> bool {
        self.moving
    }
}

const SKIP_DURATION: f32 = 0.150;

pub(super) fn blend(a: u32, b: u32, t: f32) -> u32 {
    if t == 0. {
        return a;
    }
    if t == 1. {
        return b;
    }
    let from = a.to_be_bytes();
    let to = b.to_be_bytes();
    u32::from_be_bytes(std::array::from_fn(|i| {
        let x = from[i] as f32;
        (x + (to[i] as f32 - x) * t).round() as u8
    }))
}

#[test]
fn skip_reacts_on_the_first_frame_after_idle_and_settles_without_playback() {
    let mut feedback = Feedback::default();
    let mut cfg = crate::config::defaults();
    cfg["animationSpeed"] = serde_json::json!(0.4);
    feedback.begin(1., &cfg);
    feedback.finish();
    feedback.press_skip("next");
    feedback.begin(300., &cfg);
    assert_eq!(feedback.skip_amount("prev"), 0.);
    let first = feedback.skip_amount("next");
    assert!(first > 0.5 && feedback.moving());
    feedback.finish();
    feedback.begin(300.03, &cfg);
    assert!(feedback.skip_amount("next") > 0.99);
    feedback.begin(300.11, &cfg);
    assert!((0.0..first).contains(&feedback.skip_amount("next")));
    assert!(feedback.moving());
    feedback.begin(300.16, &cfg);
    assert_eq!(feedback.skip_amount("next"), 0.);
    assert!(!feedback.moving());
}

#[test]
fn skip_restarts_for_rapid_presses_and_respects_disabled_motion() {
    let mut feedback = Feedback::default();
    let mut cfg = crate::config::defaults();
    feedback.press_skip("prev");
    feedback.begin(0., &cfg);
    let first = feedback.skip_amount("prev");
    assert!(first > 0.);
    feedback.press_skip("prev");
    feedback.begin(0.13, &cfg);
    assert_eq!(feedback.skip_amount("prev"), first);
    feedback.press_skip("next");
    feedback.begin(0.15, &cfg);
    assert_eq!(feedback.skip_amount("prev"), 0.);
    assert_eq!(feedback.skip_amount("next"), first);
    cfg["motionStyle"] = serde_json::json!("None");
    feedback.begin(0.17, &cfg);
    assert_eq!(feedback.skip_amount("next"), 0.);
    feedback.press_skip("prev");
    feedback.begin(0.18, &cfg);
    assert_eq!(feedback.skip_amount("prev"), 0.);
    assert!(!feedback.moving());
}

#[test]
fn rapid_hover_reversal_continues_at_the_current_position_and_settles() {
    let mut feedback = Feedback::default();
    let mut cfg = crate::config::defaults();
    let sample = |f: &mut Feedback, cfg: &Value, t, over| {
        f.begin(t, cfg);
        let v = f.level("play", over);
        f.finish();
        v
    };
    assert_eq!(sample(&mut feedback, &cfg, 0., true), 0.);
    let halfway = sample(&mut feedback, &cfg, 0.065, true);
    assert!((0.3..0.8).contains(&halfway));
    assert_eq!(sample(&mut feedback, &cfg, 0.065, false), halfway);
    assert!(sample(&mut feedback, &cfg, 0.09, false) < halfway);
    assert_eq!(sample(&mut feedback, &cfg, 0.4, false), 0.);
    assert!(!feedback.moving() && feedback.live.is_empty());
    cfg["motionStyle"] = serde_json::json!("None");
    assert_eq!(sample(&mut feedback, &cfg, 0.5, true), 1.);
    assert!(!feedback.moving());
    assert_eq!(blend(0x00101010, 0xff303030, 0.5), 0x80202020);
}
