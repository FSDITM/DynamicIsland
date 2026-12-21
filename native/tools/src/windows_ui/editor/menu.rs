//! Windows owns dismissal, accessibility, submenus and arrow-key navigation.
//! Custom rows use the same colours, icons and metrics as the editor frame.
use super::*;
use windows::{
    core::PWSTR,
    Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
};

pub(super) const WIDTH: i32 = 326;
pub(super) const FOLDER_WIDTH: i32 = 235;
pub(super) const ROW_H: i32 = 35;
pub(super) const SEP_H: i32 = 9;

#[derive(Clone)]
pub(super) struct Row {
    pub(super) action: Option<Cmd>,
    pub(super) label: String,
    pub(super) shortcut: &'static str,
    pub(super) enabled: bool,
    pub(super) checked: bool,
}

fn commands(state: &State, actions: &[Option<Cmd>]) -> Vec<Row> {
    actions
        .iter()
        .map(|&action| {
            let (label, key) = action.map_or(("", ""), |a| state.description(a));
            Row {
                action,
                label: label.into(),
                shortcut: key,
                enabled: action.is_some_and(|c| state.enabled(c)),
                checked: action.is_some_and(|a| state.active(a)),
            }
        })
        .collect()
}

pub(super) fn more(state: &State) -> Vec<Row> {
    commands(
        state,
        &[
            Some(New),
            Some(Save),
            Some(CopyText),
            None,
            Some(Undo),
            Some(Redo),
            Some(SelectAll),
            Some(Clear),
            None,
            Some(Pin),
            Some(Close),
            None,
            Some(Delete),
        ],
    )
}
pub(super) fn context_rows(state: &State) -> Vec<Row> {
    commands(
        state,
        &[
            Some(Undo),
            Some(Redo),
            None,
            Some(Cut),
            Some(Copy),
            Some(Paste),
            Some(SelectAll),
            None,
            Some(Clear),
        ],
    )
}

pub(super) fn folders(current: &str, names: impl IntoIterator<Item = String>) -> Vec<Row> {
    let mut list = FOLDERS.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut custom = names
        .into_iter()
        .chain([current.into()])
        .filter(|name| !name.trim().is_empty() && !FOLDERS.contains(&name.as_str()))
        .collect::<Vec<_>>();
    custom.sort();
    custom.dedup();
    list.extend(custom);
    list.into_iter()
        .enumerate()
        .map(|(i, name)| Row {
            action: Some(Move(i)),
            checked: name == current,
            label: name,
            shortcut: "",
            enabled: true,
        })
        .collect()
}

thread_local! {
    static ROWS:RefCell<Vec<Row>>=const{RefCell::new(Vec::new())};
}

pub(super) unsafe fn paint_row(v: &View, dc: HDC, r: RECT, row: &Row, selected: bool) {
    let pen = paint::Brush::new(v, dc);
    let p = |i| px(i, v.scale);
    let t = v.theme;
    // Distinguish the popover from the paper even without a DWM shadow.
    let panel = t.tone(0x2d2d31, 0xf7f7fa);
    pen.block(r, 0, panel);
    for x in [r.left, r.right - 1] {
        pen.block(
            RECT {
                left: x,
                right: x + 1,
                ..r
            },
            0,
            t.line(),
        );
    }
    let Some(cmd) = row.action else {
        let y = (r.top + r.bottom) / 2;
        pen.block(
            RECT {
                left: r.left + p(14),
                right: r.right - p(14),
                top: y,
                bottom: y + 1,
            },
            0,
            t.line(),
        );
        return;
    };
    if selected && row.enabled {
        pen.block(
            RECT {
                left: r.left + p(5),
                right: r.right - p(5),
                top: r.top + p(1),
                bottom: r.bottom - p(1),
            },
            8,
            if cmd == Delete {
                t.tone(0x48282c, 0xffe6e9)
            } else {
                t.selected()
            },
        );
    }
    let ink = if !row.enabled {
        t.tone(0x87878e, 0x93949c)
    } else if cmd == Delete {
        t.alert()
    } else {
        t.fg()
    };
    let icon = if cmd == Delete || !row.enabled {
        ink
    } else if selected || row.checked {
        t.accent()
    } else {
        t.muted()
    };
    let right = r.right - p(15);
    let shortcut = if row.checked && matches!(cmd, Move(_)) {
        "\u{e73e}"
    } else {
        row.shortcut
    };
    let size = if row.shortcut.is_empty() {
        if row.checked {
            p(29)
        } else {
            0
        }
    } else if row.shortcut.len() <= 6 {
        p(64)
    } else {
        p(101)
    };
    pen.icon(
        cmd,
        RECT {
            left: r.left + p(10),
            right: r.left + p(39),
            ..r
        },
        icon,
    );
    pen.text(
        RECT {
            left: r.left + p(44),
            right: right - size,
            ..r
        },
        &row.label,
        5,
        ink,
        DT_LEFT,
    );
    if !shortcut.is_empty() {
        let check = row.shortcut.is_empty();
        pen.text(
            RECT {
                left: right - size,
                right,
                ..r
            },
            shortcut,
            if check { 4 } else { 2 },
            if check {
                t.accent()
            } else if row.enabled {
                t.muted()
            } else {
                ink
            },
            DT_RIGHT,
        );
    }
}

pub(super) unsafe fn message(m: u32, l: LPARAM) -> Option<LRESULT> {
    if l.0 == 0 {
        return None;
    }
    ROWS.with(|rows| {
        let rows = rows.borrow();
        VIEW.with(|v| {
            let v = v.borrow();
            if m == WM_MEASUREITEM {
                let item = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
                if item.CtlType != ODT_MENU {
                    return None;
                }
                let row = rows.get(item.itemData.checked_sub(1)?)?;
                let width = if matches!(row.action, Some(Move(_))) {
                    FOLDER_WIDTH
                } else {
                    WIDTH
                };
                item.itemWidth = px(width, v.scale) as u32;
                item.itemHeight =
                    px(if row.action.is_none() { SEP_H } else { ROW_H }, v.scale) as u32;
            } else {
                let item = &*(l.0 as *const DRAWITEMSTRUCT);
                if item.CtlType != ODT_MENU {
                    return None;
                }
                let row = rows.get(item.itemData.checked_sub(1)?)?;
                paint_row(
                    &v,
                    item.hDC,
                    item.rcItem,
                    row,
                    item.itemState.0 & ODS_SELECTED.0 != 0,
                );
            }
            Some(LRESULT(1))
        })
    })
}

pub(super) unsafe fn popup(tool: &Tools, h: HWND, cmd: Cmd) -> Option<Cmd> {
    let (mut point, rows) = VIEW.with(|v| {
        let v = v.borrow();
        let b = cells(v.width, v.height)
            .find(|(command, _)| *command == cmd)?
            .1
            .rect(&v);
        let point = POINT {
            x: if cmd == Folders { b.left } else { b.right },
            y: b.bottom + px(5, v.scale),
        };
        let rows = if cmd == Folders {
            folders(
                &v.editor.folder,
                tool.0
                    .docs
                    .lock()
                    .unwrap()
                    .items
                    .iter()
                    .map(|doc| doc.folder.clone()),
            )
        } else {
            more(&v.editor)
        };
        Some((point, rows))
    })?;
    if !ClientToScreen(h, &mut point).as_bool() {
        return None;
    }
    let row = show(h, point, cmd == More, rows)?;
    if matches!(row.action, Some(Move(_))) {
        VIEW.with(|v| v.borrow_mut().editor.target = Some(row.label));
    }
    row.action
}

pub(super) unsafe fn context(h: HWND, edit: HWND, at: Option<POINT>) -> Option<Cmd> {
    let point = at.unwrap_or_else(|| {
        let mut pt = POINT::default();
        let _ = GetCaretPos(&mut pt);
        pt.y += 18;
        let _ = ClientToScreen(edit, &mut pt);
        pt
    });
    let rows = VIEW.with(|v| context_rows(&v.borrow().editor));
    show(h, point, false, rows)?.action
}

unsafe fn show(h: HWND, point: POINT, right: bool, rows: Vec<Row>) -> Option<Row> {
    let menu = CreatePopupMenu().ok()?;
    let brush = CreateSolidBrush(VIEW.with(|v| v.borrow().theme.paper()));
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND | MIM_STYLE,
        dwStyle: MNS_NOCHECK,
        hbrBack: brush,
        ..Default::default()
    };
    let _ = SetMenuInfo(menu, &info);
    let mut ok = true;
    for (i, row) in rows.iter().enumerate() {
        let mut title = row
            .label
            .replace('&', "&&")
            .encode_utf16()
            .chain([0])
            .collect::<Vec<_>>();
        let mut item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_ID | MIIM_DATA | MIIM_STATE | MIIM_FTYPE,
            fType: MFT_OWNERDRAW,
            fState: if row.enabled {
                MFS_ENABLED
            } else {
                MFS_DISABLED
            },
            wID: i as u32 + 1,
            dwItemData: i + 1,
            ..Default::default()
        };
        if row.checked {
            item.fState |= MFS_CHECKED;
        }
        if row.action.is_none() {
            item.fType |= MFT_SEPARATOR;
        } else {
            item.fMask |= MIIM_STRING;
            item.dwTypeData = PWSTR(title.as_mut_ptr());
        }
        if InsertMenuItemW(menu, u32::MAX, true, &item).is_err() {
            ok = false;
            break;
        }
    }
    let previous = ROWS.replace(rows);
    let id = if ok {
        let flags =
            TPM_RETURNCMD | TPM_RIGHTBUTTON | if right { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        TrackPopupMenu(menu, flags, point.x, point.y, None, h, None).0
    } else {
        0
    };
    let _ = DestroyMenu(menu);
    let _ = DeleteObject(brush.into());
    let rows = ROWS.replace(previous);
    let _ = InvalidateRect(Some(h), None, false);
    rows.into_iter()
        .nth((id as usize).checked_sub(1)?)
        .filter(|r| r.enabled)
}
