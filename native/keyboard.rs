//! Короткая индикация клавиатуры не открывает вкладки и не занимает очередь карточек.
use crate::{
    config::Options,
    gpu::{Canvas, Rect},
};
use di_services::KeyChange;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Timing {
    pub opacity: f32,
    pub moving: bool,
    pub wake: Option<Instant>,
}

impl Timing {
    pub fn at(now: Instant, event: Option<&(Instant, KeyChange)>, cfg: &Value) -> Self {
        let Some((start, change)) = event else {
            return Self::default();
        };
        let enabled = match change {
            KeyChange::Caps(_) => cfg.on("eventCaps"),
            KeyChange::Language { .. } => cfg.on("eventLayout"),
        };
        let end = *start + Duration::from_millis(cfg.n("keyDurationMs") as u64);
        if !enabled || now >= end {
            return Self::default();
        }
        Self::fade(
            now,
            end,
            now.saturating_duration_since(*start).as_secs_f32(),
            cfg,
        )
    }

    fn fade(now: Instant, end: Instant, elapsed: f32, cfg: &Value) -> Self {
        let speed = match cfg.str("motionStyle") {
            "None" => {
                return Self {
                    opacity: 1.,
                    moving: false,
                    wake: Some(end),
                }
            }
            "Fast" => 1.5,
            _ => 1.,
        };
        let left = end.duration_since(now).as_secs_f32();
        let t = (speed * (elapsed / 0.125).min(left / 0.165)).min(1.);
        Self {
            opacity: t * t * (3. - 2. * t),
            moving: t < 1.,
            wake: (t >= 1.).then(|| end - Duration::from_secs_f32(0.165 / speed)),
        }
    }
}

/// Повторные шаги меняют цель, не сбрасывая появление всей шкалы.
#[derive(Default)]
pub struct Volume {
    last: Option<Instant>,
    entered: Option<Instant>,
    from: f32,
    to: f32,
    pub level: f32,
}

impl Volume {
    pub fn frame(&mut self, now: Instant, stamp: Instant, value: f32, cfg: &Value) -> Timing {
        let hold = Duration::from_millis(1100);
        if now >= stamp + hold {
            return Timing::default();
        }
        if self.last != Some(stamp) {
            if self.last.is_none_or(|last| stamp >= last + hold) {
                self.entered = Some(stamp);
                self.level = value;
            }
            self.from = self.level;
            self.to = value;
            self.last = Some(stamp);
        }
        let age = now
            .saturating_duration_since(self.entered.unwrap_or(stamp))
            .as_secs_f32();
        let mut timing = Timing::fade(now, stamp + hold, age, cfg);
        let duration = match cfg.str("motionStyle") {
            "None" => 0.,
            "Fast" => 0.065,
            _ => 0.105,
        };
        let dt = now.saturating_duration_since(stamp).as_secs_f32();
        if dt < duration && self.from != self.to {
            let t = 1. - dt / duration;
            self.level = self.to + (self.from - self.to) * t * t * t;
            timing.moving = true;
        } else {
            self.level = self.to;
        }
        timing
    }
}

fn contrast(color: u32) -> u32 {
    let r = color >> 16 & 255;
    let g = color >> 8 & 255;
    let b = color & 255;
    if r * 299 + g * 587 + b * 114 > 144000 {
        0xff101215
    } else {
        0xffffffff
    }
}

pub fn outline(cfg: &Value, light: bool) -> u32 {
    let rgb = if light { 0x281e0a } else { 0xffffff };
    rgb | (((cfg.n("notchOutline") * 2.55).round() as u32) << 24)
}

fn caps_icon(c: &Canvas, cx: f32, cy: f32, size: f32, color: u32) {
    let points = [
        (0., -6.5),
        (6.6, 0.4),
        (3.2, 0.4),
        (3.2, 3.2),
        (-3.2, 3.2),
        (-3.2, 0.4),
        (-6.6, 0.4),
    ];
    c.poly(&points.map(|(x, y)| (cx + size * x, cy + size * y)), color);
    c.round(
        Rect(cx - 3.2 * size, cy + 4.7 * size, 6.4 * size, 1.7 * size),
        0.5,
        color,
        0.,
    );
}

pub fn draw(
    c: &mut Canvas,
    r: Rect,
    cfg: &Value,
    event: &KeyChange,
    clock: &str,
    light: bool,
    header: bool,
) {
    let fg = if light { 0xff18191c } else { 0xfff5f5f7 };
    let muted = if light { 0xff64646b } else { 0xffacacb4 };
    let mut cy = r.1 + r.3 / 2.;
    if !header && r.3 >= 32. {
        cy += (1. - c.alpha) * 2.;
    }
    let accent = match event {
        KeyChange::Caps(true) => cfg.color("capsColor"),
        KeyChange::Caps(false) => muted,
        KeyChange::Language { .. } => cfg.color("keyColor"),
    };
    let style = cfg.str("keyStyle");
    let pad = if header { 0. } else { 14. };
    let mut room = r.2 - pad * 2.;
    let right = r.0 + r.2 - pad;
    let height = (r.3 - 10.).clamp(14., 22.);
    let key_width = match event {
        KeyChange::Language { code, .. } => (c.measure(code, 11., true) + 14.).max(32.),
        KeyChange::Caps(_) => height + 4.,
    };
    let clock_w = if clock.is_empty() {
        0.
    } else {
        c.measure(clock, 15., true)
    };
    let with_clock =
        !header && style == "Clock" && !clock.is_empty() && room >= clock_w + 12. + key_width;
    if with_clock {
        c.text(
            Rect(r.0 + pad, cy - 14., clock_w + 3., 29.),
            clock,
            15.,
            1,
            0,
            fg,
        );
        room -= clock_w + 12.;
    }
    let short = style == "Minimal" || with_clock || r.3 < 26.;
    let (label, state) = match event {
        KeyChange::Language { name, .. } => (if short { "" } else { name.as_str() }, ""),
        KeyChange::Caps(on) => (
            if short { "" } else { "Caps Lock" },
            if *on { "Вкл" } else { "Выкл" },
        ),
    };
    let state_w = if state.is_empty() {
        0.
    } else {
        c.measure(state, 11.5, true) + 9.
    };
    let label_w = if label.is_empty() {
        0.
    } else {
        c.measure(label, 13., true) + 12.
    };
    let state_w = if key_width + state_w <= room {
        state_w
    } else {
        0.
    };
    let label_w = if key_width + state_w + label_w <= room {
        label_w
    } else {
        0.
    };
    let width = key_width + label_w + state_w;
    let x = if header || with_clock {
        right - width
    } else {
        r.0 + (r.2 - width) / 2.
    };
    let badge = Rect(x, cy - height / 2., key_width, height);
    let off = matches!(event, KeyChange::Caps(false));
    c.round(
        badge,
        height * 0.30,
        if off {
            if light {
                0xffdedee3
            } else {
                0xff303035
            }
        } else {
            accent
        },
        0.,
    );
    let ink = if off { muted } else { contrast(accent) };
    match event {
        KeyChange::Language { code, .. } => c.text(badge, code, 11., 1, 1, ink),
        KeyChange::Caps(_) => caps_icon(c, x + key_width / 2., cy, (height / 18.).min(1.), ink),
    }
    if label_w > 0. {
        c.text(
            Rect(x + key_width + 9., cy - 12., label_w - 8., 24.),
            label,
            13.,
            1,
            0,
            fg,
        );
    }
    if state_w > 0. {
        let text = if !off && light { 0xff187645 } else { accent };
        c.text(
            Rect(x + key_width + label_w + 6., cy - 12., state_w - 5., 24.),
            state,
            11.5,
            1,
            0,
            text,
        );
    }
}

pub fn sample(i: usize) -> KeyChange {
    match i {
        0 => KeyChange::Language {
            code: "RU".into(),
            name: "Русский".into(),
        },
        1 => KeyChange::Language {
            code: "EN".into(),
            name: "English".into(),
        },
        _ => KeyChange::Caps(i == 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hold_sleeps_and_expiry_clears_the_last_frame() {
        let cfg = crate::config::defaults();
        let start = Instant::now();
        let event = (start, sample(0));
        let at = |ms| Timing::at(start + Duration::from_millis(ms), Some(&event), &cfg);
        assert!(at(60).moving);
        assert_eq!(at(200).opacity, 1.);
        assert!(!at(200).moving && at(200).wake.is_some());
        assert!(at(990).moving);
        assert_eq!(at(1100).opacity, 0.);
        assert!(at(1100).wake.is_none());
    }

    #[test]
    fn volume_stays_visible_on_repeat_and_sleeps_when_done() {
        let cfg = crate::config::defaults();
        let now = Instant::now();
        let mut bar = Volume::default();
        let at = |ms| now + Duration::from_millis(ms);
        assert!(bar.frame(at(40), now, 0.2, &cfg).moving);
        let held = bar.frame(at(200), now, 0.2, &cfg);
        assert_eq!(held.opacity, 1.);
        assert!(!held.moving && held.wake.is_some());
        let next = bar.frame(at(250), at(210), 0.22, &cfg);
        assert_eq!(next.opacity, 1.);
        assert!(next.moving && bar.level > 0.2 && bar.level < 0.22);
        assert!(!bar.frame(at(340), at(210), 0.22, &cfg).moving);
        assert_eq!(bar.level, 0.22);
        assert!(bar.frame(at(1250), at(210), 0.22, &cfg).moving);
        let done = bar.frame(at(1310), at(210), 0.22, &cfg);
        assert!(!done.moving && done.wake.is_none() && done.opacity == 0.);
    }

    #[test]
    fn disabled_caps_does_not_suppress_language_changes() {
        let mut cfg = crate::config::defaults();
        cfg["eventCaps"] = false.into();
        cfg["motionStyle"] = "None".into();
        let t = Instant::now();
        assert_eq!(Timing::at(t, Some(&(t, sample(2))), &cfg).opacity, 0.);
        let key = Timing::at(t, Some(&(t, sample(1))), &cfg);
        assert_eq!(key.opacity, 1.);
        assert!(!key.moving && key.wake.is_some());
    }
}
