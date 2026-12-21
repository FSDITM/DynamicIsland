use crate::{
    config::{self, Options},
    gpu::{Canvas, Rect},
    platform::*,
};
use serde_json::{json, Value};
mod app_sources;
mod apps;
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::*, Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
const GROUPS:&[(&str,&str)]=&[
("Внешний вид","islandStyle Форма острова|theme Тема|pillMusic Во время музыки|restWidth Ширина в покое|restHeight Высота в покое|cornerRadius Скругление углов|opacity Непрозрачность|shadowStrength Сила тени|expandedWidth Ширина плеера|expandedHeight Высота плеера|notchWidth Ширина полоски|notchHeight Толщина полоски|notchOutline Яркость контура чёлки|accentFromArt Акцент из обложки|accentColor Цвет интерфейса|backgroundColor Цвет фона|equalizerColor Цвет эквалайзера|iconColor Цвет значков|tabStyle Значки вкладок|tabEmoji Эмодзи вкладок|fontFamily Шрифт"),
("Поведение","collapseMode Когда сворачиваться|collapseApps Приложения|collapsedLook Свёрнутый вид|hideInFullscreen Скрывать в полноэкранном режиме|passThrough Сквозной режим|autoHide Автоскрытие у края|hoverDelayMs Задержка раскрытия|hoverOverWindowDelayMs Задержка над окном|motionStyle Анимация острова|animationSpeed Скорость анимаций|frameRate Частота анимации|animateEqualizer Анимация эквалайзера|peekOnTrackChange Показывать новый трек|peekSeconds Длительность показа|runOnStartup Запускать при входе в систему"),
("Расположение","monitorIndex Экран|anchor Край экрана|horizontalOffset Смещение по горизонтали|topOffset Отступ от края экрана|islandScale Масштаб острова|panelWidth Ширина панели|panelHeight Высота панели"),
("Содержимое","showClock Часы|use24HourClock 24-часовой формат|showDate Дата|showBattery Заряд батареи|showEqualizer Эквалайзер|showLyrics Слова песни|showLoad Нагрузка на компьютер|showMetrics Частота кадров"),
("Панель и события","clipboardHistory История буфера обмена|clipboardLimit Лимит записей|eventMicCam Микрофон и камера|eventDownloads Загрузки файлов|eventVpn VPN|eventSteam Загрузки Steam|eventRecording Запись экрана OBS|wheelVolume Громкость колесом|volumeKeys Кнопки громкости на острове|volumeDevice Устройство вывода|micDevice Микрофон|searchUrl Поиск в интернете"),
("Клавиатура","eventLayout Показывать смену языка|eventCaps Показывать Caps Lock|keyStyle Вид индикатора|keyDurationMs Длительность показа|keyColor Цвет раскладки|capsColor Цвет Caps Lock|capsIndicator Точка у часов при Caps Lock"),
("Уведомления","showNotifications Показывать уведомления|notificationBlocklist Исключённые приложения|islandOnlyNotifications Скрывать баннеры Windows|islandOnlyApps Список мессенджеров"),
("Снимки и запись","screenshotFolder Папка снимков|recordFolder Папка записей|recordFps Кадров в секунду|recordHighQuality Высокое качество|recordGif Запись в GIF|islandInCapture Показывать остров в кадре|autoPasteAfterShot Вставлять после снимка"),
("Погода","weatherCity Город|weatherInPill Температура рядом с часами|rainWarning Предупреждать об осадках|fahrenheit Градусы Фаренгейта"),
("Горячие клавиши","hotkey Показать или скрыть|hotkeyCommandBar Быстрые команды|hotkeyScreenshot Снимок области|hotkeyOcr Текст с экрана|hotkeyQr QR с экрана|hotkeyColor Пипетка|hotkeyRecord Запись экрана|hotkeyPastePlain Вставить без форматирования|hotkeyPassThrough Сквозной режим|hotkeyStyle Сменить вид"),
("О программе","")];

fn choices(k: &str) -> &'static [(&'static str, &'static str)] {
    match k {
        "keyStyle" => &[
            ("Label", "С названием"),
            ("Clock", "Рядом с часами"),
            ("Minimal", "Минимум"),
        ],
        "motionStyle" => &[
            ("Smooth", "Плавная"),
            ("Fast", "Быстрая"),
            ("None", "Без анимации"),
        ],
        "theme" => &[("Dark", "Тёмная"), ("Light", "Светлая"), ("System", "Авто")],
        "frameRate" => &[("Auto", "Авто"), ("60", "60 FPS"), ("120", "120 FPS")],
        "tabStyle" => &[("Icons", "Значки"), ("Emoji", "Эмодзи")],
        "islandStyle" => &[("Classic", "Капсула"), ("Liquid", "Чёлка")],
        "pillMusic" => &[("Normal", "Часы"), ("Wide", "Трек"), ("Mini", "Плеер")],
        "collapseMode" => &[
            ("Never", "Никогда"),
            ("ListedApps", "По списку"),
            ("AllWindows", "Все окна"),
        ],
        "collapsedLook" => &[("Notch", "Полоска"), ("Hidden", "Скрыть")],
        "anchor" => &[("Top", "Сверху"), ("Bottom", "Снизу")],
        _ => &[],
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Theme {
    light: bool,
    ink: u32,
    secondary: u32,
    detail: u32,
    background: u32,
    sidebar: u32,
    group: u32,
    control: u32,
    selected: u32,
    segment: u32,
    line: u32,
    hover: u32,
    accent: u32,
    track: u32,
    inactive: u32,
    danger: u32,
}

impl Theme {
    fn new(light: bool) -> Self {
        let color = |dark, day| if light { day } else { dark };
        Self {
            light,
            ink: color(0xfff6f5f2, 0xff19191b),
            secondary: color(0xffababae, 0xff62636b),
            detail: color(0xffd3d3d6, 0xff34353b),
            background: color(0xff171719, 0xfff3f3f6),
            sidebar: color(0xff1e1e20, 0xffeaeaec),
            group: color(0xff232325, 0xffffffff),
            control: color(0xff303033, 0xffe5e5ea),
            selected: color(0xff37373a, 0xffd9dade),
            segment: color(0xff515154, 0xffffffff),
            line: color(0x19ffffff, 0x19090915),
            hover: color(0x0dffffff, 0x0a101021),
            accent: color(0xff5ba6ff, 0xff1378e4),
            track: color(0xff49494c, 0xffd9dae0),
            inactive: color(0xff50535f, 0xffb5b6be),
            danger: color(0xfffa9896, 0xffbe3328),
        }
    }

    fn from_config(cfg: &Value, system_dark: bool) -> Self {
        Self::new(crate::ui::light_theme(cfg, system_dark))
    }

    unsafe fn apply(self, h: HWND) {
        let dark = i32::from(!self.light);
        let caption = self.background.swap_bytes() >> 8;
        SetWindowLongPtrW(h, GWLP_USERDATA, self.light as isize);
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, (&caption as *const u32).cast(), 4);
    }
}
const SIDEBAR: f32 = 232.;
const NAV_Y: f32 = 108.;
const SEARCH: Rect = Rect(16., 62., SIDEBAR - 32., 33.);
const FIELDS: &[&str] = &[
    "\u{e790}", "\u{e713}", "\u{e7f4}", "\u{e8a9}", "\u{e8a1}", "\u{e765}", "\u{ea8f}", "\u{e722}",
    "\u{e753}", "\u{e7c9}", "\u{e946}",
];
const SAMPLES: &[(&str, &str)] = &[("", "В покое"), ("", "Музыка"), ("", "Плеер")];

fn section_height(height: f32) -> f32 {
    ((height - NAV_Y - 97.) / GROUPS.len() as f32).clamp(23., 39.)
}

fn footer(h: f32, index: usize) -> Rect {
    Rect(12., h - 81. + 33. * index as f32, SIDEBAR - 24., 32.)
}
fn controls(row: Rect) -> Rect {
    let width = (row.2 * 0.46).min(266.);
    Rect(
        row.0 + row.2 - width - 17.,
        row.1 + (row.3 - 30.) / 2.,
        width,
        30.,
    )
}
fn slider(row: Rect, x: f32, k: &str) -> Option<Value> {
    let (lo, hi, step) = config::range(k)?;
    let b = controls(row);
    let frac = ((x - b.0) / (b.2 - 73.).max(1.)).clamp(0., 1.);
    Some(config::number(
        (lo + ((hi - lo) * frac / step).round() * step).clamp(lo, hi),
    ))
}
fn group_at(y: f32, h: f32) -> Option<usize> {
    let i = ((y - NAV_Y) / section_height(h)).floor() as isize;
    (0..GROUPS.len() as isize)
        .contains(&i)
        .then_some(i as usize)
}
fn segment_at(b: Rect, x: f32, n: usize) -> usize {
    (((x - b.0 - 3.) / (b.2 - 6.).max(1.) * n as f32).floor() as usize).min(n - 1)
}
fn direct(k: &str) -> bool {
    choices(k).len() == 2 || matches!(k, "theme" | "pillMusic" | "collapseMode" | "frameRate")
}
fn segmented(c: &mut Canvas, r: Rect, items: &[(&str, &str)], selected: usize, theme: Theme) {
    c.round(r, 10., theme.control, 0.);
    let width = (r.2 - 6.) / items.len() as f32;
    for (i, &(_, label)) in items.iter().enumerate() {
        let tab = Rect(r.0 + 3. + width * i as f32, r.1 + 3., width, r.3 - 6.);
        if selected == i {
            c.round(tab, 7., theme.segment, 0.);
            c.round(tab, 7., theme.line, 0.8);
        }
        c.text(
            tab,
            label,
            12.,
            if selected == i { 1 } else { 0 },
            1,
            if selected == i {
                theme.ink
            } else {
                theme.secondary
            },
        );
    }
}

fn sample_island(
    c: &mut Canvas,
    cfg: &Value,
    b: Rect,
    sample: usize,
    keyboard: bool,
    theme: Theme,
) {
    c.artwork(b, 17., crate::ui::scenery(), true);
    c.round(b, 17., 0x2bffffff, 0.8);
    if keyboard {
        let half = b.2 / 2.;
        for (x, event) in [(b.0, 0), (b.0 + half, 2)] {
            sample_state(c, cfg, Rect(x, b.1, half, b.3), 0, Some(event), theme);
        }
    } else {
        sample_state(c, cfg, b, sample, None, theme);
    }
}

fn sample_state(
    c: &mut Canvas,
    cfg: &Value,
    b: Rect,
    sample: usize,
    key: Option<usize>,
    theme: Theme,
) {
    use crate::{
        motion::{self, Mode},
        ui::{Data, View},
    };
    use windows_numerics::{Matrix3x2, Vector2};
    let mut media = di_services::State::default();
    media.keyboard = key.map(|i| (std::time::Instant::now(), crate::keyboard::sample(i)));
    media.playing = sample != 0;
    media.title = "Сумерки".into();
    media.artist = "Тихий океан".into();
    media.battery = Some(86);
    media.duration = 216.;
    media.temp = "+12°".into();
    media.dark = !theme.light;
    media.cpu = 0.16;
    media.ram = 0.49;
    let mode = if sample == 2 {
        Mode::Player
    } else {
        Mode::Rest
    };
    let (w, h) = mode.size(cfg, motion::rest_size(cfg, &media));
    let liquid = cfg.str("islandStyle") == "Liquid";
    let factor = cfg
        .n("islandScale")
        .min((b.2 - 44.) / w)
        .min((b.3 - 12.) / h);
    let offset = if liquid {
        0.
    } else {
        (cfg.n("topOffset") * factor).clamp(0., (b.3 - h * factor - 2.).max(0.))
    };
    let cx = b.0 + b.2 / 2.;
    let anchor = if cfg.str("anchor") == "Bottom" {
        b.1 + b.3 - offset - h * factor
    } else {
        b.1 + offset
    };
    let r = Rect(cx - w / 2., anchor, w, h);
    let shape = liquid.then(|| {
        crate::liquid::outline(
            r,
            cfg.n("cornerRadius").min(h / 2.),
            cfg.str("anchor") == "Bottom",
        )
    });
    let data = Data {
        cfg,
        unavailable_keys: &[],
        media: &media,
        clips: &[],
        shelf: &[],
        colors: &[],
        shape: shape.as_deref(),
    };
    let transform = Matrix3x2::scale_around(factor, factor, Vector2 { X: cx, Y: anchor });
    c.clip(b);
    unsafe { c.rt.SetTransform(&transform) };
    let radius = cfg.n("cornerRadius").min(h / 2.);
    crate::passive::Shadow::new(cfg, r, 1.).paint(c);
    let mut view = View::default();
    if sample == 2 {
        // В предпросмотре нет медиасессии. Показываем, как выглядит
        // воспроизведение в середине трека, вместе с цветом шкалы.
        view.scrub = Some(0.38);
    }
    if key.is_some() {
        view.indicator_opacity = 1.;
    }
    view.draw(
        c,
        r,
        radius,
        mode,
        1.,
        if sample == 2 { 1. } else { 0. },
        &data,
        (-100., -100.),
        0.7,
    );
    unsafe { c.rt.SetTransform(&Matrix3x2::identity()) };
    c.alpha = 1.;
    c.unclip();
}

fn sidebar(
    c: &mut Canvas,
    h: f32,
    group: usize,
    query: &str,
    hover: (f32, f32),
    native_search: bool,
    theme: Theme,
) {
    c.round(Rect(0., 0., SIDEBAR, h), 0., theme.sidebar, 0.);
    c.round(Rect(SIDEBAR - 1., 0., 1., h), 0., theme.line, 0.);
    c.mark(18., 15., 36.);
    c.text(
        Rect(63., 14., 155., 22.),
        "DynamicIsland",
        16.,
        1,
        0,
        theme.ink,
    );
    c.text(
        Rect(63., 34., 155., 15.),
        "Настройки",
        11.5,
        0,
        0,
        theme.secondary,
    );
    c.round(SEARCH, 10., theme.control, 0.);
    c.round(SEARCH, 10., theme.line, 0.8);
    c.text(
        Rect(19., 62., 30., 33.),
        "\u{e721}",
        14.,
        2,
        1,
        theme.secondary,
    );
    if !native_search {
        c.text(
            Rect(47., 62., 106., 33.),
            if query.is_empty() {
                "Поиск"
            } else {
                query
            },
            13.,
            0,
            0,
            theme.secondary,
        );
    }
    if !query.is_empty() {
        c.text(
            Rect(174., 62., 30., 33.),
            "\u{e711}",
            11.5,
            2,
            1,
            theme.secondary,
        );
    } else {
        c.text(
            Rect(157., 62., 47., 33.),
            "Ctrl+F",
            11.5,
            0,
            2,
            theme.secondary,
        );
    }
    if native_search {
        c.round(SEARCH, 10., theme.accent, 1.2);
    }
    let step = section_height(h);
    for (i, (name, _)) in GROUPS.iter().enumerate() {
        let y = NAV_Y + i as f32 * step;
        let active = group == i && query.is_empty();
        let card = Rect(12., y + 1., SIDEBAR - 24., step - 2.);
        if active || card.contains(hover.0, hover.1) {
            c.round(
                card,
                10.,
                if active { theme.selected } else { theme.hover },
                0.,
            );
        }
        let icon_box = Rect(21., y, 24., step);
        c.text(
            icon_box,
            FIELDS[i],
            16.,
            2,
            1,
            if active { theme.ink } else { theme.secondary },
        );
        c.text(
            Rect(55., y, 161., step),
            name,
            13.4,
            if active { 1 } else { 0 },
            0,
            if active { theme.ink } else { theme.detail },
        );
    }
    c.round(Rect(20., h - 87., SIDEBAR - 40., 1.), 0., theme.line, 0.);
    for (i, (icon, title)) in [("\u{e8a5}", "Файл настроек"), ("\u{e777}", "Сбросить всё")]
        .iter()
        .enumerate()
    {
        let r = footer(h, i);
        if r.contains(hover.0, hover.1) {
            c.round(r, 9., theme.hover, 0.);
        }
        let ink = if i == 1 { theme.danger } else { theme.detail };
        c.text(Rect(22., r.1, 23., r.3), icon, 14., 2, 1, ink);
        c.text(Rect(55., r.1, 153., r.3), title, 13., 0, 0, ink);
    }
}

// Цвет хранится как AARRGGBB. У значков и эквалайзера ноль означает
// автоматический выбор. hotkeyColor — сочетание клавиш, а не цвет.
fn color_field(k: &str) -> bool {
    k.ends_with("Color") && !k.starts_with("hotkey")
}

fn automatic(k: &str) -> bool {
    matches!(k, "iconColor" | "equalizerColor")
}

fn parse_color(text: &str) -> Option<u32> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let argb = u32::from_str_radix(hex, 16).ok()?;
    Some(if hex.len() == 6 {
        argb | 0xff000000
    } else {
        argb
    })
}

fn spectrum(h: f32, s: f32, v: f32, alpha: u8) -> u32 {
    let color = |k: f32| {
        let t = (k + 6. * h) % 6.;
        ((1. - s * t.min(4. - t).clamp(0., 1.)) * v * 255.).round() as u8
    };
    u32::from_be_bytes([alpha, color(5.), color(3.), color(1.)])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    Shade,
    Hue,
    Alpha,
}

struct Picker {
    key: &'static str,
    hue: f32,
    sat: f32,
    value: f32,
    alpha: u8,
    drag: Option<Channel>,
    input: String,
    valid: bool,
}

impl Picker {
    fn new(k: &'static str, argb: u32) -> Self {
        let mut picker = Self {
            key: k,
            hue: 0.,
            sat: 0.,
            value: 0.,
            alpha: 0,
            drag: None,
            input: String::new(),
            valid: true,
        };
        picker.sync(format!("#{argb:08X}"));
        picker
    }
    fn sync(&mut self, text: String) -> bool {
        if self.input == text {
            return false;
        }
        self.input = text;
        let Some(argb) = parse_color(&self.input) else {
            self.valid = false;
            return true;
        };
        let [a, r, g, b] = argb.to_be_bytes();
        let [r, g, b] = [r, g, b].map(|v| v as f32 / 255.);
        let hi = r.max(g).max(b);
        let d = hi - r.min(g).min(b);
        if d > 0. {
            self.hue = (if hi == r {
                (g - b) / d
            } else if hi == g {
                2. + (b - r) / d
            } else {
                4. + (r - g) / d
            })
            .rem_euclid(6.)
                / 6.;
        }
        self.sat = if hi > 0. { d / hi } else { 0. };
        self.value = hi;
        self.alpha = a;
        self.valid = true;
        true
    }
    fn argb(&self) -> u32 {
        spectrum(self.hue, self.sat, self.value, self.alpha)
    }
    fn update(&mut self, b: PickerBounds, channel: Channel, x: f32, y: f32) {
        let pos = |range: Rect| ((x - range.0) / range.2).clamp(0., 1.);
        if automatic(self.key) && self.argb() == 0 && channel != Channel::Alpha {
            self.alpha = 255;
            self.value = 1.;
            self.sat = 1.;
        }
        match channel {
            Channel::Shade => {
                self.sat = pos(b.shade);
                self.value = 1. - ((y - b.shade.1) / b.shade.3).clamp(0., 1.);
            }
            Channel::Hue => self.hue = pos(b.hue),
            Channel::Alpha => self.alpha = (255. * pos(b.alpha)).round() as u8,
        }
        self.valid = true;
        self.input = format!("#{:08X}", self.argb());
    }
}

#[derive(Clone, Copy)]
struct PickerBounds {
    backdrop: Option<Rect>,
    frame: Rect,
    shade: Rect,
    hue: Rect,
    alpha: Rect,
    input: Rect,
    auto: Rect,
    cancel: Rect,
    apply: Rect,
}

impl PickerBounds {
    fn new(w: f32, h: f32, top: f32) -> Self {
        let margin = if w < 800. { 20. } else { 30. };
        let available = w - SIDEBAR - margin * 2.;
        let width = if available < 568. {
            available.max(322.)
        } else {
            322.
        };
        let x = w - margin - width;
        let y = top.min(h - 256.).max(12.);
        Self {
            backdrop: (width > 322.).then_some(Rect(SIDEBAR, y - 6., w - SIDEBAR, h - y + 6.)),
            frame: Rect(x, y, width, 238.),
            shade: Rect(x + 17., y + 40., width - 34., 83.),
            hue: Rect(x + 17., y + 137., width - 34., 10.),
            alpha: Rect(x + 17., y + 163., width - 88., 10.),
            input: Rect(x + 49., y + 191., 112., 31.),
            auto: Rect(x + width - 82., y + 4., 67., 30.),
            cancel: Rect(x + width - 156., y + 191., 65., 31.),
            apply: Rect(x + width - 88., y + 191., 72., 31.),
        }
    }
    fn channel(self, x: f32, y: f32) -> Option<Channel> {
        [
            (Channel::Shade, self.shade),
            (Channel::Hue, self.hue),
            (Channel::Alpha, self.alpha),
        ]
        .into_iter()
        .find(|(_, r)| Rect(r.0 - 6., r.1 - 6., r.2 + 12., r.3 + 12.).contains(x, y))
        .map(|(channel, _)| channel)
    }
}

fn checker(c: &Canvas, r: Rect) {
    c.round(r, 0., 0xff999999, 0.);
    let side = r.3 / if r.3 > 12. { 4. } else { 2. };
    let mut x = r.0;
    let mut column = 0;
    while x < r.0 + r.2 {
        let mut y = r.1 + side * (column % 2) as f32;
        while y + side <= r.1 + r.3 + 0.001 {
            c.round(
                Rect(x, y, side.min(r.0 + r.2 - x), side),
                0.,
                0xffe6e6e6,
                0.,
            );
            y += side * 2.;
        }
        column += 1;
        x += side;
    }
}

fn draw_picker(c: &mut Canvas, b: PickerBounds, p: &Picker, t: Theme, native_input: bool) {
    let Rect(x, y, w, h) = b.frame;
    if let Some(backdrop) = b.backdrop {
        c.round(backdrop, 0., t.background, 0.);
    }
    for i in 1..=7 {
        let s = i as f32;
        c.round(
            Rect(x - s, y - s + 3., w + 2. * s, h + 2. * s),
            16. + s,
            if t.light { 0x04000000 } else { 0x08000000 },
            0.,
        );
    }
    c.round(
        b.frame,
        16.,
        if t.light { 0xfffafafa } else { 0xff2a2a2d },
        0.,
    );
    c.round(b.frame, 16., t.line, 0.9);
    let title = GROUPS
        .iter()
        .flat_map(|(_, lines)| lines.split('|'))
        .filter_map(|line| line.split_once(' '))
        .find(|(k, _)| *k == p.key)
        .map(|(_, label)| label)
        .unwrap_or_default();
    c.text(Rect(x + 17., y, 220., 40.), title, 13., 1, 0, t.ink);
    let auto = automatic(p.key) && p.argb() == 0;
    if automatic(p.key) {
        c.text(
            b.auto,
            if auto { "✓ Авто" } else { "Авто" },
            12.5,
            1,
            2,
            t.accent,
        );
    }
    let Rect(sx, sy, sw, sh) = b.shade;
    let Rect(hx, hy, hw, hh) = b.hue;
    let Rect(ax, ay, aw, ah) = b.alpha;
    // У Canvas растяжка вертикальная. Меняем оси для трёх горизонтальных
    // дорожек, чтобы на дробном масштабе не было стыков между столбцами.
    checker(c, b.alpha);
    use windows_numerics::Matrix3x2;
    unsafe {
        c.rt.SetTransform(&Matrix3x2 {
            M12: 1.,
            M21: 1.,
            ..Default::default()
        });
    }
    c.gradient(
        Rect(sy, sx, sh, sw),
        0.,
        0xffffffff,
        spectrum(p.hue, 1., 1., 255),
    );
    for i in 0..6 {
        let u = i as f32 / 6.;
        c.gradient(
            Rect(hy, hx + u * hw, hh, hw / 6. + if i < 5 { 1. } else { 0. }),
            0.,
            spectrum(u, 1., 1., 255),
            spectrum((i + 1) as f32 / 6., 1., 1., 255),
        );
    }
    let solid = p.argb() & 0x00ffffff;
    c.gradient(Rect(ay, ax, ah, aw), 0., solid, solid | 0xff000000);
    unsafe {
        c.rt.SetTransform(&Matrix3x2::identity());
    }
    c.gradient(b.shade, 0., 0x00000000, 0xff000000);
    let cursor = |x, y| {
        c.round(Rect(x - 7., y - 7., 14., 14.), 7., 0x66000000, 3.);
        c.round(Rect(x - 6.5, y - 6.5, 13., 13.), 6.5, 0xffffffff, 2.);
    };
    cursor(sx + sw * p.sat, sy + sh * (1. - p.value));
    cursor(hx + hw * p.hue, hy + hh / 2.);
    cursor(ax + aw * p.alpha as f32 / 255., ay + ah / 2.);
    c.text(
        Rect(ax + aw + 7., ay - 7., 47., 24.),
        &format!("{:.0} %", p.alpha as f32 * 100. / 255.),
        12.,
        0,
        2,
        t.detail,
    );
    let swatch = Rect(x + 17., y + 195., 23., 23.);
    checker(c, swatch);
    c.round(swatch, 0., p.argb(), 0.);
    c.round(swatch, 0., t.line, 1.);
    c.round(b.input, 8., t.control, 0.);
    c.round(b.input, 8., if p.valid { t.line } else { t.danger }, 1.);
    if !native_input {
        c.text(b.input, &p.input, 13., 0, 1, t.ink);
    }
    if !p.valid {
        c.text(
            Rect(x + 50., y + 221., 170., 16.),
            "#RRGGBB или #AARRGGBB",
            10.,
            0,
            0,
            t.danger,
        );
    }
    c.text(b.cancel, "Отмена", 12.5, 0, 1, t.detail);
    c.round(
        b.apply,
        8.,
        if p.valid { 0xff1570da } else { t.inactive },
        0.,
    );
    c.text(b.apply, "Готово", 12.5, 1, 1, 0xffffffff);
}

fn number_label(k: &str, v: f32) -> String {
    match k {
        "opacity" | "shadowStrength" | "islandScale" => format!("{:.0} %", v * 100.),
        "animationSpeed" => format!("{}×", config::number(v)).replace('.', ","),
        "notchOutline" => format!("{v} %"),
        "hoverDelayMs" | "hoverOverWindowDelayMs" | "keyDurationMs" => format!("{v} мс"),
        "peekSeconds" => format!("{v} с").replace('.', ","),
        "clipboardLimit" => v.to_string(),
        _ => format!("{v} px"),
    }
}

fn draw_row(
    c: &mut Canvas,
    cfg: &Value,
    r: Rect,
    k: &str,
    label: &str,
    context: Option<usize>,
    hover: (f32, f32),
    theme: Theme,
) {
    let v = &cfg[k];
    let b = controls(r);
    let mid = r.1 + r.3 / 2.;
    let right = b.0 + b.2;
    if r.contains(hover.0, hover.1) {
        c.round(
            Rect(r.0 + 4., r.1 + 2., r.2 - 8., r.3 - 4.),
            10.,
            theme.hover,
            0.,
        );
    }
    let label_width = if v.is_boolean() {
        r.2 - 90.
    } else {
        b.0 - r.0 - 28.
    };
    let detail = match (context, k) {
        (None, "islandOnlyApps" | "notificationBlocklist") => Some("Названия через запятую"),
        (None, "collapseMode") => Some("Когда окно перекрывает остров"),
        (None, "frameRate") => Some("В режиме «Авто» — по частоте экрана"),
        (None, "collapseApps") => Some(if cfg.str("collapseMode") == "ListedApps" {
            "Для режима «По списку»"
        } else {
            "При выборе включится «По списку»"
        }),
        (None, "collapsedLook") => Some(if cfg.str("collapsedLook") == "Hidden" {
            "Остров полностью исчезает"
        } else {
            "Остаётся полоска у края экрана"
        }),
        (None, "backgroundColor") if theme.light => Some("Для тёмной темы"),
        (None, "accentColor") if cfg.on("accentFromArt") => Some("Акцент берётся из обложки"),
        (Some(i), _) => Some(GROUPS[i].0),
        (None, "passThrough") => Some("Клики проходят сквозь свёрнутый остров"),
        (None, "autoHide") => Some("Подведите курсор к краю экрана, чтобы открыть остров"),
        (None, "accentFromArt") => Some("Цвет плеера меняется вместе с треком"),
        _ => None,
    };
    let label_size = if c.measure(label, 13.6, false) > label_width {
        12.
    } else {
        13.6
    };
    c.text(
        Rect(
            r.0 + 17.,
            r.1 - if detail.is_some() { 7. } else { 0. },
            label_width,
            r.3,
        ),
        label,
        label_size,
        0,
        0,
        theme.ink,
    );
    if let Some(detail) = detail {
        c.text(
            Rect(r.0 + 17., mid + 2., label_width, 18.),
            detail,
            11.,
            0,
            0,
            theme.secondary,
        );
    }
    if k == "collapseApps" {
        apps::choose_button(c, cfg, b, theme);
    } else if v.is_boolean() {
        let on = cfg.on(k);
        c.round(
            Rect(right - 38., mid - 11., 38., 22.),
            11.,
            if on { 0xff288bf5 } else { theme.inactive },
            0.,
        );
        c.round(
            Rect(right - if on { 20.5 } else { 35.5 }, mid - 8.5, 17., 17.),
            8.5,
            0xffffffff,
            0.,
        );
    } else if let Some((lo, hi, _)) = config::range(k) {
        let f = ((cfg.n(k) - lo) / (hi - lo)).clamp(0., 1.);
        let track = b.2 - 73.;
        let xx = b.0 + track * f;
        c.round(Rect(b.0, mid - 2., track, 4.), 2., theme.track, 0.);
        c.round(Rect(b.0, mid - 2., track * f, 4.), 2., theme.accent, 0.);
        c.round(Rect(xx - 8., mid - 7., 16., 16.), 8., 0x50000000, 0.);
        c.round(Rect(xx - 7.5, mid - 7.5, 15., 15.), 7.5, 0xffffffff, 0.);
        c.text(
            Rect(right - 63., b.1, 63., b.3),
            &number_label(k, cfg.n(k)),
            12.,
            0,
            2,
            theme.detail,
        );
    } else if direct(k) {
        let items = choices(k);
        let selected = items
            .iter()
            .position(|&(id, _)| id == cfg.str(k))
            .unwrap_or(0);
        segmented(c, b, items, selected, theme);
    } else {
        let items = choices(k);
        let cycle = !items.is_empty()
            || matches!(
                k,
                "monitorIndex" | "recordFps" | "volumeDevice" | "micDevice"
            );
        let text = match v {
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            Value::String(s) => items
                .iter()
                .find(|e| e.0 == s)
                .map(|v| v.1)
                .unwrap_or(s)
                .to_owned(),
            _ if automatic(k) && cfg.color(k) == 0 => "Авто".into(),
            _ if color_field(k) => format!("#{:08X}", cfg.color(k)),
            _ if k == "monitorIndex" => format!("Экран {}", cfg.n(k) as u32 + 1),
            _ => v.to_string(),
        };
        let empty = text.is_empty();
        let fallback = if k.starts_with("hotkey") {
            "Не назначено"
        } else {
            "По умолчанию"
        };
        let label = if empty { fallback } else { &text };
        let swatch = color_field(k);
        let inset = if swatch { 36. } else { 11. };
        let extra = if cycle { 25. } else { 9. };
        c.round(b, 8., theme.control, 0.);
        c.round(b, 8., theme.line, 0.8);
        if swatch {
            let square = Rect(b.0 + 9., mid - 9., 18., 18.);
            if automatic(k) && cfg.color(k) == 0 {
                c.text(square, "\u{e790}", 15., 2, 1, theme.secondary);
            } else {
                if cfg.color(k) >> 24 < 255 {
                    checker(c, square);
                }
                c.round(square, 5., cfg.color(k), 0.);
                c.round(
                    square,
                    5.,
                    if theme.light { 0x33000000 } else { 0x44ffffff },
                    0.8,
                );
            }
            c.text(
                Rect(right - 25., b.1, 20., b.3),
                "\u{e70d}",
                11.,
                2,
                1,
                theme.secondary,
            );
        } else if cycle {
            c.text(
                Rect(right - 25., b.1, 20., b.3),
                "\u{e895}",
                11.,
                2,
                1,
                theme.secondary,
            );
        }
        c.text(
            Rect(b.0 + inset, b.1, b.2 - inset - extra, b.3),
            label,
            12.5,
            0,
            0,
            if empty { theme.secondary } else { theme.ink },
        );
    }
}

#[derive(Default)]
struct Layout {
    rows: Vec<(Rect, &'static str)>,
    sample_bar: Option<Rect>,
    max: i32,
    scroll: i32,
}

impl Layout {
    // Keep an absolute result index across scrolls, including key repeats
    // that arrive before the following paint.
    fn select(&mut self, current: Option<i32>, key: u32, backwards: bool) -> Option<i32> {
        let page = self.rows.len() as i32;
        if page == 0 {
            return None;
        }
        let last = self.max + page - 1;
        let index = match key {
            36 => 0,
            35 => last,
            33 => current.unwrap_or(self.scroll) - page,
            34 => current.unwrap_or(self.scroll) + page,
            9 if backwards && current.unwrap_or(0) == 0 => return None,
            9 if !backwards && current == Some(last) => return None,
            38 => current.map_or(self.scroll, |i| i - 1),
            9 if backwards => current? - 1,
            _ => current.map_or(self.scroll, |i| i + 1),
        }
        .clamp(0, last);
        self.scroll = self.scroll.clamp(index - page + 1, index);
        Some(index)
    }

    fn selected_row(&self, index: i32) -> Option<(Rect, &'static str)> {
        self.rows.get((index - self.scroll) as usize).copied()
    }
}

fn paint(
    c: &mut Canvas,
    cfg: &Value,
    w: f32,
    h: f32,
    group: usize,
    query: &str,
    scroll: i32,
    sample: usize,
    hover: (f32, f32),
    native_search: bool,
    theme: Theme,
) -> Layout {
    let mut layout = Layout::default();
    let search = !query.is_empty();
    let appearance = !search && group == 0;
    let keyboard = !search && GROUPS[group].1.starts_with("eventLayout ");
    let margin = if w < 800. { 20. } else { 30. };
    let x = SIDEBAR + margin;
    let width = (w - x - margin).max(1.);
    c.round(Rect(0., 0., w, h), 0., theme.background, 0.);
    sidebar(c, h, group, query, hover, native_search, theme);
    let title = if search {
        "Результаты поиска"
    } else {
        GROUPS[group].0
    };
    c.text(Rect(x, 0., width, 76.), title, 24., 1, 0, theme.ink);
    let mut y = 74.;
    if appearance || keyboard {
        if appearance {
            let bar_width = (width - 180.).clamp(194., 240.);
            let bar = Rect(w - margin - bar_width, 21., bar_width, 33.);
            segmented(c, bar, SAMPLES, sample, theme);
            layout.sample_bar = Some(bar);
        }
        let height = if keyboard {
            90.
        } else {
            (h * 0.23).clamp(96., 188.)
        };
        sample_island(c, cfg, Rect(x, y, width, height), sample, keyboard, theme);
        y += height + 18.;
    }
    if group == GROUPS.len() - 1 && !search {
        c.round(Rect(x, y, width, 116.), 16., theme.group, 0.);
        c.mark(x + 22., y + 26., 36.);
        c.text(
            Rect(x + 74., y + 16., width - 90., 28.),
            "DynamicIsland",
            18.,
            1,
            0,
            theme.ink,
        );
        c.text(
            Rect(x + 74., y + 42., width - 90., 24.),
            concat!("Версия ", env!("CARGO_PKG_VERSION"), "   ·   FSDITM"),
            13.,
            0,
            0,
            theme.secondary,
        );
        c.text(
            Rect(x + 22., y + 73., width - 44., 24.),
            "Rust    /    Direct3D 12    /    DirectComposition    /    Rubik",
            12.,
            0,
            0,
            theme.secondary,
        );
        return layout;
    }
    let fields = GROUPS
        .iter()
        .enumerate()
        .filter(|(i, _)| search || *i == group)
        .flat_map(|(i, (_, fields))| {
            fields
                .split('|')
                .filter_map(move |line| Some((i, line.split_once(' ')?)))
        })
        .filter(|(i, (key, label))| {
            if !search {
                return true;
            }
            let translated = choices(key)
                .iter()
                .find(|&&(id, _)| id == cfg.str(key))
                .map_or("", |(_, title)| *title);
            let extra = if *key == "collapseApps" {
                "список выбрать приложения свернуть скрыть полоска exe"
            } else {
                ""
            };
            let terms = format!(
                "{key} {label} {} {} {translated} {extra}",
                GROUPS[*i].0, cfg[*key]
            )
            .to_lowercase()
            .replace('ё', "е");
            query
                .split_whitespace()
                .all(|word| terms.contains(&word.replace('ё', "е")))
        })
        .collect::<Vec<_>>();
    if fields.is_empty() {
        c.text(
            Rect(x, h * 0.38, width, 48.),
            "\u{e721}",
            34.,
            2,
            1,
            theme.secondary,
        );
        c.text(
            Rect(x, h * 0.38 + 54., width, 28.),
            "Ничего не найдено",
            18.,
            1,
            1,
            theme.ink,
        );
        c.text(
            Rect(x, h * 0.38 + 84., width, 23.),
            "Попробуйте другое название настройки",
            13.,
            0,
            1,
            theme.secondary,
        );
        return layout;
    }
    let avail = (h - y - 22.).max(40.);
    let count = (avail / 49.).floor().max(1.) as usize;
    let step = (avail / count as f32).min(55.);
    let list = Rect(x, y, width, step * count.min(fields.len()) as f32);
    layout.max = (fields.len() as i32 - count as i32).max(0);
    layout.scroll = scroll.clamp(0, layout.max);
    if layout.max > 0 {
        let size = (list.3 * count as f32 / fields.len() as f32).max(26.);
        let top = y + (list.3 - size) * layout.scroll as f32 / layout.max as f32;
        c.round(
            Rect(w - margin / 2. - 2., top, 4., size),
            2.,
            theme.inactive,
            0.,
        );
    }
    let visible = fields
        .iter()
        .skip(layout.scroll as usize)
        .take(count)
        .copied()
        .collect::<Vec<_>>();
    // Consecutive controls share one background. A gap separates different
    // tasks without introducing extra headings or changing scroll geometry.
    let starts = |index: usize| {
        index == 0
            || !search
                && matches!(
                    visible[index].1 .0,
                    "restWidth"
                        | "expandedWidth"
                        | "accentFromArt"
                        | "tabStyle"
                        | "motionStyle"
                        | "passThrough"
                        | "peekOnTrackChange"
                        | "panelWidth"
                        | "showEqualizer"
                        | "eventMicCam"
                        | "wheelVolume"
                        | "keyStyle"
                        | "hotkeyScreenshot"
                )
    };
    let mut group_top = y;
    for (index, &(_, _)) in visible.iter().enumerate() {
        let last = index + 1 == visible.len();
        if last || starts(index + 1) {
            let bottom = y + (index + 1) as f32 * step;
            c.round(
                Rect(
                    x,
                    group_top,
                    width,
                    bottom - group_top - if last { 0. } else { 6. },
                ),
                13.,
                theme.group,
                0.,
            );
            group_top = bottom + 6.;
        }
    }
    for (index, &(i, (k, label))) in visible.iter().enumerate() {
        let top_margin = if index > 0 && starts(index) { 6. } else { 0. };
        let bottom_margin = if index + 1 < visible.len() && starts(index + 1) {
            6.
        } else {
            0.
        };
        if !starts(index) {
            c.round(Rect(x + 17., y, width - 34., 0.8), 0., theme.line, 0.);
        }
        let row = Rect(x, y + top_margin, width, step - top_margin - bottom_margin);
        layout.rows.push((row, k));
        draw_row(c, cfg, row, k, label, search.then_some(i), hover, theme);
        y += step;
    }
    layout
}

pub fn preview(c: &mut Canvas, cfg: &Value, w: f32, h: f32) {
    paint(
        c,
        cfg,
        w,
        h,
        0,
        "",
        0,
        0,
        (-1., -1.),
        false,
        Theme::from_config(cfg, true),
    );
}

pub struct Prefs {
    h: HWND,
    search: HWND,
    edit: HWND,
    canvas: Canvas,
    scale: f32,
    client: (i32, i32),
    group: usize,
    layout: Layout,
    drag: Option<(Rect, &'static str, Value)>,
    slider_focus: Option<&'static str>,
    selected: Option<i32>,
    sample: usize,
    hover: (f32, f32),
    font: HFONT,
    editing: &'static str,
    picker: Option<Picker>,
    apps: Option<apps::Panel>,
    query: String,
    dirty: bool,
    theme: Theme,
}
fn read(h: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(h);
        if length <= 0 {
            return String::new();
        }
        let mut b = vec![0; length as usize + 1];
        let n = GetWindowTextW(h, &mut b).max(0) as usize;
        String::from_utf16_lossy(&b[..n])
    }
}
fn shortcut(key: u32, pressed: impl Fn(i32) -> bool) -> Option<String> {
    let mut keys = String::new();
    for (vk, name) in [(17, "Ctrl+"), (18, "Alt+"), (16, "Shift+"), (91, "Win+")] {
        if pressed(vk) || (vk == 91 && pressed(92)) {
            keys.push_str(name);
        }
    }
    match key {
        8 | 46 => keys.clear(),
        32 => keys.push_str("Space"),
        48..=57 | 65..=90 => keys.push(key as u8 as char),
        112..=135 => keys.push_str(&format!("F{}", key - 111)),
        _ => return None,
    }
    Some(keys)
}
const SETTINGS_STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0);
const MIN_CLIENT: (i32, i32) = (710, 470);
const DEFAULT_CLIENT: (i32, i32) = (920, 720);

fn outer_size(client: (i32, i32), dpi: u32) -> POINT {
    let pixels = |n: i32| (n * dpi as i32 + 95) / 96;
    let mut frame = RECT {
        right: pixels(client.0),
        bottom: pixels(client.1),
        ..Default::default()
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, SETTINGS_STYLE, false, WS_EX_APPWINDOW, dpi);
    }
    POINT {
        x: frame.right - frame.left,
        y: frame.bottom - frame.top,
    }
}

fn fit_bounds(work: RECT, min: POINT, requested: RECT) -> RECT {
    let width = (requested.right - requested.left)
        .max(min.x)
        .min(work.right - work.left);
    let height = (requested.bottom - requested.top)
        .max(min.y)
        .min(work.bottom - work.top);
    let left = requested.left.clamp(work.left, work.right - width);
    let top = requested.top.clamp(work.top, work.bottom - height);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

unsafe fn work_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        info.rcWork
    } else {
        RECT {
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
            ..Default::default()
        }
    }
}

unsafe fn window_dpi(h: HWND) -> u32 {
    match GetDpiForWindow(h) {
        0 => GetDpiForSystem().max(96),
        dpi => dpi,
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CTLCOLOREDIT {
        let dc = HDC(w.0 as _);
        let theme = Theme::new(GetWindowLongPtrW(h, GWLP_USERDATA) != 0);
        let bg = COLORREF(theme.control.swap_bytes() >> 8);
        SetTextColor(dc, COLORREF(theme.ink.swap_bytes() >> 8));
        SetBkColor(dc, bg);
        SetDCBrushColor(dc, bg);
        return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
    }
    if msg == WM_GETMINMAXINFO && l.0 != 0 {
        let limits = &mut *(l.0 as *mut MINMAXINFO);
        let min = outer_size(MIN_CLIENT, window_dpi(h));
        let work = work_area(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST));
        limits.ptMinTrackSize = POINT {
            x: min.x.min(work.right - work.left),
            y: min.y.min(work.bottom - work.top),
        };
        return LRESULT(0);
    }
    if msg == WM_DPICHANGED && l.0 != 0 {
        let suggested = *(l.0 as *const RECT);
        let bounds = if IsZoomed(h).as_bool() {
            suggested
        } else {
            let work = work_area(MonitorFromRect(&suggested, MONITOR_DEFAULTTONEAREST));
            let dpi = (w.0 as u16 as u32).max(96);
            fit_bounds(work, outer_size(MIN_CLIENT, dpi), suggested)
        };
        let _ = SetWindowPos(
            h,
            None,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        return LRESULT(0);
    }
    if msg == WM_CLOSE {
        let _ = ShowWindow(h, SW_HIDE);
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    DefWindowProcW(h, msg, w, l)
}
impl Prefs {
    pub fn open(cfg: &Value, system_dark: bool) -> Result<Self> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let class = w!("DynamicIsland.Settings.Rust");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst.into(),
                hIcon: LoadIconW(Some(inst.into()), PCWSTR(1 as *const u16)).unwrap_or_default(),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let work = work_area(monitor);
            let mut dpi = GetDpiForSystem().max(96);
            let mut vertical_dpi = dpi;
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical_dpi);
            let scale = dpi as f32 / 96.;
            let size = outer_size(DEFAULT_CLIENT, dpi);
            let left = work.left + (work.right - work.left - size.x) / 2;
            let top = work.top + (work.bottom - work.top - size.y) / 2;
            let bounds = fit_bounds(
                work,
                outer_size(MIN_CLIENT, dpi),
                RECT {
                    left,
                    top,
                    right: left + size.x,
                    bottom: top + size.y,
                },
            );
            let h = CreateWindowExW(
                WS_EX_APPWINDOW,
                class,
                w!("Настройки DynamicIsland"),
                SETTINGS_STYLE,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            let theme = Theme::from_config(cfg, system_dark);
            theme.apply(h);
            let child = |y| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    w!(""),
                    WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                    (20. * scale) as i32,
                    (y * scale) as i32,
                    (176. * scale) as i32,
                    (24. * scale) as i32,
                    Some(h),
                    None,
                    Some(inst.into()),
                    None,
                )
            };
            let search = child(69.)?;
            let edit = child(0.)?;

            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateHwndRenderTarget(
                &Default::default(),
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: h,
                    pixelSize: Common::D2D_SIZE_U {
                        width: 1,
                        height: 1,
                    },
                    ..Default::default()
                },
            )?;
            let canvas = Canvas::new(target.cast()?, "")?;
            let _ = ShowWindow(h, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(h);
            let mut prefs = Self {
                h,
                search,
                edit,
                canvas,
                scale,
                client: (0, 0),
                group: 0,
                layout: Layout::default(),
                drag: None,
                slider_focus: None,
                selected: None,
                sample: 0,
                font: HFONT::default(),
                hover: (-1., -1.),
                editing: "",
                picker: None,
                apps: None,
                query: String::new(),
                dirty: true,
                theme,
            };
            prefs.update_font();
            Ok(prefs)
        }
    }
    unsafe fn update_font(&mut self) {
        let size = -(13.5 * self.scale).round() as i32;
        let font = CreateFontW(
            size,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        for child in [self.search, self.edit] {
            SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
        if !self.font.is_invalid() {
            let _ = DeleteObject(self.font.into());
        }
        self.font = font;
        let scale = self.scale;
        let _ = SetWindowPos(
            self.search,
            None,
            (47. * scale).round() as i32,
            (69.5 * scale).round() as i32,
            (109. * scale) as i32,
            (19. * scale).round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    unsafe fn focus_search(&mut self) {
        self.selected = None;
        self.slider_focus = None;
        let _ = ShowWindow(self.search, SW_SHOW);
        let _ = SetFocus(Some(self.search));
        SendMessageW(self.search, 0xB1, Some(WPARAM(0)), Some(LPARAM(-1)));
        self.dirty = true;
    }
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
    pub fn owns(&self, h: HWND) -> bool {
        [self.h, self.edit, self.search].contains(&h)
    }
    pub fn activate(&mut self) {
        unsafe {
            if IsIconic(self.h).as_bool() {
                let _ = ShowWindow(self.h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.h);
        }
        self.redraw();
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.h).as_bool() }
    }
    pub fn app_picker(&mut self, cfg: &Value) {
        // Opening it again via the tray must keep an existing draft.
        if self.apps.is_some() {
            return;
        }
        self.cancel();
        self.selected = None;
        self.group = GROUPS
            .iter()
            .position(|(_, fields)| fields.starts_with("collapseMode "))
            .unwrap_or(1);
        self.layout.scroll = 0;
        unsafe {
            let _ = SetWindowTextW(self.search, w!(""));
            self.open_apps(cfg);
        }
    }
    pub fn city(&mut self) {
        self.cancel();
        self.selected = None;
        self.group = GROUPS
            .iter()
            .position(|(_, fields)| fields.starts_with("weatherCity "))
            .unwrap_or(0);
        unsafe {
            let _ = SetWindowTextW(self.search, w!(""));
        }
        self.layout.scroll = 0;
        self.dirty = true
    }
    fn picker_bounds(&self) -> PickerBounds {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.h, &mut r);
        }
        let top = self.layout.rows.first().map_or(74., |(r, _)| r.1);
        PickerBounds::new(
            r.right as f32 / self.scale,
            r.bottom as f32 / self.scale,
            top,
        )
    }
    unsafe fn show_editor(&self, b: Rect, focus: bool) {
        let _ = SetWindowPos(
            self.edit,
            Some(HWND_TOP),
            ((b.0 + 9.) * self.scale).round() as i32,
            ((b.1 + (b.3 - 19.) / 2.) * self.scale).round() as i32,
            ((b.2 - 18.) * self.scale).round() as i32,
            (19. * self.scale).round() as i32,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        if focus {
            let _ = SetFocus(Some(self.edit));
            SendMessageW(self.edit, 0xB1, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
    unsafe fn picker_input(&mut self, msg: &MSG, cfg: &mut Value) -> bool {
        let b = self.picker_bounds();
        let m = msg.message;
        let key = msg.wParam.0;
        let Some(p) = self.picker.as_mut() else {
            return false;
        };
        if m == WM_KEYDOWN && key == 27 {
            self.cancel();
            let _ = SetFocus(Some(self.h));
            return true;
        }
        if m == WM_KEYDOWN && key == 13 {
            p.sync(read(self.edit));
            if p.valid {
                cfg[p.key] = json!(p.argb());
                self.cancel();
                let _ = SetFocus(Some(self.h));
            }
            self.dirty = true;
            return true;
        }
        if m == WM_MOUSEWHEEL {
            return true;
        }
        if m == WM_LBUTTONDOWN && msg.hwnd == self.search {
            self.cancel();
            return false;
        }
        if msg.hwnd != self.h {
            return false;
        }
        if m == WM_LBUTTONDOWN || p.drag.is_some() && matches!(m, WM_MOUSEMOVE | WM_LBUTTONUP) {
            let x = (msg.lParam.0 as i16) as f32 / self.scale;
            let y = ((msg.lParam.0 >> 16) as i16) as f32 / self.scale;
            self.dirty = true;
            if m == WM_LBUTTONDOWN {
                if b.cancel.contains(x, y) || !b.frame.contains(x, y) {
                    self.cancel();
                    let _ = SetFocus(Some(self.h));
                    return true;
                }
                p.sync(read(self.edit));
                if b.apply.contains(x, y) {
                    if p.valid {
                        cfg[p.key] = json!(p.argb());
                        self.cancel();
                        let _ = SetFocus(Some(self.h));
                    }
                    return true;
                }
                if automatic(p.key) && b.auto.contains(x, y) {
                    p.sync("#00000000".into());
                    let _ = SetWindowTextW(self.edit, w!("#00000000"));
                }
                p.drag = b.channel(x, y);
                if p.drag.is_some() {
                    let _ = SetCapture(self.h);
                }
            }
            if let Some(channel) = p.drag {
                if GetCapture() == self.h {
                    p.update(b, channel, x, y);
                    let _ = SetWindowTextW(self.edit, &HSTRING::from(&p.input));
                }
                if m == WM_LBUTTONUP || GetCapture() != self.h {
                    p.drag = None;
                    if GetCapture() == self.h {
                        let _ = ReleaseCapture();
                    }
                }
            }
            return true;
        }
        false
    }

    fn commit(&mut self, cfg: &mut Value) {
        let k = self.editing;
        let s = read(self.edit);
        if cfg[k].is_array() {
            cfg[k] = json!(s
                .split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>())
        } else {
            cfg[k] = json!(s.trim())
        }
    }
    fn leave_editor(&mut self, cfg: &mut Value) {
        if !self.editing.is_empty() && !self.editing.starts_with("hotkey") {
            self.commit(cfg);
        }
        self.cancel();
    }

    fn cancel(&mut self) {
        if self.apps.take().is_some() && unsafe { GetCapture() == self.h } {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.slider_focus = None;
        self.editing = "";
        self.dirty = true;
        if self.picker.take().is_some() && unsafe { GetCapture() == self.h } {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        unsafe {
            if GetFocus() == self.edit {
                let _ = SetFocus(Some(self.h));
            }
            let _ = ShowWindow(self.edit, SW_HIDE);
        }
    }
    pub fn refresh(&mut self, cfg: &Value, system_dark: bool) -> Result<()> {
        unsafe {
            if !self.visible() {
                return Ok(());
            }
            let theme = Theme::from_config(cfg, system_dark);
            if theme != self.theme {
                theme.apply(self.h);
                self.theme = theme;
                self.dirty = true;
                for child in [self.search, self.edit] {
                    let _ = InvalidateRect(Some(child), None, true);
                }
            }
            let q = read(self.search).to_lowercase();
            if q != self.query {
                self.layout.scroll = 0;
                self.selected = None;
                self.slider_focus = None;
                self.query = q;
                self.dirty = true
            }
            if self.drag.is_some() && GetCapture() != self.h {
                self.drag = None;
                self.dirty = true;
            }
            if let Some(p) = self.picker.as_mut() {
                self.dirty |= p.sync(read(self.edit));
            }
            if let Some(panel) = &mut self.apps {
                self.dirty |= panel.sync(self.edit);
            }
            // Windows can send WM_SIZE and WM_DPICHANGED straight to the
            // window procedure without ever queueing them for handle().
            let mut r = RECT::default();
            GetClientRect(self.h, &mut r)?;
            if r.right <= 0 || r.bottom <= 0 {
                return Ok(());
            }
            let dpi = window_dpi(self.h) as f32 / 96.;
            let scale = dpi
                .min(r.right as f32 / MIN_CLIENT.0 as f32)
                .min(r.bottom as f32 / MIN_CLIENT.1 as f32);
            if self.scale != scale {
                self.scale = scale;
                self.update_font();
                self.dirty = true;
            }
            let resized = self.client != (r.right, r.bottom);
            if !resized && !self.dirty {
                return Ok(());
            }
            self.dirty = false;
            let (w, h) = (r.right as f32 / self.scale, r.bottom as f32 / self.scale);
            let rt: ID2D1HwndRenderTarget = self.canvas.rt.cast()?;
            if resized {
                rt.Resize(&Common::D2D_SIZE_U {
                    width: r.right as u32,
                    height: r.bottom as u32,
                })?;
                self.client = (r.right, r.bottom);
            }
            rt.SetDpi(96. * self.scale, 96. * self.scale);
            rt.BeginDraw();
            let native_search =
                self.apps.is_none() && (!self.query.is_empty() || GetFocus() == self.search);
            if !native_search {
                let _ = ShowWindow(self.search, SW_HIDE);
            } else if !IsWindowVisible(self.search).as_bool() {
                let _ = ShowWindow(self.search, SW_SHOWNA);
            }
            // While dragging, only the live example and its controls change.
            // Rebuilding DirectComposition and syncing the file on every mouse
            // message would stall the UI. Commit once on button release.
            let preview = self
                .drag
                .as_ref()
                .map(|(_, key, value)| {
                    let mut preview = cfg.clone();
                    preview[*key] = value.clone();
                    preview
                })
                .or_else(|| {
                    self.picker.as_ref().map(|p| {
                        let mut preview = cfg.clone();
                        preview[p.key] = json!(p.argb());
                        preview
                    })
                });
            self.layout = paint(
                &mut self.canvas,
                preview.as_ref().unwrap_or(cfg),
                w,
                h,
                self.group,
                &self.query,
                self.layout.scroll,
                self.sample,
                self.hover,
                native_search,
                theme,
            );
            if let Some(panel) = &mut self.apps {
                let field = panel.draw(&mut self.canvas, w, h, theme, GetFocus() == self.edit);
                if let Some(b) = field {
                    self.show_editor(b, false);
                } else {
                    let _ = ShowWindow(self.edit, SW_HIDE);
                }
                return rt.EndDraw(None, None);
            }
            if let Some(selected) = self.selected {
                if let Some((r, _)) = self.layout.selected_row(selected) {
                    if self.picker.is_none()
                        && self.editing.is_empty()
                        && self.slider_focus.is_none()
                    {
                        self.canvas.round(
                            Rect(r.0 + 2., r.1 + 2., r.2 - 4., r.3 - 4.),
                            11.,
                            theme.accent,
                            1.4,
                        );
                    }
                } else {
                    self.selected = None;
                }
            }
            if self.picker.is_some() {
                let b = self.picker_bounds();
                if let Some(p) = &self.picker {
                    draw_picker(&mut self.canvas, b, p, theme, true);
                }
                self.show_editor(b.input, false);
            } else if let Some(k) = self.slider_focus {
                if let Some((r, _)) = self.layout.rows.iter().find(|(_, key)| *key == k) {
                    let b = controls(*r);
                    self.canvas
                        .round(Rect(b.0 + b.2 - 63., b.1, 69., b.3), 7., theme.accent, 1.);
                } else {
                    self.slider_focus = None;
                }
            } else if !self.editing.is_empty() {
                if let Some((r, _)) = self.layout.rows.iter().find(|(_, k)| *k == self.editing) {
                    self.canvas.round(controls(*r), 8., theme.accent, 1.2);
                    self.show_editor(controls(*r), false);
                } else {
                    self.cancel();
                }
            }
            rt.EndDraw(None, None)
        }
    }
    pub fn handle(
        &mut self,
        msg: &MSG,
        cfg: &mut Value,
        outputs: &[String],
        inputs: &[String],
    ) -> bool {
        unsafe {
            if !self.owns(msg.hwnd) {
                return false;
            }
            let m = msg.message;
            if msg.hwnd == self.h && matches!(m, WM_SIZE | WM_PAINT | WM_DPICHANGED) {
                self.dirty = true
            }
            if self.apps.is_some() {
                return self.apps_input(msg, cfg);
            }
            if self.picker.is_some() {
                if self.picker_input(msg, cfg) {
                    return true;
                }
                if self.picker.is_some() && m == WM_KEYDOWN {
                    if msg.wParam.0 == 65 && GetKeyState(17) < 0 {
                        SendMessageW(self.edit, 0xB1, Some(WPARAM(0)), Some(LPARAM(-1)));
                        return true;
                    }
                    return msg.wParam.0 == 9;
                }
            }
            if m == WM_LBUTTONDOWN && msg.hwnd == self.search {
                self.leave_editor(cfg);
                self.selected = None;
                let _ = SetFocus(Some(self.search));
                DispatchMessageW(msg);
                return true;
            }
            if self.drag.is_some() {
                if m == WM_LBUTTONUP {
                    if let Some((r, k, value)) = self.drag.take() {
                        if GetCapture() == self.h {
                            let x = msg.lParam.0 as i16 as f32 / self.scale;
                            cfg[k] = slider(r, x, k).unwrap_or(value);
                            let _ = ReleaseCapture();
                        }
                    }
                    self.dirty = true;
                    return true;
                }
                if m == WM_KEYDOWN && msg.wParam.0 == 27 {
                    self.drag = None;
                    self.dirty = true;
                    let _ = ReleaseCapture();
                    return true;
                }
                if matches!(m, WM_MOUSEWHEEL | WM_KEYDOWN) {
                    return true;
                }
            }
            if m == WM_MOUSEWHEEL {
                self.layout.scroll -= ((msg.wParam.0 >> 16) as i16 as i32).signum() * 2;
                self.selected = None;
                self.leave_editor(cfg);
                return true;
            }
            if m == WM_KEYDOWN || m == WM_SYSKEYDOWN {
                let key = msg.wParam.0 as u32;
                if let Some(k) = self
                    .slider_focus
                    .filter(|_| msg.hwnd == self.h && self.drag.is_none())
                {
                    if key == 27 {
                        self.slider_focus = None;
                        self.dirty = true;
                        return true;
                    }
                    if matches!(key, 37 | 39) {
                        if let Some((lo, hi, step)) = config::range(k) {
                            let units = if GetKeyState(16) < 0 { 10. } else { 1. };
                            let value = cfg.n(k)
                                + if key == 37 {
                                    -step * units
                                } else {
                                    step * units
                                };
                            cfg[k] = config::number(value.clamp(lo, hi));
                            self.dirty = true;
                            return true;
                        }
                    }
                }
                if key == 27 {
                    if !self.editing.is_empty() {
                        self.cancel();
                        if !self.query.is_empty() {
                            self.focus_search();
                        }
                    } else if msg.hwnd == self.search || !self.query.is_empty() {
                        let _ = SetWindowTextW(self.search, w!(""));
                        let _ = SetFocus(Some(self.h));
                        self.selected = None;
                        self.dirty = true;
                    } else if self.selected.take().is_some() {
                        self.dirty = true;
                    } else {
                        let _ = ShowWindow(self.h, SW_HIDE);
                    }
                    return true;
                }
                // During shortcut recording Ctrl+F and Ctrl+A are valid bindings.
                let k = self.editing;
                if msg.hwnd == self.edit && k.starts_with("hotkey") && key != 9 {
                    if let Some(keys) = shortcut(key, |vk| GetKeyState(vk) < 0) {
                        cfg[k] = json!(keys);
                        self.cancel();
                    }
                    return true;
                }
                if key == 70 && GetKeyState(17) < 0 {
                    self.leave_editor(cfg);
                    self.focus_search();
                    return true;
                }
                if key == 65 && GetKeyState(17) < 0 && msg.hwnd != self.h {
                    SendMessageW(msg.hwnd, 0xB1, Some(WPARAM(0)), Some(LPARAM(-1)));
                    return true;
                }
                if msg.hwnd == self.edit && !k.is_empty() && key == 13 {
                    self.leave_editor(cfg);
                    return true;
                }
                let navigate = key == 9
                    || msg.hwnd == self.h && matches!(key, 33..=36 | 38 | 40)
                    || msg.hwnd == self.search && matches!(key, 33 | 34 | 38 | 40);
                let activate = msg.hwnd == self.search && key == 13
                    || msg.hwnd == self.h && self.selected.is_some() && matches!(key, 13 | 32);
                if navigate || activate {
                    // A burst of typing, scrolling, Enter can come in a single
                    // message batch. Resolve the row against the current query.
                    if self.refresh(cfg, !self.theme.light).is_err() {
                        self.dirty = true;
                        return true;
                    }
                    if !self.editing.is_empty() && self.selected.is_none() {
                        self.selected = self
                            .layout
                            .rows
                            .iter()
                            .position(|(_, field)| *field == self.editing)
                            .map(|index| self.layout.scroll + index as i32);
                    }
                    self.leave_editor(cfg);
                    if navigate {
                        self.selected = self.layout.select(self.selected, key, GetKeyState(16) < 0);
                        if self.selected.is_some() {
                            let _ = SetFocus(Some(self.h));
                        } else {
                            self.focus_search();
                        }
                        return true;
                    }
                    let index = self.selected.unwrap_or(self.layout.scroll);
                    if let Some(row) = self.layout.selected_row(index) {
                        self.selected = Some(index);
                        let _ = SetFocus(Some(self.h));
                        return self.activate_row(row, None, cfg, outputs, inputs);
                    }
                    return true;
                }
            }
            if m == WM_MOUSEMOVE && msg.hwnd == self.h {
                let x = (msg.lParam.0 as i16) as f32 / self.scale;
                let y = ((msg.lParam.0 >> 16) as i16) as f32 / self.scale;
                let mut client = RECT::default();
                let _ = GetClientRect(self.h, &mut client);
                let height = client.bottom as f32 / self.scale;
                let hover_target = |(x, y)| {
                    if x < SIDEBAR {
                        if let Some(i) = group_at(y, height) {
                            let step = section_height(height);
                            Rect(12., NAV_Y + step * i as f32 + 1., SIDEBAR - 24., step - 2.)
                                .contains(x, y)
                                .then_some(i)
                        } else {
                            (0..2)
                                .find(|i| footer(height, *i).contains(x, y))
                                .map(|i| i + GROUPS.len())
                        }
                    } else {
                        self.layout
                            .rows
                            .iter()
                            .position(|(b, _)| b.contains(x, y))
                            .map(|i| GROUPS.len() + 2 + i)
                    }
                };
                self.dirty |= hover_target(self.hover) != hover_target((x, y));
                self.hover = (x, y);
                if let Some((r, k, current)) = self.drag.as_mut() {
                    if msg.wParam.0 & 1 != 0 && GetCapture() == self.h {
                        if let Some(val) = slider(*r, x, k) {
                            self.dirty |= *current != val;
                            *current = val;
                            return true;
                        }
                    } else {
                        self.drag = None;
                    }
                }
                return false;
            }
            if m != WM_LBUTTONDOWN || msg.hwnd != self.h {
                return false;
            }
            self.leave_editor(cfg);
            self.selected = None;
            let x = (msg.lParam.0 as i16) as f32 / self.scale;
            let y = ((msg.lParam.0 >> 16) as i16) as f32 / self.scale;
            if SEARCH.contains(x, y) {
                if !self.query.is_empty() && x >= 170. {
                    let _ = SetWindowTextW(self.search, w!(""));
                }
                self.focus_search();
                return true;
            }
            let _ = SetFocus(Some(self.h));
            if let Some(bar) = self.layout.sample_bar.filter(|b| b.contains(x, y)) {
                self.sample = segment_at(bar, x, SAMPLES.len());
                return true;
            }
            if x < SIDEBAR {
                let mut r = RECT::default();
                let _ = GetClientRect(self.h, &mut r);
                let height = r.bottom as f32 / self.scale;
                if let Some(group) = group_at(y, height) {
                    self.group = group;
                    self.layout.scroll = 0;
                    let _ = SetWindowTextW(self.search, w!(""));
                } else if footer(height, 1).contains(x, y) {
                    if MessageBoxW(
                        Some(self.h),
                        w!("Вернуть исходные настройки островка?"),
                        w!("DynamicIsland"),
                        MB_YESNO | MB_ICONQUESTION,
                    ) == IDYES
                    {
                        let backup = cfg["bannerBackup"].take();
                        *cfg = config::defaults();
                        cfg["bannerBackup"] = backup;
                    }
                } else if footer(height, 0).contains(x, y) {
                    if let Ok(p) = config::active_path() {
                        let _ = std::process::Command::new(
                            std::path::PathBuf::from(
                                std::env::var_os("SystemRoot").unwrap_or_default(),
                            )
                            .join("System32/notepad.exe"),
                        )
                        .arg(p)
                        .spawn();
                    }
                }
                return true;
            }
            let Some(&(r, k)) = self.layout.rows.iter().find(|(r, _)| r.contains(x, y)) else {
                return false;
            };
            self.activate_row((r, k), Some((x, y)), cfg, outputs, inputs)
        }
    }

    fn activate_row(
        &mut self,
        (r, k): (Rect, &'static str),
        pointer: Option<(f32, f32)>,
        cfg: &mut Value,
        outputs: &[String],
        inputs: &[String],
    ) -> bool {
        unsafe {
            self.dirty = true;
            let b = controls(r);
            let choices = choices(k);
            if k == "collapseApps" {
                self.open_apps(cfg);
            } else if color_field(k) {
                if matches!(k, "iconColor" | "accentColor") {
                    self.sample = 2;
                } else if k == "equalizerColor" {
                    self.sample = 1;
                }
                let picker = Picker::new(k, cfg.color(k));
                let _ = SetWindowTextW(self.edit, &HSTRING::from(&picker.input));
                self.picker = Some(picker);
                self.show_editor(self.picker_bounds().input, true);
            } else if cfg[k].is_boolean() {
                cfg[k] = json!(!cfg.on(k));
            } else if config::range(k).is_some() {
                self.slider_focus = Some(k);
                if matches!(k, "expandedWidth" | "expandedHeight") {
                    self.sample = 2;
                } else if matches!(k, "restWidth" | "restHeight") {
                    self.sample = 0;
                }
                if let Some((x, _)) =
                    pointer.filter(|(x, _)| *x >= b.0 - 8. && *x <= b.0 + b.2 - 65.)
                {
                    let Some(val) = slider(r, x, k) else {
                        return true;
                    };
                    self.drag = Some((r, k, val));
                    let _ = SetCapture(self.h);
                }
            } else if !choices.is_empty() {
                let i = choices.iter().position(|v| cfg.str(k) == v.0).unwrap_or(0);
                let next = pointer
                    .filter(|(x, y)| direct(k) && b.contains(*x, *y))
                    .map_or_else(
                        || (i + 1) % choices.len(),
                        |(x, _)| segment_at(b, x, choices.len()),
                    );
                cfg[k] = json!(choices[next].0);
                if k == "pillMusic" {
                    self.sample = 1;
                }
            } else if k == "monitorIndex" {
                cfg[k] = json!((cfg.n(k) as usize + 1) % monitors().len().max(1))
            } else if k == "recordFps" {
                cfg[k] = json!(if cfg.n(k) == 30. { 60 } else { 30 })
            } else if k == "volumeDevice" || k == "micDevice" {
                let list = if k == "volumeDevice" { outputs } else { inputs };
                let next = list
                    .iter()
                    .position(|v| v == cfg.str(k))
                    .map(|n| n + 1)
                    .unwrap_or(0);
                cfg[k] = json!(list.get(next).cloned().unwrap_or_default())
            } else {
                let text = if k.starts_with("hotkey") {
                    "Нажмите сочетание…".into()
                } else if let Some(v) = cfg[k].as_array() {
                    v.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                } else {
                    cfg.str(k).to_owned()
                };
                self.editing = k;
                let _ = SetWindowTextW(self.edit, &HSTRING::from(text));
                self.show_editor(b, true);
            }
            true
        }
    }
}
impl Drop for Prefs {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.h);
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}
#[test]
fn settings_keys() {
    let c = config::defaults();
    let mut keys = std::collections::HashSet::new();
    for height in [480., 571., 600., 720., 860.] {
        let bottom = NAV_Y + section_height(height) * GROUPS.len() as f32;
        assert!(bottom <= height - 87.);
        assert_eq!(GROUPS.len(), FIELDS.len());
    }
    for (_, s) in GROUPS {
        for line in s.split('|') {
            if let Some((k, _)) = line.split_once(' ') {
                assert!(!c[k].is_null(), "{k}");
                assert!(keys.insert(k), "Повторяющийся параметр {k}");
            }
        }
    }
}

#[test]
fn settings_follow_dpi_and_work_area_on_a_secondary_screen() {
    let work = RECT {
        left: -1920,
        top: 20,
        right: 0,
        bottom: 1160,
    };
    for dpi in [96, 120, 144, 168, 192, 240] {
        let min = outer_size(MIN_CLIENT, dpi);
        let usual = outer_size(DEFAULT_CLIENT, dpi);
        assert!(min.x >= (710 * dpi as i32 + 95) / 96);
        assert!(min.y >= (470 * dpi as i32 + 95) / 96);
        assert!(usual.x > min.x && usual.y > min.y);
        let bounds = fit_bounds(
            work,
            min,
            RECT {
                left: -2000,
                top: -30,
                right: -2000 + usual.x,
                bottom: -30 + usual.y,
            },
        );
        assert_eq!((bounds.left, bounds.top), (work.left, work.top));
        assert!(bounds.right <= work.right && bounds.bottom <= work.bottom);
        let small = fit_bounds(
            work,
            min,
            RECT {
                left: 40,
                top: 1190,
                right: 300,
                bottom: 1210,
            },
        );
        assert_eq!((small.right, small.bottom), (work.right, work.bottom));
        assert_eq!(small.right - small.left, min.x.min(1920));
        assert_eq!(small.bottom - small.top, min.y.min(1140));
    }
}

#[test]
fn keyboard_selection_and_shortcut_capture() {
    let mut list = Layout {
        rows: ["islandStyle", "theme", "pillMusic"]
            .into_iter()
            .map(|k| (Rect(0., 0., 100., 40.), k))
            .collect(),
        max: 7,
        ..Default::default()
    };
    let first = list.select(None, 40, false);
    assert_eq!(first, Some(0));
    assert_eq!(list.selected_row(first.unwrap()).unwrap().1, "islandStyle");
    assert_eq!(list.select(first, 9, true), None);
    assert_eq!(list.select(first, 9, false), Some(1));
    assert_eq!(list.select(Some(2), 40, false), Some(3));
    assert_eq!(list.scroll, 1);
    assert_eq!(list.select(Some(3), 34, false), Some(6));
    assert_eq!(list.scroll, 4);
    assert_eq!(list.select(Some(6), 35, false), Some(9));
    assert_eq!(list.scroll, 7);
    assert_eq!(list.select(Some(9), 9, false), None);
    assert_eq!(list.select(Some(9), 36, false), Some(0));
    assert_eq!(list.scroll, 0);
    assert!(Layout::default().select(None, 9, false).is_none());
    assert_eq!(shortcut(70, |vk| vk == 17).as_deref(), Some("Ctrl+F"));
    assert_eq!(shortcut(113, |vk| vk == 92).as_deref(), Some("Win+F2"));
    assert_eq!(
        shortcut(32, |vk| (16..=17).contains(&vk)).as_deref(),
        Some("Ctrl+Shift+Space")
    );
    assert_eq!(shortcut(8, |_| true).as_deref(), Some(""));
    assert_eq!(shortcut(17, |_| true), None);
}

#[test]
fn settings_offscreen() {
    use windows::Win32::{
        Graphics::{Direct2D::Common::*, Dxgi::Common::*, Imaging::*},
        System::Com::*,
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            for (w, h, sample, dpi, name) in [
                (920, 720, 0, 96., "920"),
                (710, 470, 2, 96., "710"),
                (1000, 860, 1, 96., "1000"),
                (1150, 900, 0, 120., "liquid-125-rest"),
                (1150, 900, 1, 120., "liquid-125-music"),
                (1150, 900, 2, 120., "liquid-125-player"),
                (888, 588, 2, 120., "liquid-125-compact"),
            ] {
                let mut cfg = config::defaults();
                if dpi == 120. {
                    cfg["islandStyle"] = json!("Liquid");
                    cfg["theme"] = json!("Dark");
                    cfg["restWidth"] = json!(185);
                    cfg["restHeight"] = json!(38);
                    cfg["expandedWidth"] = json!(450);
                    cfg["expandedHeight"] = json!(132);
                } else if sample != 0 {
                    cfg["theme"] = json!(if sample == 1 { "Light" } else { "System" });
                    cfg["islandStyle"] = json!("Liquid");
                }
                let (width, height) = (w as f32 * 96. / dpi, h as f32 * 96. / dpi);
                let bm = wic
                    .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
                    .unwrap();
                let rt = factory
                    .CreateWicBitmapRenderTarget(
                        &bm,
                        &D2D1_RENDER_TARGET_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: dpi,
                            dpiY: dpi,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                let mut c = Canvas::new(rt, "").unwrap();
                for page in 0..GROUPS.len() + 5 {
                    if dpi == 120. && sample != 0 && page != 0 {
                        continue;
                    }
                    let picker = page == GROUPS.len();
                    let search = page == GROUPS.len() + 1;
                    let apps_view = page.checked_sub(GROUPS.len() + 2);
                    let group = if picker || search {
                        0
                    } else if apps_view.is_some() {
                        1
                    } else {
                        page
                    };
                    c.rt.BeginDraw();
                    let layout = paint(
                        &mut c,
                        &cfg,
                        width,
                        height,
                        group,
                        if search { "цвет" } else { "" },
                        if picker { 14 } else { 0 },
                        sample,
                        (-1., -1.),
                        false,
                        Theme::from_config(&cfg, true),
                    );
                    if picker {
                        let b = PickerBounds::new(width, height, layout.rows[0].0 .1);
                        assert!(b.frame.0 > SIDEBAR && b.frame.1 + b.frame.3 < height);
                        draw_picker(
                            &mut c,
                            b,
                            &Picker::new("equalizerColor", 0xc03194ff),
                            Theme::from_config(&cfg, true),
                            false,
                        );
                    }
                    if let Some(case) = apps_view {
                        let mut sheet = apps::sample(&cfg, case);
                        sheet.draw(&mut c, width, height, Theme::from_config(&cfg, true), false);
                    }
                    c.rt.EndDraw(None, None).unwrap();
                    assert_eq!(layout.sample_bar.is_some(), group == 0 && !search);
                    if search {
                        assert!(layout.rows.iter().any(|(_, k)| *k == "backgroundColor"));
                    }
                    for (rect, _) in &layout.rows {
                        assert!(rect.0 >= SIDEBAR && rect.0 + rect.2 <= width);
                        assert!(rect.1 >= 65. && rect.1 + rect.3 <= height);
                    }
                    if std::env::var_os("DI_PREFS_TEST_IMAGES").is_some() {
                        let mut pixels = vec![0; (w * h * 4) as usize];
                        bm.CopyPixels(std::ptr::null(), w * 4, &mut pixels).unwrap();
                        for p in pixels.chunks_exact_mut(4) {
                            p.swap(0, 2);
                        }
                        image::save_buffer(
                            if let Some(case) = apps_view {
                                format!("target/prefs-{name}-apps-{case}.png")
                            } else if picker {
                                format!("target/prefs-{name}-color.png")
                            } else if search {
                                format!("target/prefs-{name}-search.png")
                            } else if group == 0 {
                                format!("target/prefs-{name}.png")
                            } else {
                                format!("target/prefs-{name}-{group}.png")
                            },
                            &pixels,
                            w,
                            h,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                    }
                }
            }
        }
        CoUninitialize();
    }
}

#[test]
fn navigation_and_segments_share_drawn_bounds() {
    for height in [470., 584., 720., 830.] {
        let step = section_height(height);
        for i in 0..GROUPS.len() {
            assert_eq!(group_at(NAV_Y + (i as f32 + 0.5) * step, height), Some(i));
        }
        assert_eq!(group_at(footer(height, 0).1, height), None);
    }
    let b = Rect(340., 22., 231., 33.);
    for n in [2, 3] {
        for i in 0..n {
            let center = b.0 + 3. + (b.2 - 6.) * (i as f32 + 0.5) / n as f32;
            assert_eq!(segment_at(b, center, n), i);
        }
        assert_eq!(segment_at(b, b.0, n), 0);
        assert_eq!(segment_at(b, b.0 + b.2, n), n - 1);
    }
}

#[test]
fn slider_capture_uses_the_original_control_and_clamps_to_both_ends() {
    for width in [430., 620., 980.] {
        let row = Rect(252., 200., width, 54.);
        let b = controls(row);
        for k in ["opacity", "restWidth", "keyDurationMs", "horizontalOffset"] {
            let (lo, hi, _) = config::range(k).unwrap();
            assert_eq!(slider(row, b.0 - 400., k), Some(config::number(lo)));
            assert_eq!(slider(row, b.0 + b.2 - 73., k), Some(config::number(hi)));
            assert_eq!(slider(row, b.0 + b.2 + 400., k), Some(config::number(hi)));
        }
    }
}

#[test]
fn picker_keeps_alpha_and_separates_the_hotkey_from_color_fields() {
    assert!(!color_field("hotkeyColor"));
    assert!(color_field("iconColor"));
    assert!(automatic("iconColor") && !automatic("backgroundColor"));
    assert_eq!(parse_color("#12Abee"), Some(0xff12abee));
    assert_eq!(parse_color(" 7100FfaB "), Some(0x7100ffab));
    for bad in [
        "#",
        "000",
        "ABCDEF0",
        "ABCDEF012",
        "-12345",
        "ZZZZZZ",
        "##112233",
    ] {
        assert!(parse_color(bad).is_none());
    }
    let b = PickerBounds::new(710., 470., 200.);
    for argb in [
        0x00ff0000, 0x01000000, 0x00ffffff, 0x807532a0, 0xffeeeeee, 0xffff3110, 0x00000000,
    ] {
        let mut p = Picker::new("backgroundColor", argb);
        assert_eq!(p.argb(), argb);
        p.update(b, Channel::Hue, 355., 125.);
        assert_eq!(p.argb() >> 24, argb >> 24);
        p.update(b, Channel::Alpha, b.alpha.0 + b.alpha.2, 0.);
        assert_eq!(p.alpha, 255);
        p.update(b, Channel::Alpha, 0., 0.);
        assert_eq!(p.alpha, 0);
    }
    let mut auto = Picker::new("iconColor", 0);
    auto.update(b, Channel::Hue, b.hue.0 + b.hue.2 * 0.52, 0.);
    assert_eq!(auto.alpha, 255);
    assert_eq!(parse_color(&auto.input), Some(auto.argb()));
}
