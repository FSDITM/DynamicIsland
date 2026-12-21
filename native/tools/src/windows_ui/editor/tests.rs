use super::*;
use windows::Win32::UI::Controls::{EM_EMPTYUNDOBUFFER, EM_REPLACESEL};

#[test]
fn editor_hits_match_chrome_at_all_sizes() {
    for w in [MIN_WIDTH, 528, 628, 1100] {
        let controls = cells(w, 480).collect::<Vec<_>>();
        for (i, (cmd, b)) in controls.iter().enumerate() {
            let (x, y) = (b.0 + b.2 / 2, b.1 + b.3 / 2);
            assert_eq!(hit(w, 480, x, y), Some(*cmd));
            assert_eq!(frame_hit(w, 480, x, y, false), HTCLIENT);
            for (_, other) in &controls[i + 1..] {
                assert!(
                    b.0 + b.2 <= other.0
                        || other.0 + other.2 <= b.0
                        || b.1 + b.3 <= other.1
                        || other.1 + other.3 <= b.1,
                    "{cmd:?} {b:?} {other:?}"
                );
            }
        }
        assert_eq!(frame_hit(w, 480, 180, 22, false), HTCAPTION);
        assert_eq!(frame_hit(w, 480, 1, 478, false), HTBOTTOMLEFT);
    }
}
#[test]
fn menus_preserve_custom_folders_and_keyboard_shortcuts() {
    let folders = menu::folders(
        "Проект",
        ["Дом".into(), "Идеи".into(), "Проект".into(), "Дом".into()],
    );
    assert_eq!(folders.len(), 5);
    assert_eq!(folders.iter().filter(|row| row.checked).count(), 1);
    assert_eq!(folders.last().unwrap().label, "Проект");
    assert_eq!(shortcut(66, true, false, false), Some(Bold));
    assert_eq!(shortcut(66, true, false, true), None);
    assert_eq!(shortcut(46, true, true, false), Some(Delete));
    assert_eq!(shortcut(46, false, false, false), None);
    assert_eq!(shortcut(VK_F10.0 as usize, false, false, false), Some(More));
    let state = State::default();
    let rows = menu::more(&state);
    assert!(
        !rows
            .iter()
            .find(|r| r.action == Some(Undo))
            .unwrap()
            .enabled
    );
}
#[test]
fn keyboard_visits_enabled_actions_and_escape_returns_to_the_caret() {
    let mut s = State {
        zoom: 100,
        ..Default::default()
    };
    assert_eq!(navigate(&mut s, VK_F6.0 as usize, false), Some(None));
    assert_eq!(s.keyboard, Some(Folders));
    navigate(&mut s, VK_RIGHT.0 as usize, false);
    assert_eq!(s.keyboard, Some(Bold));
    assert_eq!(
        navigate(&mut s, VK_RETURN.0 as usize, false),
        Some(Some(Bold))
    );
    assert!(s.keyboard.is_none());
    navigate(&mut s, VK_F6.0 as usize, false);
    navigate(&mut s, VK_TAB.0 as usize, true);
    assert_eq!(s.keyboard, Some(Larger));
    assert_eq!(navigate(&mut s, VK_ESCAPE.0 as usize, false), Some(None));
    assert!(s.keyboard.is_none());
}

struct HiddenEdit(HWND);
impl Drop for HiddenEdit {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
            CoUninitialize();
        }
    }
}
unsafe fn edit(doc: &Document, w: i32, h: i32) -> HiddenEdit {
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
    static LOAD: Once = Once::new();
    LOAD.call_once(|| {
        LoadLibraryExW(w!("Msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap();
        for bytes in [
            include_bytes!(
                "../../../../../src/DynamicIsland.App/Resources/Fonts/Rubik-Regular.ttf"
            )
            .as_slice(),
            include_bytes!(
                "../../../../../src/DynamicIsland.App/Resources/Fonts/Rubik-SemiBold.ttf"
            )
            .as_slice(),
        ] {
            let mut n = 0;
            AddFontMemResourceEx(bytes.as_ptr().cast(), bytes.len() as u32, None, &mut n);
        }
    });
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("RICHEDIT50W"),
        w!(""),
        WS_POPUP | WINDOW_STYLE((ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32),
        0,
        0,
        w,
        h,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    rich::init(hwnd, doc).unwrap();
    HiddenEdit(hwnd)
}

fn colors(edit: HWND) -> (COLORREF, COLORREF) {
    let mut fmt = CHARFORMAT2W::default();
    fmt.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
    send(
        edit,
        EM_GETCHARFORMAT,
        SCF_SELECTION as usize,
        ptr(&mut fmt),
    );
    (fmt.Base.crTextColor, fmt.crBackColor)
}
#[test]
fn real_richedit_preserves_selection_undo_and_legacy_rtf() {
    unsafe {
        let mut doc = Document {
            plain: "Первая строка\nВторой абзац".into(),
            ..Default::default()
        };
        let control = edit(&doc, 500, 300);
        let h = control.0;
        send(h, EM_SETSEL, 0, 6);
        for cmd in [Bold, Italic, Underline, Strike, Marker] {
            format(h, cmd, Theme(false));
        }
        assert_eq!(
            selected(h).styles,
            [true, true, true, true, true, false, false]
        );
        let before = rich::text(h).unwrap();
        let original = colors(h);
        assert_eq!(original, (Theme(false).ink(), Theme(false).marker()));
        send(h, EM_SETMODIFY, 0, 0);
        apply_paper(h, Theme(true));
        assert_eq!(selected(h).length, 6);
        assert_eq!(send(h, EM_GETMODIFY, 0, 0), 0);
        assert_eq!(colors(h), (Theme(true).ink(), Theme(true).marker()));
        assert_eq!(rich::text(h).unwrap(), before);
        paper::save(h, &mut doc).unwrap();
        assert_eq!(doc.plain, before);
        let reload = edit(&doc, 500, 300);
        send(reload.0, EM_SETSEL, 0, 6);
        assert_eq!(
            selected(reload.0).styles,
            [true, true, true, true, true, false, false]
        );
        assert_eq!(colors(reload.0), original);
        send(h, EM_SETSEL, 6, 6);
        send(h, EM_EMPTYUNDOBUFFER, 0, 0);
        send(h, EM_REPLACESEL, 1, w!("!").0 as isize);
        apply_paper(h, Theme(false));
        assert_ne!(send(h, EM_UNDO, 0, 0), 0);
        assert_eq!(rich::text(h).unwrap(), before);
        assert_ne!(send(h, EM_REDO, 0, 0), 0);
        assert!(rich::text(h).unwrap().starts_with("Первая!"));
    }
}

#[test]
fn empty_draft_protects_the_clipboard_and_can_still_be_closed() {
    let mut state = State::default();
    assert!(state.enabled(Close));
    for action in [CopyText, SelectAll, Delete] {
        assert!(!state.enabled(action));
    }
    unsafe {
        let control = edit(&Document::default(), 300, 160);
        send(control.0, EM_REPLACESEL, 1, w!("Строка").0 as isize);
        state.selection = selected(control.0);
        for action in [CopyText, SelectAll, Delete] {
            assert!(state.enabled(action));
        }
        send(control.0, EM_SETSEL, 0, -1);
        send(control.0, EM_REPLACESEL, 1, w!("").0 as isize);
        state.selection = selected(control.0);
        assert!(!state.enabled(CopyText));
        state.saved_once = true;
        assert!(state.enabled(Delete));
    }
}

#[test]
fn new_note_in_light_theme_uses_dark_ink() {
    unsafe {
        let control = edit(&Document::default(), 300, 160);
        apply_paper(control.0, Theme(true));
        send(control.0, EM_REPLACESEL, 1, w!("Текст").0 as isize);
        send(control.0, EM_SETSEL, 0, 5);
        assert_eq!(colors(control.0).0, Theme(true).ink());
    }
}

fn save_png(name: &str, w: i32, h: i32, bytes: &[u8]) {
    let Some(dir) = std::env::var_os("DI_NOTE_TEST_IMAGES") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let file =
        std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let rgb = bytes
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect::<Vec<_>>();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgb)
        .unwrap();
}

#[test]
fn render_synthetic_editor_and_popup_without_desktop_capture() {
    unsafe {
        for (label, scale, light, width) in [
            ("dark", 1., false, 628),
            ("light", 1., true, 628),
            ("narrow", 1.25, false, MIN_WIDTH),
            ("dark-125", 1.25, false, 628),
            ("light-125", 1.25, true, 628),
        ] {
            let doc=Document{
                plain:"Выходные в горах\n\nПятница, 18 октября\nВстретиться у вокзала к 19:30. С билетом можно сразу пройти к поезду.\n\nВзять с собой\n☑  Термос и чай\n☐  Фонарик и зарядку\n☐  Карту маршрута".into(),
                folder:"Идеи".into(),..Default::default()
            };
            let mut v = View {
                note: true,
                theme: Theme(light),
                scale,
                width,
                height: 494,
                fonts: make_fonts(scale),
                save: SaveState::Saved,
                ..Default::default()
            };
            v.editor.folder = doc.folder.clone();
            v.editor.zoom = 100;
            v.editor.pinned = true;
            v.editor.summary(&doc);
            let area = v.rect(0, 0, width, v.height);
            let b = body(area, scale);
            let control = edit(&doc, b.right - b.left, b.bottom - b.top);
            let h = control.0;
            // A memory DC always uses the runner's DPI. Match the note's
            // requested physical pixel size independently of that default.
            let dpi = GetDpiForWindow(h);
            send(h, EM_SETZOOM, px(96, scale) as usize, dpi.max(1) as isize);
            for text in [
                "Выходные в горах",
                "Взять с собой",
                "Пятница, 18 октября",
                "19:30",
            ] {
                let pos = doc.plain[..doc.plain.find(text).unwrap()]
                    .encode_utf16()
                    .count();
                send(
                    h,
                    EM_SETSEL,
                    pos,
                    (pos + text.encode_utf16().count()) as isize,
                );
                format(h, if text == "19:30" { Marker } else { Bold }, Theme(false));
            }
            apply_paper(h, v.theme);
            send(h, EM_SETSEL, 2, 2);
            v.editor.selection = selected(h);
            assert!(v.editor.selection.styles[0]);
            let (w, hg) = (area.right, area.bottom);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -hg,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut pixels = std::ptr::null_mut();
            let bmp =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut pixels, None, 0).unwrap();
            let old = SelectObject(dc, bmp.into());
            let draw = |v: &View| {
                paint(v, dc);
                let saved = SaveDC(dc);
                let _ = SetViewportOrgEx(dc, b.left, b.top, None);
                send(h, WM_PRINTCLIENT, dc.0 as usize, PRF_CLIENT as isize);
                let _ = RestoreDC(dc, saved);
            };
            let snapshot = |name: &str| {
                let _ = GdiFlush();
                let bytes = std::slice::from_raw_parts(pixels.cast::<u8>(), (w * hg * 4) as usize);
                let mut ink = 0;
                for y in b.top..b.bottom {
                    for x in b.left..b.right {
                        let value = bytes[(4 * (y * w + x)) as usize];
                        ink += usize::from(if light { value < 100 } else { value > 155 });
                    }
                }
                save_png(name, w, hg, bytes);
                assert!(ink > 300, "RichEdit не нарисовал текст: {ink}");
            };
            draw(&v);
            snapshot(label);
            for (name, rows, left, top, width, hover) in [
                (
                    "menu",
                    menu::more(&v.editor),
                    width - 137 - menu::WIDTH,
                    45,
                    menu::WIDTH,
                    CopyText,
                ),
                (
                    "folders",
                    menu::folders("Идеи", ["Поездки".into(), "Планы на весну".into()]),
                    12,
                    45,
                    menu::FOLDER_WIDTH,
                    Move(3),
                ),
                (
                    "context",
                    menu::context_rows(&v.editor),
                    width - menu::WIDTH - 39,
                    166,
                    menu::WIDTH,
                    Paste,
                ),
            ] {
                draw(&v);
                let left = px(left, scale);
                let mut y = px(top, scale);
                let right = left + px(width, scale);
                for row in rows {
                    let bottom = y + px(
                        if row.action.is_none() {
                            menu::SEP_H
                        } else {
                            menu::ROW_H
                        },
                        scale,
                    );
                    assert!(left >= 0 && right <= w && bottom < hg);
                    menu::paint_row(
                        &v,
                        dc,
                        RECT {
                            left,
                            right,
                            top: y,
                            bottom,
                        },
                        &row,
                        row.action == Some(hover),
                    );
                    y = bottom;
                }
                snapshot(&format!("{label}-{name}"));
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            for font in v.fonts {
                let _ = DeleteObject(font.into());
            }
        }
    }
}
