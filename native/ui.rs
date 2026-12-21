mod home;
mod interaction;
pub(crate) use home::scenery;
use interaction::{blend, Feedback};
mod navigation;
mod notices;
mod tint;
use crate::{
    config::Options,
    gpu::{Canvas, Rect as R},
    motion::Mode,
};
use chrono::{Datelike, Local};
use di_capture::Clip;
use di_services::{Card, State};
use di_tools::{Note, Reminder};
pub use notices::card_mode;
use serde_json::Value;
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub struct View {
    pub tab: usize,
    pub cover_tint: tint::CoverTint,
    pub selection: navigation::Selection,
    pub(crate) feedback: Feedback,
    pub scroll: usize,
    pub folder: String,
    pub hits: Vec<(R, String)>,
    pub text: String,
    pub undo: Option<String>,
    pub qr: Option<(Vec<u8>, Vec<u8>, u32)>,
    pub timer: Option<(String, f32)>,
    pub recording: Option<Duration>,
    pub notes: Vec<Note>,
    pub reminders: Vec<Reminder>,
    pub card: Option<Card>,
    pub alarm: bool,
    pub stats: String,
    /// Позиция перемотки, пока мышь зажата.
    pub scrub: Option<f32>,
    /// Only request continuous frames for animations that are actually visible.
    pub media_motion: bool,
    pub last_expanded: Option<Mode>,
    pub last_compact: Option<Mode>,
    pub indicator_opacity: f32,
    pub show_volume: bool,
    pub volume: crate::keyboard::Volume,
    pub retiring: Option<(Card, bool)>,
    pub swap: Option<(Mode, f32)>,
}
pub struct Data<'a> {
    /// Общий контур чёлки для заливки и региона окна.
    pub shape: Option<&'a [(f32, f32)]>,
    pub unavailable_keys: &'a [usize],
    pub cfg: &'a Value,
    pub media: &'a State,
    pub clips: &'a [Clip],
    pub shelf: &'a [String],
    pub colors: &'a [String],
}
struct Paint<'a> {
    c: &'a mut Canvas,
    x: f32,
    y: f32,
    fg: u32,
    muted: u32,
    surface: u32,
    hover: u32,
    line: u32,
    accent: u32,
    light: bool,
    mouse: (f32, f32),
    hits: &'a mut Vec<(R, String)>,
    media_motion: &'a mut bool,
    feedback: &'a mut Feedback,
    interactive: bool,
}

const RED: u32 = 0xffff6961;
const GREEN: u32 = 0xff34c759;
const LEFT: u8 = 0;
const CENTER: u8 = 1;
const RIGHT: u8 = 2;
pub(crate) fn light_theme(cfg: &Value, system_dark: bool) -> bool {
    match cfg.str("theme") {
        "Light" => true,
        "System" => !system_dark,
        _ => false,
    }
}
const DAYS: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
const MONTHS: [&str; 12] = [
    "янв.",
    "февр.",
    "мар.",
    "апр.",
    "мая",
    "июн.",
    "июл.",
    "авг.",
    "сент.",
    "окт.",
    "нояб.",
    "дек.",
];

fn centered(r: R, (w, h): (f32, f32)) -> R {
    R(r.0 + (r.2 - w) / 2., r.1 + (r.3 - h) / 2., w, h)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Перекрытие короткое, но даже при медленном наведении нет пустого кадра.
fn content_weights(reveal: f32) -> (f32, f32) {
    let compact = 1. - smooth((reveal - 0.12) / 0.43);
    let expanded = smooth((reveal - 0.22) / 0.43);
    (compact, expanded)
}

#[test]
fn transition_never_goes_blank() {
    assert_eq!(content_weights(0.), (1., 0.));
    assert_eq!(content_weights(1.), (0., 1.));
    for n in 0..=100 {
        let (small, large) = content_weights(n as f32 / 100.);
        assert!(small + large > 0.65);
        assert!(small.min(large) < 0.34);
    }
}

fn time(t: f32) -> String {
    let t = t as u32;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}
fn ago(t: SystemTime) -> String {
    let s = t.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=44 => "сейчас".into(),
        45..=3599 => format!("{} мин", (s / 60).max(1)),
        3600..=86399 => format!("{} ч", s / 3600),
        _ => {
            let d = chrono::DateTime::<Local>::from(t);
            format!("{} {}", d.day(), MONTHS[d.month0() as usize])
        }
    }
}
const BATTERY_SPACE: f32 = 28.;

struct StatusRow {
    inset: f32,
    gap: f32,
    icon: bool,
    chip_room: f32,
}

impl StatusRow {
    fn layout(width: f32, clock: f32, chip: f32, label: f32) -> Self {
        let groups = 1 + usize::from(clock > 0.) + usize::from(chip > 0.);
        let gaps = (groups - 1) as f32;
        let free = width - clock - label - chip - BATTERY_SPACE;
        // Приоритет у часов и заряда. Сначала сжимаем поля, потом скрываем значок.
        let icon = free >= 22. + gaps * 6.;
        let reserve = if icon { BATTERY_SPACE } else { 0. };
        let slack = width - clock - label - chip - reserve;
        let inset = ((slack - gaps * 9.) / 2.).clamp(11., 16.);
        let gap = ((slack - 2. * inset) / gaps.max(1.)).clamp(6., 12.);
        // Если при минимальных отступах строка помещается, не обрезаем её
        // из-за погрешности вычитания дробных размеров текста.
        let chip_room = if slack >= 22. + gaps * 6. {
            chip
        } else {
            (width - 2. * inset - gaps * gap - clock - label - reserve).max(0.)
        };
        Self {
            inset,
            gap,
            icon,
            chip_room,
        }
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn vpn_and_three_digit_battery_fit_narrow_notch() {
        for label in [24., 32.] {
            let row = StatusRow::layout(185., 44., 40., label);
            assert!(row.icon && row.chip_room >= 40.);
            assert!(row.gap >= 6. && row.inset >= 11.);
        }
    }

    #[test]
    fn fractional_advances_keep_the_entire_vpn_label() {
        for digit in 0..100 {
            let clock = 42. + digit as f32 * 0.03;
            let row = StatusRow::layout(185., clock, 39.873, 24.927);
            assert!(row.icon && row.chip_room >= 39.873);
        }
    }

    #[test]
    fn long_status_cannot_overlap_clock_or_charge() {
        for width in [120., 150., 185., 250.] {
            let row = StatusRow::layout(width, 44., 160., 32.);
            let occupied = 2. * (row.inset + row.gap)
                + 44.
                + 32.
                + row.chip_room
                + if row.icon { BATTERY_SPACE } else { 0. };
            assert!(occupied <= width);
        }
    }
}

fn alpha(color: u32, a: u32) -> u32 {
    color & 0x00ff_ffff | a << 24
}

impl Paint<'_> {
    fn rect(&self, r: R) -> R {
        R(r.0 + self.x, r.1 + self.y, r.2, r.3)
    }
    fn over(&self, r: R) -> bool {
        self.rect(r).contains(self.mouse.0, self.mouse.1)
    }
    fn response(&mut self, id: &str, over: bool) -> f32 {
        if self.interactive {
            self.feedback.level(id, over)
        } else {
            0.
        }
    }
    /// Строка по базовой линии, как в прежней версии.
    fn text(&mut self, s: &str, x: f32, base: f32, size: f32, bold: bool, align: u8, color: u32) {
        let w = self.c.measure(s, size, bold) + 3.;
        let left = match align {
            CENTER => x - w / 2.,
            RIGHT => x - w,
            _ => x,
        };
        let r = self.rect(R(left, base - size * 0.36 - size, w, size * 2.));
        self.c.text(r, s, size, bold as u8, align, color)
    }
    /// Строка с многоточием в пределах ширины.
    fn fit(&mut self, s: &str, x: f32, base: f32, width: f32, size: f32, bold: bool, color: u32) {
        let r = self.rect(R(x, base - size * 0.36 - size, width, size * 2.));
        self.c.text(r, s, size, bold as u8, LEFT, color)
    }
    fn glyph(&mut self, g: &str, cx: f32, cy: f32, size: f32, color: u32) {
        let r = self.rect(R(cx - size, cy - size, size * 2., size * 2.));
        self.c.text(r, g, size, 2, CENTER, color)
    }
    fn fill(&self, r: R, rad: f32, color: u32) {
        self.c.round(self.rect(r), rad, color, 0.)
    }
    fn outline(&self, r: R, rad: f32, color: u32) {
        self.c.round(self.rect(r), rad, color, 1.)
    }
    fn battery(
        &mut self,
        right: f32,
        cy: f32,
        label: &str,
        icon: bool,
        percent: u8,
        charging: bool,
    ) {
        let level = match (charging, percent) {
            (true, _) => GREEN,
            (_, 0..=20) => RED,
            _ => self.fg,
        };
        let text_right = if icon { right - BATTERY_SPACE } else { right };
        self.text(
            label,
            text_right,
            cy + 4.3,
            12.,
            false,
            RIGHT,
            if icon { self.fg } else { level },
        );
        if icon {
            // Привязка к пикселям нужна и при нечётной ширине чёлки.
            let x = (self.x + right - 23.).round() - self.x;
            let y = (self.y + cy - 5.).round() - self.y;
            self.outline(R(x + 0.5, y + 0.5, 20., 9.), 3., self.muted);
            self.fill(R(x + 22., y + 3., 1.5, 4.), 0.75, self.muted);
            if percent > 0 {
                let w = (17. * percent.min(100) as f32 / 100.).max(1.);
                self.fill(R(x + 2., y + 2., w, 6.), 1.5f32.min(w / 2.), level);
            }
        }
    }
    fn dot(&self, cx: f32, cy: f32, radius: f32, color: u32) {
        self.fill(
            R(cx - radius, cy - radius, radius * 2., radius * 2.),
            radius,
            color,
        )
    }
    fn hit(&mut self, r: R, id: &str) {
        let rect = self.rect(r);
        self.hits.push((rect, id.into()))
    }
    fn button(&mut self, r: R, label: &str, id: &str, glyph: &str, primary: bool, danger: bool) {
        let level = self.response(id, self.over(r));
        let fg = if primary {
            self.fill(r, 9., blend(self.accent, alpha(self.accent, 225), level));
            let [_, red, green, blue] = self.accent.to_be_bytes();
            if 0.299 * red as f32 + 0.587 * green as f32 + 0.114 * blue as f32 > 140. {
                0xff0e0d0b
            } else {
                0xfff4f1ea
            }
        } else {
            self.fill(
                r,
                8.,
                if danger {
                    blend(0x16ff453a, 0x33ff453a, level)
                } else {
                    blend(self.surface, self.hover, level)
                },
            );
            if danger {
                RED
            } else {
                self.fg
            }
        };
        let (mx, my) = (r.0 + r.2 / 2., r.1 + r.3 / 2.);
        if glyph.is_empty() {
            self.text(label, mx, my + 4., 11.5, true, CENTER, fg);
        } else if label.is_empty() {
            self.glyph(glyph, mx, my, 12., fg);
        } else {
            let start = mx - (20. + self.c.measure(label, 11.5, true)) / 2.;
            self.glyph(glyph, start + 7., my, 12., fg);
            self.text(label, start + 20., my + 4., 11.5, true, LEFT, fg);
        }
        self.hit(r, id)
    }
    fn icon(&mut self, r: R, g: &str, id: &str, active: bool, tint: u32) {
        let level = self.response(id, self.over(r));
        let emphasis = if active { 1. } else { level };
        let color = if tint != 0 {
            alpha(tint, (150. + emphasis * 105.).round() as u32)
        } else {
            blend(self.muted, self.fg, emphasis)
        };
        if active || level > 0. {
            self.fill(
                r,
                9.,
                if active {
                    alpha(self.accent, 36)
                } else {
                    blend(alpha(self.surface, 0), self.surface, level)
                },
            );
        }
        self.glyph(
            g,
            r.0 + r.2 / 2.,
            r.1 + r.3 / 2.,
            r.2.min(r.3) * 0.52,
            color,
        );
        self.hit(r, id)
    }
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: u32) {
        let (ox, oy) = (self.x, self.y);
        self.c
            .polyline(&[(x1 + ox, y1 + oy), (x2 + ox, y2 + oy)], width, color)
    }
    /// Значок погоды из фигур: без шрифтов и картинок.
    fn wicon(&mut self, code: i32, day: bool, cx: f32, cy: f32, size: f32) {
        let k = size / 40.;
        let sun = 0xffffcc33;
        let cloud = if self.light { 0xff8c96a5 } else { 0xffd2d6de };
        let rain = 0xff5aaaff;
        let sun_at = |p: &mut Self, x: f32, y: f32, r: f32| {
            p.dot(x, y, r, if day { sun } else { 0xffc8cde6 });
            if day {
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    p.line(
                        x + a.cos() * (r + 3. * k),
                        y + a.sin() * (r + 3. * k),
                        x + a.cos() * (r + 7. * k),
                        y + a.sin() * (r + 7. * k),
                        2. * k,
                        sun,
                    )
                }
            }
        };
        let cloud_at = |p: &mut Self, x: f32, y: f32, s: f32| {
            p.dot(x - 9. * s, y + 3. * s, 8. * s, cloud);
            p.dot(x + s, y - 3. * s, 11. * s, cloud);
            p.dot(x + 11. * s, y + 3. * s, 8. * s, cloud);
            p.fill(R(x - 15. * s, y + 3. * s, 32. * s, 8. * s), 4. * s, cloud)
        };
        match code {
            0 => sun_at(self, cx, cy, 9. * k),
            1 | 2 => {
                sun_at(self, cx - 6. * k, cy - 6. * k, 7. * k);
                cloud_at(self, cx + 3. * k, cy + 4. * k, 0.8 * k)
            }
            3 => cloud_at(self, cx, cy, k),
            45 | 48 => {
                cloud_at(self, cx, cy - 4. * k, 0.9 * k);
                for i in 0..2 {
                    let y = cy + 10. * k + i as f32 * 6. * k;
                    self.line(cx - 12. * k, y, cx + 12. * k, y, 2.2 * k, cloud)
                }
            }
            71..=77 | 85 | 86 => {
                cloud_at(self, cx, cy - 5. * k, 0.95 * k);
                for dx in [-9., 0., 9.] {
                    self.dot(cx + dx * k, cy + 12. * k, 2.2 * k, 0xffffffff)
                }
            }
            95..=99 => {
                cloud_at(self, cx, cy - 5. * k, 0.95 * k);
                self.line(
                    cx + 2. * k,
                    cy + 6. * k,
                    cx - 3. * k,
                    cy + 13. * k,
                    2.6 * k,
                    sun,
                );
                self.line(
                    cx - 3. * k,
                    cy + 13. * k,
                    cx + 3. * k,
                    cy + 13. * k,
                    2.6 * k,
                    sun,
                );
                self.line(
                    cx + 3. * k,
                    cy + 13. * k,
                    cx - 2. * k,
                    cy + 19. * k,
                    2.6 * k,
                    sun,
                )
            }
            _ => {
                cloud_at(self, cx, cy - 5. * k, 0.95 * k);
                for dx in [-9., 0., 9.] {
                    self.line(
                        cx + dx * k,
                        cy + 8. * k,
                        cx + (dx - 3.) * k,
                        cy + 16. * k,
                        2.2 * k,
                        rain,
                    )
                }
            }
        }
    }
    fn marquee(&mut self, x: f32, base: f32, width: f32, size: f32, line: (&str, f32, f32)) {
        let (text, elapsed, total) = line;
        let t = (elapsed / total).clamp(0., 1.);
        let ease = t * t * (3. - 2. * t);
        let full = self.c.measure(text, size, false);
        let area = self.rect(R(x, base - size * 1.3, width, size * 1.8));
        self.c.clip(area);
        *self.media_motion |= full > width && t < 1.;
        let shift = (full - width).max(0.) * ease;
        self.text(text, x - shift, base, size, false, LEFT, self.accent);
        self.c.unclip()
    }
    fn scrollbar(&self, x: f32, top: f32, height: f32, first: usize, count: usize, rows: usize) {
        if count <= rows || rows == 0 {
            return;
        }
        let h = (height * rows as f32 / count as f32).max(18.);
        let y = top + (height - h) * first as f32 / (count - rows) as f32;
        self.fill(R(x, y, 4., h), 2., self.hover)
    }
}
impl View {
    pub fn take_card(&mut self) -> Option<Card> {
        let card = self.card.take()?;
        self.swap = None;
        self.retiring = Some((card.clone(), self.alarm));
        Some(card)
    }

    pub fn interacting(&self) -> bool {
        self.feedback.moving() || self.selection.moving() || self.swap.is_some()
    }

    pub fn draw(
        &mut self,
        c: &mut Canvas,
        r: R,
        rad: f32,
        mode: Mode,
        fade: f32,
        reveal: f32,
        d: &Data,
        mouse: (f32, f32),
        phase: f32,
    ) {
        self.hits.clear();
        self.media_motion = false;
        if r.2 <= 2. || r.3 <= 1. || fade <= 0.01 {
            return;
        }
        let cfg = d.cfg;
        self.feedback.begin(phase, cfg);
        let m = d.media;
        let light = light_theme(cfg, m.dark);
        let (fg, bg, muted, surface, hover, line) = if light {
            (
                0xff151923, 0xffedf1f7, 0xff536176, 0x10203868, 0x23203868, 0x22203868,
            )
        } else {
            (
                0xfff6f5f2,
                cfg.color("backgroundColor"),
                0xffababae,
                0x16ffffff,
                0x2dffffff,
                0x20ffffff,
            )
        };
        let accent = if !cfg.on("accentFromArt") {
            cfg.color("accentColor")
        } else if let Some(art) = m
            .art
            .as_ref()
            .filter(|_| m.playing || self.tab == 0 && mode == Mode::Player)
        {
            self.cover_tint.color(art, bg)
        } else if self.tab == 0 && (m.playing || mode == Mode::Player && !home::idle(m)) {
            if light {
                0xffac3917
            } else {
                0xffff905e
            }
        } else {
            if light {
                0xff006aba
            } else {
                0xff69b4ff
            }
        };
        c.alpha = cfg.n("opacity") * fade.clamp(0., 1.);
        let rest = crate::motion::rest_size(cfg, m);
        let layers = self.layers(mode, phase, reveal, r.3, rest.1, cfg);
        let player_weight = layers
            .iter()
            .find(|layer| layer.0 == Mode::Player)
            .map_or(0., |layer| layer.1);
        let scenery_weight = if self.tab == 0 && home::idle(m) {
            player_weight
        } else {
            0.
        };
        match d.shape {
            Some(shape) => {
                let border = crate::keyboard::outline(cfg, light);
                // На семипиксельной полоске полный контур выглядит толще самой фигуры.
                let strength = ((r.3 - 2.) / 32.).clamp(0., 1.).sqrt();
                let edge = alpha(border, ((border >> 24) as f32 * strength).round() as u32);
                c.notch(shape, bg, edge);
            }
            None => c.round(r, rad, bg, 0.),
        }
        if r.3 > 14. {
            let surface_radius = rad.min(r.3 / 2.);
            if scenery_weight > 0.005 {
                let base = c.alpha;
                c.alpha *= scenery_weight;
                c.panorama(r, surface_radius, scenery(), d.shape);
                c.alpha = base;
            } else if player_weight > 0.005 && !home::idle(m) {
                let glow = if m.art.is_none() { 0xffe8a05b } else { accent };
                c.wash(
                    r,
                    surface_radius,
                    glow,
                    player_weight * if light { 0.08 } else { 0.13 },
                    d.shape,
                );
            }
            if d.shape.is_none() {
                let base = c.alpha;
                c.alpha *= 1. - scenery_weight;
                c.gradient(
                    r,
                    surface_radius,
                    if light { 0x70ffffff } else { 0x11dee4ff },
                    0x00ffffff,
                );
                c.alpha = base;
                let inset = R(r.0 + 0.55, r.1 + 0.55, r.2 - 1.1, r.3 - 1.1);
                c.round(inset, (surface_radius - 0.55).max(0.), line, 0.9);
            }
        }
        if !matches!(mode, Mode::Player | Mode::Panel(..)) {
            self.selection.at(self.tab, phase, cfg, true);
        }
        let palette = (fg, muted, surface, hover, line, accent, light);
        let opacity = c.alpha;
        for (layout, weight, outgoing) in layers {
            if weight < 0.005 {
                continue;
            }
            let mut bounds = centered(r, layout.size(cfg, rest));
            if layout == Mode::Rest && bounds.3 < r.3 {
                // Удерживаем часы на месте до появления вкладок.
                bounds.1 = if cfg.str("anchor") == "Bottom" {
                    r.1 + r.3 - bounds.3
                } else {
                    r.1
                };
            }
            let center = windows_numerics::Vector2 {
                X: bounds.0 + bounds.2 / 2.,
                Y: bounds.1 + bounds.3 / 2.,
            };
            let fit = (r.2 / bounds.2).min(r.3 / bounds.3).min(1.);
            // Компактная строка немного сжимается, плеер растёт вместе с окном.
            let scale = if layout == Mode::Rest {
                fit * (1. - 0.10 * (1. - weight))
            } else {
                fit
            };
            let interactive = !outgoing && layout == mode && weight >= 0.5;
            let pointer = if interactive {
                (
                    center.X + (mouse.0 - center.X) / scale,
                    center.Y + (mouse.1 - center.Y) / scale,
                )
            } else {
                (-1e4, -1e4)
            };
            let first_hit = self.hits.len();
            if scale < 1. {
                let transform = windows_numerics::Matrix3x2::scale_around(scale, scale, center);
                unsafe { c.rt.SetTransform(&transform) };
            }
            c.alpha = opacity * weight;
            let tabs = smooth((reveal - 0.48) / 0.26);
            self.content(
                c,
                bounds,
                layout,
                d,
                pointer,
                phase,
                palette,
                tabs,
                outgoing,
                weight,
                interactive,
            );
            if scale < 1. {
                unsafe { c.rt.SetTransform(&windows_numerics::Matrix3x2::identity()) };
            }
            // Исчезающие элементы не должны принимать нажатия.
            if !interactive {
                self.hits.truncate(first_hit);
            } else if scale < 1. {
                for (hit, _) in &mut self.hits[first_hit..] {
                    hit.0 = center.X + (hit.0 - center.X) * scale;
                    hit.1 = center.Y + (hit.1 - center.Y) * scale;
                    hit.2 *= scale;
                    hit.3 *= scale;
                }
            }
        }
        c.alpha = opacity;
        self.feedback.finish();
    }

    fn content(
        &mut self,
        c: &mut Canvas,
        r: R,
        mode: Mode,
        d: &Data,
        mouse: (f32, f32),
        phase: f32,
        (fg, muted, surface, hover, line, accent, light): (u32, u32, u32, u32, u32, u32, bool),
        tabs: f32,
        outgoing: bool,
        weight: f32,
        interactive: bool,
    ) {
        let cfg = d.cfg;
        let m = d.media;
        let mut p = Paint {
            c,
            x: r.0,
            y: r.1,
            fg,
            muted,
            surface,
            hover,
            line,
            accent,
            light,
            mouse,
            hits: &mut self.hits,
            media_motion: &mut self.media_motion,
            feedback: &mut self.feedback,
            interactive,
        };
        let now = Local::now();
        let clock = if cfg.on("showClock") {
            now.format(if cfg.on("use24HourClock") {
                "%H:%M"
            } else {
                "%I:%M %p"
            })
            .to_string()
        } else {
            String::new()
        };
        let key = m
            .keyboard
            .as_ref()
            .map(|(_, key)| key)
            .filter(|_| self.indicator_opacity > 0.);
        let indicator = self.indicator_opacity > 0. && (self.show_volume || key.is_some());
        if indicator && mode == Mode::Rest && r.3 >= 15. {
            let opacity = p.c.alpha;
            p.c.alpha *= self.indicator_opacity;
            if self.show_volume {
                p.level(
                    R(16., 0., r.2 - 32., r.3),
                    m.volume,
                    self.volume.level,
                    m.muted,
                );
            } else if let Some(event) = key {
                crate::keyboard::draw(p.c, r, cfg, event, &clock, light, false);
            }
            p.c.alpha = opacity;
            if self.indicator_opacity >= 0.5 {
                return;
            }
            p.c.alpha *= (1. - 2. * self.indicator_opacity).max(0.);
        }
        let date = if cfg.on("showDate") {
            format!(
                "{}, {} {}",
                DAYS[now.weekday().num_days_from_monday() as usize],
                now.day(),
                MONTHS[now.month0() as usize]
            )
        } else {
            String::new()
        };
        let battery = m.battery.filter(|_| cfg.on("showBattery"));
        let load = if cfg.on("showLoad") {
            format!("ЦП {:.0}%  ОЗУ {:.0}%", m.cpu * 100., m.ram * 100.)
        } else {
            String::new()
        };
        let (w, h) = (r.2, r.3);
        if mode == Mode::Hidden {
            return;
        }
        if mode == Mode::Notch {
            if m.playing && m.duration > 0. {
                let t = (h - 4.).clamp(1., 3.);
                let y = (h - t) / 2.;
                p.fill(R(8., y, w - 16., t), t / 2., hover);
                let done = (w - 16.) * (m.position() / m.duration).clamp(0., 1.);
                p.fill(R(8., y, done, t), t / 2., accent);
            }
            return;
        }
        if h < 15. {
            return;
        }

        // ---------- Пилюля ----------
        let pill = cfg.str("pillMusic");
        if mode == Mode::Rest
            && m.playing
            && !m.title.is_empty()
            && (pill == "Wide" || pill == "Mini")
        {
            let side = (h - 10.).min(50.);
            p.art(R(8., (h - side) / 2., side, side), m.art.as_ref());
            let x0 = 8. + side + 10.;
            if pill == "Mini" {
                let width = w - x0 - 3. * 28. - 18.;
                p.fit(&m.title, x0, h / 2. - 3., width, 12., true, fg);
                p.fit(&m.artist, x0, h / 2. + 11., width, 10.5, false, muted);
                for (i, kind) in ["prev", "play", "next"].iter().enumerate() {
                    p.transport(
                        R(w - 12. - 84. + i as f32 * 28., h / 2. - 12., 24., 24.),
                        kind,
                        m.playing,
                    )
                }
            } else {
                let eq = cfg.on("showEqualizer");
                let width = w - x0 - 14. - if eq { 28. } else { 0. };
                p.fit(&m.title, x0, h / 2. + 4.5, width, 12.5, true, fg);
                if eq {
                    let color = cfg.color("equalizerColor");
                    let color = if color == 0 { accent } else { color };
                    let at = if cfg.on("animateEqualizer") {
                        *p.media_motion = true;
                        phase
                    } else {
                        0.4
                    };
                    p.equalizer(w - 36., h / 2., 21., (h - 6.).clamp(3., 14.), color, at);
                }
            }
            if m.duration > 0. && d.shape.is_none() {
                let frac = (m.position() / m.duration).clamp(0., 1.);
                p.fill(R(14., h - 5., w - 28., 2.), 1., hover);
                p.fill(R(14., h - 5., (w - 28.) * frac, 2.), 1., accent);
            }
            return;
        }
        if mode == Mode::Rest {
            let base = h / 2. + 5.;
            let playing = cfg.on("showEqualizer") && m.playing;
            let chip = if let Some(t) = self.recording {
                format!("● {}", time(t.as_secs_f32()))
            } else if let Some((t, _)) = &self.timer {
                format!("◷ {t}")
            } else if !m.chip.is_empty() {
                m.chip.clone()
            } else if cfg.on("weatherInPill") && !playing {
                m.temp.clone()
            } else {
                String::new()
            };
            let vpn = chip == "VPN" || chip.starts_with("VPN ");
            let bold = !vpn;
            let cw = if chip.is_empty() {
                0.
            } else {
                p.c.measure(&chip, 11.5, bold)
            };
            let clock_width = if clock.is_empty() {
                0.
            } else {
                p.c.measure(&clock, 15., true)
            };
            let charge = battery.filter(|_| !playing).map(|percent| {
                let label = format!("{percent}%");
                let tw = p.c.measure(&label, 12., false);
                (
                    percent,
                    label,
                    tw,
                    StatusRow::layout(w, clock_width, cw, tw),
                )
            });
            let inset = charge.as_ref().map_or(16., |v| v.3.inset);
            let mut left = inset;
            if !clock.is_empty() {
                p.text(&clock, left, base, 15., true, LEFT, fg);
                let gap = charge.as_ref().map_or(12., |v| v.3.gap);
                if m.caps_on && cfg.on("eventCaps") && cfg.on("capsIndicator") {
                    p.dot(
                        left + clock_width + gap * 0.5,
                        h * 0.5 - 4.,
                        1.8,
                        cfg.color("capsColor"),
                    );
                }
                left += clock_width + gap;
            }
            let mut x = w - inset;
            let room = if let Some((percent, label, tw, row)) = charge {
                if x - left >= tw {
                    p.battery(x, h / 2., &label, row.icon, percent, m.charging);
                    x -= tw + if row.icon { BATTERY_SPACE } else { 0. };
                    x -= row.gap;
                }
                row.chip_room
            } else {
                (x - left - if playing { 34.5 } else { 0. }).max(0.)
            };
            if !chip.is_empty() && room >= 8. {
                let color = if self.recording.is_some() {
                    RED
                } else if self.timer.is_some() {
                    0xffff9f0a
                } else if vpn {
                    if light {
                        0xff31618c
                    } else {
                        0xff9ec9f4
                    }
                } else {
                    accent
                };
                let width = room.min(cw);
                let start = x - width;
                if (vpn || self.recording.is_some() || self.timer.is_some())
                    && h >= 26.
                    && room >= cw
                    && start >= left + 5.
                {
                    p.fill(
                        R(start - 5., h / 2. - 10., width + 10., 20.),
                        8.,
                        alpha(color, 30),
                    );
                }
                if cw <= room {
                    p.text(&chip, x, h / 2. + 4., 11.5, bold, RIGHT, color);
                } else {
                    p.fit(&chip, start, h / 2. + 4., width, 11.5, bold, color);
                }
                if self.recording.is_some() {
                    p.hit(R(start, 0., width, h), "cap:record")
                } else if self.timer.is_some() {
                    p.hit(R(start, 0., width, h), "tab4")
                }
                x = start - 12.;
            }
            if playing {
                let color = cfg.color("equalizerColor");
                let color = if color == 0 { accent } else { color };
                let at = if cfg.on("animateEqualizer") {
                    *p.media_motion = true;
                    phase
                } else {
                    0.4
                };
                let start = x - (4. * 3. + 3. * 3.5);
                p.equalizer(start, h / 2., 22.5, (h - 3.).min(16.), color, at);
                x = start - 12.;
            } else if battery.is_none() && chip.is_empty() && (!date.is_empty() || !load.is_empty())
            {
                let text = if load.is_empty() { &date } else { &load };
                if p.c.measure(text, 12., false) <= x - left {
                    p.text(text, x, base, 12., false, RIGHT, muted);
                    x -= p.c.measure(text, 12., false) + 12.;
                }
            }
            if let Some(line) = m.lyric().filter(|_| m.playing && cfg.on("showLyrics")) {
                if x - left > 60. {
                    p.marquee(left, base, x - left, 11., line)
                }
            }
            return;
        }

        if matches!(mode, Mode::Card(..)) {
            if outgoing {
                if let Some((card, alarm)) = &self.retiring {
                    p.notice(card, *alarm, w, h, weight);
                }
            } else if let Some(card) = &self.card {
                p.notice(card, self.alarm, w, h, weight);
            }
            return;
        }

        let today = self.tab == 0 && home::idle(m);
        if today {
            // The navigation sits on the same shaded panorama in either theme.
            p.light = false;
            p.fg = 0xfffcfcfe;
            p.muted = 0xffc7cbd4;
            p.line = 0x36ffffff;
            p.surface = 0x27ffffff;
        }
        if tabs > 0.005 {
            let first_tab = p.hits.len();
            let opacity = p.c.alpha;
            p.c.alpha *= tabs;
            let position = self
                .selection
                .at(self.tab, phase, cfg, tabs < 0.99 || outgoing);
            let (slot, hint) = p.navigation(w, cfg, self.tab, position);
            if indicator && slot.2 >= 35. {
                p.c.alpha *= self.indicator_opacity;
                if self.show_volume {
                    p.level(slot, m.volume, self.volume.level, m.muted);
                } else if let Some(event) = key {
                    let slot = p.rect(slot);
                    crate::keyboard::draw(p.c, slot, cfg, event, "", p.light, true);
                }
            } else {
                let status = if cfg.on("showMetrics") {
                    self.stats.as_str()
                } else {
                    &load
                };
                let (time, day) = if today {
                    ("", "")
                } else {
                    (clock.as_str(), date.as_str())
                };
                p.info(slot, hint, time, day, status, battery, m.charging);
            }
            if tabs < 0.5 {
                p.hits.truncate(first_tab);
            }
            p.c.alpha = opacity;
        }

        if self.tab == 0 {
            if today {
                p.today(w, h, m, &clock, &date, cfg);
            } else {
                p.player(w, h, m, cfg, self.scrub, phase);
            }
            return;
        }

        // ---------- Вкладки ----------
        p.x += 16.;
        p.y += 44.;
        let w = w - 32.;
        let h = h - 56.;
        if w < 325. || h < (if self.tab == 2 { 90. } else { 140. }) {
            return;
        }
        let area = p.rect(R(-1., -1., w + 2., h + 2.));
        p.c.clip(area);
        match self.tab {
            1 => p.history(w, h, d, &mut self.scroll),
            2 => p.shelf_panel(w, h, d.shelf, &mut self.scroll),
            3 => p.text_panel(w, h, &self.text, self.undo.is_some(), self.qr.as_ref()),
            4 => {
                let right = (w * 0.41).clamp(150., 224.);
                let left = w - right - 10.;
                p.notebook(left, h, &self.notes, &mut self.folder, &mut self.scroll);
                p.schedule(
                    R(w - right, 0., right, h),
                    self.timer.as_ref(),
                    &self.reminders,
                );
            }
            5 => p.controls_panel(w, h, m, cfg.color("iconColor")),
            6 => p.forecast(w, h, d),
            7 => p.tools_panel(w, h, d, self.recording, cfg.color("iconColor")),
            _ => {}
        }
        p.c.unclip()
    }
}

mod panels;
