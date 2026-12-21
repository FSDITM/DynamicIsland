//! У каждого вспомогательного окна свой поток и собственный цикл сообщений.
//! Внутри оконной процедуры нет ссылок на изменяемое состояние приложения.
//! Обработку действий откладываем до возврата из вызовов Windows.
use crate::{
    command::{self, Action, Row},
    rich, units, Document, Event, Tools,
};
use std::{
    cell::RefCell,
    mem::size_of,
    sync::{atomic::Ordering, mpsc, Once},
    time::Duration,
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, DataExchange::*, LibraryLoader::*, Memory::*},
        UI::{
            Controls::{
                RichEdit::EM_PASTESPECIAL, SetWindowTheme, EM_SETCUEBANNER, EM_SETLIMITTEXT,
                EM_SETSEL, WM_MOUSELEAVE,
            },
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

pub(super) enum Mode {
    Command {
        prefill: String,
        clips: Vec<(u64, String)>,
        search: String,
    },
    Note(Document),
}
impl Mode {
    pub fn key(&self) -> Option<String> {
        match self {
            Self::Note(d) => Some(d.id.clone()),
            _ => None,
        }
    }
}

const CHANGED: u32 = WM_APP + 1;
const FINISH: u32 = WM_APP + 2;
const SELECT: u32 = WM_APP + 3;
const THEME: u32 = WM_APP + 4;
const INPUT_ID: usize = 11;
const QUERY: usize = 1;
const REFRESH: usize = 2;
const SAVE: usize = 3;
const HEIGHT: i32 = 62;
const ROW: i32 = 54;
const FOLDERS: [&str; 3] = ["Заметки", "Задачи", "Идеи"];

const fn rgb(value: u32) -> COLORREF {
    COLORREF(value.swap_bytes() >> 8)
}
#[derive(Clone, Copy, Default)]
struct Theme(bool);
impl Theme {
    fn tone(self, dark: u32, light: u32) -> COLORREF {
        rgb(if self.0 { light } else { dark })
    }
    fn bg(self) -> COLORREF {
        self.tone(0x1b1b1d, 0xf6f6f8)
    }
    fn fg(self) -> COLORREF {
        self.tone(0xf6f5f2, 0x19191e)
    }
    fn muted(self) -> COLORREF {
        self.tone(0xb8b8c0, 0x565762)
    }
    fn line(self) -> COLORREF {
        self.tone(0x39393f, 0xdbdbe1)
    }
    fn accent(self) -> COLORREF {
        self.tone(0x8bc4ff, 0x075eb9)
    }
    fn alert(self) -> COLORREF {
        self.tone(0xff938d, 0xa91e32)
    }
    fn surface(self) -> COLORREF {
        self.tone(0x2d2d31, 0xe6e6ec)
    }
    fn selected(self) -> COLORREF {
        self.tone(0x233d5b, 0xdbeaff)
    }
    fn field(self) -> COLORREF {
        self.tone(0x222225, 0xffffff)
    }
}

// Existing RTF has an explicit cream foreground and an amber marker. Changing
// the document's character formats to match the chrome would mutate the text
// runs, undo state and data ultimately serialized by rich::save.
const PAPER: COLORREF = rgb(0x1e1f23);
const TOOL_HINT: [&str; 8] = [
    "Полужирный · Ctrl+B",
    "Курсив · Ctrl+I",
    "Зачёркнутый текст",
    "Выделить маркером",
    "Маркированный список",
    "Нумерованный список",
    "Отметка задачи",
    "Удалить заметку",
];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum SaveState {
    #[default]
    Blank,
    Pending,
    Saved,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hover {
    Folder(usize),
    Tool(usize),
    Result(usize),
    Escape,
}
fn hit(note: bool, w: i32, count: usize, (x, y): (i32, i32)) -> Option<Hover> {
    if x < 0 || x >= w || y < 0 {
        return None;
    }
    if note {
        if !(12..50).contains(&y) {
            return None;
        }
        let left = w - 8 - 8 * 33;
        if (8..left).contains(&x) {
            let i = ((x - 8) / ((left - 8) / 3).max(1)) as usize;
            return (i < FOLDERS.len()).then_some(Hover::Folder(i));
        }
        if (left..w - 8).contains(&x) {
            return Some(Hover::Tool(((x - left) / 33) as usize));
        }
    } else if y >= HEIGHT {
        let i = ((y - HEIGHT) / ROW) as usize;
        if i < count && (8..w - 8).contains(&x) {
            return Some(Hover::Result(i));
        }
    } else if (w - 61..w - 12).contains(&x) && (14..HEIGHT - 14).contains(&y) {
        return Some(Hover::Escape);
    }
    None
}

fn command_icon(action: &Action) -> &'static str {
    match action {
        Action::Timer(_) => "\u{e823}",
        Action::Reminder(_) => "\u{ea8f}",
        Action::Copy(_) | Action::Convert(..) => "\u{e8ef}",
        Action::Shell(..) => "\u{e756}",
        Action::Url(_) => "\u{e774}",
        Action::Launch(_) => "\u{e8a9}",
        Action::City(_) => "\u{e753}",
        Action::Paste(_) => "\u{e77f}",
        Action::Hint => "\u{e946}",
        Action::Main(id) => match id.as_str() {
            "wifi" => "\u{e701}",
            "bt" => "\u{e702}",
            "theme" | "cap:color" => "\u{e790}",
            "lock" => "\u{e72e}",
            "sleep" | "shutdown" => "\u{e7e8}",
            "restart" => "\u{e777}",
            "tab1" => "\u{e77f}",
            "tab2" => "\u{e8b7}",
            "tab4" | "newnote" => "\u{e70b}",
            "tab6" => "\u{e753}",
            "cap:shot" => "\u{e722}",
            "cap:ocr" => "\u{e8d2}",
            "cap:qr" => "\u{e71e}",
            "cap:record" => "\u{e714}",
            _ => "\u{e713}",
        },
    }
}

// Read only the current selection. Never reformat the text to style the toolbar.
unsafe fn note_styles(edit: HWND) -> [bool; 6] {
    use windows::Win32::UI::Controls::RichEdit::*;
    let mut chars = CHARFORMAT2W::default();
    chars.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
    SendMessageW(
        edit,
        EM_GETCHARFORMAT,
        Some(WPARAM(SCF_SELECTION as usize)),
        Some(LPARAM(std::ptr::from_mut(&mut chars) as isize)),
    );
    let mut para = PARAFORMAT::default();
    para.cbSize = size_of::<PARAFORMAT>() as u32;
    SendMessageW(
        edit,
        EM_GETPARAFORMAT,
        Some(WPARAM(0)),
        Some(LPARAM(std::ptr::from_mut(&mut para) as isize)),
    );
    let active =
        |mask: CFM_MASK| chars.Base.dwMask.0 & mask.0 != 0 && chars.Base.dwEffects.0 & mask.0 != 0;
    let numbering = para.dwMask.0 & PFM_NUMBERING.0 != 0;
    [
        active(CFM_BOLD),
        active(CFM_ITALIC),
        active(CFM_STRIKEOUT),
        chars.Base.dwMask.0 & CFM_BACKCOLOR.0 != 0 && !active(CFM_BACKCOLOR),
        numbering && para.wNumbering == PFN_BULLET,
        numbering && para.wNumbering == PFN_ARABIC,
    ]
}

fn ours(raw: isize) -> bool {
    let h = HWND(raw as _);
    let mut pid = 0;
    let mut class = [0u16; 64];
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        let n = GetClassNameW(h, &mut class).max(0) as usize;
        pid == std::process::id()
            && class[..n]
                .iter()
                .copied()
                .eq("DynamicIsland.Tools".encode_utf16())
    }
}
pub(super) fn focus(raw: isize) {
    if !ours(raw) {
        return;
    }
    unsafe {
        let h = HWND(raw as _);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
}
pub(super) fn refresh_theme(raw: isize) {
    if ours(raw) {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as _)), THEME, WPARAM(0), LPARAM(0));
        }
    }
}
pub(super) fn close(raw: isize) {
    if !ours(raw) {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(raw as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

#[derive(Default)]
struct View {
    scale: f32,
    width: i32,
    height: i32,
    theme: Theme,
    hover: Option<Hover>,
    save: SaveState,
    rows: Vec<Row>,
    selected: usize,
    confirm: Option<(usize, bool)>,
    note: bool,
    folder: String,
    fonts: [HFONT; 5],
    styles: [bool; 6],
}
thread_local! {static VIEW:RefCell<View>=RefCell::new(View::default());}

fn px(x: i32, scale: f32) -> i32 {
    (x as f32 * scale).round() as i32
}
impl View {
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        let p = |v| px(v, self.scale);
        RECT {
            left: p(x),
            top: p(y),
            right: p(x + w),
            bottom: p(y + h),
        }
    }
    unsafe fn paint(&self, dc: HDC, area: &RECT) {
        let state = SaveDC(dc);
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SelectObject(dc, GetStockObject(NULL_PEN));
        SelectObject(dc, GetStockObject(DC_BRUSH));
        let fill = |r: &RECT, bg: COLORREF| {
            SetDCBrushColor(dc, bg);
            FillRect(dc, r, brush);
        };
        let round = |r: RECT, radius: i32, color| {
            SetDCBrushColor(dc, color);
            let d = px(2 * radius, self.scale);
            let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, d, d);
        };
        let t = self.theme;
        fill(area, t.bg());
        SetBkMode(dc, TRANSPARENT);
        let label = |s: &str, mut r: RECT, font: usize, color: COLORREF, center: bool| {
            let prev = SelectObject(dc, self.fonts[font].into());
            SetTextColor(dc, color);
            let mut buf = s
                .chars()
                .take(500)
                .collect::<String>()
                .encode_utf16()
                .collect::<Vec<_>>();
            let align = if center { DT_CENTER } else { DT_LEFT };
            DrawTextW(
                dc,
                &mut buf,
                &mut r,
                align | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | DT_VCENTER,
            );
            SelectObject(dc, prev);
        };
        let w = self.width;
        let mut line = self.rect(0, HEIGHT - 1, w, 1);
        line.top = line.bottom - 1;
        if self.note {
            let space = (w - 8 * 33 - 16) / 3;
            round(self.rect(10, 14, space * 3 - 5, 34), 10, t.surface());
            for (i, &folder) in FOLDERS.iter().enumerate() {
                let x = 8 + i as i32 * space;
                let active = folder == self.folder;
                let hover = self.hover == Some(Hover::Folder(i));
                let b = self.rect(x + 4, 17, space - 8, 28);
                if active || hover {
                    round(
                        b,
                        8,
                        if active {
                            t.tone(0x515156, 0xffffff)
                        } else {
                            t.tone(0x404044, 0xf4f4f7)
                        },
                    );
                }
                label(
                    folder,
                    b,
                    2,
                    if active || hover { t.fg() } else { t.muted() },
                    true,
                );
            }
            let tools = [
                ("\u{e8dd}", 4),
                ("\u{e8db}", 4),
                ("S", 1),
                ("A", 1),
                ("\u{e8fd}", 4),
                ("1.", 1),
                ("\u{e73a}", 4),
                ("\u{e74d}", 4),
            ];
            for (i, &(glyph, font)) in tools.iter().enumerate() {
                let x = w - 8 - (8 - i as i32) * 33;
                let b = self.rect(x + 2, 16, 29, 30);
                let active = self.styles.get(i).copied().unwrap_or(false);
                let hover = self.hover == Some(Hover::Tool(i));
                if active || hover {
                    round(
                        b,
                        8,
                        if i == 7 {
                            t.tone(0x48282c, 0xffe6e9)
                        } else if active {
                            t.selected()
                        } else {
                            t.surface()
                        },
                    );
                }
                let ink = if i == 7 {
                    t.alert()
                } else if active {
                    t.accent()
                } else {
                    t.fg()
                };
                label(glyph, b, font, ink, true);
                if i == 2 {
                    fill(&self.rect(x + 10, 31, 13, 1), ink);
                }
                if i == 3 {
                    round(self.rect(x + 10, 40, 13, 3), 1, t.tone(0xffce62, 0xda930a));
                }
                if i == 7 {
                    fill(&self.rect(x - 1, 21, 1, 20), t.line());
                }
            }
            round(
                self.rect(10, HEIGHT, w - 20, self.height - HEIGHT - 36),
                12,
                PAPER,
            );
            let footer_y = self.height - 36;
            let (hint, ink) = match self.hover {
                Some(Hover::Tool(i)) => (TOOL_HINT[i], if i == 7 { t.alert() } else { t.fg() }),
                Some(Hover::Folder(_)) => ("Переместить в раздел", t.fg()),
                _ => match self.save {
                    SaveState::Pending => ("Сохранение…", t.muted()),
                    SaveState::Saved => ("Сохранено", t.muted()),
                    SaveState::Failed => ("Ошибка сохранения", t.alert()),
                    SaveState::Blank => ("Автосохранение", t.muted()),
                },
            };
            label(hint, self.rect(19, footer_y, w - 162, 36), 2, ink, false);
            label(
                "Ctrl+S   Сохранить",
                self.rect(w - 144, footer_y, 132, 36),
                2,
                t.muted(),
                true,
            );
        } else {
            // The input itself is a native single-line edit. Let its field
            // and the surrounding rounded surface share one fill colour.
            round(self.rect(8, 8, w - 16, HEIGHT - 16), 11, t.field());
            label("\u{e721}", self.rect(13, 0, 34, HEIGHT), 3, t.muted(), true);
            let esc = self.rect(w - 55, 19, 37, 24);
            round(
                esc,
                6,
                if self.hover == Some(Hover::Escape) {
                    t.selected()
                } else {
                    t.surface()
                },
            );
            label("Esc", esc, 2, t.muted(), true);
            if !self.rows.is_empty() {
                line.left = px(18, self.scale);
                line.right = px(w - 18, self.scale);
                fill(&line, t.line());
            }
            for (i, row) in self.rows.iter().enumerate() {
                let y = HEIGHT + i as i32 * ROW;
                let current = self.selected == i;
                let hover = self.hover == Some(Hover::Result(i));
                let confirm = self.confirm.filter(|(idx, _)| *idx == i);
                let needs_enter =
                    current && !matches!(row.action, Action::Hint | Action::Convert(..));
                if current || hover {
                    let shade = if confirm.is_some() {
                        t.tone(0x41292c, 0xffe6e8)
                    } else if current {
                        t.selected()
                    } else {
                        t.surface()
                    };
                    round(self.rect(8, y + 3, w - 16, ROW - 5), 11, shade);
                }
                let tone = if confirm.is_some() {
                    t.alert()
                } else if current {
                    t.accent()
                } else {
                    t.muted()
                };
                let tile = self.rect(18, y + 11, 32, 32);
                round(
                    tile,
                    9,
                    if current || hover {
                        t.field()
                    } else {
                        t.surface()
                    },
                );
                label(command_icon(&row.action), tile, 3, tone, true);
                let room = w - if needs_enter { 132 } else { 86 };
                let title = self.rect(62, y + 6, room, 23);
                label(&row.title, title, 1, t.fg(), false);
                let hint = match confirm {
                    Some((_, true)) => "Для подтверждения снова нажмите Ctrl+Shift+Enter",
                    Some(_) => "Для подтверждения снова нажмите Enter",
                    None => &row.hint,
                };
                label(
                    hint,
                    self.rect(62, y + 28, room, 19),
                    2,
                    if confirm.is_some() {
                        t.alert()
                    } else {
                        t.muted()
                    },
                    false,
                );
                if needs_enter {
                    label("Enter", self.rect(w - 66, y, 48, ROW), 2, tone, true);
                }
            }
        }
        let _ = RestoreDC(dc, state);
    }
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let post = |id| {
        let _ = PostMessageW(Some(h), id, w, l);
    };
    match m {
        WM_CLOSE => post(FINISH),
        WM_ACTIVATE if w.0 & 0xffff == 0 && !VIEW.with(|v| v.borrow().note) => post(FINISH),
        WM_COMMAND if w.0 & 0xffff == INPUT_ID && w.0 >> 16 == EN_CHANGE as usize => post(CHANGED),
        WM_LBUTTONUP => post(SELECT),
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            let (changed, watch) = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                let next = if m == WM_MOUSEMOVE && v.scale > 0. {
                    let x = (l.0 as i16 as f32 / v.scale).floor() as i32;
                    let y = ((l.0 >> 16) as i16 as f32 / v.scale).floor() as i32;
                    hit(v.note, v.width, v.rows.len(), (x, y))
                } else {
                    None
                };
                let old = v.hover;
                v.hover = next;
                (old != next, old.is_none() && next.is_some())
            });
            if watch {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                });
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(w.0 as _);
            let (note, theme) = VIEW.with(|v| {
                let v = v.borrow();
                (v.note, v.theme)
            });
            let bg = if note { PAPER } else { theme.field() };
            SetTextColor(dc, if note { rgb(0xf0ede6) } else { theme.fg() });
            SetBkColor(dc, bg);
            SetDCBrushColor(dc, bg);
            return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut paint);
            VIEW.with(|v| v.borrow().paint(dc, &paint.rcPaint));
            let _ = EndPaint(h, &paint);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

unsafe fn apply_theme(h: HWND, edit: HWND, note: bool, theme: Theme) {
    VIEW.with(|v| v.borrow_mut().theme = theme);
    let set = |attribute, value: u32| {
        let _ = DwmSetWindowAttribute(
            h,
            attribute,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        );
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, (!theme.0) as u32);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
    set(DWMWA_CAPTION_COLOR, theme.bg().0);
    set(DWMWA_TEXT_COLOR, theme.fg().0);
    set(DWMWA_BORDER_COLOR, theme.line().0);
    let control_theme = if theme.0 && !note {
        w!("Explorer")
    } else {
        w!("DarkMode_Explorer")
    };
    let _ = SetWindowTheme(edit, control_theme, None);
    if note {
        SendMessageW(
            edit,
            windows::Win32::UI::Controls::RichEdit::EM_SETBKGNDCOLOR,
            Some(WPARAM(0)),
            Some(LPARAM(PAPER.0 as isize)),
        );
    }
    let _ = InvalidateRect(Some(h), None, false);
    let _ = InvalidateRect(Some(edit), None, true);
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
            VIEW.with(|v| {
                let old = v.replace(View::default());
                for f in old.fonts {
                    if !f.is_invalid() {
                        let _ = DeleteObject(f.into());
                    }
                }
            });
        }
    }
}

pub(super) fn run(tool: Tools, mode: Mode) -> Result<(), String> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let value = window(tool, mode);
        if com {
            CoUninitialize()
        }
        value.map_err(|e| e.to_string())
    }
}

unsafe fn window(tool: Tools, mut mode: Mode) -> windows::core::Result<()> {
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let class = w!("DynamicIsland.Tools");
    let note = matches!(mode, Mode::Note(_));
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), windows::core::PCWSTR(1 as *const u16))
                .unwrap_or_default(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        for data in [
            include_bytes!("../../../src/DynamicIsland.App/Resources/Fonts/Rubik-Regular.ttf")
                .as_slice(),
            include_bytes!("../../../src/DynamicIsland.App/Resources/Fonts/Rubik-SemiBold.ttf")
                .as_slice(),
        ] {
            let mut count = 0u32;
            AddFontMemResourceEx(data.as_ptr().cast(), data.len() as u32, None, &mut count);
        }
    });
    if note {
        static LOADED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !LOADED.get_or_init(|| {
            LoadLibraryExW(w!("Msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).is_ok()
        }) {
            tool.emit(Event::Toast("Редактор RichEdit недоступен".into()));
            return Ok(());
        }
    }
    let mut pos = POINT::default();
    let _ = GetCursorPos(&mut pos);
    let mon = MonitorFromPoint(pos, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(mon, &mut info).ok()?;
    let rect = info.rcWork;
    let (mut dpi, mut other) = (96, 96);
    let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
    let width = if note { 560 } else { 624 };
    let height = if note { 620 } else { HEIGHT + 9 * ROW + 10 };
    let available_w = rect.right - rect.left;
    let available_h = rect.bottom - rect.top;
    let scale = (dpi as f32 / 96.)
        .min(available_w as f32 / (width + 10) as f32)
        .min(available_h as f32 / (height + 12) as f32)
        .max(0.5);
    let p = |d| px(d, scale);
    let x = rect.left + (available_w - p(width)) / 2;
    let y = rect.top
        + if note {
            (available_h - p(height)) / 2
        } else {
            (available_h / 6).min(available_h - p(height))
        };
    let title = if note {
        w!("Заметка — DynamicIsland")
    } else {
        w!("Быстрые команды — DynamicIsland")
    };
    let style = if note {
        WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
    } else {
        WS_POPUP
    };
    let holder = Window(CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        class,
        title,
        style | WS_CLIPCHILDREN,
        x,
        y,
        p(width),
        p(if note { height } else { HEIGHT }),
        None,
        None,
        Some(instance),
        None,
    )?);
    let h = holder.0;
    let mut client = RECT::default();
    GetClientRect(h, &mut client)?;
    let logical_width = (client.right as f32 / scale).round() as i32;
    let font = |sz, weight, face| {
        CreateFontW(
            -p(sz),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            face,
        )
    };
    let fonts = [
        font(20, 400, w!("Rubik")),
        font(15, 600, w!("Rubik")),
        font(12, 400, w!("Rubik")),
        font(18, 400, w!("Segoe MDL2 Assets")),
        font(15, 400, w!("Segoe MDL2 Assets")),
    ];
    let search_height = {
        let dc = GetDC(Some(h));
        let old = SelectObject(dc, fonts[0].into());
        let mut metrics = TEXTMETRICW::default();
        let _ = GetTextMetricsW(dc, &mut metrics);
        SelectObject(dc, old);
        ReleaseDC(Some(h), dc);
        metrics.tmHeight.max(p(22)).min(p(HEIGHT - 12))
    };
    VIEW.with(|v| {
        v.replace(View {
            note,
            width: logical_width,
            height: (client.bottom as f32 / scale).round() as i32,
            theme: Theme(tool.0.light.load(Ordering::Acquire)),
            scale,
            fonts,
            ..Default::default()
        })
    });
    let edit_class = if note { w!("RICHEDIT50W") } else { w!("EDIT") };
    let flags = if note {
        WS_VSCROLL | WINDOW_STYLE((ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32)
    } else {
        WINDOW_STYLE(ES_AUTOHSCROLL as u32)
    };
    let edit = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        edit_class,
        w!(""),
        WS_VISIBLE | WS_CHILD | flags,
        p(if note { 22 } else { 52 }),
        if note {
            p(HEIGHT + 13)
        } else {
            (p(HEIGHT) - search_height) / 2
        },
        client.right - p(if note { 44 } else { 118 }),
        if note {
            client.bottom - p(HEIGHT + 63)
        } else {
            search_height + 1
        },
        Some(h),
        Some(HMENU(INPUT_ID as _)),
        Some(instance),
        None,
    )?;
    let send = |m, w, l| SendMessageW(edit, m, Some(WPARAM(w)), Some(LPARAM(l)));
    send(WM_SETFONT, fonts[if note { 1 } else { 0 }].0 as usize, 1);
    match &mode {
        Mode::Note(doc) => {
            if let Err(e) = rich::init(edit, doc) {
                tool.emit(Event::Toast(e));
                return Ok(());
            }
            let styles = note_styles(edit);
            VIEW.with(|v| {
                let mut view = v.borrow_mut();
                view.folder = doc.folder.clone();
                view.styles = styles;
            });
            tool.0
                .editors
                .lock()
                .unwrap()
                .insert(doc.id.clone(), h.0 as isize);
        }
        Mode::Command { prefill, .. } => {
            send(EM_SETLIMITTEXT, 2048, 0);
            send(
                EM_SETCUEBANNER,
                1,
                w!("Найти приложение, файл или команду…").0 as isize,
            );
            SetWindowTextW(edit, &HSTRING::from(prefill))?;
            send(EM_SETSEL, prefill.encode_utf16().count(), -1);
            tool.0.command.store(h.0 as isize, Ordering::Release);
            resize(h, scale, width, 0);
        }
    }
    apply_theme(h, edit, note, Theme(tool.0.light.load(Ordering::Acquire)));
    let _ = ShowWindow(h, SW_SHOW);
    let _ = SetForegroundWindow(h);
    let _ = SetFocus(Some(edit));
    let mut dirty = false;
    let mut last_input = String::new();
    let mut index_status = tool.0.index.status();
    let mut pending = None;
    // При быстром наборе не создаём новый поток на каждый символ.
    // Один обработчик на окно заменяет устаревшие задания последним.
    let mut rate_worker: Option<mpsc::Sender<(f64, String, String, mpsc::Sender<Option<String>>)>> =
        None;
    let mut query_pending = false;
    let mut msg = MSG::default();
    let invalidate = || {
        let _ = InvalidateRect(Some(h), None, false);
    };
    let saved = |state: SaveState| {
        if VIEW.with(|v| {
            let mut v = v.borrow_mut();
            let old = v.save;
            v.save = state;
            old != state
        }) {
            invalidate();
        }
    };
    let mut execute = None;
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        if msg.hwnd == h && msg.message == THEME {
            apply_theme(h, edit, note, Theme(tool.0.light.load(Ordering::Acquire)));
            continue;
        }
        let key = if msg.message == WM_KEYDOWN {
            msg.wParam.0
        } else {
            0
        };
        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let enter = key == VK_RETURN.0 as usize;
        let close = key == VK_ESCAPE.0 as usize || msg.message == FINISH;
        let point = if msg.message == SELECT {
            let raw = msg.lParam.0;
            Some((
                ((raw as i16) as f32 / scale) as i32,
                (((raw >> 16) as i16) as f32 / scale) as i32,
            ))
        } else {
            None
        };
        let mut handled = close;
        match &mut mode {
            Mode::Note(doc) => {
                let mut changed = msg.message == CHANGED;
                if close || msg.message == WM_TIMER && msg.wParam.0 == SAVE || ctrl && key == 83 {
                    // EN_CHANGE может ещё ждать в очереди при быстром Escape.
                    if close && send(windows::Win32::UI::Controls::EM_GETMODIFY, 0, 0).0 != 0 {
                        dirty = true;
                    }
                    let _ = KillTimer(Some(h), SAVE);
                    if dirty {
                        let result = rich::save(edit, doc).and_then(|_| {
                            doc.updated = chrono::Local::now().to_rfc3339();
                            if !doc.plain.is_empty()
                                || tool
                                    .0
                                    .docs
                                    .lock()
                                    .unwrap()
                                    .items
                                    .iter()
                                    .any(|d| d.id == doc.id)
                            {
                                tool.write_note(doc, false).map(|_| SaveState::Saved)
                            } else {
                                Ok(SaveState::Blank)
                            }
                        });
                        let state = match result {
                            Ok(state) => state,
                            Err(e) => {
                                saved(SaveState::Failed);
                                if !close {
                                    let _ = MessageBoxW(
                                        Some(h),
                                        &HSTRING::from(e),
                                        w!("Заметка не сохранена"),
                                        MB_ICONERROR | MB_OK,
                                    );
                                } else if discard(h, edit, &e) {
                                    break;
                                }
                                continue;
                            }
                        };
                        dirty = false;
                        saved(state);
                        send(windows::Win32::UI::Controls::EM_SETMODIFY, 0, 0);
                    }
                    if close {
                        break;
                    }
                    handled = true;
                }
                if ctrl && matches!(key, 66 | 73) {
                    rich::format(edit, if key == 66 { 0 } else { 1 });
                    changed = true;
                    handled = true;
                }
                if ctrl && key == 86 || shift && key == VK_INSERT.0 as usize {
                    send(EM_PASTESPECIAL, 13, 0);
                    handled = true;
                }
                if let Some((x, y)) = point {
                    handled = true;
                    if let Some(hit) = hit(true, logical_width, 0, (x, y)) {
                        if let Hover::Folder(idx) = hit {
                            if let Some(f) = FOLDERS.get(idx).filter(|&&name| name != doc.folder) {
                                doc.folder = f.to_string();
                                VIEW.with(|v| v.borrow_mut().folder = doc.folder.clone());
                                changed = true;
                                invalidate();
                            }
                        } else if let Hover::Tool(idx) = hit {
                            if idx == 7 {
                                if MessageBoxW(
                                    Some(h),
                                    w!("Удалить эту заметку? Вернуть её будет нельзя."),
                                    w!("DynamicIsland"),
                                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                                ) == IDYES
                                {
                                    match tool.write_note(doc, true) {
                                        Ok(()) => break,
                                        Err(e) => {
                                            let _ = MessageBoxW(
                                                Some(h),
                                                &HSTRING::from(e),
                                                w!("Ошибка удаления"),
                                                MB_ICONERROR | MB_OK,
                                            );
                                        }
                                    }
                                }
                            } else if idx < 7 {
                                rich::format(edit, idx);
                                changed = true;
                            }
                        }
                        let _ = SetFocus(Some(edit));
                    }
                }
                if changed {
                    dirty = true;
                    saved(SaveState::Pending);
                    SetTimer(Some(h), SAVE, 700, None);
                }
            }
            Mode::Command { clips, search, .. } => {
                if close
                    || point.is_some_and(|p| hit(false, logical_width, 0, p) == Some(Hover::Escape))
                {
                    break;
                }
                if msg.message == CHANGED {
                    query_pending = true;
                    VIEW.with(|v| {
                        let mut v = v.borrow_mut();
                        v.confirm = None;
                        v.selected = 0;
                        v.rows.clear();
                    });
                    invalidate();
                    SetTimer(Some(h), QUERY, 70, None);
                    handled = true;
                }
                if msg.message == WM_TIMER || enter || point.is_some() {
                    let mut buf = [0u16; 2049];
                    let len = GetWindowTextW(edit, &mut buf);
                    let input = String::from_utf16_lossy(&buf[..len as usize]);
                    let status = tool.0.index.status();
                    if query_pending && msg.message == WM_TIMER && msg.wParam.0 == QUERY
                        || input != last_input
                        || status != index_status
                            && msg.message == WM_TIMER
                            && VIEW.with(|v| v.borrow().confirm.is_none())
                    {
                        let _ = KillTimer(Some(h), QUERY);
                        query_pending = false;
                        let mut rows = command::query(&input, search, clips, &tool.0.index);
                        pending = None;
                        for r in &rows {
                            if let Action::Convert(n, a, b) = r.action.clone() {
                                let (tx, rx) = mpsc::channel();
                                let worker = rate_worker.get_or_insert_with(|| {
                                    let (sender, jobs) = mpsc::channel::<(
                                        f64,
                                        String,
                                        String,
                                        mpsc::Sender<Option<String>>,
                                    )>();
                                    let _ = std::thread::Builder::new()
                                        .name("Курс валют".into())
                                        .spawn(move || {
                                            while let Ok(first) = jobs.recv() {
                                                let (n, a, b, reply) =
                                                    jobs.try_iter().last().unwrap_or(first);
                                                let _ = reply.send(units::currency(n, a, b));
                                            }
                                        });
                                    sender
                                });
                                let _ = worker.send((n, a, b, tx));
                                pending = Some(rx);
                            }
                        }
                        if input == last_input {
                            VIEW.with(|v| {
                                let mut v = v.borrow_mut();
                                let prior = v.rows.get(v.selected);
                                if let Some(i) = prior.and_then(|prev| {
                                    rows.iter()
                                        .position(|r| r.title == prev.title && r.hint == prev.hint)
                                }) {
                                    v.selected = i
                                } else {
                                    v.selected = 0
                                }
                            });
                        } else {
                            VIEW.with(|v| v.borrow_mut().selected = 0)
                        }
                        last_input = input;
                        index_status = status;
                        let count = rows.len();
                        VIEW.with(|v| {
                            let mut v = v.borrow_mut();
                            v.rows = std::mem::take(&mut rows);
                            v.confirm = None;
                        });
                        resize(h, scale, width, count);
                        invalidate();
                        if status.0 || pending.is_some() {
                            SetTimer(Some(h), REFRESH, 150, None);
                        }
                        if point.is_some() {
                            continue;
                        }
                    }
                    if let Some(rx) = &pending {
                        let value = match rx.try_recv() {
                            Ok(v) => Some(v),
                            Err(mpsc::TryRecvError::Disconnected) => Some(None),
                            _ => None,
                        };
                        if let Some(value) = value {
                            pending = None;
                            VIEW.with(|v| {
                                let mut v = v.borrow_mut();
                                if let Some(row) = v
                                    .rows
                                    .iter_mut()
                                    .find(|r| matches!(r.action, Action::Convert(..)))
                                {
                                    *row = value.map(Row::copy).unwrap_or_else(|| {
                                        Row::new(
                                            "Курс недоступен",
                                            "Проверьте валюту и подключение",
                                            Action::Hint,
                                        )
                                    });
                                }
                            });
                            invalidate()
                        }
                    }
                    if !status.0 && pending.is_none() {
                        let _ = KillTimer(Some(h), REFRESH);
                    }
                }
                if key == VK_UP.0 as usize || key == VK_DOWN.0 as usize {
                    VIEW.with(|v| {
                        let mut v = v.borrow_mut();
                        let n = v.rows.len();
                        if n > 0 {
                            v.selected =
                                (v.selected + if key == VK_UP.0 as usize { n - 1 } else { 1 }) % n;
                            v.confirm = None;
                        }
                    });
                    invalidate();
                    handled = true;
                }
                if enter || point.is_some() {
                    handled = true;
                    if enter && msg.lParam.0 & (1 << 30) != 0 {
                        continue;
                    }
                    execute = VIEW.with(|v| {
                        let mut v = v.borrow_mut();
                        if let Some(pos) = point {
                            let Some(Hover::Result(idx)) = hit(false, v.width, v.rows.len(), pos)
                            else {
                                return None;
                            };
                            v.selected = idx;
                        }
                        let row = v.rows.get(v.selected)?.clone();
                        if matches!(row.action, Action::Hint | Action::Convert(..)) {
                            return None;
                        }
                        let token = (v.selected, ctrl && shift);
                        if row.confirm(token.1) && (v.confirm != Some(token) || !enter) {
                            v.confirm = Some(token);
                            return None;
                        }
                        Some((row, ctrl, shift))
                    });
                    if execute.is_some() {
                        break;
                    }
                    invalidate()
                }
            }
        }
        if !handled {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if note && msg.hwnd == edit && msg.message == WM_LBUTTONUP && rich::task(edit, false) {
                dirty = true;
                saved(SaveState::Pending);
                SetTimer(Some(h), SAVE, 700, None);
            }
        }
        if note && matches!(msg.message, WM_KEYUP | WM_LBUTTONUP | SELECT | CHANGED) {
            let styles = note_styles(edit);
            let updated = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                let changed = v.styles != styles;
                v.styles = styles;
                changed
            });
            if updated {
                invalidate();
            }
        }
    }
    if !note {
        tool.0.command.store(-1, Ordering::Release);
    }
    drop(holder);
    if let Some((row, ctrl, shift)) = execute {
        if matches!(row.action, Action::Paste(_) | Action::Main(_)) {
            std::thread::sleep(Duration::from_millis(180));
        }
        row.run(&tool, ctrl, shift)
    }
    Ok(())
}

/// Заметка не сохраняется: закрыть её можно, но текст сначала уходит в буфер.
unsafe fn discard(h: HWND, edit: HWND, error: &str) -> bool {
    let ask = |text: String| {
        MessageBoxW(
            Some(h),
            &HSTRING::from(text),
            w!("Заметка не сохранена"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    };
    ask(format!(
        "{error}\n\nЗакрыть без сохранения? Текст будет скопирован в буфер обмена."
    )) && (rich::text(edit).is_ok_and(|t| to_clipboard(h, &t))
        || ask("Скопировать текст не удалось. Всё равно закрыть и потерять его?".into()))
}

/// Пишем в буфер сами: при выходе из программы события уже могут не обработаться.
unsafe fn to_clipboard(h: HWND, text: &str) -> bool {
    let data: Vec<u16> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect();
    if OpenClipboard(Some(h)).is_err() {
        return false;
    }
    let copied = (|| {
        EmptyClipboard().ok()?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2).ok()?;
        let target = GlobalLock(memory);
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return None;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast(), data.len());
        let _ = GlobalUnlock(memory);
        // 13 — CF_UNICODETEXT.
        if SetClipboardData(13, Some(HANDLE(memory.0))).is_err() {
            let _ = GlobalFree(Some(memory));
            return None;
        }
        Some(())
    })();
    let _ = CloseClipboard();
    copied.is_some()
}

unsafe fn resize(h: HWND, scale: f32, width: i32, count: usize) {
    let w = px(width, scale);
    let height = px(
        HEIGHT + count as i32 * ROW + if count > 0 { 9 } else { 0 },
        scale,
    );
    let _ = SetWindowPos(
        h,
        None,
        0,
        0,
        w,
        height,
        SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
    );
    let r = px(30, scale);
    let region = CreateRoundRectRgn(0, 0, w + 1, height + 1, r, r);
    if !region.is_invalid() && SetWindowRgn(h, Some(region), true) == 0 {
        let _ = DeleteObject(region.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toolbar_hit_areas_match_painted_controls() {
        for width in [532, 544, 560] {
            for i in 0..8 {
                let x = width - 8 - (8 - i) * 33 + 16;
                assert_eq!(hit(true, width, 0, (x, 31)), Some(Hover::Tool(i as usize)));
                assert_eq!(hit(true, width, 0, (x, 5)), None);
            }
            for i in 0..3 {
                let x = 8 + (width - 8 * 33 - 16) / 3 * i + 20;
                assert_eq!(
                    hit(true, width, 0, (x, 30)),
                    Some(Hover::Folder(i as usize))
                );
            }
            assert_eq!(hit(true, width, 0, (width - 2, 31)), None);
            assert_eq!(hit(true, width, 0, (30, HEIGHT + 6)), None);
        }
    }

    #[test]
    fn command_clicks_distinguish_results_and_gutters() {
        assert_eq!(hit(false, 624, 0, (590, 31)), Some(Hover::Escape));
        assert_eq!(hit(false, 624, 0, (210, 31)), None);
        for i in 0..9 {
            assert_eq!(
                hit(false, 624, 9, (100, HEIGHT + i * ROW + 5)),
                Some(Hover::Result(i as usize))
            );
        }
        assert_eq!(hit(false, 624, 9, (40, HEIGHT + 9 * ROW)), None);
        assert_eq!(hit(false, 624, 9, (4, HEIGHT + 40)), None);
    }

    fn contrast(fg: COLORREF, bg: COLORREF) -> f32 {
        let luminance = |v: COLORREF| {
            let channel = |shift: u32| {
                let s = ((v.0 >> shift) & 255) as f32 / 255.;
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(0) + 0.7152 * channel(8) + 0.0722 * channel(16)
        };
        let a = luminance(fg);
        let b = luminance(bg);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn both_themes_keep_readable_text() {
        for t in [Theme(false), Theme(true)] {
            for (fg, bg) in [
                (t.fg(), t.field()),
                (t.muted(), t.bg()),
                (t.muted(), t.selected()),
                (t.accent(), t.selected()),
                (t.alert(), t.bg()),
                (t.muted(), t.surface()),
                (rgb(0xf0ede6), PAPER),
            ] {
                assert!(
                    contrast(fg, bg) >= 4.5,
                    "{:?} {:?} {}",
                    fg,
                    bg,
                    contrast(fg, bg)
                );
            }
        }
    }
}
