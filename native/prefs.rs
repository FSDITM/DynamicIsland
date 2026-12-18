use crate::{
    config::{self, Options},
    gpu::{Canvas, Rect},
    platform::*,
};
use serde_json::{json, Value};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::Direct2D::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
const GROUPS:&[(&str,&str)]=&[
("Вид","islandStyle Стиль острова|pillMusic Пилюля при музыке|showLoad Нагрузка ПК|notchWidth Ширина полоски|notchHeight Толщина полоски|restWidth Ширина в покое|restHeight Высота в покое|expandedWidth Ширина плеера|expandedHeight Высота плеера|cornerRadius Скругление углов|notchOutline Яркость контура чёлки, %|topOffset Отступ от края экрана|opacity Непрозрачность|shadowStrength Сила тени|backgroundColor Цвет фона|accentFromArt Акцент из обложки|accentColor Цвет интерфейса|equalizerColor Цвет эквалайзера|iconColor Цвет значков|tabStyle Значки вкладок|tabEmoji Эмодзи вкладок"),
("Поведение","passThrough Сквозной режим|autoHide Автоскрытие у края|hoverDelayMs Задержка раскрытия, мс|hoverOverWindowDelayMs Поверх другого окна, мс|motionStyle Анимация островка|animationSpeed Скорость анимаций|collapseMode Когда сворачиваться|collapsedLook Свёрнутый вид|hideInFullscreen Прятаться на полном экране|collapseApps Приложения через запятую|peekOnTrackChange Показывать новый трек|peekSeconds Длительность показа, с|animateEqualizer Живой эквалайзер"),
("Расположение","monitorIndex Экран|anchor Край экрана|horizontalOffset Смещение по горизонтали"),
("Содержимое","showClock Часы|showDate Дата|showBattery Заряд батареи|showEqualizer Эквалайзер|use24HourClock 24-часовое время|fontFamily Шрифт|runOnStartup Запускать при входе в систему|showMetrics Показывать метрики"),
("Панель и события","panelWidth Ширина панели|panelHeight Высота панели|islandScale Масштаб островка|theme Тема островка|clipboardHistory История буфера обмена|clipboardLimit Сколько записей хранить|eventMicCam Микрофон и камера|eventDownloads Загрузки файлов|eventVpn VPN|eventSteam Загрузки Steam|eventRecording Запись экрана OBS|wheelVolume Громкость колесом|volumeKeys Кнопки громкости в островке|showLyrics Слова песни|volumeDevice Устройство вывода|micDevice Микрофон|searchUrl Поиск в интернете"),
("Клавиатура","eventLayout Показывать смену языка|eventCaps Показывать Caps Lock|keyStyle Вид индикатора|keyDurationMs Длительность показа, мс|keyColor Цвет раскладки|capsColor Цвет Caps Lock|capsIndicator Точка у часов при Caps Lock"),
("Уведомления","showNotifications Показывать уведомления|notificationBlocklist Не показывать от приложений|islandOnlyNotifications Убирать баннеры Windows|islandOnlyApps Мессенджеры через запятую"),
("Снимки и запись","screenshotFolder Папка снимков|recordFolder Папка записей|recordFps Кадров в секунду|recordHighQuality Высокое качество|recordGif Запись в GIF|islandInCapture Показывать островок в кадре|autoPasteAfterShot Вставлять после снимка"),
("Погода","weatherCity Город|weatherInPill Температура в пилюле|rainWarning Предупреждать об осадках|fahrenheit Градусы Фаренгейта"),
("Горячие клавиши","hotkey Показать или скрыть|hotkeyCommandBar Командная строка|hotkeyScreenshot Снимок области|hotkeyOcr Текст с экрана|hotkeyQr QR с экрана|hotkeyColor Пипетка|hotkeyRecord Запись экрана|hotkeyPastePlain Вставить без форматирования|hotkeyPassThrough Сквозной режим|hotkeyStyle Сменить вид"),
("О программе","")];
fn section_height(height: f32) -> f32 {
    let reserved = if height > 570. { 106. } else { 6. };
    ((height - 124. - reserved) / GROUPS.len() as f32).clamp(22., 36.)
}

fn choices(k: &str) -> &'static [(&'static str, &'static str)] {
    match k {
        "keyStyle" => &[("Label", "С названием"), ("Clock", "Рядом с часами"), ("Minimal", "Минимум")],
        "motionStyle" => &[("Smooth", "Плавная"), ("Fast", "Быстрая"), ("None", "Без анимации")],
        "theme" => &[
            ("Dark", "Тёмная"),
            ("Light", "Светлая"),
            ("System", "Как в Windows"),
        ],
        "tabStyle" => &[("Icons", "Значки"), ("Emoji", "Эмодзи")],
        "islandStyle" => &[
            ("Classic", "Классический"),
            ("Liquid", "Чёлка"),
        ],
        "pillMusic" => &[
            ("Normal", "Обычная"),
            ("Wide", "Широкая с названием"),
            ("Mini", "Мини-плеер"),
        ],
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
const WHITE: u32 = 0xfff0ede6;
const GREY: u32 = 0xffaaa399;
const LINE: u32 = 0xff34302b;
pub struct Prefs {
    h: HWND,
    search: HWND,
    edit: HWND,
    canvas: Canvas,
    scale: f32,
    group: usize,
    rows: Vec<(Rect, &'static str)>,
    scroll: i32,
    max: i32,
    editing: &'static str,
    query: String,
    dirty: bool,
}
fn read(h: HWND) -> String {
    unsafe {
        let mut b = [0; 4096];
        let n = GetWindowTextW(h, &mut b).max(0) as usize;
        String::from_utf16_lossy(&b[..n])
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
    pub fn open() -> Result<Self> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let class = w!("DynamicIsland.Settings.Rust");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst.into(),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
            let scale = GetDpiForSystem() as f32 / 96.;
            let h = CreateWindowExW(
                WS_EX_APPWINDOW,
                class,
                w!("DynamicIsland  ·  Настройки"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                (862. * scale) as i32,
                ((860. * scale) as i32).min(GetSystemMetrics(SM_CYSCREEN) - 62),
                None,
                None,
                Some(inst.into()),
                None,
            )?;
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
            let search = child(84.)?;
            let edit = child(0.)?;
            let _ = ShowWindow(search, SW_SHOW);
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
            Ok(Self {
                h,
                search,
                edit,
                canvas,
                scale,
                group: 0,
                scroll: 0,
                max: 0,
                rows: vec![],
                editing: "",
                query: String::new(),
                dirty: true,
            })
        }
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.h).as_bool() }
    }
    pub fn city(&mut self) {
        self.group = GROUPS.iter().position(|(_, fields)| fields.starts_with("weatherCity ")).unwrap_or(0);
        unsafe { let _ = SetWindowTextW(self.search, w!("")); }
        self.scroll = 0;
        self.dirty = true
    }
    /// Записать набранное в поле. false — значение не разобрано.
    fn commit(&mut self, cfg: &mut Value) -> bool {
        let k = self.editing;
                        let s = read(self.edit);
                        if k.ends_with("Color") {
                            let hex = s.trim().trim_start_matches('#');
                            if let Ok(color) = u32::from_str_radix(hex, 16) {
                                cfg[k] = json!(if hex.len() == 6 {
                                    color | 0xff000000
                                } else {
                                    color
                                })
                            } else {
                                return false;
                            }
                        } else if cfg[k].is_array() {
                            cfg[k] = json!(s
                                .split([',', ';'])
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>())
                        } else {
                            cfg[k] = json!(s.trim())
                        }
        true
    }
    fn cancel(&mut self) {
        self.editing = "";
        unsafe {
            let _ = ShowWindow(self.edit, SW_HIDE);
        }
    }
    pub fn refresh(&mut self, cfg: &Value) -> Result<()> {
        unsafe {
            if !self.visible() {
                return Ok(());
            }
            let q = read(self.search).to_lowercase();
            if q != self.query {
                self.scroll = 0;
                self.query = q;
                self.dirty = true
            }
            if !self.dirty {
                return Ok(());
            }
            self.dirty = false;
            let mut r = RECT::default();
            GetClientRect(self.h, &mut r)?;
            if r.right <= 0 || r.bottom <= 0 {
                return Ok(());
            }
            self.scale = GetDpiForWindow(self.h) as f32 / 96.;
            let (w, h) = (r.right as f32 / self.scale, r.bottom as f32 / self.scale);
            let rt: ID2D1HwndRenderTarget = self.canvas.rt.cast()?;
            rt.Resize(&Common::D2D_SIZE_U {
                width: r.right as u32,
                height: r.bottom as u32,
            })?;
            rt.SetDpi(96. * self.scale, 96. * self.scale);
            rt.BeginDraw();
            let c = &mut self.canvas;
            c.round(Rect(0., 0., w, h), 0., 0xff0e0d0c, 0.);
            c.round(Rect(0., 0., 218., h), 0., 0xff121110, 0.);
            c.text(Rect(20., 13., 183., 28.), "DynamicIsland", 16., 1, 0, WHITE);
            c.text(
                Rect(20., 42., 183., 32.),
                "Поиск настроек   Ctrl+F",
                12.,
                0,
                0,
                GREY,
            );
            let step = section_height(h);
            for (i, (name, _)) in GROUPS.iter().enumerate() {
                let y = 124. + i as f32 * step;
                if i == self.group && self.query.is_empty() {
                    c.round(Rect(0., y, 217., step), 0., 0xff201e1c, 0.);
                    c.round(Rect(1., y, 2., step), 1., WHITE, 0.)
                }
                c.text(
                    Rect(16., y, 25., step),
                    ["", "", "", "", "", "\u{E765}", "", "", "", "", ""][i],
                    14.,
                    2,
                    1,
                    GREY,
                );
                c.text(Rect(48., y, 162., step), name, 13., 0, 0, WHITE);
            }
            if h > 570. {
                for (i, label) in ["Файл настроек", "Сбросить всё"].iter().enumerate()
                {
                    let b = Rect(16., h - 98. + i as f32 * 44., 182., 36.);
                    c.round(b, 5., LINE, 1.);
                    c.text(b, label, 13., 0, 1, WHITE);
                }
            }
            let x = 245.;
            let width = (w - 278.).max(40.);
            let search = !self.query.is_empty();
            c.text(
                Rect(x, 12., width, 52.),
                if search {
                    "Результаты поиска"
                } else {
                    GROUPS[self.group].0
                },
                23.,
                1,
                0,
                WHITE,
            );
            self.rows.clear();
            let mut y = 74.;
            if self.group == 0 && !search {
                c.round(Rect(x, y, width, 106.), 16., 0xff282520, 0.);
                let bw = (cfg.n("restWidth") * 0.65).min(width);
                let bh = cfg.n("restHeight") * 0.65;
                let b = Rect(x + (width - bw) / 2., y + 6., bw, bh);
                c.round(
                    b,
                    (cfg.n("cornerRadius") * 0.65).min(bh / 2.),
                    cfg.color("backgroundColor"),
                    0.,
                );
                c.text(
                    b,
                    "17:25     вс, 8 нояб.     72%",
                    9.,
                    1,
                    1,
                    cfg.color("accentColor"),
                );
                y += 122.;
            }
            if !search && GROUPS[self.group].1.starts_with("eventLayout ") {
                let light = cfg.str("theme") == "Light";
                c.round(Rect(x, y, width, 86.), 16., 0xff222226, 0.);
                let bw = ((width - 42.) / 2.).min(cfg.n("restWidth").max(120.));
                let bh = cfg.n("restHeight").clamp(20., 56.);
                for (i, event) in [crate::keyboard::sample(0), crate::keyboard::sample(2)].iter().enumerate() {
                    let bx = x + width / 2. + if i == 0 { -bw - 7. } else { 7. };
                    let r = Rect(bx, y + 43. - bh / 2., bw, bh);
                    c.round(r, cfg.n("cornerRadius").min(bh / 2.), if light { 0xfff2f4f7 } else { cfg.color("backgroundColor") }, 0.);
                    let clock = if cfg.on("showClock") { "17:25" } else { "" };
                    crate::keyboard::draw(c, r, cfg, event, clock, light, false);
                }
                y += 102.;
            }
            if self.group == GROUPS.len() - 1 && !search {
                c.text(
                    Rect(x, y, width, 38.),
                    concat!(
                        "DynamicIsland   ",
                        env!("CARGO_PKG_VERSION"),
                        "    ·    FSDITM"
                    ),
                    16.,
                    1,
                    0,
                    WHITE,
                );
                c.text(
                    Rect(x, y + 40., width, 38.),
                    "Rust  ·  Direct3D 12  ·  DirectComposition  ·  Rubik",
                    13.,
                    0,
                    0,
                    GREY,
                );
            }
            let top = y;
            let fields = GROUPS
                .iter()
                .enumerate()
                .flat_map(|(i, (_, fields))| {
                    fields
                        .split('|')
                        .filter_map(move |line| Some((i, line.split_once(' ')?)))
                })
                .filter(|(i, (key, label))| {
                    if search {
                        format!("{key} {label} {} {}", GROUPS[*i].0, cfg[*key])
                            .to_lowercase()
                            .contains(&self.query)
                    } else {
                        *i == self.group
                    }
                })
                .collect::<Vec<_>>();
            self.max = (fields.len() as i32 - ((h - top) / 51.).floor() as i32).max(0);
            self.scroll = self.scroll.clamp(0, self.max);
            for (_, (k, label)) in fields.into_iter().skip(self.scroll as usize) {
                if y + 42. > h {
                    break;
                }
                let row = Rect(x, y, width, 50.);
                self.rows.push((row, k));
                c.round(Rect(x, y, width, 0.7), 0., LINE, 0.);
                let v = &cfg[k];
                let right = (width * 0.45).min(264.);
                c.text(Rect(x, y, width - right - 6., 50.), label, 13., 0, 0, WHITE);
                let b = Rect(x + width - right, y + 9., right, 32.);
                if v.is_boolean() {
                    c.round(
                        Rect(x + width - 44., y + 15., 40., 20.),
                        6.,
                        if cfg.on(k) { WHITE } else { LINE },
                        0.,
                    );
                    c.round(
                        Rect(
                            x + width - if cfg.on(k) { 22. } else { 41. },
                            y + 18.,
                            15.,
                            14.,
                        ),
                        4.,
                        if cfg.on(k) { LINE } else { GREY },
                        0.,
                    );
                } else if let Some((lo, hi, _)) = config::range(k) {
                    let track = right - 62.;
                    let xx = b.0 + track * (cfg.n(k) - lo) / (hi - lo);
                    c.round(Rect(b.0, y + 24., track, 4.), 2., LINE, 0.);
                    c.round(Rect(b.0, y + 24., xx - b.0, 4.), 2., WHITE, 0.);
                    c.round(Rect(xx - 7., y + 19., 14., 14.), 7., WHITE, 0.);
                    c.text(b, &cfg.n(k).to_string(), 12., 0, 2, GREY);
                } else {
                    let mut text = match v {
                        Value::Array(a) => a
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "),
                        Value::String(s) => choices(k)
                            .iter()
                            .find(|e| e.0 == s)
                            .map(|v| v.1)
                            .unwrap_or(s)
                            .to_owned(),
                        _ if k.ends_with("Color") => format!("#{:08X}", cfg.color(k)),
                        _ if k == "monitorIndex" => format!("Экран {}", cfg.n(k) as u32 + 1),
                        _ => v.to_string(),
                    };
                    if text.is_empty() {
                        text = "По умолчанию".into()
                    }
                    c.round(b, 5., 0xff211f1d, 0.);
                    if k.ends_with("Color") {
                        c.round(Rect(b.0 + 8., y + 16., 23., 18.), 4., cfg.color(k), 0.)
                    }
                    c.text(b, &text, 12., 0, 1, WHITE);
                }
                y += 51.;
            }
            if self.max > 0 {
                c.round(
                    Rect(
                        w - 7.,
                        top + (h - top - 56.).max(0.) * self.scroll as f32 / self.max as f32,
                        4.,
                        52.,
                    ),
                    2.,
                    GREY,
                    0.,
                )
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
            if ![self.h, self.edit, self.search].contains(&msg.hwnd) {
                return false;
            }
            let m = msg.message;
            if matches!(m, WM_SIZE | WM_PAINT | WM_DPICHANGED) {
                self.dirty = true
            }
            if m == WM_MOUSEWHEEL {
                self.scroll -= ((msg.wParam.0 >> 16) as i16 as i32).signum() * 2;
                self.cancel();
                self.dirty = true;
                return true;
            }
            if m == WM_KEYDOWN || m == WM_SYSKEYDOWN {
                let key = msg.wParam.0 as u32;
                if key == 27 {
                    if self.editing.is_empty() {
                        let _ = ShowWindow(self.h, SW_HIDE);
                    } else {
                        self.cancel()
                    }
                    return true;
                }
                if key == 70 && GetKeyState(17) < 0 {
                    let _ = SetFocus(Some(self.search));
                    return true;
                }
                let k = self.editing;
                if !k.is_empty() && msg.hwnd == self.edit {
                    if k.starts_with("hotkey") {
                        if matches!(key, 16..=18 | 91 | 92) {
                            return true;
                        }
                        let mut s = String::new();
                        for (vk, name) in
                            [(17, "Ctrl+"), (18, "Alt+"), (16, "Shift+"), (91, "Win+")]
                        {
                            if GetKeyState(vk) < 0 {
                                s.push_str(name)
                            }
                        }
                        match key {
                            8 | 46 => s.clear(),
                            32 => s.push_str("Space"),
                            48..=57 | 65..=90 => s.push(key as u8 as char),
                            112..=135 => s.push_str(&format!("F{}", key - 111)),
                            _ => return true,
                        }
                        cfg[k] = json!(s);
                        self.cancel();
                        self.dirty = true;
                        return true;
                    }
                    if key == 13 {
                        if self.commit(cfg) {
                            self.cancel();
                            self.dirty = true;
                        }
                        return true;
                    }
                }
            }
            // Ползунок тянется с зажатой кнопкой.
            if m == WM_MOUSEMOVE && msg.hwnd == self.h && msg.wParam.0 & 1 != 0 {
                let x = (msg.lParam.0 as i16) as f32 / self.scale;
                let y = ((msg.lParam.0 >> 16) as i16) as f32 / self.scale;
                if let Some(&(r, k)) = self.rows.iter().find(|(r, _)| r.contains(x, y)) {
                    let width = (r.2 * 0.45).min(264.);
                    let start = r.0 + r.2 - width;
                    if let Some((lo, hi, step)) = config::range(k).filter(|_| x >= start - 8.) {
                        let f = ((x - start) / (width - 62.).max(1.)).clamp(0., 1.);
                        cfg[k] = config::number(
                            (lo + ((hi - lo) * f / step).round() * step).clamp(lo, hi),
                        );
                        self.dirty = true;
                        return true;
                    }
                }
                return false;
            }
            if m != WM_LBUTTONDOWN || msg.hwnd != self.h {
                return false;
            }
            // Клик мимо поля сохраняет набранное; отмена — клавишей Esc.
            if !self.editing.is_empty() && !self.editing.starts_with("hotkey") {
                self.commit(cfg);
            }
            self.cancel();
            self.dirty = true;
            let x = (msg.lParam.0 as i16) as f32 / self.scale;
            let y = ((msg.lParam.0 >> 16) as i16) as f32 / self.scale;
            if x < 218. {
                let mut r = RECT::default();
                let _ = GetClientRect(self.h, &mut r);
                let bottom = r.bottom as f32 / self.scale - y;
                let step = section_height(r.bottom as f32 / self.scale);
                if (124. ..124. + GROUPS.len() as f32 * step).contains(&y) {
                    self.group = (((y - 124.) / step) as usize).min(GROUPS.len() - 1);
                    self.scroll = 0;
                    let _ = SetWindowTextW(self.search, w!(""));
                } else if r.bottom as f32 / self.scale > 570. && (18. ..54.).contains(&bottom) {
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
                } else if r.bottom as f32 / self.scale > 570. && (62. ..98.).contains(&bottom) {
                    if let Ok(p) = config::path() {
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
            let Some(&(r, k)) = self.rows.iter().find(|(r, _)| r.contains(x, y)) else {
                return false;
            };
            let width = (r.2 * 0.45).min(264.);
            let start = r.0 + r.2 - width;
            let choices = choices(k);
            if cfg[k].is_boolean() {
                cfg[k] = json!(!cfg.on(k))
            } else if let Some((lo, hi, step)) = config::range(k) {
                if x >= start - 8. {
                    let f = ((x - start) / (width - 62.).max(1.)).clamp(0., 1.);
                    cfg[k] =
                        config::number((lo + ((hi - lo) * f / step).round() * step).clamp(lo, hi))
                }
            } else if !choices.is_empty() {
                let i = choices.iter().position(|v| cfg.str(k) == v.0).unwrap_or(0);
                cfg[k] = json!(choices[(i + 1) % choices.len()].0);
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
                } else if k.ends_with("Color") {
                    format!("#{:08X}", cfg.color(k))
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
                let _ = SetWindowPos(
                    self.edit,
                    Some(HWND_TOP),
                    (start * self.scale) as i32,
                    ((r.1 + 10.) * self.scale) as i32,
                    (width * self.scale) as i32,
                    (30. * self.scale) as i32,
                    SWP_SHOWWINDOW,
                );
                let _ = SetFocus(Some(self.edit));
                SendMessageW(self.edit, 0xB1, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
            true
        }
    }
}
impl Drop for Prefs {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.h);
        }
    }
}
#[test]
fn settings_keys() {
    let c = config::defaults();
    for height in [480., 571., 600., 720., 860.] {
        let bottom = 124. + section_height(height) * GROUPS.len() as f32;
        let reserved = if height > 570. { 98. } else { 0. };
        assert!(bottom <= height - reserved);
    }
    for (_, s) in GROUPS {
        for line in s.split('|') {
            if let Some((k, _)) = line.split_once(' ') {
                assert!(!c[k].is_null(), "{k}")
            }
        }
    }
}
