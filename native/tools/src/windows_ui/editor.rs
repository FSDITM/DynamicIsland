//! Native RichEdit remains the only owner of the document and its undo stack.
//! The frame paints a snapshot. All editing takes place outside the window procedure.
use super::*;
use windows::Win32::UI::Controls::{
    RichEdit::*, EM_CANUNDO, EM_GETMODIFY, EM_SETMODIFY, EM_UNDO, NMHDR,
};

mod menu;
mod paint;
mod paper;
#[cfg(test)]
mod tests;

pub(super) use paint::paint;
pub(super) use paper::apply_paper;
pub(super) const SELECTION: u32 = WM_APP + 5;
const HEADER: i32 = 46;
const TOOLBAR: i32 = 92;
const FOOTER: i32 = 38;
const MIN_WIDTH: i32 = 496;
const MIN_HEIGHT: i32 = 342;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Cmd {
    Folders,
    More,
    Pin,
    Minimize,
    Maximize,
    Close,
    Undo,
    Redo,
    Bold,
    Italic,
    Underline,
    Strike,
    Marker,
    Bullets,
    Numbers,
    Task,
    Save,
    Smaller,
    Zoom,
    Larger,
    New,
    CopyText,
    SelectAll,
    Delete,
    Clear,
    Move(usize),
    Cut,
    Copy,
    Paste,
}

use Cmd::*;

const TOOLS: [Cmd; 10] = [
    Undo, Redo, Bold, Italic, Underline, Strike, Marker, Bullets, Numbers, Task,
];
const FRAME: [Cmd; 5] = [Pin, More, Minimize, Maximize, Close];

#[derive(Default, PartialEq)]
struct Selection {
    styles: [bool; 7],
    can_undo: bool,
    can_redo: bool,
    has_text: bool,
    length: i32,
}
#[derive(Default)]
pub(super) struct State {
    selection: Selection,
    title: String,
    folder: String,
    words: usize,
    letters: usize,
    saved_once: bool,
    pinned: bool,
    maximized: bool,
    zoom: i32,
    pressed: Option<Cmd>,
    clicked: Option<Cmd>,
    keyboard: Option<Cmd>,
    target: Option<String>,
}

impl State {
    fn summary(&mut self, doc: &Document) {
        self.title = if doc.plain.is_empty() {
            "Новая заметка".into()
        } else {
            doc.summary().title
        };
        self.words = doc
            .plain
            .split_whitespace()
            .filter(|s| s.chars().any(char::is_alphanumeric))
            .count();
        self.letters = doc.plain.chars().count();
    }

    fn enabled(&self, cmd: Cmd) -> bool {
        match cmd {
            Undo => self.selection.can_undo,
            Redo => self.selection.can_redo,
            Smaller => self.zoom > 70,
            Larger => self.zoom < 200,
            Copy | Cut | Clear => self.selection.length > 0,
            CopyText | SelectAll => self.selection.has_text,
            Delete => self.saved_once || self.selection.has_text,
            _ => true,
        }
    }

    fn active(&self, cmd: Cmd) -> bool {
        match cmd {
            Pin => self.pinned,
            Bold | Italic | Underline | Strike | Marker | Bullets | Numbers => {
                self.selection.styles[TOOLS.iter().position(|c| *c == cmd).unwrap() - 2]
            }
            _ => false,
        }
    }

    fn description(&self, cmd: Cmd) -> (&'static str, &'static str) {
        match cmd {
            Folders => ("Переместить в папку", "Ctrl+Shift+M"),
            More => ("Ещё", "F10"),
            Pin if self.pinned => ("Открепить окно", "Ctrl+Shift+P"),
            Pin => ("Поверх других окон", "Ctrl+Shift+P"),
            Minimize => ("Свернуть", ""),
            Maximize if self.maximized => ("Восстановить", ""),
            Maximize => ("Развернуть", ""),
            Close => ("Закрыть", "Ctrl+W"),
            Undo => ("Отменить", "Ctrl+Z"),
            Redo => ("Повторить", "Ctrl+Y"),
            Bold => ("Полужирный", "Ctrl+B"),
            Italic => ("Курсив", "Ctrl+I"),
            Underline => ("Подчёркнутый", "Ctrl+U"),
            Strike => ("Зачёркнутый", "Ctrl+Shift+X"),
            Marker => ("Выделить маркером", "Ctrl+Shift+H"),
            Bullets => ("Маркированный список", "Ctrl+Shift+8"),
            Numbers => ("Нумерованный список", "Ctrl+Shift+7"),
            Task => ("Отметка задачи", "Ctrl+Enter"),
            Save => ("Сохранить", "Ctrl+S"),
            Smaller => ("Уменьшить масштаб", "Ctrl+−"),
            Zoom => ("Исходный масштаб", "Ctrl+0"),
            Larger => ("Увеличить масштаб", "Ctrl++"),
            New => ("Новая заметка", "Ctrl+N"),
            CopyText => ("Копировать весь текст", "Ctrl+Shift+C"),
            Delete => ("Удалить заметку…", "Ctrl+Shift+Del"),
            SelectAll => ("Выделить всё", "Ctrl+A"),
            Clear => ("Сбросить стиль текста", "Ctrl+\\"),
            Cut => ("Вырезать", "Ctrl+X"),
            Copy => ("Копировать", "Ctrl+C"),
            Paste => ("Вставить текст", "Ctrl+V"),
            Move(_) => ("Переместить", ""),
        }
    }
}

// One geometry for drawing, hit-testing, keyboard focus and the menu anchor.
#[derive(Clone, Copy, Debug)]
struct BoxAt(i32, i32, i32, i32);
impl BoxAt {
    fn contains(self, x: i32, y: i32) -> bool {
        (self.0..self.0 + self.2).contains(&x) && (self.1..self.1 + self.3).contains(&y)
    }
    fn rect(self, v: &View) -> RECT {
        v.rect(self.0, self.1, self.2, self.3)
    }
}
fn cells(w: i32, h: i32) -> impl Iterator<Item = (Cmd, BoxAt)> {
    let step = ((w - 174) / 10).clamp(29, 38);
    let list = TOOLS.into_iter().enumerate().map(move |(i, cmd)| {
        let x = 14
            + step * i as i32
            + if i >= 7 {
                24
            } else if i >= 2 {
                12
            } else {
                0
            };
        (cmd, BoxAt(x, HEADER + 4, step, 34))
    });
    let controls = FRAME.into_iter().enumerate().map(move |(i, cmd)| {
        let x = if i < 2 {
            w - 213 + i as i32 * 36
        } else {
            w - 132 + (i as i32 - 2) * 42
        };
        (cmd, BoxAt(x, 6, if i < 2 { 34 } else { 42 }, 34))
    });
    [
        (Folders, BoxAt(12, 6, 136, 34)),
        (Save, BoxAt(w - 126, HEADER + 4, 114, 34)),
        (Smaller, BoxAt(w - 132, h - 34, 34, 28)),
        (Zoom, BoxAt(w - 98, h - 34, 52, 28)),
        (Larger, BoxAt(w - 46, h - 34, 34, 28)),
    ]
    .into_iter()
    .chain(list)
    .chain(controls)
}
pub(super) fn hit(w: i32, h: i32, x: i32, y: i32) -> Option<Cmd> {
    cells(w, h)
        .find(|(_, b)| b.contains(x, y))
        .map(|(cmd, _)| cmd)
}

pub(super) fn body(client: RECT, scale: f32) -> RECT {
    let p = |v| px(v, scale);
    RECT {
        left: p(28),
        top: p(TOOLBAR + 19),
        right: client.right - p(15),
        bottom: client.bottom - p(FOOTER + 12),
    }
}

fn send(edit: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(edit, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}
fn ptr<T>(v: &mut T) -> isize {
    std::ptr::from_mut(v) as isize
}

fn selected(edit: HWND) -> Selection {
    let mut chars = CHARFORMAT2W::default();
    chars.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
    send(
        edit,
        EM_GETCHARFORMAT,
        SCF_SELECTION as usize,
        ptr(&mut chars),
    );
    let mut para = PARAFORMAT::default();
    para.cbSize = size_of::<PARAFORMAT>() as u32;
    send(edit, EM_GETPARAFORMAT, 0, ptr(&mut para));
    let mut range = CHARRANGE::default();
    send(edit, EM_EXGETSEL, 0, ptr(&mut range));
    let active =
        |mask: CFM_MASK| chars.Base.dwMask.0 & mask.0 != 0 && chars.Base.dwEffects.0 & mask.0 != 0;
    let numbering = para.dwMask.0 & PFM_NUMBERING.0 != 0;
    Selection {
        styles: [
            active(CFM_BOLD),
            active(CFM_ITALIC),
            active(CFM_UNDERLINE),
            active(CFM_STRIKEOUT),
            chars.Base.dwMask.0 & CFM_BACKCOLOR.0 != 0 && !active(CFM_BACKCOLOR),
            numbering && para.wNumbering == PFN_BULLET,
            numbering && para.wNumbering == PFN_ARABIC,
        ],
        can_undo: send(edit, EM_CANUNDO, 0, 0) != 0,
        can_redo: send(edit, EM_CANREDO, 0, 0) != 0,
        has_text: send(edit, WM_GETTEXTLENGTH, 0, 0) != 0,
        length: range.cpMax.saturating_sub(range.cpMin),
    }
}

pub(super) unsafe fn init(edit: HWND, doc: &Document) {
    let mut state = State {
        folder: doc.folder.clone(),
        saved_once: !doc.updated.is_empty() || !doc.plain.is_empty(),
        pinned: true,
        zoom: 100,
        selection: selected(edit),
        ..Default::default()
    };
    state.summary(doc);
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        if state.saved_once {
            v.save = SaveState::Saved;
        }
        v.editor = state;
    });
    send(
        edit,
        EM_SETEVENTMASK,
        0,
        (ENM_CHANGE | ENM_SELCHANGE) as isize,
    );
}
pub(super) unsafe fn refresh(h: HWND, edit: HWND) {
    let next = selected(edit);
    if VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let changed = v.editor.selection != next;
        v.editor.selection = next;
        changed
    }) {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn format(edit: HWND, cmd: Cmd, theme: Theme) {
    let mut fmt = CHARFORMAT2W::default();
    fmt.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
    let s = selected(edit);
    let index = match cmd {
        Bold => 0,
        Italic => 1,
        Underline => 2,
        Strike => 3,
        Marker => 4,
        Bullets => return rich::format(edit, 4),
        Numbers => return rich::format(edit, 5),
        Task => return rich::format(edit, 6),
        Clear => {
            fmt.Base.dwMask = CFM_BOLD | CFM_ITALIC | CFM_UNDERLINE | CFM_STRIKEOUT | CFM_BACKCOLOR;
            fmt.Base.dwEffects = CFE_AUTOBACKCOLOR;
            send(
                edit,
                EM_SETCHARFORMAT,
                SCF_SELECTION as usize,
                ptr(&mut fmt),
            );
            return;
        }
        _ => return,
    };
    let mask = [
        CFM_BOLD,
        CFM_ITALIC,
        CFM_UNDERLINE,
        CFM_STRIKEOUT,
        CFM_BACKCOLOR,
    ][index];
    fmt.Base.dwMask = mask;
    // A mixed selection is always formatted first, then toggled off uniformly.
    let effect = if cmd == Marker {
        s.styles[index]
    } else {
        !s.styles[index]
    };
    if effect {
        fmt.Base.dwEffects = CFE_EFFECTS(mask.0);
    }
    fmt.crBackColor = theme.marker();
    send(
        edit,
        EM_SETCHARFORMAT,
        SCF_SELECTION as usize,
        ptr(&mut fmt),
    );
}

fn shortcut(key: usize, ctrl: bool, shift: bool, alt: bool) -> Option<Cmd> {
    if alt {
        return None;
    }
    if key == VK_F10.0 as usize && !ctrl && !shift {
        return Some(More);
    }
    if key == VK_ESCAPE.0 as usize {
        return Some(Close);
    }
    if shift && key == VK_INSERT.0 as usize {
        return Some(Paste);
    }
    if !ctrl {
        return None;
    }
    Some(match (key, shift) {
        (66, false) => Bold,
        (73, false) => Italic,
        (85, false) => Underline,
        (88, true) => Strike,
        (72, true) => Marker,
        (55, true) => Numbers,
        (56, true) => Bullets,
        (13, false) => Task,
        (83, false) => Save,
        (78, false) => New,
        (87, false) => Close,
        (77, true) => Folders,
        (80, true) => Pin,
        (67, true) => CopyText,
        (46, true) => Delete,
        (220, false) => Clear,
        (86, _) => Paste,
        (90, false) => Undo,
        (89, false) | (90, true) => Redo,
        (48, _) => Zoom,
        (187 | 107, _) => Larger,
        (189 | 109, _) => Smaller,
        _ => return None,
    })
}

pub(super) enum Outcome {
    Handled,
    Pass,
    Close,
}

// The text control keeps its selection while the user traverses the toolbar.
// Escape returns to the caret without closing the note.
fn navigate(state: &mut State, key: usize, reverse: bool) -> Option<Option<Cmd>> {
    let order = [
        Folders, Undo, Redo, Bold, Italic, Underline, Strike, Marker, Bullets, Numbers, Task, Save,
        Pin, More, Smaller, Zoom, Larger,
    ];
    if key == VK_F6.0 as usize {
        state.keyboard = if state.keyboard.is_some() {
            None
        } else {
            Some(Folders)
        };
        return Some(None);
    }
    let focused = state.keyboard?;
    let enabled = order
        .into_iter()
        .filter(|cmd| state.enabled(*cmd))
        .collect::<Vec<_>>();
    let i = enabled
        .iter()
        .position(|cmd| *cmd == focused)
        .unwrap_or_default();
    let n = enabled.len();
    state.keyboard = match key as u16 {
        27 => None,
        13 | 32 => {
            state.keyboard = None;
            return Some(Some(focused));
        }
        36 => Some(enabled[0]),
        35 => Some(enabled[n - 1]),
        37 | 38 => Some(enabled[(i + n - 1) % n]),
        39 | 40 | 9 => Some(enabled[(i + if key == 9 && reverse { n - 1 } else { 1 }) % n]),
        _ => {
            state.keyboard = None;
            return None;
        }
    };
    Some(None)
}

unsafe fn save(
    tool: &Tools,
    h: HWND,
    edit: HWND,
    doc: &mut Document,
    dirty: &mut bool,
    closing: bool,
) -> Outcome {
    let _ = KillTimer(Some(h), SAVE);
    *dirty |= send(edit, EM_GETMODIFY, 0, 0) != 0;
    if *dirty {
        let result = paper::save(edit, doc).and_then(|_| {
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
        match result {
            Ok(state) => {
                *dirty = false;
                send(edit, EM_SETMODIFY, 0, 0);
                VIEW.with(|v| {
                    let mut v = v.borrow_mut();
                    v.editor.saved_once = matches!(state, SaveState::Saved);
                    v.save = state;
                    v.editor.summary(doc);
                });
                let _ = SetWindowTextW(
                    h,
                    &HSTRING::from(format!("{} — DynamicIsland", doc.summary().title)),
                );
            }
            Err(e) => {
                VIEW.with(|v| v.borrow_mut().save = SaveState::Failed);
                let _ = InvalidateRect(Some(h), None, false);
                if closing {
                    if discard(h, edit, &e) {
                        return Outcome::Close;
                    }
                } else {
                    let _ = MessageBoxW(
                        Some(h),
                        &HSTRING::from(e),
                        w!("Заметка не сохранена"),
                        MB_ICONERROR | MB_OK,
                    );
                }
                return Outcome::Handled;
            }
        }
        let _ = InvalidateRect(Some(h), None, false);
    }
    if closing {
        Outcome::Close
    } else {
        Outcome::Handled
    }
}

pub(super) unsafe fn process(
    tool: &Tools,
    h: HWND,
    edit: HWND,
    doc: &mut Document,
    msg: &MSG,
    dirty: &mut bool,
) -> Outcome {
    let mut changed = msg.message == CHANGED;
    let mut cmd = match msg.message {
        FINISH => Some(Close),
        WM_TIMER if msg.wParam.0 == SAVE && msg.hwnd == h => Some(Save),
        SELECT => VIEW.with(|v| v.borrow_mut().editor.clicked.take()),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let held = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            let key = msg.wParam.0;
            let navigation =
                VIEW.with(|v| navigate(&mut v.borrow_mut().editor, key, held(VK_SHIFT)));
            if let Some(action) = navigation {
                let _ = InvalidateRect(Some(h), None, false);
                if action.is_none() {
                    return Outcome::Handled;
                }
                action
            } else if key == VK_F10.0 as usize && held(VK_SHIFT) || key == VK_APPS.0 as usize {
                let Some(command) = menu::context(h, edit, None) else {
                    return Outcome::Handled;
                };
                Some(command)
            } else {
                let cmd = shortcut(key, held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
                if cmd.is_some()
                    && msg.lParam.0 & (1 << 30) != 0
                    && !matches!(cmd, Some(Undo | Redo | Larger | Smaller))
                {
                    return Outcome::Handled;
                }
                cmd
            }
        }
        WM_CONTEXTMENU if msg.hwnd == edit || msg.hwnd == h => {
            let point = (msg.lParam.0 != -1).then_some(POINT {
                x: msg.lParam.0 as i16 as i32,
                y: (msg.lParam.0 >> 16) as i16 as i32,
            });
            menu::context(h, edit, point)
        }
        WM_RBUTTONUP if msg.hwnd == edit => menu::context(h, edit, Some(msg.pt)),
        _ => None,
    };
    if matches!(cmd, Some(Folders | More)) {
        cmd = menu::popup(tool, h, cmd.unwrap());
        if cmd.is_none() {
            return Outcome::Handled;
        }
    }
    let theme = VIEW.with(|v| v.borrow().theme);
    if let Some(action) = cmd {
        if !VIEW.with(|v| v.borrow().editor.enabled(action)) {
            return Outcome::Handled;
        }
        match action {
            Save | Close => return save(tool, h, edit, doc, dirty, action == Close),
            New => tool.edit(None, &doc.folder),
            Delete => {
                if MessageBoxW(
                    Some(h),
                    w!("Удалить эту заметку? Вернуть её будет нельзя."),
                    w!("DynamicIsland"),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) == IDYES
                {
                    match tool.write_note(doc, true) {
                        Ok(()) => return Outcome::Close,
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
            }
            Move(_) => {
                let folder = VIEW.with(|v| v.borrow_mut().editor.target.take());
                if let Some(folder) = folder.filter(|s| *s != doc.folder) {
                    doc.folder = folder;
                    VIEW.with(|v| v.borrow_mut().editor.folder = doc.folder.clone());
                    changed = true;
                }
            }
            Pin => {
                let pin = VIEW.with(|v| !v.borrow().editor.pinned);
                if SetWindowPos(
                    h,
                    Some(if pin { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
                .is_ok()
                {
                    VIEW.with(|v| v.borrow_mut().editor.pinned = pin);
                }
            }
            Minimize | Maximize => {
                let show = if action == Minimize {
                    SW_MINIMIZE
                } else if IsZoomed(h).as_bool() {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                };
                let _ = ShowWindow(h, show);
                return Outcome::Handled;
            }
            Smaller | Larger | Zoom => {
                let current = VIEW.with(|v| v.borrow().editor.zoom);
                let next = match action {
                    Smaller => current - 10,
                    Larger => current + 10,
                    _ => 100,
                }
                .clamp(70, 200);
                if send(edit, EM_SETZOOM, next as usize, 100) != 0 {
                    VIEW.with(|v| v.borrow_mut().editor.zoom = next);
                }
            }
            CopyText => {
                if !rich::text(edit).is_ok_and(|s| to_clipboard(h, &s)) {
                    tool.emit(Event::Toast("Не удалось скопировать заметку".into()));
                }
            }
            Cut | Copy | Paste | SelectAll => edit_command(edit, action),
            Undo | Redo => {
                changed = send(edit, if action == Undo { EM_UNDO } else { EM_REDO }, 0, 0) != 0;
            }
            Folders | More => {}
            _ => {
                format(edit, action, theme);
                changed = true;
            }
        }
        if action != New {
            let _ = SetFocus(Some(edit));
        }
        refresh(h, edit);
        let _ = InvalidateRect(Some(h), None, false);
    }
    if changed {
        *dirty = true;
        VIEW.with(|v| v.borrow_mut().save = SaveState::Pending);
        let _ = InvalidateRect(Some(h), None, false);
        SetTimer(Some(h), SAVE, 700, None);
    }
    if cmd.is_some()
        || matches!(
            msg.message,
            CHANGED | SELECT | SELECTION | WM_CONTEXTMENU | WM_RBUTTONUP
        )
    {
        Outcome::Handled
    } else {
        Outcome::Pass
    }
}

fn edit_command(edit: HWND, cmd: Cmd) {
    match cmd {
        Cut => {
            send(edit, WM_CUT, 0, 0);
        }
        Copy => {
            send(edit, WM_COPY, 0, 0);
        }
        Paste => {
            send(edit, EM_PASTESPECIAL, 13, 0);
        }
        SelectAll => {
            send(edit, EM_SETSEL, 0, -1);
        }
        _ => {}
    }
}

fn frame_hit(w: i32, h: i32, x: i32, y: i32, maximized: bool) -> u32 {
    if !maximized {
        let edge = match (x < 5, x >= w - 5, y < 5, y >= h - 5) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => 0,
        };
        if edge != 0 {
            return edge;
        }
    }
    if y < HEADER && hit(w, h, x, y).is_none() {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

pub(super) unsafe fn message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let scale = VIEW.with(|v| v.borrow().scale.max(0.5));
    let to_dip = |i: i32| (i as f32 / scale).floor() as i32;
    match m {
        WM_NCCALCSIZE => return Some(LRESULT(0)),
        WM_NCHITTEST => {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).ok()?;
            let x = to_dip(l.0 as i16 as i32 - r.left);
            let y = to_dip((l.0 >> 16) as i16 as i32 - r.top);
            return Some(LRESULT(frame_hit(
                to_dip(r.right - r.left),
                to_dip(r.bottom - r.top),
                x,
                y,
                IsZoomed(h).as_bool(),
            ) as isize));
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(l.0 as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT {
                x: px(MIN_WIDTH, scale),
                y: px(MIN_HEIGHT, scale),
            };
            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let r = mi.rcWork;
                info.ptMaxPosition = POINT {
                    x: r.left - mi.rcMonitor.left,
                    y: r.top - mi.rcMonitor.top,
                };
                info.ptMaxSize = POINT {
                    x: r.right - r.left,
                    y: r.bottom - r.top,
                };
            }
        }
        WM_SIZE if w.0 != SIZE_MINIMIZED as usize => {
            let mut rect = RECT::default();
            GetClientRect(h, &mut rect).ok()?;
            VIEW.with(|v| {
                let mut v = v.borrow_mut();
                v.width = to_dip(rect.right);
                v.height = to_dip(rect.bottom);
                v.editor.maximized = w.0 == SIZE_MAXIMIZED as usize;
            });
            if let Ok(edit) = GetDlgItem(Some(h), INPUT_ID as i32) {
                let b = body(rect, scale);
                let _ = MoveWindow(
                    edit,
                    b.left,
                    b.top,
                    (b.right - b.left).max(1),
                    (b.bottom - b.top).max(1),
                    true,
                );
            }
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_DPICHANGED => {
            let next = (w.0 & 0xffff) as f32 / 96.;
            let fonts = make_fonts(next);
            let old = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                v.scale = next;
                std::mem::replace(&mut v.fonts, fonts)
            });
            let r = *(l.0 as *const RECT);
            let _ = SetWindowPos(
                h,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            for f in old {
                if !f.is_invalid() {
                    let _ = DeleteObject(f.into());
                }
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if VIEW.with(|v| v.borrow_mut().editor.pressed.take().is_some()) {
                let _ = InvalidateRect(Some(h), None, false);
            }
            if m == WM_CANCELMODE {
                return None;
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let x = to_dip(l.0 as i16 as i32);
            let y = to_dip((l.0 >> 16) as i16 as i32);
            let button = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                v.editor.keyboard = None;
                let next = hit(v.width, v.height, x, y);
                if m == WM_LBUTTONDOWN {
                    v.editor.pressed = next;
                    return next.is_some();
                }
                if v.editor.pressed.take() == next && next.is_some() {
                    v.editor.clicked = next;
                    return true;
                }
                false
            });
            // Mouse capture is synchronous and may re-enter the window
            // procedure. Release the RefCell borrow before changing capture.
            if m == WM_LBUTTONDOWN && button {
                let _ = SetCapture(h);
            } else if m == WM_LBUTTONUP {
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                if button {
                    let _ = PostMessageW(Some(h), SELECT, w, l);
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_NOTIFY if l.0 != 0 => {
            let hdr = &*(l.0 as *const NMHDR);
            if hdr.idFrom == INPUT_ID && hdr.code == EN_SELCHANGE {
                let _ = PostMessageW(Some(h), SELECTION, WPARAM(0), LPARAM(0));
            }
        }
        WM_DRAWITEM | WM_MEASUREITEM => return menu::message(m, l),
        WM_SETFOCUS => {
            if let Ok(edit) = GetDlgItem(Some(h), INPUT_ID as i32) {
                let _ = SetFocus(Some(edit));
            }
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
