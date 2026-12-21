use super::*;

/// Положение подсветки хранится в единицах вкладки, чтобы на переходе между
/// плеером и панелью изменение ширины не сбивало траекторию.
#[derive(Default)]
pub struct Selection {
    target: Option<usize>,
    from: f32,
    start: f32,
    current: f32,
    moving: bool,
}

impl Selection {
    pub(super) fn at(&mut self, tab: usize, phase: f32, cfg: &Value, reset: bool) -> f32 {
        if reset || self.target.is_none() || cfg.str("motionStyle") == "None" {
            self.target = Some(tab);
            self.current = tab as f32;
            self.from = self.current;
            self.moving = false;
            return self.current;
        }
        if self.target != Some(tab) {
            self.from = self.current;
            self.start = phase;
            self.target = Some(tab);
            self.moving = true;
        }
        if self.moving {
            let duration = if cfg.str("motionStyle") == "Fast" {
                0.11
            } else {
                0.19
            };
            let t =
                ((phase - self.start) * cfg.n("animationSpeed").cbrt() / duration).clamp(0., 1.);
            self.current = self.from + (tab as f32 - self.from) * (1. - (1. - t).powi(3));
            self.moving = t < 1.;
        }
        self.current
    }
    pub fn moving(&self) -> bool {
        self.moving
    }
}

const TITLES: [&str; 8] = [
    "Главная",
    "Буфер обмена",
    "Полка",
    "Текст",
    "Заметки",
    "Управление",
    "Погода",
    "Инструменты",
];
const GLYPHS: [&str; 8] = [
    "\u{e80f}", "\u{e77f}", "\u{e8b7}", "\u{e8d2}", "\u{e70b}", "\u{e9e9}", "\u{e753}", "\u{e71d}",
];

struct Header {
    left: f32,
    step: f32,
    gear: Option<R>,
    status: R,
}

/// Временная индикация громкости и клавиатуры не двигает кнопки под мышью.
fn header(w: f32) -> Header {
    let left = if w < 330. { 8. } else { 13. };
    let end = w - left;
    let gear = (w >= 345.).then_some(R(end - 28., 7., 28., 28.));
    let right = end - if gear.is_some() { 36. } else { 0. };
    let step = ((right - left - 96.) / GLYPHS.len() as f32).clamp(22., 34.);
    let x = left + step * GLYPHS.len() as f32 + 5.;
    Header {
        left,
        step,
        gear,
        status: R(x, 5., (right - x - 6.).max(0.), 32.),
    }
}

impl Paint<'_> {
    fn symbol(&mut self, index: usize, x: f32, y: f32, ink: u32) {
        let bar = |a: f32, b: f32, c: f32, d: f32| self.fill(R(x + a, y + b, c, d), 1., ink);
        match index {
            5 => {
                for (offset, knob) in [(-4.6, -2.), (0., 3.2), (4.6, -0.5)] {
                    bar(-7.3, offset - 0.7, 14.6, 1.4);
                    self.dot(x + knob, y + offset, 2.1, ink);
                }
            }
            7 => {
                for dx in [-6.6, 1.2] {
                    for dy in [-6.6, 1.2] {
                        self.outline(R(x + dx, y + dy, 5.4, 5.4), 1.6, ink);
                    }
                }
            }
            3 => self.text("Aa", x, y + 4.4, 13., true, CENTER, ink),
            _ => self.glyph(GLYPHS[index], x, y, 16., ink),
        }
    }

    /// Отдельный прямоугольник под состояние. Длинные названия на узкой
    /// панели никогда не перекрывают область клика соседней вкладки.
    pub(super) fn navigation(
        &mut self,
        w: f32,
        cfg: &Value,
        tab: usize,
        position: f32,
    ) -> (R, Option<&'static str>) {
        let custom = cfg.color("iconColor");
        let emoji = cfg.str("tabStyle") == "Emoji";
        let Header {
            left,
            step,
            gear,
            status,
        } = header(w);
        let cy = 20.;
        let mut label = None;
        // A single short stroke follows the selection. Only a pointer hover
        // needs a full background across the interactive hit target.
        let focus = left + step * (position + 0.5);
        let marker = if custom == 0 { self.fg } else { custom };
        self.fill(R(focus - 5.5, 33., 11., 2.), 1., marker);
        let mut symbols = cfg.str("tabEmoji").split_whitespace();
        for i in 0..GLYPHS.len() {
            let cell = R(left + step * i as f32, 5., step, 32.);
            let cx = cell.0 + step / 2.;
            let hover = self.over(cell);
            let id = format!("tab{i}");
            let level = self.response(&id, hover);
            if hover {
                let full = TITLES[i];
                label = Some(if self.c.measure(full, 11.5, false) + 2. <= status.2 {
                    full
                } else {
                    match i {
                        1 => "Буфер",
                        5 => "Система",
                        7 => "Ещё",
                        _ => full,
                    }
                });
            }
            if i != tab && level > 0. {
                self.fill(
                    R(cell.0 + 1., 7.5, step - 2., 26.),
                    8.,
                    blend(alpha(self.surface, 0), self.surface, level),
                );
            }
            let emphasis = if i == tab { 1. } else { level };
            let ink = if custom != 0 {
                alpha(custom, (183. + 72. * emphasis).round() as u32)
            } else {
                blend(self.muted, self.fg, emphasis)
            };
            if let Some(sym) = symbols.next().filter(|_| emoji) {
                self.c.text(self.rect(cell), sym, 15., 3, CENTER, ink);
            } else {
                self.symbol(i, cx, cy, ink)
            }
            self.hit(cell, &id);
        }
        if let Some(gear) = gear {
            if self.over(gear) {
                label = Some("Настройки");
            }
            self.icon(gear, "\u{E713}", "settings", false, custom);
            self.fill(R(gear.0 - 5., 14., 0.8, 14.), 0.4, self.line);
        }
        (status, label)
    }

    pub(super) fn info(
        &mut self,
        r: R,
        hint: Option<&str>,
        clock: &str,
        date: &str,
        status: &str,
        battery: Option<u8>,
        charging: bool,
    ) {
        if r.2 <= 10. {
            return;
        }
        if let Some(label) = hint {
            self.c.text(self.rect(r), label, 11.5, 0, RIGHT, self.fg);
            return;
        }
        let mut right = r.0 + r.2;
        if let Some(n) = battery {
            let label = format!("{n}%");
            let space = self.c.measure(&label, 12., false);
            if r.2 >= space + 2. {
                let icon = r.2 >= BATTERY_SPACE + space;
                self.battery(right, 21., &label, icon, n, charging);
                right -= space + if icon { BATTERY_SPACE } else { 0. } + 10.;
            }
        }
        let room = right - r.0;
        if room < 16. {
            return;
        }
        let both = format!("{date}   {clock}");
        let text = if !status.is_empty() {
            status
        } else if !date.is_empty()
            && !clock.is_empty()
            && self.c.measure(&both, 11.5, false) + 2. <= room
        {
            &both
        } else if !clock.is_empty() {
            clock
        } else if self.c.measure(date, 11.5, false) + 2. <= room {
            date
        } else {
            ""
        };
        if !status.is_empty() || self.c.measure(text, 11.5, false) <= room {
            self.c.text(
                self.rect(R(r.0, r.1, room, r.3)),
                text,
                11.5,
                0,
                RIGHT,
                self.muted,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_tabs_and_transient_indicators_fit_without_moving_targets() {
        for width in 260..=900 {
            let h = header(width as f32);
            assert!(h.step >= 22.);
            assert!(h.status.2 >= 57.);
            assert!(h.left + GLYPHS.len() as f32 * h.step < h.status.0);
            let end = h.gear.map(|r| r.0).unwrap_or(width as f32);
            assert!(h.status.0 + h.status.2 < end);
        }
    }
    #[test]
    fn fast_retarget_starts_at_visible_position_and_comes_to_rest() {
        let mut cfg = crate::config::defaults();
        let mut s = Selection::default();
        assert_eq!(s.at(1, 0., &cfg, false), 1.);
        assert_eq!(s.at(6, 1., &cfg, false), 1.);
        let halfway = s.at(6, 1.06, &cfg, false);
        assert!(halfway > 1. && halfway < 6.);
        assert_eq!(s.at(3, 1.06, &cfg, false), halfway);
        assert_eq!(s.at(3, 2., &cfg, false), 3.);
        assert!(!s.moving());
        cfg["motionStyle"] = serde_json::json!("None");
        assert_eq!(s.at(7, 2., &cfg, false), 7.);
        assert!(!s.moving());
    }
}
