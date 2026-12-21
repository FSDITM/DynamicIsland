//! The native menu owns keyboard navigation, accessibility and dismissal.
//! Only the visible rows use the same DirectWrite and Direct2D canvas as the island.
use super::*;
use crate::gpu::{Canvas, Rect as R};
use windows::Win32::{
    Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
};

const DIVIDER: usize = MENU.len() + 1;
const PANEL_WIDTH: i32 = 276;
const LABEL_X: f32 = 42.;
const EDGE: f32 = 16.;
const BODY: f32 = 13.;
const HINT: f32 = 11.5;
const GEAR: &str = "\u{e713}";

fn height(id: usize) -> i32 {
    match id {
        1 => 51,
        DIVIDER => 9,
        n if n == MENU.len() => 36,
        _ => 30,
    }
}

fn starts_group(op: &str) -> bool {
    matches!(op, "tab0" | "cap:shot" | "pass" | "quit")
}

fn toggle(cfg: &Value, op: &str) -> Option<bool> {
    match op {
        "startup" => Some(cfg.on("runOnStartup")),
        "pass" => Some(cfg.on("passThrough")),
        _ => None,
    }
}

// Display the same shortcut registered by parse_key, even when the file uses
// aliases, repeated modifiers, unusual casing or whitespace.
fn shortcut(combo: &str) -> String {
    let Some((mods, key)) = parse_key(combo) else {
        return String::new();
    };
    let mut keys = Vec::new();
    for (flag, name) in [
        (MOD_CONTROL, "Ctrl"),
        (MOD_ALT, "Alt"),
        (MOD_SHIFT, "Shift"),
        (MOD_WIN, "Win"),
    ] {
        if mods.contains(flag) {
            keys.push(name);
        }
    }
    let last = match key {
        9 => "Tab".into(),
        27 => "Esc".into(),
        32 => "Space".into(),
        33 => "PgUp".into(),
        34 => "PgDn".into(),
        35 => "End".into(),
        36 => "Home".into(),
        37 => "Left".into(),
        38 => "Up".into(),
        39 => "Right".into(),
        40 => "Down".into(),
        45 => "Ins".into(),
        46 => "Del".into(),
        112..=135 => format!("F{}", key - 111),
        _ => (key as u8 as char).to_string(),
    };
    keys.push(&last);
    keys.join("\u{2009}+\u{2009}")
}

// Resolve labels, actions and hints from one snapshot so the owner-drawn menu
// and the native fallback always expose the same commands.
#[derive(Clone, Copy)]
struct MenuState {
    hidden: bool,
    recording: bool,
    liquid: bool,
    bottom: bool,
}

impl MenuState {
    fn new(cfg: &Value, hidden: bool, recording: bool) -> Self {
        Self {
            hidden,
            recording,
            liquid: cfg.str("islandStyle") == "Liquid",
            bottom: cfg.str("anchor") == "Bottom",
        }
    }

    fn label(self, label: &'static str, op: &str) -> &'static str {
        match op {
            "hide" if self.hidden => "Показать остров",
            "hide" => "Скрыть остров",
            "cap:record" if self.recording => "Остановить запись",
            "style" if self.liquid => "Сменить на капсулу",
            "style" => "Сменить на чёлку",
            _ => label,
        }
    }

    fn hint(cfg: &Value, command: &'static str, unavailable: &[usize]) -> String {
        OPS.iter()
            .position(|&s| s == command)
            .map(|i| key_hint(cfg, i, unavailable))
            .map(shortcut)
            .unwrap_or_default()
    }
}

struct Row {
    label: &'static str,
    hint: String,
    hint_width: f32,
    label_width: f32,
    toggle: Option<bool>,
}

impl Row {
    fn new(
        c: &Canvas,
        cfg: &Value,
        label: &'static str,
        op: &'static str,
        state: MenuState,
        unavailable: &[usize],
    ) -> Self {
        let label = state.label(label, op);
        let hint = MenuState::hint(cfg, op, unavailable);
        let hint_width = if hint.is_empty() {
            0.
        } else {
            c.measure(&hint, HINT, false).ceil() + 2.
        };
        Self {
            label,
            hint,
            hint_width,
            label_width: c.measure(label, BODY, false).ceil(),
            toggle: toggle(cfg, op),
        }
    }

    fn tail(&self) -> f32 {
        EDGE + if self.toggle.is_some() { 40. } else { 0. }
    }

    fn width(&self) -> f32 {
        LABEL_X + self.label_width + 16. + self.hint_width + self.tail()
    }

    fn hint_space(&self, panel_width: f32) -> f32 {
        self.hint_width
            .min((panel_width - self.tail() - LABEL_X - self.label_width - 12.).max(0.))
    }
}

#[derive(Clone, Copy)]
struct Palette(bool);

impl Palette {
    fn tone(self, dark: u32, light: u32) -> u32 {
        0xff000000 | if self.0 { light } else { dark }
    }
    fn background(self) -> u32 {
        self.tone(0x202022, 0xf8f8fa)
    }
    fn text(self) -> u32 {
        self.tone(0xf6f5f2, 0x171820)
    }
    fn secondary(self) -> u32 {
        self.tone(0xb6b6b9, 0x575e6b)
    }
    fn active(self) -> u32 {
        self.tone(0x308cfb, 0x0876dd)
    }
    fn red(self) -> u32 {
        self.tone(0xff8984, 0xb32533)
    }
}

struct Popup {
    target: ID2D1DCRenderTarget,
    canvas: Canvas,
    dpi: i32,
    palette: Palette,
    rows: Vec<Row>,
    width: i32,
    state: MenuState,
    framed: bool,
}

// User32 calls back synchronously inside TrackPopupMenu. Store numeric menu IDs
// in the native structures and keep all Rust allocations on this thread.
thread_local! {
    static OPEN: RefCell<Option<Popup>> = const { RefCell::new(None) };
}

impl Popup {
    unsafe fn new(
        cfg: &Value,
        dpi: i32,
        palette: Palette,
        state: MenuState,
        unavailable: &[usize],
    ) -> Result<Self> {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: dpi as f32,
            dpiY: dpi as f32,
            ..Default::default()
        })?;
        let canvas = Canvas::new(target.cast()?, cfg.str("fontFamily"))?;
        let rows: Vec<_> = MENU
            .iter()
            .map(|&(label, op)| Row::new(&canvas, cfg, label, op, state, unavailable))
            .collect();
        let width = rows
            .iter()
            .map(|r| r.width().ceil() as i32)
            .max()
            .unwrap_or_default()
            .clamp(PANEL_WIDTH, 408);
        Ok(Self {
            target,
            canvas,
            dpi,
            palette,
            rows,
            width,
            state,
            framed: false,
        })
    }

    fn px(&self, n: i32) -> u32 {
        ((n * self.dpi + 48) / 96) as u32
    }

    unsafe fn frame(&mut self, dc: HDC) {
        // A print DC has no window. Only request DWM styling on this popup.
        let window = WindowFromDC(dc);
        if window.is_invalid() || GetWindowThreadProcessId(window, None) != GetCurrentThreadId() {
            return;
        }
        let mut class = [0u16; 32];
        let count = GetClassNameW(window, &mut class) as usize;
        if class.get(..count) != Some(w!("#32768").as_wide()) {
            return;
        }
        self.framed = true;
        let edge = rgb(self.palette.tone(0x383a41, 0xd4d8df));
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_BORDER_COLOR,
            (&edge as *const COLORREF).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&DWMWCP_ROUND as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            4,
        );
    }

    unsafe fn paint(&mut self, item: &DRAWITEMSTRUCT) -> Result<()> {
        if !self.framed {
            self.frame(item.hDC);
        }
        let rect = &item.rcItem;
        self.target.BindDC(item.hDC, rect)?;
        let scale = self.dpi as f32 / 96.;
        let w = (rect.right - rect.left) as f32 / scale;
        let h = (rect.bottom - rect.top) as f32 / scale;
        let id = item.itemData;
        let p = self.palette;
        let c = &mut self.canvas;
        self.target.BeginDraw();
        c.round(R(-1., -1., w + 2., h + 2.), 0., p.background(), 0.);
        if id == DIVIDER {
            let y = ((rect.bottom - rect.top) / 2) as f32 / scale;
            c.round(
                R(17., y, w - 34., 1. / scale),
                0.,
                p.tone(0x39393c, 0xdedfe5),
                0.,
            );
        } else {
            let op = MENU[id - 1].1;
            let row = &self.rows[id - 1];
            let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
            let h = if op == "quit" { h - 6. } else { h };
            let ink = if selected {
                0xffffffff
            } else if op == "quit" {
                p.red()
            } else {
                p.text()
            };
            let muted = if selected { 0xffe6f4ff } else { p.secondary() };
            if selected {
                let fill = if op == "quit" {
                    p.tone(0xb72e42, 0xbc2942)
                } else {
                    p.tone(0x116cdd, 0x0668d3)
                };
                let (top, bottom, radius) = if op == "settings" {
                    (5., 1., 10.)
                } else {
                    (0.5, 0.5, 7.)
                };
                c.round(R(5., top, w - 10., h - top - bottom), radius, fill, 0.);
            }
            if op == "settings" {
                let y = h / 2. + 2.;
                c.mark(14., y - 15., 30.);
                c.text(
                    R(53., y - 13., w - 163., 26.),
                    "DynamicIsland",
                    14.,
                    1,
                    0,
                    ink,
                );
                c.text(R(w - 110., y - 12., 72., 24.), row.label, 12., 0, 2, muted);
                c.text(R(w - 33., y - 12., 18., 24.), GEAR, 15., 2, 1, ink);
            } else {
                let cy = h / 2.;
                let icon = if selected || matches!(op, "tab0" | "quit") {
                    ink
                } else if op == "cap:record" && self.state.recording {
                    p.red()
                } else {
                    p.tone(0xc9c9ce, 0x525663)
                };
                symbol(c, op, cy, icon, self.state);
                let mut right = w - row.tail();
                if let Some(checked) = row.toggle {
                    let x = w - EDGE - 29.;
                    let track = match (checked, selected) {
                        (true, true) => 0xff80c8ff,
                        (true, false) => p.active(),
                        (false, true) => 0xff2356a4,
                        (false, false) => p.tone(0x50535b, 0xaeaeb8),
                    };
                    c.round(R(x, cy - 8.5, 29., 17.), 8.5, track, 0.);
                    if selected {
                        c.round(R(x, cy - 8.5, 29., 17.), 8.5, 0x55ffffff, 0.75);
                    }
                    let knob = if checked { x + 13.75 } else { x + 1.75 };
                    c.round(R(knob, cy - 6., 13.5, 13.5), 6.75, 0x36000000, 0.);
                    c.round(R(knob, cy - 6.75, 13.5, 13.5), 6.75, 0xffffffff, 0.);
                }
                if !row.hint.is_empty() {
                    let width = row.hint_space(w);
                    c.text(R(right - width, 0., width, h), &row.hint, HINT, 0, 2, muted);
                    right -= width + 10.;
                }
                c.text(
                    R(LABEL_X, 0., right - LABEL_X, h),
                    row.label,
                    BODY,
                    0,
                    0,
                    ink,
                );
            }
        }
        self.target.EndDraw(None, None)
    }
}

// Use the home, clipboard and notes symbols from the island itself. Small
// custom paths remove OS font dependencies for the actions with no close match.
fn symbol(c: &mut Canvas, op: &str, y: f32, ink: u32, state: MenuState) {
    let x = 23.5;
    let round = |l, t, w, h, r, b| c.round(R(x + l, y + t, w, h), r, ink, b);
    let dot = |cx, cy, r| round(cx - r, cy - r, r * 2., r * 2., r, 0.);
    let line = |pts: &[(f32, f32)]| {
        for pair in pts.windows(2) {
            let (a, b) = pair[0];
            let (d, e) = pair[1];
            c.polyline(&[(x + a, y + b), (x + d, y + e)], 1.2, ink);
        }
        for &(a, b) in pts {
            dot(a, b, 0.6);
        }
    };
    match op {
        "command" => {
            round(-7., -5.8, 14., 11.6, 2.4, 1.2);
            line(&[(-4., -2.2), (-1.5, 0.), (-4., 2.2)]);
            line(&[(0.5, 2.2), (3.8, 2.2)]);
        }
        "hide" => {
            line(&[
                (-7.3, 0.),
                (-5.3, -2.5),
                (-3., -4.),
                (0., -4.6),
                (3., -4.),
                (5.3, -2.5),
                (7.3, 0.),
            ]);
            line(&[
                (-7.3, 0.),
                (-5.3, 2.5),
                (-3., 4.),
                (0., 4.6),
                (3., 4.),
                (5.3, 2.5),
                (7.3, 0.),
            ]);
            dot(0., 0., 2.2);
            if !state.hidden {
                line(&[(-5.8, -6.), (5.8, 6.)]);
            }
        }
        "cap:shot" => {
            for dx in [-1., 1.] {
                for dy in [-1., 1.] {
                    line(&[
                        (3.3 * dx, 6. * dy),
                        (5.4 * dx, 6. * dy),
                        (6.6 * dx, 4.8 * dy),
                        (6.6 * dx, 2.5 * dy),
                    ]);
                }
            }
            round(-2.8, -2.8, 5.6, 5.6, 2.8, 1.2);
        }
        "cap:record" => {
            round(-6.5, -6.5, 13., 13., 6.5, 1.2);
            if state.recording {
                round(-3.1, -3.1, 6.2, 6.2, 1.25, 0.);
            } else {
                dot(0., 0., 3.2);
            }
        }
        "pass" => {
            line(&[
                (-6., -6.4),
                (-4.3, 4.),
                (-1.8, 1.5),
                (1.6, 5.8),
                (3.5, 4.2),
                (0.2, 0.1),
                (3.2, -1.),
                (-6., -6.4),
            ]);
            for i in [-5., -1.6, 1.8, 5.2] {
                dot(6.6, i, 0.8);
            }
        }
        "style" if state.liquid => {
            round(-7., -3.8, 14., 7.6, 3.8, 1.25);
            dot(3.2, 0., 1.15);
        }
        "style" => {
            let k = if state.bottom { -1. } else { 1. };
            line(&[(-7.6, -4. * k), (7.6, -4. * k)]);
            line(&[
                (-5.7, -4. * k),
                (-5.7, 1.9 * k),
                (-5.1, 3.2 * k),
                (-3.7, 3.8 * k),
                (3.7, 3.8 * k),
                (5.1, 3.2 * k),
                (5.7, 1.9 * k),
                (5.7, -4. * k),
            ]);
            dot(2.4, -0.1, 1.05);
        }
        "startup" => {
            // Clock with an open arrow conveys automatic startup.
            let arc: [(f32, f32); 25] = std::array::from_fn(|i| {
                let t = (-145. + i as f32 * 12.5).to_radians();
                (6.25 * t.cos(), 6.25 * t.sin())
            });
            line(&arc);
            line(&[(-5.1, -6.6), (-5.1, -3.6), (-2.1, -3.6)]);
            line(&[(0., -3.4), (0., 0.), (2.3, 1.4)]);
        }
        _ => {
            let glyph = match op {
                "tab0" => "\u{e80f}",
                "tab1" => "\u{e77f}",
                "tab4" => "\u{e70b}",
                "apps" => "\u{e71d}",
                "quit" => "\u{e7e8}",
                _ => GEAR,
            };
            c.text(R(x - 11., y - 11., 22., 22.), glyph, 15., 2, 1, ink);
        }
    }
}

fn rgb(n: u32) -> COLORREF {
    COLORREF(n.swap_bytes() >> 8)
}

pub(super) unsafe fn show(
    hwnd: HWND,
    cfg: &Value,
    light: bool,
    hidden: bool,
    recording: bool,
    unavailable: &[usize],
    pt: POINT,
) -> Option<&'static str> {
    let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let (mut dpi, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
    let palette = Palette(light);
    let state = MenuState::new(cfg, hidden, recording);
    let popup = Popup::new(cfg, dpi.max(96) as i32, palette, state, unavailable).ok();
    let menu = CreatePopupMenu().ok()?;
    let brush = CreateSolidBrush(rgb(palette.background()));
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND | MIM_STYLE,
        dwStyle: MNS_NOCHECK,
        hbrBack: brush,
        ..Default::default()
    };
    if popup.is_some() {
        let _ = SetMenuInfo(menu, &info);
    }
    for (index, &(label, op)) in MENU.iter().enumerate() {
        let insert = |id: usize, title: &str, kind: MENU_ITEM_TYPE, state: MENU_ITEM_STATE| {
            let mut label: Vec<u16> = title.encode_utf16().chain([0]).collect();
            let item = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID
                    | MIIM_FTYPE
                    | MIIM_DATA
                    | MIIM_STATE
                    | if id == DIVIDER {
                        MENU_ITEM_MASK(0)
                    } else {
                        MIIM_STRING
                    },
                fType: kind
                    | if popup.is_some() {
                        MFT_OWNERDRAW
                    } else {
                        MFT_STRING
                    },
                fState: state,
                wID: id as u32,
                dwItemData: id,
                dwTypeData: PWSTR(label.as_mut_ptr()),
                ..Default::default()
            };
            InsertMenuItemW(menu, u32::MAX, true, &item)
        };
        let flags = if toggle(cfg, op) == Some(true) {
            MFS_CHECKED
        } else {
            MFS_ENABLED
        };
        let result = if starts_group(op) {
            insert(DIVIDER, "", MFT_SEPARATOR, MFS_DISABLED)
        } else {
            Ok(())
        };
        if result
            .and_then(|_| insert(index + 1, state.label(label, op), MFT_STRING, flags))
            .is_err()
        {
            let _ = DestroyMenu(menu);
            let _ = DeleteObject(brush.into());
            return None;
        }
    }
    let previous = OPEN.replace(popup);
    let _ = SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        None,
        hwnd,
        None,
    )
    .0;
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
    OPEN.set(previous);
    let _ = DeleteObject(brush.into());
    MENU.get(id.checked_sub(1)? as usize).map(|p| p.1)
}

pub(super) unsafe fn measure(l: LPARAM) -> LRESULT {
    let item = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
    if item.CtlType != ODT_MENU || !(1..=DIVIDER).contains(&item.itemData) {
        return LRESULT(0);
    }
    OPEN.with(|slot| {
        if let Ok(state) = slot.try_borrow() {
            if let Some(popup) = state.as_ref() {
                item.itemWidth = popup.px(popup.width);
                item.itemHeight = popup.px(height(item.itemData));
                return LRESULT(1);
            }
        }
        LRESULT(0)
    })
}

pub(super) unsafe fn draw(l: LPARAM) -> LRESULT {
    let item = &*(l.0 as *const DRAWITEMSTRUCT);
    if item.CtlType != ODT_MENU || !(1..=DIVIDER).contains(&item.itemData) {
        return LRESULT(0);
    }
    OPEN.with(|slot| {
        if let Ok(mut state) = slot.try_borrow_mut() {
            if let Some(popup) = state.as_mut() {
                if popup.paint(item).is_err() && item.itemData != DIVIDER {
                    // Preserve readable commands when a device context cannot be bound.
                    let saved = SaveDC(item.hDC);
                    SetBkMode(item.hDC, TRANSPARENT);
                    SetTextColor(item.hDC, rgb(popup.palette.text()));
                    let mut r = item.rcItem;
                    let mut label: Vec<_> =
                        popup.rows[item.itemData - 1].label.encode_utf16().collect();
                    DrawTextW(
                        item.hDC,
                        &mut label,
                        &mut r,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
                    );
                    let _ = RestoreDC(item.hDC, saved);
                }
                return LRESULT(1);
            }
        }
        LRESULT(0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn labels_name_the_destination_and_shortcuts_match_registered_keys() {
        let mut cfg = config::defaults();
        let visible = MenuState::new(&cfg, false, false);
        assert_eq!(visible.label("", "style"), "Сменить на чёлку");
        assert_eq!(visible.label("", "hide"), "Скрыть остров");
        cfg["islandStyle"] = "Liquid".into();
        let hidden = MenuState::new(&cfg, true, false);
        assert_eq!(hidden.label("", "style"), "Сменить на капсулу");
        assert_eq!(hidden.label("", "hide"), "Показать остров");
        assert!(shortcut("Ctrl+Alt").is_empty());
        assert_eq!(
            shortcut("Control+CTRL+Alt+d").replace('\u{2009}', ""),
            "Ctrl+Alt+D"
        );
        assert_eq!(
            shortcut("WIN+shift+CONTROL+Alt+PageDown").replace('\u{2009}', ""),
            "Ctrl+Alt+Shift+Win+PgDn"
        );
    }

    #[test]
    fn both_edges_support_the_same_style_action() {
        let mut cfg = config::defaults();
        cfg["hotkeyStyle"] = "Ctrl+Alt+L".into();
        for style in ["Classic", "Liquid"] {
            cfg["islandStyle"] = style.into();
            cfg["anchor"] = "Bottom".into();
            let bottom = MenuState::new(&cfg, false, false);
            assert_eq!(MenuState::hint(&cfg, "style", &[]), shortcut("Ctrl+Alt+L"));
            cfg["anchor"] = "Top".into();
            let top = MenuState::new(&cfg, false, false);
            assert_eq!(top.label("", "style"), bottom.label("", "style"));
            assert_eq!(MenuState::hint(&cfg, "style", &[]), shortcut("Ctrl+Alt+L"));
        }
    }

    #[test]
    fn recording_changes_action_name_and_unregistered_shortcuts_are_hidden() {
        let mut cfg = config::defaults();
        cfg["hotkeyCommandBar"] = "Alt+Space".into();
        cfg["hotkeyRecord"] = "Control+ALT+r".into();
        let busy = vec![1];
        for recording in [false, true] {
            let menu = MenuState::new(&cfg, false, recording);
            let expected = if recording {
                "Остановить запись"
            } else {
                "Запись экрана"
            };
            assert_eq!(menu.label("Запись экрана", "cap:record"), expected);
            assert!(MenuState::hint(&cfg, "command", &busy).is_empty());
            assert_eq!(
                MenuState::hint(&cfg, "cap:record", &busy),
                shortcut("Ctrl+Alt+R")
            );
            assert!(MenuState::hint(&cfg, "cap:record", &[6]).is_empty());
        }
        cfg["hotkeyRecord"] = "Alt+Space".into();
        assert_eq!(
            MenuState::hint(&cfg, "command", &[6]),
            shortcut("Alt+Space")
        );
        assert!(MenuState::hint(&cfg, "cap:record", &[6]).is_empty());
    }

    /// Exercise the exact WM_DRAWITEM path against an offscreen memory DC.
    /// No tray interaction, screenshot of the desktop or GUI window involved.
    #[test]
    fn measured_rows_render_at_native_and_fractional_dpi() {
        use windows::Win32::System::Com::*;
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            for (dpi, variant) in [
                (96, ""),
                (120, ""),
                (144, ""),
                (192, ""),
                (120, "liquid-"),
                (120, "recording-"),
            ] {
                let mut cfg = config::defaults();
                let long = dpi >= 144;
                let recording = variant == "recording-";
                let selected = variant.is_empty();
                if long || variant == "liquid-" {
                    cfg["islandStyle"] = "Liquid".into();
                }
                if long {
                    cfg["hotkeyStyle"] = "Control+Alt+Shift+Win+PageDown".into();
                    cfg["hotkeyPassThrough"] = "Ctrl+Alt+Shift+Win+Space".into();
                }
                let mut unavailable = vec![];
                if recording {
                    cfg["anchor"] = "Bottom".into();
                    unavailable.push(1);
                }
                cfg["passThrough"] = selected.into();
                let state = MenuState::new(&cfg, long, recording);
                let mut popup = Popup::new(
                    &cfg,
                    dpi,
                    Palette(dpi == 96 || dpi == 144),
                    state,
                    &unavailable,
                )
                .unwrap();
                assert_eq!(popup.width > PANEL_WIDTH, long);
                let mut ids = Vec::new();
                for (i, &(_, op)) in MENU.iter().enumerate() {
                    if starts_group(op) {
                        ids.push(DIVIDER);
                    }
                    ids.push(i + 1);
                    let actual_width = popup.px(popup.width) as f32 * 96. / dpi as f32;
                    assert_eq!(
                        popup.rows[i].hint_space(actual_width),
                        popup.rows[i].hint_width,
                        "{op}: {dpi}"
                    );
                    assert!(popup.rows[i].width() <= popup.width as f32, "{op}: {dpi}");
                }
                let width = popup.px(popup.width);
                let total: u32 = ids.iter().map(|&id| popup.px(height(id))).sum();
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width as i32,
                        biHeight: -(total as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let dc = CreateCompatibleDC(None);
                let mut ptr = std::ptr::null_mut();
                let bmp =
                    CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut ptr, None, 0).unwrap();
                let old = SelectObject(dc, bmp.into());
                let mut y = 0;
                for id in ids {
                    let bottom = y + popup.px(height(id)) as i32;
                    let mut draw = DRAWITEMSTRUCT {
                        CtlType: ODT_MENU,
                        itemData: id,
                        hDC: dc,
                        rcItem: RECT {
                            left: 0,
                            top: y,
                            right: width as i32,
                            bottom,
                        },
                        ..Default::default()
                    };
                    if selected && id != DIVIDER && MENU[id - 1].1 == "style" {
                        draw.itemState = ODS_SELECTED;
                    }
                    popup.paint(&draw).unwrap();
                    y = bottom;
                }
                let _ = GdiFlush();
                let bytes =
                    std::slice::from_raw_parts(ptr.cast::<u8>(), (width * total * 4) as usize);
                if selected {
                    assert!(bytes.chunks_exact(4).any(|p| p[0] > 190 && p[2] < 80));
                } else {
                    assert!(bytes
                        .chunks_exact(4)
                        .any(|p| p[..3].iter().all(|&v| v > 200)));
                }
                if std::env::var_os("DI_TRAY_TEST_IMAGES").is_some() {
                    let mut rgba = bytes.to_vec();
                    for px in rgba.chunks_exact_mut(4) {
                        px.swap(0, 2);
                        px[3] = 255;
                    }
                    image::save_buffer(
                        format!("target/tray-{variant}{dpi}.png"),
                        &rgba,
                        width,
                        total,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
                SelectObject(dc, old);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
            }
            CoUninitialize();
        }
    }
}
