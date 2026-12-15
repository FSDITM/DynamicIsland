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
            Controls::{RichEdit::EM_PASTESPECIAL, EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL},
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
const INPUT_ID: usize = 11;
const QUERY: usize = 1;
const REFRESH: usize = 2;
const SAVE: usize = 3;
const HEIGHT: i32 = 58;
const ROW: i32 = 51;
const BG: COLORREF = COLORREF(0x0d0f10);
const FG: COLORREF = COLORREF(0xe6edf0);
const MUTED: COLORREF = COLORREF(0x8b959a);
const SELECTED: COLORREF = COLORREF(0x292a2e);
const ALERT: COLORREF = COLORREF(0x6169ff);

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
    rows: Vec<Row>,
    selected: usize,
    confirm: Option<(usize, bool)>,
    note: bool,
    folder: String,
    fonts: [HFONT; 3],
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
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let fill = |r: &RECT, bg: COLORREF| {
            SetDCBrushColor(dc, bg);
            FillRect(dc, r, brush);
        };
        fill(area, BG);
        SetBkMode(dc, TRANSPARENT);
        let label = |s: &str, mut r: RECT, font: usize, color: COLORREF, center: bool| {
            let prev = SelectObject(dc, self.fonts[font].into());
            SetTextColor(dc, color);
            let mut buf = s.encode_utf16().take(500).collect::<Vec<_>>();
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
        fill(&self.rect(0, HEIGHT - 1, w, 1), SELECTED);
        if self.note {
            let folders = ["Заметки", "Задачи", "Идеи"];
            let space = (w - 8 * 33 - 16) / 3;
            for (i, f) in folders.iter().enumerate() {
                let x = 8 + i as i32 * space;
                let active = *f == self.folder;
                label(
                    f,
                    self.rect(x, 6, space - 4, 44),
                    2,
                    if active { FG } else { MUTED },
                    true,
                );
                if active {
                    fill(&self.rect(x + 4, 48, space - 12, 2), FG);
                }
            }
            for (i, name) in ["B", "I", "S̶", "A", "•", "1.", "☑", "×"].iter().enumerate() {
                let x = w - 8 - (8 - i as i32) * 33;
                if i == 3 {
                    fill(&self.rect(x + 3, 16, 24, 24), COLORREF(0x12507d));
                }
                label(
                    name,
                    self.rect(x, 6, 30, 44),
                    1,
                    if i == 7 { ALERT } else { FG },
                    true,
                );
            }
        } else {
            label("⌕", self.rect(10, 4, 36, HEIGHT - 8), 0, MUTED, true);
            for (i, row) in self.rows.iter().enumerate() {
                let y = HEIGHT + i as i32 * ROW;
                if i == self.selected {
                    fill(&self.rect(8, y, w - 16, ROW), SELECTED);
                    fill(&self.rect(8, y, 2, ROW), FG);
                }
                let glyph = match row.action {
                    Action::Timer(_) | Action::Reminder(_) => "◷",
                    Action::Copy(_) => "=",
                    Action::Shell(..) => ">",
                    Action::Url(_) => "↗",
                    Action::Launch(_) => "▣",
                    Action::City(_) => "☁",
                    _ => "·",
                };
                label(glyph, self.rect(14, y, 32, ROW), 1, MUTED, true);
                label(&row.title, self.rect(52, y + 4, w - 74, 23), 1, FG, false);
                let confirmed = self.confirm.is_some_and(|(idx, _)| idx == i);
                label(
                    if confirmed {
                        "Подтвердите повторным Enter"
                    } else {
                        &row.hint
                    },
                    self.rect(52, y + 27, w - 74, 19),
                    2,
                    if confirmed { ALERT } else { MUTED },
                    false,
                );
            }
        }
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
        WM_CTLCOLOREDIT => {
            let dc = HDC(w.0 as _);
            SetTextColor(dc, FG);
            SetBkColor(dc, BG);
            SetDCBrushColor(dc, BG);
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
        w!("DynamicIsland — командная строка")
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
    let _ = DwmSetWindowAttribute(
        h,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&1i32 as *const i32).cast(),
        4,
    );
    let mut client = RECT::default();
    GetClientRect(h, &mut client)?;
    let logical_width = (client.right as f32 / scale).round() as i32;
    let font = |sz, weight| {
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
            w!("Rubik"),
        )
    };
    let fonts = [font(20, 400), font(15, 600), font(12, 400)];
    VIEW.with(|v| {
        v.replace(View {
            note,
            width: logical_width,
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
        p(if note { HEIGHT + 18 } else { 16 }),
        client.right - p(if note { 44 } else { 72 }),
        if note {
            client.bottom - p(HEIGHT + 35)
        } else {
            p(31)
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
            VIEW.with(|v| v.borrow_mut().folder = doc.folder.clone());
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
                w!("Программа, файл, расчёт, таймер…").0 as isize,
            );
            SetWindowTextW(edit, &HSTRING::from(prefill))?;
            send(EM_SETSEL, prefill.encode_utf16().count(), -1);
            tool.0.command.store(h.0 as isize, Ordering::Release);
            resize(h, scale, width, 0);
        }
    }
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
    let mut execute = None;
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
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
                                tool.write_note(doc, false)
                            } else {
                                Ok(())
                            }
                        });
                        if let Err(e) = result {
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
                        dirty = false;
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
                    if (0..HEIGHT).contains(&y) {
                        let left = logical_width - 8 - 8 * 33;
                        if (8..left).contains(&x) {
                            let idx = (x - 8) / ((left - 8) / 3).max(1);
                            if let Some(f) = ["Заметки", "Задачи", "Идеи"].get(idx as usize)
                            {
                                doc.folder = f.to_string();
                                VIEW.with(|v| v.borrow_mut().folder = doc.folder.clone());
                                changed = true;
                                invalidate();
                            }
                        } else if x >= left {
                            let idx = (x - left) / 33;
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
                                rich::format(edit, idx as usize);
                                changed = true;
                            }
                        }
                        let _ = SetFocus(Some(edit));
                    }
                }
                if changed {
                    dirty = true;
                    SetTimer(Some(h), SAVE, 700, None);
                }
            }
            Mode::Command { clips, search, .. } => {
                if close {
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
                        if let Some((_, y)) = point {
                            if y < HEIGHT {
                                return None;
                            }
                            let idx = ((y - HEIGHT) / ROW) as usize;
                            if idx >= v.rows.len() {
                                return None;
                            }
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
                SetTimer(Some(h), SAVE, 700, None);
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
    let r = px(20, scale);
    let region = CreateRoundRectRgn(0, 0, w + 1, height + 1, r, r);
    if !region.is_invalid() && SetWindowRgn(h, Some(region), true) == 0 {
        let _ = DeleteObject(region.into());
    }
}
