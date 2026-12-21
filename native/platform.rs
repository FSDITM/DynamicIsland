mod tray;
use crate::{config::Options, gpu::Rect};
use serde_json::Value;
use std::{cell::RefCell, collections::VecDeque, mem::size_of};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};

pub const WAKE: u32 = WM_APP + 10;
pub const TRAY: u32 = WM_APP + 11;
pub const SETTINGS: u32 = WM_APP + 12;
pub const OPEN_PREFS: u32 = WM_APP + 13;
const WINDOW_CLASS: PCWSTR = w!("DynamicIsland.Rust");
const ICON_ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
pub const KEYS: [&str; 10] = [
    "hotkey",
    "hotkeyCommandBar",
    "hotkeyScreenshot",
    "hotkeyOcr",
    "hotkeyQr",
    "hotkeyColor",
    "hotkeyRecord",
    "hotkeyPastePlain",
    "hotkeyPassThrough",
    "hotkeyStyle",
];
pub const OPS: [&str; 10] = [
    "hide",
    "command",
    "cap:shot",
    "cap:ocr",
    "cap:qr",
    "cap:color",
    "cap:record",
    "cap:plain",
    "pass",
    "style",
];
pub const MENU: [(&str, &str); 13] = [
    ("Настройки", "settings"),
    ("Открыть остров", "tab0"),
    ("Быстрые команды", "command"),
    ("Показать / скрыть", "hide"),
    ("Снимок области", "cap:shot"),
    ("Запись экрана", "cap:record"),
    ("Буфер обмена", "tab1"),
    ("Заметки", "tab4"),
    ("Сквозной режим", "pass"),
    ("Скрытие в приложениях…", "apps"),
    ("Сменить вид", "style"),
    ("Автозапуск", "startup"),
    ("Выйти", "quit"),
];

pub struct Instance(HANDLE);
impl Instance {
    pub fn take() -> Result<Option<Self>> {
        unsafe {
            let mutex = CreateMutexW(None, true, w!("Local\\DynamicIsland.SingleInstance"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(mutex)?;
                Ok(None)
            } else {
                Ok(Some(Self(mutex)))
            }
        }
    }

    /// Другой процесс уже владеет мьютексом. При двух быстрых запусках
    /// окно первого процесса может быть ещё не создано.
    pub fn open_settings() -> Result<()> {
        let started = std::time::Instant::now();
        loop {
            match unsafe { FindWindowW(WINDOW_CLASS, None) } {
                Ok(hwnd) => unsafe {
                    let mut pid = 0;
                    if GetWindowThreadProcessId(hwnd, Some(&mut pid)) != 0 && pid != 0 {
                        // Запуск из Пуска даёт право активировать окно только
                        // новому процессу. Передаём это право владельцу окна.
                        let _ = AllowSetForegroundWindow(pid);
                    }
                    return PostMessageW(Some(hwnd), OPEN_PREFS, WPARAM(0), LPARAM(0));
                },
                Err(e) if started.elapsed().as_secs() >= 2 => return Err(e),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(32)),
            }
        }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}
pub fn parse_key(combo: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut m = MOD_NOREPEAT;
    let mut key = 0;
    for s in combo.split('+').map(|v| v.trim().to_ascii_uppercase()) {
        match s.as_str() {
            "CTRL" | "CONTROL" => m |= MOD_CONTROL,
            "ALT" => m |= MOD_ALT,
            "SHIFT" => m |= MOD_SHIFT,
            "WIN" => m |= MOD_WIN,
            s if key == 0 => {
                key = match s {
                    "SPACE" => 32,
                    "ESC" | "ESCAPE" => 27,
                    "TAB" => 9,
                    "INSERT" => 45,
                    "DELETE" | "DEL" => 46,
                    "HOME" => 36,
                    "END" => 35,
                    "PAGEUP" => 33,
                    "PAGEDOWN" => 34,
                    "LEFT" => 37,
                    "UP" => 38,
                    "RIGHT" => 39,
                    "DOWN" => 40,
                    _ if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                        s.as_bytes()[0] as u32
                    }
                    _ => {
                        111 + s
                            .strip_prefix('F')?
                            .parse::<u32>()
                            .ok()
                            .filter(|n| (1..=24).contains(n))?
                    }
                }
            }
            _ => return None,
        }
    }
    (key != 0).then_some((m, key))
}
// Windows присылает только эти три команды. Повтор при удержании нужен
// для уровня звука, но не для переключателя «без звука».
const VOLUME_KEYS: [(i32, VIRTUAL_KEY, &str, f32); 3] = [
    (210, VK_VOLUME_DOWN, "wheel", -0.02),
    (211, VK_VOLUME_UP, "wheel", 0.02),
    (212, VK_VOLUME_MUTE, "mute", 0.),
];

pub fn volume_key(id: usize) -> Option<(&'static str, f32)> {
    VOLUME_KEYS
        .iter()
        .find(|k| k.0 as usize == id)
        .map(|k| (k.2, k.3))
}

#[test]
fn volume_commands_do_not_shadow_other_hotkeys() {
    assert_eq!(volume_key(100), None);
    assert_eq!(volume_key(210), Some(("wheel", -0.02)));
    assert_eq!(volume_key(211), Some(("wheel", 0.02)));
    assert_eq!(volume_key(212), Some(("mute", 0.)));
}

fn register_volume_keys(hwnd: HWND, enabled: bool) -> bool {
    unsafe {
        let clear = || {
            for (id, ..) in VOLUME_KEYS {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
        };
        clear();
        if enabled {
            for (id, key, ..) in VOLUME_KEYS {
                let flags = if key == VK_VOLUME_MUTE {
                    MOD_NOREPEAT
                } else {
                    HOT_KEY_MODIFIERS(0)
                };
                if RegisterHotKey(Some(hwnd), id, flags, key.0 as u32).is_err() {
                    clear();
                    return false;
                }
            }
        }
        true
    }
}

/// Если двум действиям назначено одно сочетание, Windows регистрирует
/// первое. Подсказка исчезает только у команды, получившей отказ.
pub fn key_hint<'a>(cfg: &'a Value, index: usize, unavailable: &[usize]) -> &'a str {
    if unavailable.contains(&index) {
        ""
    } else {
        cfg.str(KEYS[index])
    }
}

pub fn register(hwnd: HWND, cfg: &Value) -> (Vec<usize>, Vec<String>) {
    unsafe {
        for i in 0..KEYS.len() {
            let _ = UnregisterHotKey(Some(hwnd), 100 + i as i32);
        }
        let mut unavailable = vec![];
        let mut errors = vec![];
        if !register_volume_keys(hwnd, cfg.on("volumeKeys")) {
            errors.push("кнопки громкости".into());
        }
        for (i, key) in KEYS.iter().enumerate() {
            let text = cfg.str(key);
            if !text.is_empty()
                && !parse_key(text)
                    .is_some_and(|(m, k)| RegisterHotKey(Some(hwnd), 100 + i as i32, m, k).is_ok())
            {
                unavailable.push(i);
                errors.push(text.to_string())
            }
        }
        (unavailable, errors)
    }
}
#[derive(Default, Clone, Copy)]
pub struct Monitor {
    pub bounds: RECT,
    pub dpi: u32,
    pub refresh_hz: u32,
}
// Read the mode for the actual output, not the fastest adapter in the PC.
// In particular, remote displays can run at a different rate.
unsafe fn refresh_rate(monitor: HMONITOR) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool()
        && EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
        .as_bool()
        && mode.dmDisplayFrequency > 1
    {
        mode.dmDisplayFrequency
    } else {
        60
    }
}
pub fn monitors() -> Vec<Monitor> {
    unsafe {
        unsafe extern "system" fn add(m: HMONITOR, _: HDC, r: *mut RECT, p: LPARAM) -> BOOL {
            let mut dpi = 96;
            let mut y = 96;
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
            (*(p.0 as *mut Vec<Monitor>)).push(Monitor {
                bounds: *r,
                dpi,
                refresh_hz: refresh_rate(m),
            });
            true.into()
        }
        let mut out: Vec<Monitor> = vec![];
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut out as *mut _ as isize));
        out.sort_by_key(|m| (m.bounds.left, m.bounds.top));
        out
    }
}
pub struct Stage {
    pub refresh_hz: u32,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub screen: RECT,
    pub center: f32,
    pub bottom: bool,
}
impl Stage {
    pub fn new(cfg: &Value) -> Result<Self> {
        let monitors = monitors();
        let m = monitors
            .get((cfg.n("monitorIndex") as usize).min(monitors.len().saturating_sub(1)))
            .ok_or_else(Error::from_thread)?;
        let screen = m.bounds;
        let (sw, sh) = (
            (screen.right - screen.left) as f32,
            (screen.bottom - screen.top) as f32,
        );
        let max_w = cfg
            .n("panelWidth")
            .max(cfg.n("expandedWidth"))
            .max(cfg.n("restWidth"))
            .max(cfg.n("notchWidth"))
            .max(400.)
            * 1.12;
        let max_h = cfg.n("panelHeight").max(cfg.n("expandedHeight")).max(175.) * 1.12
            + cfg.n("topOffset")
            + 4.;
        let scale = (m.dpi as f32 / 96. * cfg.n("islandScale"))
            .min(sw / max_w)
            .min(sh / max_h)
            .max(0.1);
        let width = (max_w * scale).ceil().min(sw) as u32;
        let height = (max_h * scale).ceil().min(sh) as u32;
        let bottom = cfg.str("anchor") == "Bottom";
        let center = (sw / 2. + cfg.n("horizontalOffset") * scale).clamp(0., sw);
        let x = (center - width as f32 / 2.)
            .round()
            .clamp(0., sw - width as f32);
        Ok(Self {
            refresh_hz: m.refresh_hz,
            left: screen.left + x as i32,
            top: if bottom {
                screen.bottom - height as i32
            } else {
                screen.top
            },
            width,
            height,
            screen,
            scale,
            center: (center - x) / scale,
            bottom,
        })
    }
    pub fn rect(&self, w: f32, h: f32, offset: f32) -> Rect {
        let x = (self.center - w / 2.).clamp(0., (self.width as f32 / self.scale - w).max(0.));
        Rect(
            x,
            if self.bottom {
                self.height as f32 / self.scale - h - offset
            } else {
                offset
            },
            w,
            h,
        )
    }
    /// Зона наведения: запас вокруг фигуры и до самого края экрана.
    pub fn zone(&self, r: Rect) -> Rect {
        if r.2 <= 0. || r.3 <= 0. {
            return r;
        }
        let top = if self.bottom { r.1 - 6. } else { 0. };
        let bottom = if self.bottom {
            self.height as f32 / self.scale
        } else {
            r.1 + r.3 + 6.
        };
        Rect(r.0 - 6., top, r.2 + 12., bottom - top)
    }
    pub fn cursor(&self) -> (f32, f32) {
        unsafe {
            let mut p = POINT::default();
            if GetCursorPos(&mut p).is_err() {
                return (-1e4, -1e4);
            }
            (
                (p.x - self.left) as f32 / self.scale,
                (p.y - self.top) as f32 / self.scale,
            )
        }
    }
}
pub type Input = (HWND, u32, usize, isize);
thread_local! {static QUEUE:RefCell<VecDeque<Input>>=RefCell::default();}
pub fn input() -> Option<Input> {
    QUEUE.with(|q| q.borrow_mut().pop_front())
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MEASUREITEM if w.0 == 0 && l.0 != 0 => return tray::measure(l),
        WM_DRAWITEM if w.0 == 0 && l.0 != 0 => return tray::draw(l),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        // Выход из системы: вернуть баннеры уведомлений, пока процесс ещё жив.
        WM_ENDSESSION if w.0 != 0 => crate::end_session(),
        WM_SETTINGCHANGE => QUEUE.with(|q| q.borrow_mut().push_back((h, SETTINGS, 0, 0))),
        WM_MOUSEMOVE if w.0 & 1 != 0 && GetCapture() == h => {
            QUEUE.with(|q| q.borrow_mut().push_back((h, m, w.0, l.0)));
            return LRESULT(0);
        }
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_HOTKEY | WM_CLIPBOARDUPDATE | WM_DISPLAYCHANGE
        | WM_DPICHANGED | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSEWHEEL
        | WM_CLOSE | WAKE | TRAY | OPEN_PREFS => {
            QUEUE.with(|q| q.borrow_mut().push_back((h, m, w.0, l.0)));
            return LRESULT(0);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}
pub fn post(addr: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(addr as _)), WAKE, WPARAM(0), LPARAM(0));
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuPoint {
    Cursor,
    Icon,
    Screen(i32, i32),
}

/// В протоколе v4 Explorer присылает как отпускание кнопки, так и команду.
/// Используем только команду, иначе закрытое меню тут же откроется снова.
pub fn tray_point(w: usize, l: isize) -> Option<MenuPoint> {
    let event = l as u32 & 0xFFFF;
    match (l as u32 >> 16, event) {
        (0, WM_LBUTTONUP | WM_RBUTTONUP) => Some(MenuPoint::Cursor),
        (ICON_ID, NIN_KEYSELECT) => Some(MenuPoint::Icon),
        (ICON_ID, NIN_SELECT | WM_CONTEXTMENU) => {
            let x = w as i16 as i32;
            let y = (w >> 16) as i16 as i32;
            Some(if (x, y) == (-1, -1) {
                MenuPoint::Icon
            } else {
                MenuPoint::Screen(x, y)
            })
        }
        _ => None,
    }
}

#[test]
fn tray_handles_keyboard_and_monitors_left_of_primary_without_double_open() {
    let v4 = |event| ((ICON_ID << 16) | event) as isize;
    let pos = ((-123_i16 as u16 as usize) << 16) | (-940_i16 as u16 as usize);
    for event in [WM_LBUTTONUP, WM_RBUTTONUP] {
        assert_eq!(tray_point(1, event as isize), Some(MenuPoint::Cursor));
        assert_eq!(tray_point(pos, v4(event)), None);
    }
    for event in [NIN_SELECT, WM_CONTEXTMENU] {
        assert_eq!(
            tray_point(pos, v4(event)),
            Some(MenuPoint::Screen(-940, -123))
        );
    }
    assert_eq!(
        tray_point(usize::MAX, v4(WM_CONTEXTMENU)),
        Some(MenuPoint::Icon)
    );
    assert_eq!(tray_point(pos, v4(NIN_KEYSELECT)), Some(MenuPoint::Icon));
    assert_eq!(tray_point(pos, v4(WM_MOUSEMOVE)), None);
}

fn tray_icon(dpi: u32) -> Result<Owned<HICON>> {
    unsafe {
        // LR_SHARED может вернуть уже загруженный значок класса другого размера.
        // Приватный HICON освобождается при смене DPI и при закрытии окна.
        let handle = LoadImageW(
            Some(GetModuleHandleW(None)?.into()),
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            GetSystemMetricsForDpi(SM_CXSMICON, dpi),
            GetSystemMetricsForDpi(SM_CYSMICON, dpi),
            LR_DEFAULTCOLOR,
        )?;
        Ok(Owned::new(HICON(handle.0)))
    }
}

pub struct Window {
    pub hwnd: HWND,
    tray: NOTIFYICONDATAW,
    tray_icon: Option<(u32, Owned<HICON>)>,
    region: Option<[i32; 5]>,
    pub taskbar: u32,
}
impl Window {
    pub fn new() -> Result<Self> {
        Self::create(WINDOW_CLASS, true)
    }

    #[cfg(test)]
    pub fn motion_probe() -> Result<Self> {
        Self::create(w!("DynamicIsland.MotionProbe"), false)
    }

    fn create(class: PCWSTR, register_icon: bool) -> Result<Self> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let icon = LoadIconW(Some(inst.into()), PCWSTR(1 as *const u16))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst.into(),
                lpszClassName: class,
                hIcon: icon,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(Error::from_thread());
            }
            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class,
                w!("DynamicIsland"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            let mut tray = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: ICON_ID,
                uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP,
                uCallbackMessage: TRAY,
                hIcon: icon,
                Anonymous: NOTIFYICONDATAW_0 {
                    uVersion: NOTIFYICON_VERSION_4,
                },
                ..Default::default()
            };
            for (c, u) in tray.szTip.iter_mut().zip("DynamicIsland".encode_utf16()) {
                *c = u;
            }
            let mut win = Self {
                hwnd,
                tray,
                tray_icon: None,
                region: None,
                taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
            };
            win.shape(Rect::default(), 0., 1.)?;
            if register_icon {
                win.add_icon();
            }
            Ok(win)
        }
    }
    pub fn add_icon(&mut self) -> bool {
        unsafe {
            let dpi = GetDpiForSystem();
            if self.tray_icon.as_ref().is_none_or(|(last, _)| *last != dpi) {
                // При ошибке остаётся предыдущий значок либо общий значок класса.
                if let Ok(icon) = tray_icon(dpi) {
                    self.tray.hIcon = *icon;
                    self.tray_icon = Some((dpi, icon));
                }
            }
            let ready = Shell_NotifyIconW(NIM_ADD, &self.tray).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &self.tray).as_bool();
            if ready {
                // После перезапуска Проводника протокол нужно задать снова.
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &self.tray);
            }
            ready
        }
    }
    pub fn place(&mut self, s: &Stage, cfg: &Value) -> Result<()> {
        unsafe {
            self.shape(Rect::default(), 0., 1.)?;
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                s.left,
                s.top,
                s.width as i32,
                s.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            let _ = SetWindowDisplayAffinity(
                self.hwnd,
                if cfg.on("islandInCapture") {
                    WDA_NONE
                } else {
                    WDA_EXCLUDEFROMCAPTURE
                },
            );
            Ok(())
        }
    }
    pub fn shape(&mut self, r: Rect, radius: f32, scale: f32) -> Result<()> {
        unsafe {
            let px = |x: f32| (x * scale).round() as i32;
            let key = [
                px(r.0),
                px(r.1),
                px(r.0 + r.2),
                px(r.1 + r.3),
                px(2. * radius),
            ];
            if self.region == Some(key) {
                return Ok(());
            }
            let [l, t, x, y, d] = key;
            let region = if x <= l || y <= t {
                CreateRectRgn(0, 0, 0, 0)
            } else {
                CreateRoundRectRgn(l, t, x + 1, y + 1, d, d)
            };
            if region.is_invalid() {
                return Err(Error::from_thread());
            }
            if SetWindowRgn(self.hwnd, Some(region), false) == 0 {
                let error = Error::from_thread();
                let _ = DeleteObject(region.into());
                return Err(error);
            }
            self.region = Some(key);
            Ok(())
        }
    }
    /// Регион окна по многоугольнику: жидкая фигура острова.
    pub fn shape_poly(&mut self, points: &[(f32, f32)], scale: f32) -> Result<()> {
        unsafe {
            let pts: Vec<POINT> = points
                .iter()
                .map(|p| POINT {
                    x: (p.0 * scale).round() as i32,
                    y: (p.1 * scale).round() as i32,
                })
                .collect();
            let hash = pts.iter().fold(pts.len() as i32, |a, p| {
                a.wrapping_mul(31)
                    .wrapping_add(p.x)
                    .wrapping_mul(17)
                    .wrapping_add(p.y)
            });
            let key = [hash, pts.len() as i32, 7, 7, 7];
            if self.region == Some(key) {
                return Ok(());
            }
            let region = CreatePolygonRgn(&pts, ALTERNATE);
            if region.is_invalid() {
                return Err(Error::from_thread());
            }
            if SetWindowRgn(self.hwnd, Some(region), false) == 0 {
                let error = Error::from_thread();
                let _ = DeleteObject(region.into());
                return Err(error);
            }
            self.region = Some(key);
            Ok(())
        }
    }
    pub fn menu(
        &self,
        cfg: &Value,
        light: bool,
        hidden: bool,
        recording: bool,
        unavailable: &[usize],
        at: MenuPoint,
    ) -> Option<&'static str> {
        unsafe {
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor).ok()?;
            let point = match at {
                MenuPoint::Cursor => cursor,
                MenuPoint::Screen(x, y) => POINT { x, y },
                MenuPoint::Icon => Shell_NotifyIconGetRect(&NOTIFYICONIDENTIFIER {
                    cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                    hWnd: self.hwnd,
                    uID: ICON_ID,
                    ..Default::default()
                })
                .ok()
                .filter(|r| r.right > r.left && r.bottom > r.top)
                .map(|r| POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                })
                .unwrap_or(cursor),
            };
            tray::show(self.hwnd, cfg, light, hidden, recording, unavailable, point)
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.tray);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[derive(Default)]
pub struct Watch {
    last: Option<(HWND, RECT)>,
    settle: Option<std::time::Instant>,
    scanned: Option<std::time::Instant>,
    pub full: bool,
    pub covered: bool,
    pub notch: bool,
}
struct Scan {
    own: HWND,
    zone: RECT,
    found: Option<(HWND, RECT, String)>,
}

/// WS_VISIBLE is also set for windows that the desktop compositor keeps
/// hidden. The list and the overlap detector must agree about these windows.
pub(crate) unsafe fn app_window_pid(h: HWND) -> Option<u32> {
    let mut cloak = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut cloak as *mut u32).cast(), 4);
    if cloak != 0 {
        return None;
    }
    let mut class = [0; 128];
    let len = GetClassNameW(h, &mut class).max(0) as usize;
    let owner = match String::from_utf16_lossy(&class[..len]).as_str() {
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => return None,
        // A shared host owns the frame on Windows 10. Identify the app
        // itself so selecting one Store app doesn't hide the island in all.
        "ApplicationFrameWindow" => FindWindowExW(
            Some(h),
            None,
            w!("Windows.UI.Core.CoreWindow"),
            PCWSTR::null(),
        )
        .unwrap_or(h),
        _ => h,
    };
    let mut pid = 0;
    GetWindowThreadProcessId(owner, Some(&mut pid));
    (pid != 0).then_some(pid)
}

pub(crate) fn shell_process(name: &str) -> bool {
    matches!(
        name,
        "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "textinputhost.exe"
    )
}

unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> BOOL {
    let s = &mut *(data.0 as *mut Scan);
    let mut r = RECT::default();
    let z = s.zone;
    if h == s.own
        || !IsWindowVisible(h).as_bool()
        || IsIconic(h).as_bool()
        || GetWindowRect(h, &mut r).is_err()
        || r.left >= z.right
        || r.right <= z.left
        || r.top >= z.bottom
        || r.bottom <= z.top
        || GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize != 0
    {
        return true.into();
    }
    let Some(id) = app_window_pid(h) else {
        return true.into();
    };
    let mut name = String::new();
    if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) {
        let mut buf = [0; 1024];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .is_ok()
        {
            name = String::from_utf16_lossy(&buf[..len as usize])
                .rsplit('\\')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
        }
        let _ = CloseHandle(p);
    }
    if shell_process(&name) {
        return true.into();
    }
    s.found = Some((h, r, name));
    false.into()
}
/// Older settings may contain paths, quotes, mixed case or just a process stem.
pub(crate) fn app_key(input: &str) -> String {
    let mut file = input
        .trim()
        .trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if file.ends_with(".exe") {
        file.truncate(file.len() - 4);
    }
    file
}

fn collapse_for(c: &Value, process: &str) -> bool {
    match c.str("collapseMode") {
        "AllWindows" => true,
        "Never" => false,
        _ => {
            let key = app_key(process);
            !key.is_empty()
                && c["collapseApps"].as_array().is_some_and(|apps| {
                    apps.iter()
                        .filter_map(Value::as_str)
                        .any(|app| app_key(app) == key)
                })
        }
    }
}

#[test]
fn chosen_apps_match_complete_executable_names_and_legacy_paths() {
    let mut cfg = crate::config::defaults();
    cfg["collapseApps"] = serde_json::json!([
        " FireFox.EXE ",
        r#""C:\Apps\Ёжик.EXE""#,
        "C:/Apps/CODE.insiders.exe",
        "browser",
        ".exe"
    ]);
    for app in [
        "firefox.exe",
        "ЁЖИК.exe",
        "Code.Insiders.EXE",
        "Browser.exe",
    ] {
        assert!(collapse_for(&cfg, app));
    }
    for app in ["FirefoxBeta.exe", "Code.exe", "browser.exe.old", ""] {
        assert!(!collapse_for(&cfg, app));
    }
    cfg["collapseMode"] = serde_json::json!("Never");
    assert!(!collapse_for(&cfg, "firefox.exe"));
    cfg["collapseMode"] = serde_json::json!("AllWindows");
    assert!(collapse_for(&cfg, "other.exe"));
}

impl Watch {
    pub fn hides_island(&self, cfg: &Value) -> bool {
        self.full || self.notch && cfg.str("collapsedLook") == "Hidden"
    }

    pub fn needs_initial_scan(&self) -> bool {
        self.scanned.is_none()
    }

    pub fn poll(&mut self, own: HWND, s: &Stage, c: &Value) {
        unsafe {
            let fg = GetForegroundWindow();
            let mut rect = RECT::default();
            let _ = GetWindowRect(fg, &mut rect);
            if self.last != Some((fg, rect)) {
                self.last = Some((fg, rect));
                self.settle =
                    Some(std::time::Instant::now() + std::time::Duration::from_millis(450))
            } else if self.settle.is_some_and(|t| t <= std::time::Instant::now()) {
                self.settle = None
            } else if !self.full
                // Окна под островком меняются и без смены активного: раз в секунду смотрим снова.
                && self.scanned.is_some_and(|t| t.elapsed().as_millis() < 1000)
            {
                return;
            }
            self.scanned = Some(std::time::Instant::now());
            let offset = if c.str("islandStyle") == "Liquid" {
                0.
            } else {
                c.n("topOffset")
            };
            let Rect(x, y, w, h) = s.rect(c.n("restWidth"), c.n("restHeight"), offset);
            let zone = RECT {
                left: s.left + (x * s.scale) as i32,
                top: s.top + (y * s.scale) as i32,
                right: s.left + ((x + w) * s.scale) as i32,
                bottom: s.top + ((y + h) * s.scale) as i32,
            };
            let mut scan = Scan {
                own,
                zone,
                found: None,
            };
            let _ = EnumWindows(Some(visit), LPARAM(&mut scan as *mut _ as isize));
            self.covered = scan.found.is_some();
            self.notch = false;
            self.full = false;
            if let Some((hwnd, r, name)) = scan.found {
                let m = s.screen;
                let fills = r.left <= m.left
                    && r.top <= m.top
                    && r.right >= m.right
                    && r.bottom >= m.bottom
                    && !IsZoomed(hwnd).as_bool();
                let same = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
                    == MonitorFromWindow(own, MONITOR_DEFAULTTONEAREST);
                self.full = c.on("hideInFullscreen")
                    && (fills
                        || same
                            && matches!(
                                SHQueryUserNotificationState(),
                                Ok(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
                            ));
                self.notch = collapse_for(c, &name);
            }
        }
    }
}
#[test]
fn shortcuts() {
    for k in KEYS {
        let text = crate::config::defaults().str(k).to_string();
        assert!(text.is_empty() || parse_key(&text).is_some());
    }
    assert!(parse_key("Alt+A+B").is_none());
    assert!(parse_key("Ctrl+F25").is_none());
}
