use crate::{
    config::Options,
    gpu::{Canvas, Rect as R},
    motion::Mode,
};
use chrono::{Datelike, Local};
use di_capture::Clip;
use di_services::{Card, State};
use di_tools::{Note, Reminder};
use serde_json::Value;
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub struct View {
    pub tab: usize,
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
    /// Строка песни не помещается и едет: только тогда нужны кадры в такт экрану.
    pub scrolling: bool,
    pub last_expanded: Option<Mode>,
    pub last_compact: Option<Mode>,
    pub key_opacity: f32,
}
pub struct Data<'a> {
    /// Общий контур чёлки для заливки и региона окна.
    pub shape: Option<&'a [(f32, f32)]>,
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
    scrolling: &'a mut bool,
}

const RED: u32 = 0xffff6961;
const GREEN: u32 = 0xff34c759;
const LEFT: u8 = 0;
const CENTER: u8 = 1;
const RIGHT: u8 = 2;
const DAYS: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
const MONTHS: [&str; 12] = [
    "янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек.",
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
        Self { inset, gap, icon, chip_room }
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
            let occupied = 2. * (row.inset + row.gap) + 44. + 32. + row.chip_room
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
    fn battery(&mut self, right: f32, cy: f32, label: &str, icon: bool, percent: u8, charging: bool) {
        let level = match (charging, percent) {
            (true, _) => GREEN,
            (_, 0..=20) => RED,
            _ => self.fg,
        };
        let text_right = if icon { right - BATTERY_SPACE } else { right };
        self.text(label, text_right, cy + 4.3, 12., false, RIGHT,
            if icon { self.fg } else { level });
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
        self.fill(R(cx - radius, cy - radius, radius * 2., radius * 2.), radius, color)
    }
    fn hit(&mut self, r: R, id: &str) {
        let rect = self.rect(r);
        self.hits.push((rect, id.into()))
    }
    fn button(&mut self, r: R, label: &str, id: &str, glyph: &str, primary: bool, danger: bool) {
        let hover = self.over(r);
        let fg = if primary {
            self.fill(r, 6., if hover { alpha(self.accent, 225) } else { self.accent });
            let [_, red, green, blue] = self.accent.to_be_bytes();
            if 0.299 * red as f32 + 0.587 * green as f32 + 0.114 * blue as f32 > 140. {
                0xff0e0d0b
            } else {
                0xfff4f1ea
            }
        } else {
            self.fill(r, 8., match (danger,hover) {
                (true,true)=>0x33ff453a,(true,false)=>0x16ff453a,
                (_,true)=>self.hover,_=>self.surface
            });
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
        let hover = self.over(r);
        let color = if tint != 0 {
            alpha(tint, if active || hover { 255 } else { 150 })
        } else if active || hover {
            self.fg
        } else {
            self.muted
        };
        if active || hover {
            self.fill(r,9.,if active {alpha(self.accent,36)} else {self.surface});
        }
        self.glyph(g, r.0+r.2/2., r.1+r.3/2., r.2.min(r.3)*0.52,color);
        self.hit(r, id)
    }
    /// Строка списка: подсветка под курсором и линия снизу.
    fn row(&mut self, r: R) -> bool {
        let hover = self.over(r);
        if hover {
            self.fill(r, 4., self.surface)
        }
        self.fill(R(r.0, r.1 + r.3, r.2, 1.), 0., self.line);
        hover
    }
    /// Плитка погоды: тонкий контур.
    fn tile(&mut self, r: R, tint: u32) {
        self.outline(r, 8., self.line);
        if tint != 0 {
            self.fill(r, 12., tint)
        }
    }
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: u32) {
        let (ox, oy) = (self.x, self.y);
        self.c.polyline(&[(x1 + ox, y1 + oy), (x2 + ox, y2 + oy)], width, color)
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
                self.line(cx + 2. * k, cy + 6. * k, cx - 3. * k, cy + 13. * k, 2.6 * k, sun);
                self.line(cx - 3. * k, cy + 13. * k, cx + 3. * k, cy + 13. * k, 2.6 * k, sun);
                self.line(cx + 3. * k, cy + 13. * k, cx - 2. * k, cy + 19. * k, 2.6 * k, sun)
            }
            _ => {
                cloud_at(self, cx, cy - 5. * k, 0.95 * k);
                for dx in [-9., 0., 9.] {
                    self.line(cx + dx * k, cy + 8. * k, cx + (dx - 3.) * k, cy + 16. * k, 2.2 * k, rain)
                }
            }
        }
    }
    fn art(&mut self, r: R, img: Option<&std::sync::Arc<di_services::Image>>) {
        if let Some(i) = img {
            self.c.image(self.rect(r), i)
        } else {
            self.fill(r, 10., if self.light { self.surface } else { 0xff26262c });
            let p = |u: f32, v: f32| (self.x + r.0 + u * r.2, self.y + r.1 + v * r.3);
            let color = alpha(self.muted, 170);
            self.c
                .poly(&[p(0.49, 0.28), p(0.53, 0.28), p(0.53, 0.68), p(0.49, 0.68)], color);
            self.c
                .poly(&[p(0.53, 0.28), p(0.68, 0.34), p(0.68, 0.44), p(0.53, 0.38)], color);
            self.fill(
                R(r.0 + 0.34 * r.2, r.1 + 0.60 * r.3, 0.18 * r.2, 0.14 * r.3),
                0.07 * r.3,
                color,
            );
        }
    }
    /// Кнопки плеера: те же контуры, что в прежней версии.
    fn transport(&mut self, r: R, kind: &str, playing: bool) {
        if self.over(r) {
            self.dot(r.0 + r.2 / 2., r.1 + r.3 / 2., r.2 * 0.72, self.hover);
        }
        let (ox, oy) = (self.x + r.0, self.y + r.1);
        let p = |u: f32, v: f32| (ox + u * r.2, oy + v * r.3);
        let bar = |a: f32, b: f32| [p(a, 0.19), p(b, 0.19), p(b, 0.81), p(a, 0.81)];
        let color = self.fg;
        match kind {
            "prev" => {
                self.c.poly(&[p(0.78, 0.19), p(0.36, 0.50), p(0.78, 0.81)], color);
                self.c.poly(&bar(0.22, 0.32), color);
            }
            "next" => {
                self.c.poly(&[p(0.22, 0.19), p(0.64, 0.50), p(0.22, 0.81)], color);
                self.c.poly(&bar(0.68, 0.78), color);
            }
            _ if playing => {
                self.c.poly(&bar(0.30, 0.44), color);
                self.c.poly(&bar(0.56, 0.70), color);
            }
            _ => self.c.poly(&[p(0.30, 0.17), p(0.79, 0.50), p(0.30, 0.83)], color),
        }
        self.hit(r, kind)
    }
    fn marquee(&mut self, x: f32, base: f32, width: f32, size: f32, line: (&str, f32, f32)) {
        let (text, elapsed, total) = line;
        let t = (elapsed / total).clamp(0., 1.);
        let ease = t * t * (3. - 2. * t);
        let full = self.c.measure(text, size, false);
        let area = self.rect(R(x, base - size * 1.3, width, size * 1.8));
        self.c.clip(area);
        *self.scrolling |= full > width;
        let shift = (full - width).max(0.) * ease;
        self.text(text, x - shift, base, size, false, LEFT, self.accent);
        self.c.unclip()
    }
    fn scrollbar(&mut self, x: f32, top: f32, height: f32, first: usize, count: usize, rows: usize) {
        if count <= rows || rows == 0 {
            return;
        }
        let h = (height * rows as f32 / count as f32).max(18.);
        let y = top + (height - h) * first as f32 / (count - rows) as f32;
        self.fill(R(x, y, 4., h), 2., self.hover)
    }
}
impl View {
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
        self.scrolling = false;
        if r.2 <= 2. || r.3 <= 1. || fade <= 0.01 {
            return;
        }
        let cfg = d.cfg;
        let m = d.media;
        let light = cfg.str("theme") == "Light" || cfg.str("theme") == "System" && !m.dark;
        let (fg, bg, muted, surface, hover, line) = if light {
            (0xff1e1c18, 0xfff2f4f7, 0xff706c64, 0x0c281e0a, 0x1a281e0a, 0x24281e0a)
        } else {
            (
                0xfff0ede6,
                cfg.color("backgroundColor"),
                0xffa19fa7,
                0x15ffffff,
                0x25ffffff,
                0x1fffffff,
            )
        };
        let mut accent = if !cfg.on("accentFromArt") {
            cfg.color("accentColor")
        } else {
            fg
        };
        if cfg.on("accentFromArt") && m.playing {
            if let Some(art) = &m.art {
                if let Some(rgb) = art
                    .bgra
                    .chunks_exact(4)
                    .step_by(113)
                    .take(100)
                    .filter(|b| b[3] > 200)
                    .max_by_key(|b| b[0].abs_diff(b[1]))
                {
                    accent = 0xff000000
                        | ((rgb[2].max(95) as u32) << 16)
                        | ((rgb[1].max(95) as u32) << 8)
                        | rgb[0].max(95) as u32
                }
            }
        }
        c.alpha = cfg.n("opacity") * fade.clamp(0., 1.);
        match d.shape {
            Some(shape) => c.notch(shape, bg, crate::keyboard::outline(cfg, light)),
            None => c.round(r, rad, bg, 0.),
        }
        if light && d.shape.is_none() {
            c.round(r, rad, line, 1.);
        }
        let palette = (fg, muted, surface, hover, line, accent, light);
        let opacity = c.alpha;
        match mode {
            Mode::Rest | Mode::Notch => {
                self.last_compact = Some(mode);
                if reveal == 0. {
                    self.last_expanded = None;
                }
            }
            Mode::Hidden => return,
            _ => self.last_expanded = Some(mode),
        }
        let Some(expanded) = self.last_expanded else {
            self.content(c, r, mode, d, mouse, phase, palette, 1.);
            return;
        };
        let compact = self.last_compact.unwrap_or(Mode::Rest);
        let rest = crate::motion::rest_size(cfg, m);
        let (small, large) = if expanded == Mode::Card && self.card.is_none() {
            (1., 0.)
        } else {
            content_weights(reveal)
        };
        for (layout, weight) in [(compact, small), (expanded, large)] {
            if weight < 0.005 {
                continue;
            }
            let mut bounds = centered(r, layout.size(cfg, rest));
            if layout == compact && bounds.3 < r.3 {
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
            let scale = if layout == compact { fit * (1. - 0.10 * (1. - weight)) } else { fit };
            let interactive = layout == mode && weight >= 0.5;
            let pointer = if interactive {
                (center.X + (mouse.0 - center.X) / scale, center.Y + (mouse.1 - center.Y) / scale)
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
            self.content(c, bounds, layout, d, pointer, phase, palette, tabs);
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
            scrolling: &mut self.scrolling,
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
        let key = m.keyboard.as_ref().map(|(_, key)| key).filter(|_| self.key_opacity > 0.);
        if let Some(event) = key.filter(|_| mode == Mode::Rest && r.3 >= 15.) {
            let opacity = p.c.alpha;
            p.c.alpha *= self.key_opacity;
            crate::keyboard::draw(p.c, r, cfg, event, &clock, light, false);
            p.c.alpha = opacity;
            if self.key_opacity >= 0.5 {
                return;
            }
            p.c.alpha *= (1. - 2. * self.key_opacity).max(0.);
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
        if mode == Mode::Rest && m.playing && !m.title.is_empty() && (pill == "Wide" || pill == "Mini") {
            let side = h - 10.;
            p.art(R(8., 5., side, side), m.art.as_ref());
            let x0 = 8. + side + 10.;
            if pill == "Mini" {
                let width = w - x0 - 3. * 28. - 18.;
                p.fit(&m.title, x0, h / 2. - 3., width, 12., true, fg);
                p.fit(&m.artist, x0, h / 2. + 11., width, 10.5, false, muted);
                for (i, kind) in ["prev", "play", "next"].iter().enumerate() {
                    p.transport(R(w - 12. - 84. + i as f32 * 28., h / 2. - 12., 24., 24.), kind, m.playing)
                }
            } else {
                let eq = cfg.on("showEqualizer");
                let width = w - x0 - 14. - if eq { 28. } else { 0. };
                p.fit(&m.title, x0, h / 2. + 4.5, width, 12.5, true, fg);
                if eq {
                    let color = cfg.color("equalizerColor");
                    let color = if color == 0 { accent } else { color };
                    let at = if cfg.on("animateEqualizer") { phase } else { 0.4 };
                    for (i, (speed, shift)) in [(6.1, 0.), (8.3, 1.9), (4.7, 3.4), (7.2, 5.1)].iter().enumerate() {
                        let wave = 0.5 + 0.5 * f32::sin(at * speed + shift);
                        let bh = (4. + 9. * wave).min(h - 6.);
                        p.fill(R(w - 36. + i as f32 * 6., (h - bh) / 2., 3., bh), 1.5, color)
                    }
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
            let cw = if chip.is_empty() { 0. } else { p.c.measure(&chip, 11.5, bold) };
            let clock_width = if clock.is_empty() { 0. } else { p.c.measure(&clock, 15., true) };
            let charge = battery.filter(|_| !playing).map(|percent| {
                let label = format!("{percent}%");
                let tw = p.c.measure(&label, 12., false);
                (percent, label, tw, StatusRow::layout(w, clock_width, cw, tw))
            });
            let inset = charge.as_ref().map_or(16., |v| v.3.inset);
            let mut left = inset;
            if !clock.is_empty() {
                p.text(&clock, left, base, 15., true, LEFT, fg);
                let gap = charge.as_ref().map_or(12., |v| v.3.gap);
                if m.caps_on && cfg.on("eventCaps") && cfg.on("capsIndicator") {
                    p.dot(left + clock_width + gap * 0.5, h * 0.5 - 4., 1.8, cfg.color("capsColor"));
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
                    if light { 0xff31618c } else { 0xff9ec9f4 }
                } else {
                    accent
                };
                let width = room.min(cw);
                let start = x - width;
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
                let at = if cfg.on("animateEqualizer") { phase } else { 0.4 };
                let start = x - (4. * 3. + 3. * 3.5);
                for (i, (speed, shift)) in [(6.1, 0.), (8.3, 1.9), (4.7, 3.4), (7.2, 5.1)]
                    .iter()
                    .enumerate()
                {
                    let wave = 0.5 + 0.5 * f32::sin(at * speed + shift);
                    let bh = (5. + 11. * wave).min(h - 3.);
                    p.fill(R(start + i as f32 * 6.5, (h - bh) / 2., 3., bh), 1.5, color)
                }
                x = start - 12.;
            } else if battery.is_none() && chip.is_empty() && (!date.is_empty() || !load.is_empty()) {
                let text = if load.is_empty() { &date } else { &load };
                p.text(text, x, base, 12., false, RIGHT, muted);
                x -= p.c.measure(text, 12., false) + 12.;
            }
            if let Some(line) = m.lyric().filter(|_| m.playing && cfg.on("showLyrics")) {
                if x - left > 60. {
                    p.marquee(left, base, x - left, 11., line)
                }
            }
            return;
        }

        // ---------- Карточка события ----------
        if let Some(card) = self.card.as_ref() {
            if let Some(command) = &card.click {
                p.hit(R(0., 0., w, h), command)
            }
            p.fill(R(0., 14., 3., h - 28.), 1.5, accent);
            if card.image.is_some() {
                p.art(R(20., h / 2. - 30., 44., 44.), card.image.as_ref())
            }
            let start = if card.image.is_some() { 76. } else { 22. };
            p.fit(&card.title, start, 34., w - start - 52., 13.5, true, fg);
            p.fit(&card.subtitle, start, 56., w - start - 30., 12., false, muted);
            p.icon(R(w - 40., 12., 26., 26.), "\u{E711}", "dismiss", false, 0);
            if self.alarm {
                p.button(R(w - 149., h - 36., 135., 26.), "Через 10 мин", "snooze", "", false, false)
            }
            if card.file.is_some() {
                p.button(R(w - 149., h - 36., 135., 26.), "Показать файл", "reveal", "", true, false)
            }
            for (i, (label, command)) in card.buttons.iter().take(2).enumerate() {
                let b = R(w - 149. - i as f32 * 143., h - 36., 135., 26.);
                p.button(b, label, command, "", i == 0, false)
            }
            return;
        }

        // ---------- Полоса вкладок ----------
        let tint = cfg.color("iconColor");
        if tabs > 0.005 {
            let first_tab = p.hits.len();
            let opacity = p.c.alpha;
            p.c.alpha *= tabs;
            let emoji = cfg.str("tabStyle") == "Emoji";
            let glyphs = [
                "\u{E80F}", "\u{E77F}", "\u{E8B7}", "\u{E8D2}", "\u{E70B}", "\u{E713}", "\u{E753}", "\u{E7A8}",
            ];
            let tw = 28f32.min((w - 28.) / 8.);
            for (i, g) in glyphs.iter().enumerate() {
                let b = R(14. + tw * i as f32, 7., tw - 2., 26.);
                let id = format!("tab{i}");
                if emoji {
                    let active = i == self.tab;
                    if active {
                        p.fill(b, 8., surface)
                    }
                    let icon = cfg.str("tabEmoji").split_whitespace().nth(i).unwrap_or(g);
                    let a = if active || p.over(b) { 255 } else { 158 };
                    let at = p.rect(b);
                    p.c.text(at, icon, 15., 3, CENTER, alpha(fg, a));
                    p.hit(b, &id)
                } else {
                    p.icon(b, g, &id, i == self.tab, tint)
                }
            }
            let room = w - (14. + tw * 8.) - 16.;
            if let Some(event) = key.filter(|_| room >= 44.) {
                p.c.alpha *= self.key_opacity;
                let slot = p.rect(R(w - 16. - room, 4., room, 32.));
                crate::keyboard::draw(p.c, slot, cfg, event, "", light, true);
            } else if w >= 420. {
                let mut right = w - 16.;
                if let Some(percent) = battery {
                    let label = format!("{percent}%");
                    let color = if m.charging { accent } else { muted };
                    p.text(&label, right, 25., 11.5, false, RIGHT, color);
                    right -= p.c.measure(&label, 11.5, false) + 10.;
                }
                let header = if cfg.on("showMetrics") {
                    self.stats.clone()
                } else if !load.is_empty() {
                    format!("{load}  {clock}")
                } else {
                    match (clock.is_empty(), date.is_empty()) {
                        (false, false) => format!("{clock}  {date}"),
                        (false, true) => clock.clone(),
                        _ => date.clone(),
                    }
                };
                p.text(&header, right, 25., 11.5, false, RIGHT, muted);
            }
            if tabs < 0.5 {
                p.hits.truncate(first_tab);
            }
            p.c.alpha = opacity;
        }

        // ---------- Плеер ----------
        if self.tab == 0 {
            let size = 64f32.min(h - 68.).max(20.);
            let top = 40.;
            p.art(R(16., top, size, size), m.art.as_ref());
            let left = 16. + size + 14.;
            let controls = w - 16. - 102.;
            let avail = controls - 16. - left;
            let cy = top + size / 2. - 13.;
            for (i, kind) in ["prev", "play", "next"].iter().enumerate() {
                p.transport(R(controls + i as f32 * 38., cy, 26., 26.), kind, m.playing)
            }
            if !m.title.is_empty() {
                p.fit(&m.title, left, top + 22., avail, 14., true, fg);
                p.fit(&m.artist, left, top + 41., avail, 12., false, muted);
                if let Some(line) = m.lyric().filter(|_| cfg.on("showLyrics") && m.playing) {
                    p.marquee(left, top + 58., avail, 11.5, line)
                }
            } else {
                p.fit("Ничего не воспроизводится", left, top + 36., avail, 12., false, muted);
            }
            if m.duration > 0. {
                let position = self.scrub.map_or(m.position(), |f| f * m.duration);
                let at = time(position);
                let total = time(m.duration);
                let cy = h - 20.;
                p.text(&at, 16., cy + 4., 11., false, LEFT, muted);
                p.text(&total, w - 16., cy + 4., 11., false, RIGHT, muted);
                let start = 16. + p.c.measure(&at, 11., false) + 9.;
                let end = w - 16. - p.c.measure(&total, 11., false) - 9.;
                if end > start {
                    p.fill(R(start, cy - 2., end - start, 4.), 2., hover);
                    let done = (end - start) * (position / m.duration).clamp(0., 1.);
                    p.fill(R(start, cy - 2., done, 4.), 2., accent);
                    let area = R(start, cy - 11., end - start, 22.);
                    if m.can_seek && (p.over(area) || self.scrub.is_some()) {
                        p.dot(start + done, cy, 5., 0xffffffff)
                    }
                    p.hit(area, if m.can_seek { "seek" } else { "" })
                }
            }
            return;
        }

        // ---------- Вкладки ----------
        p.x += 16.;
        p.y += 44.;
        let w = w - 32.;
        let h = h - 56.;
        if w < 325. || h < 140. {
            return;
        }
        let area = p.rect(R(-1., -1., w + 2., h + 2.));
        p.c.clip(area);
        let title = [
            "",
            "Буфер обмена",
            "Полка",
            "Текст",
            "Заметки",
            "Управление",
            "",
            "Инструменты",
        ][self.tab];
        p.text(title, 0., 14., 13., true, LEFT, fg);
        match self.tab {
            1 => {
                let count = d.clips.len();
                let after = p.c.measure(title, 13., true) + 8.;
                p.text(&count.to_string(), after, 14., 11., false, LEFT, muted);
                if count==0 {
                    let y=h*0.49;
                    p.dot(w/2.,y-17.,23.,surface);
                    p.glyph("",w/2.,y-17.,21.,fg);
                    p.text("История пуста",w/2.,y+29.,14.,true,CENTER,fg);
                    p.text("Скопируйте текст, картинку или файл",w/2.,y+49.,11.5,false,CENTER,muted);
                }else{
                    p.button(R(w - 84.,0.,84.,22.),"Очистить","clear","",false,false);
                }
                let rows = ((h - 30.) / 39.).floor() as usize;
                self.scroll = self.scroll.min(count.saturating_sub(rows));
                for (j, i) in (self.scroll..count).take(rows).enumerate() {
                    let v = &d.clips[i];
                    let y = 30. + j as f32 * 39.;
                    let row = R(0., y, w - 10., 38.);
                    let over = p.row(row);
                    let g = match v.kind {
                        "files" => "\u{E8B7}",
                        "image" => "\u{EB9F}",
                        _ => "\u{E8D2}",
                    };
                    p.glyph(g, 22., y + 21., 16., muted);
                    let width = w - 10. - 46. - if over { 100. } else { 84. };
                    p.fit(&v.preview, 46., y + 23.5, width, 12.5, false, fg);
                    p.hit(row, &format!("paste:{}", v.id));
                    if over {
                        let edge = w - 10.;
                        let pin = if v.pinned { "\u{E840}" } else { "\u{E718}" };
                        p.icon(R(edge - 86., y + 8., 24., 22.), pin, &format!("pin:{}", v.id), v.pinned, 0);
                        p.icon(R(edge - 58., y + 8., 24., 22.), "\u{E8C8}", &format!("copy:{}", v.id), false, 0);
                        p.icon(R(edge - 30., y + 8., 24., 22.), "\u{E74D}", &format!("remove:{}", v.id), false, 0);
                    } else {
                        p.text(&ago(v.time), w - 20., y + 23., 10.5, false, RIGHT, muted);
                        if v.pinned {
                            p.glyph("\u{E840}", w - 76., y + 19., 12., accent)
                        }
                    }
                }
                p.scrollbar(w - 4., 30., h - 32., self.scroll, count, rows);
            }
            2 => {
                let count = d.shelf.len();
                p.text(&count.to_string(), 50., 14., 11., false, LEFT, muted);
                if count > 0 {
                    p.button(R(w - 84., 0., 84., 22.), "Очистить", "empty", "", false, false);
                    p.button(R(w - 214., 0., 122., 22.), "Забрать все", "drag", "\u{E72D}", false, false);
                } else {
                    p.text("Полка пуста", 0., 58., 13., true, LEFT, fg);
                    let hint = "Бросьте файлы на островок — он подержит их, пока не понадобятся";
                    p.fit(hint, 0., 78., w, 11.5, false, muted);
                }
                let rows = ((h - 30.) / 34.).floor() as usize;
                self.scroll = self.scroll.min(count.saturating_sub(rows));
                for (j, i) in (self.scroll..count).take(rows).enumerate() {
                    let y = 30. + j as f32 * 34.;
                    let row = R(0., y, w - 10., 33.);
                    let over = p.row(row);
                    p.glyph("\u{E7C3}", 16., y + 18., 15., muted);
                    let name = d.shelf[i].rsplit('\\').next().unwrap_or("");
                    p.fit(name, 36., y + 21., w - 90., 12.5, false, fg);
                    p.hit(row, &format!("drag:{i}"));
                    if over {
                        p.icon(R(w - 40., y + 5., 24., 23.), "\u{E711}", &format!("remove:{i}"), false, 0);
                    }
                }
                p.scrollbar(w - 4., 30., h - 32., self.scroll, count, rows);
            }
            3 => {
                if let Some((_, pixels, n)) = &self.qr {
                    let side = (h - 8.).min(210.);
                    p.fill(R(0., 4., side, side), 6., 0xffffffff);
                    let at = p.rect(R(6., 10., side - 12., side - 12.));
                    p.c.bitmap(at, *n, *n, pixels);
                    let x = side + 20.;
                    p.text("QR-код", x, 22., 14., true, LEFT, fg);
                    p.fit(&self.text, x, 42., w - x, 11.5, false, muted);
                    p.button(R(x, 62., w - x, 30.), "Скопировать картинку", "qrCopy", "\u{E8C8}", true, false);
                    p.button(R(x, 100., w - x, 30.), "Сохранить в файл", "qrSave", "\u{E74E}", false, false);
                    p.button(R(x, 138., w - x, 30.), "Назад", "back", "", false, false);
                } else {
                    p.button(R(w - 34., 0., 34., 22.), "", "refresh", "\u{E72C}", false, false);
                    let mut edge = w - 42.;
                    if self.undo.is_some() {
                        p.button(R(edge - 84., 0., 84., 22.), "Отменить", "undo", "", false, false);
                        edge -= 92.;
                    }
                    p.fit("работает с тем, что в буфере обмена", 56., 14., edge - 56., 11., false, muted);
                    p.outline(R(0., 30., w, 68.), 6., line);
                    if self.text.is_empty() {
                        p.text("В буфере нет текста", w / 2., 68., 12., false, CENTER, muted);
                    } else {
                        let start: String = self.text.chars().take(600).collect();
                        let clip = p.rect(R(12., 36., w - 24., 46.));
                        p.c.clip(clip);
                        let body = p.rect(R(12., 36., w - 24., 48.));
                        p.c.text(body, &start, 12., 4, LEFT, fg);
                        p.c.unclip();
                        let count = format!("{} симв.", self.text.chars().count());
                        p.text(&count, 12., 92., 10.5, false, LEFT, muted);
                    }
                    let step = ((h - 108. + 8.) / 4.).min(38.);
                    let cw = (w - 24.) / 4.;
                    for (i, label) in [
                        "Раскладка",
                        "ВЕРХНИЙ",
                        "нижний",
                        "Заглавные",
                        "Предложения",
                        "иНВЕРСИЯ",
                        "Транслит",
                        "В одну строку",
                        "JSON красиво",
                        "JSON сжать",
                        "В Base64",
                        "Из Base64",
                        "В URL",
                        "Из URL",
                        "Чистка пробелов",
                        "QR-код",
                    ]
                    .iter()
                    .enumerate()
                    {
                        let b = R(
                            (i % 4) as f32 * (cw + 8.),
                            108. + (i / 4) as f32 * step,
                            cw,
                            step - 8.,
                        );
                        p.button(b, label, &format!("text:{i}"), "", false, false)
                    }
                }
            }
            4 => {
                let right = 188.;
                let left = w - right - 14.;
                p.fill(R(left + 7., 0., 1., h - 2.), 0., line);
                p.button(R(left - 74., 0., 74., 22.), "Новая", "new", "", true, false);
                let mut folders = vec![String::new()];
                for n in &self.notes {
                    if !folders.contains(&n.folder) {
                        folders.push(n.folder.clone())
                    }
                }
                if !folders.contains(&self.folder) {
                    self.folder.clear()
                }
                let mut cx = 0.;
                for f in folders.iter().take(5) {
                    let label = if f.is_empty() { "Все" } else { f };
                    let cw = p.c.measure(label, 11.5, true);
                    let b = R(cx, 30., cw, 20.);
                    let active = f == &self.folder;
                    let color = if active || p.over(b) { fg } else { muted };
                    p.text(label, cx, 44., 11.5, true, LEFT, color);
                    if active {
                        p.fill(R(cx, 49., cw, 2.), 1., accent)
                    }
                    p.hit(R(cx - 4., 30., cw + 8., 20.), &format!("folder:{f}"));
                    cx += cw + 16.;
                }
                let items: Vec<_> = self
                    .notes
                    .iter()
                    .filter(|n| self.folder.is_empty() || n.folder == self.folder)
                    .collect();
                if items.is_empty() {
                    p.text("Заметок нет", 0., 82., 13., true, LEFT, fg);
                    p.text("«Новая» создаёт первую", 0., 102., 11.5, false, LEFT, muted);
                }
                let rows = ((h - 58.) / 39.) as usize;
                self.scroll = self.scroll.min(items.len().saturating_sub(rows));
                for (j, n) in items.iter().skip(self.scroll).take(rows).enumerate() {
                    let y = 58. + j as f32 * 39.;
                    let row = R(0., y, left - 6., 38.);
                    p.row(row);
                    p.fit(&n.title, 12., y + 16., left - 30., 12.5, false, fg);
                    let sub = format!("{} · {}", n.folder, n.updated.get(..10).unwrap_or(""));
                    p.fit(&sub, 12., y + 31., left - 30., 10., false, muted);
                    p.hit(row, &format!("edit:{}", n.id));
                }
                p.scrollbar(left - 3., 58., h - 60., self.scroll, items.len(), rows);
                let x = left + 14.;
                p.text("Таймер", x, 14., 13., true, LEFT, fg);
                if let Some((t, f)) = &self.timer {
                    p.text(t, x, 52., 26., true, LEFT, 0xffff9f0a);
                    p.fill(R(x, 62., right, 4.), 2., hover);
                    p.fill(R(x, 62., right * f.clamp(0., 1.), 4.), 2., 0xffff9f0a);
                    p.button(R(x, 74., right, 24.), "Остановить", "stop", "", false, true)
                } else {
                    let cw = (right - 12.) / 3.;
                    for (i, minutes) in [5, 10, 15, 25, 45, 0].iter().enumerate() {
                        let label = if *minutes == 0 {
                            "Свой…".into()
                        } else {
                            format!("{minutes} мин")
                        };
                        let b = R(
                            x + (i % 3) as f32 * (cw + 6.),
                            24. + (i / 3) as f32 * 30.,
                            cw,
                            24.,
                        );
                        p.button(b, &label, &format!("timer:{minutes}"), "", false, false)
                    }
                }
                p.text("Напоминания", x, 116., 13., true, LEFT, fg);
                let mut y = 126.;
                if self.reminders.is_empty() {
                    p.text("Нет напоминаний", x, 140., 11.5, false, LEFT, muted);
                    y = 150.;
                }
                for a in self.reminders.iter().take(3) {
                    if y + 34. > h - 28. {
                        break;
                    }
                    let row = R(x, y, right, 34.);
                    let over = p.row(row);
                    p.fit(&a.text, x + 9., y + 14., right - 34., 11.5, false, fg);
                    p.fit(&a.when, x + 9., y + 28., right - 34., 10., false, muted);
                    if over {
                        let b = R(x + right - 26., y + 6., 22., 22.);
                        p.icon(b, "\u{E711}", &format!("forget:{}", a.id), false, 0)
                    }
                    y += 38.;
                }
                p.button(R(x, (y + 2.).min(h - 26.), right, 24.), "Напомнить", "remind", "\u{E710}", false, false)
            }
            5 => {
                if m.vpn && !m.vpn_info.is_empty() {
                    p.text(&format!("VPN: {}", m.vpn_info), w, 14., 11., false, RIGHT, GREEN)
                }
                let cw = (w - 14.) / 2.;
                let state = |v: Option<bool>| match v {
                    Some(true) => "включён",
                    Some(false) => "выключен",
                    None => "нет модуля",
                };
                for (i, (g, label, value, on, id)) in [
                    ("\u{E701}", "Wi-Fi", state(m.wifi), m.wifi == Some(true), "wifi"),
                    ("\u{E702}", "Bluetooth", state(m.bluetooth), m.bluetooth == Some(true), "bluetooth"),
                    (
                        "\u{E708}",
                        "Тёмная тема",
                        if m.dark { "включена" } else { "выключена" },
                        m.dark,
                        "theme",
                    ),
                    ("\u{EA18}", "VPN", if m.vpn { "подключён" } else { "отключён" }, m.vpn, "vpn"),
                ]
                .iter()
                .enumerate()
                {
                    let b = R((i % 2) as f32 * (cw + 14.), 24. + (i / 2) as f32 * 32., cw, 31.);
                    p.row(b);
                    let cy = b.1 + 15.5;
                    p.glyph(g, b.0 + 12., cy + 1., 15., if *on { accent } else { muted });
                    p.text(label, b.0 + 32., cy + 4.5, 12.5, true, LEFT, fg);
                    let sw = p.c.measure(value, 11., false);
                    p.dot(b.0 + b.2 - 12. - sw - 8., cy, 3., if *on { accent } else { line });
                    p.text(value, b.0 + b.2 - 10., cy + 4., 11., false, RIGHT, if *on { fg } else { muted });
                    p.hit(b, id);
                }
                let y = 100.;
                p.icon(
                    R(0., y, 28., 28.),
                    if m.muted { "\u{E74F}" } else { "\u{E767}" },
                    "mute",
                    false,
                    if m.muted { muted } else { fg },
                );
                let (from, to) = (40., w - 130.);
                let done = (to - from) * m.volume.clamp(0., 1.);
                let color = if m.muted { muted } else { accent };
                p.fill(R(from, y + 13.5, to - from, 3.), 1.5, hover);
                p.fill(R(from, y + 13.5, done, 3.), 1.5, color);
                p.dot(from + done, y + 15., 5., color);
                p.hit(R(from, y, to - from, 30.), "volume");
                let percent = format!("{:.0}%", 100. * m.volume);
                p.text(&percent, to + 14., y + 19., 11.5, false, LEFT, muted);
                p.button(
                    R(w - 74., y, 74., 28.),
                    if m.mic_muted { "Выкл." } else { "Микр." },
                    "mic",
                    "\u{E720}",
                    false,
                    m.mic_muted,
                );
                p.text("Bluetooth-устройства", 0., 146., 11.5, true, LEFT, muted);
                if m.bt.is_empty() {
                    let none = if m.bluetooth == Some(false) {
                        "Bluetooth выключен"
                    } else {
                        "Нет сопряжённых устройств"
                    };
                    p.text(none, 0., 170., 11.5, false, LEFT, muted);
                }
                for (i, name) in m.bt.iter().take(3).enumerate() {
                    let y = 154. + i as f32 * 28.;
                    p.row(R(0., y, w * 0.58, 24.));
                    p.dot(12., y + 12., 3.5, muted);
                    p.fit(name, 24., y + 16., w * 0.58 - 32., 11.5, false, fg);
                }
                let px = w * 0.58 + 14.;
                let pw = (w - px - 8.) / 2.;
                for (i, (label, g, id)) in [
                    ("Блок", "\u{E72E}", "lock"),
                    ("Сон", "\u{E708}", "sleep"),
                    ("Рестарт", "\u{E777}", "restart"),
                    ("Выкл.", "\u{E7E8}", "shutdown"),
                ]
                .iter()
                .enumerate()
                {
                    let b = if h >= 190. {
                        R(
                            px + (i % 2) as f32 * (pw + 8.),
                            h - 62. + (i / 2) as f32 * 32.,
                            pw,
                            26.,
                        )
                    } else {
                        R(i as f32 * (w + 6.) / 4., h - 28., (w - 18.) / 4., 26.)
                    };
                    p.button(b, label, id, g, false, false)
                }
            }
            6 => {
                if cfg.str("weatherCity").is_empty() {
                    p.text("Город не задан", 0., 30., 13., true, LEFT, fg);
                    let hint = "Название вводится вручную: по сети остров его не определяет";
                    p.fit(hint, 0., 50., w, 11.5, false, muted);
                    p.button(R(0., 66., 150., 26.), "Выбрать город", "city", "", true, false)
                } else if let Some(wx) = &m.wx {
                    // Слева погода сейчас, справа часы и плитки.
                    let sky = if wx.is_day { 0xff3b4f6e } else { 0xff1d2233 };
                    p.fill(R(0., 0., 150., h), 14., sky);
                    p.fit(&m.city, 12., 20., 100., 12., true, 0xfff2f4f7);
                    p.icon(R(120., 6., 26., 26.), "\u{E72C}", "weather", false, 0xfff2f4f7);
                    p.hit(R(0., 6., 110., 26.), "city");
                    p.wicon(wx.code, wx.is_day, 42., 66., 50.);
                    p.text(&m.temp, 12., 118., 32., true, LEFT, 0xfff2f4f7);
                    p.fit(&m.weather, 12., 140., 130., 12.5, false, 0xfff2f4f7);
                    p.fit(&format!("Ощущается {}°", wx.feels), 12., 157., 130., 10.5, false, 0xffc9d1e0);
                    if !wx.hint.is_empty() && h > 200. {
                        p.fill(R(8., h - 58., 134., 48.), 10., 0x30000000);
                        let at = p.rect(R(16., h - 54., 120., 40.));
                        p.c.text(at, &wx.hint, 10.5, 4, LEFT, 0xfff2f4f7);
                    }
                    let (x0, tw) = (158., w - 158.);
                    p.tile(R(x0, 0., tw, 72.), 0);
                    let cw = (tw - 8.) / 7.;
                    for (i, hour) in wx.hourly.iter().take(7).enumerate() {
                        let cx = x0 + 4. + cw * i as f32 + cw / 2.;
                        let label = if i == 0 { "Сейчас" } else { hour.time.as_str() };
                        p.text(label, cx, 15., 9.5, false, CENTER, muted);
                        p.wicon(hour.code, true, cx, 33., 18.);
                        p.text(&format!("{}°", hour.temp), cx, 53., 12., true, CENTER, fg);
                        if hour.precip >= 30. {
                            p.text(&format!("{:.0}%", hour.precip), cx, 66., 9., false, CENTER, 0xff5aaaff);
                        }
                    }
                    let cell = (tw - 16.) / 3.;
                    let tile = |i: usize, row: usize| {
                        R(x0 + i as f32 * (cell + 8.), 80. + row as f32 * 84., cell, 76.)
                    };
                    // ветер
                    let b = tile(0, 0);
                    p.tile(b, 0);
                    p.text("ВЕТЕР", b.0 + 10., b.1 + 16., 9., true, LEFT, muted);
                    p.text(&format!("{:.0} м/с", wx.wind), b.0 + 10., b.1 + 44., 17., true, LEFT, fg);
                    let names = ["С", "СВ", "В", "ЮВ", "Ю", "ЮЗ", "З", "СЗ"];
                    let dir = names[((wx.wind_dir / 45.).round() as usize) % 8];
                    p.text(dir, b.0 + 10., b.1 + 64., 10.5, false, LEFT, muted);
                    let (cx, cy) = (b.0 + b.2 - 26., b.1 + 44.);
                    p.fill(R(cx - 17., cy - 17., 34., 34.), 17., alpha(muted, 60));
                    p.fill(R(cx - 15.5, cy - 15.5, 31., 31.), 15.5, 0xff0c0c0e);
                    let a = (wx.wind_dir + 180.).to_radians();
                    p.line(cx - 10. * a.sin(), cy + 10. * a.cos(), cx + 11. * a.sin(), cy - 11. * a.cos(), 2., fg);
                    p.dot(cx, cy, 2., fg);
                    // влажность
                    let b = tile(1, 0);
                    p.tile(b, 0);
                    p.text("ВЛАЖНОСТЬ", b.0 + 10., b.1 + 16., 9., true, LEFT, muted);
                    p.text(&format!("{:.0}%", wx.humidity), b.0 + 10., b.1 + 44., 17., true, LEFT, fg);
                    p.fill(R(b.0 + 10., b.1 + 52., b.2 - 20., 4.), 2., hover);
                    p.fill(R(b.0 + 10., b.1 + 52., (b.2 - 20.) * (wx.humidity / 100.).clamp(0., 1.), 4.), 2., 0xff4fd1b5);
                    p.text(&format!("Точка росы {}°", wx.dew), b.0 + 10., b.1 + 69., 10., false, LEFT, muted);
                    // давление
                    let b = tile(2, 0);
                    p.tile(b, 0);
                    p.text("ДАВЛЕНИЕ", b.0 + 10., b.1 + 16., 9., true, LEFT, muted);
                    p.text(&format!("{:.0}", wx.pressure_mmhg), b.0 + 10., b.1 + 44., 17., true, LEFT, fg);
                    p.text("мм рт. ст.", b.0 + 46., b.1 + 44., 10., false, LEFT, muted);
                    let trend = match wx.pressure_trend {
                        -1 => "↓ падает",
                        1 => "↑ растёт",
                        _ => "стабильно",
                    };
                    p.text(trend, b.0 + 10., b.1 + 66., 10.5, false, LEFT, muted);
                    if h >= 250. {
                        // солнце
                        let b = tile(0, 1);
                        p.tile(b, 0);
                        p.text("СОЛНЦЕ", b.0 + 10., b.1 + 16., 9., true, LEFT, muted);
                        let (ax, ay, ar) = (b.0 + b.2 / 2., b.1 + 52., b.2 / 2. - 16.);
                        let arc: Vec<(f32, f32)> = (0..=20)
                            .map(|k| {
                                let t = std::f32::consts::PI * k as f32 / 20.;
                                (ax - ar * t.cos(), ay - 24. * t.sin())
                            })
                            .collect();
                        let off = (p.x, p.y);
                        let arc: Vec<_> = arc.iter().map(|q| (q.0 + off.0, q.1 + off.1)).collect();
                        p.c.polyline(&arc, 1., alpha(0xffffcc33, 120));
                        if (0. ..=1.).contains(&wx.sun_progress) {
                            let t = std::f32::consts::PI * wx.sun_progress;
                            p.dot(ax - ar * t.cos(), ay - 24. * t.sin(), 4., 0xffffcc33);
                        }
                        p.text(&format!("↑ {}   ↓ {}", wx.sunrise, wx.sunset), b.0 + 10., b.1 + 70., 10., false, LEFT, muted);
                        // осадки
                        let b = tile(1, 1);
                        p.tile(b, 0);
                        p.text("ОСАДКИ", b.0 + 10., b.1 + 16., 9., true, LEFT, muted);
                        p.text(&format!("{:.1} мм", wx.precip_day), b.0 + 10., b.1 + 44., 17., true, LEFT, fg);
                        p.text("за сутки", b.0 + 10., b.1 + 66., 10.5, false, LEFT, muted);
                        // УФ
                        let b = tile(2, 1);
                        p.tile(b, 0);
                        p.text("УФ-ИНДЕКС", b.0 + 10., b.1 + 16., 9., true, LEFT, muted);
                        let name = match wx.uv {
                            u if u < 3. => "низкий",
                            u if u < 6. => "умеренный",
                            u if u < 8. => "высокий",
                            _ => "очень высокий",
                        };
                        p.text(&format!("{:.0}", wx.uv), b.0 + 10., b.1 + 44., 17., true, LEFT, fg);
                        p.text(name, b.0 + 38., b.1 + 44., 10.5, false, LEFT, muted);
                        for (k, col) in [0xff34c759u32, 0xffffd60a, 0xffff9f0a, 0xffff453a].iter().enumerate() {
                            let seg = (b.2 - 20.) / 4.;
                            p.fill(R(b.0 + 10. + seg * k as f32, b.1 + 54., seg - 1., 4.), 2., *col);
                        }
                        p.dot(b.0 + 10. + (b.2 - 20.) * (wx.uv / 11.).clamp(0., 1.), b.1 + 56., 4., 0xffffffff);
                        p.text(&format!("Завтра до {:.0}", wx.uv_tomorrow), b.0 + 10., b.1 + 70., 10., false, LEFT, muted);
                    }
                } else {
                    p.fit(&m.city, 0., 14., w - 70., 13., true, fg);
                    p.icon(R(w - 28., 0., 28., 22.), "\u{E70F}", "city", false, 0);
                    p.icon(R(w - 58., 0., 28., 22.), "\u{E72C}", "weather", false, 0);
                    p.text(&m.temp, 0., 58., 34., true, LEFT, fg);
                    p.text(&m.weather, 0., 80., 12.5, false, LEFT, fg);
                    p.text("Загружаю прогноз…", 0., 110., 11.5, false, LEFT, muted);
                }
            }
            7 => {
                let cw = (w - 14.) / 2.;
                for (i, (g, label, op)) in [
                    ("\u{E722}", "Снимок области", 2),
                    ("\u{E790}", "Пипетка", 5),
                    ("\u{E8D2}", "Текст с экрана", 3),
                    ("\u{E714}", "Запись экрана", 6),
                    ("\u{E71E}", "QR с экрана", 4),
                    ("\u{E77F}", "Чистая вставка", 7),
                ]
                .iter()
                .enumerate()
                {
                    let b = R(
                        (i % 2) as f32 * (cw + 14.),
                        24. + (i / 2) as f32 * 34.,
                        cw,
                        33.,
                    );
                    p.row(b);
                    let cy = b.1 + 16.5;
                    let rec = self.recording.filter(|_| *op == 6);
                    let color = if rec.is_some() { RED } else { accent };
                    let glyph = if rec.is_some() { "\u{E71A}" } else { g };
                    let tone=if tint!=0{tint}else if light{0xff2866ad}else{[0xff75bbff,0xffffba67,0xff78d3c2,0xffff7879,0xffb5a2ff,0xff82c9ff][i]};
                    p.fill(R(b.0+2.,cy-11.,22.,22.),7.,alpha(tone,31));
                    p.glyph(glyph,b.0+13.,cy,13.,if rec.is_some(){color}else{tone});
                    let hint = match rec {
                        Some(t) => time(t.as_secs_f32()),
                        None => cfg.str(crate::platform::KEYS[*op]).to_string(),
                    };
                    let hw = p.c.measure(&hint, 11., false);
                    p.fit(
                        if rec.is_some() { "Остановить запись" } else { label },
                        b.0 + 38.,
                        cy + 4.5,
                        cw - 60. - hw,
                        12.5,
                        true,
                        if rec.is_some() { RED } else { fg },
                    );
                    p.text(&hint, b.0 + cw - 10., cy + 4., 11., false, RIGHT, muted);
                    p.hit(b, crate::platform::OPS[*op]);
                }
                let cy = 136.;
                p.text("Недавние цвета", 0., cy + 10., 11.5, true, LEFT, muted);
                if d.colors.is_empty() {
                    p.text("Пока пусто — возьмите цвет пипеткой", 120., cy + 10., 11.5, false, LEFT, muted);
                }
                for (i, s) in d.colors.iter().take(12).enumerate() {
                    let b = R(i as f32 * 30., cy + 18., 24., 24.);
                    let color = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
                    p.fill(b, 3., 0xff000000 | color);
                    p.outline(b, 3., line);
                    if p.over(b) {
                        p.text(s, b.0 + 12., b.1 + 36., 9.5, false, CENTER, fg)
                    }
                    p.hit(b, &format!("color:{s}"))
                }
                let by = h - 26.;
                let bw = (w - 16.) / 3.;
                for (i, (label, g, id)) in [
                    ("Папка снимков", "\u{E8B7}", "cap:shots_folder"),
                    ("Папка записей", "\u{E714}", "cap:records_folder"),
                    ("Настройки", "\u{E713}", "settings"),
                ]
                .iter()
                .enumerate()
                {
                    p.button(R(i as f32 * (bw + 8.), by, bw, 24.), label, id, g, false, false)
                }
            }
            _ => {}
        }
        p.c.unclip()
    }
}
