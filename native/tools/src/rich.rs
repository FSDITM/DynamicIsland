//! Windows RichEdit. Сохраняем RTF без вложенных объектов и отдельно
//! исходный текст для переноса или восстановления.
use crate::Document;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::mem::size_of;
use windows::{
    core::{w, HSTRING, PWSTR},
    Win32::{
        Foundation::*,
        UI::{
            Controls::{RichEdit::*, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL},
            WindowsAndMessaging::*,
        },
    },
};

fn msg(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}
fn ptr<T>(v: &mut T) -> isize {
    std::ptr::from_mut(v) as isize
}

unsafe extern "system" fn write_data(
    cookie: usize,
    data: *mut u8,
    len: i32,
    written: *mut i32,
) -> u32 {
    if len < 0 || data.is_null() || written.is_null() {
        return 1;
    }
    let bytes = &mut *(cookie as *mut Vec<u8>);
    if bytes.len() + len as usize > 32 * 1024 * 1024 {
        return 1;
    }
    bytes.extend_from_slice(std::slice::from_raw_parts(data, len as usize));
    *written = len;
    0
}
unsafe extern "system" fn read_data(
    cookie: usize,
    data: *mut u8,
    len: i32,
    written: *mut i32,
) -> u32 {
    if len < 0 || data.is_null() || written.is_null() {
        return 1;
    }
    let buf = &mut *(cookie as *mut &[u8]);
    let n = (len as usize).min(buf.len());
    std::ptr::copy_nonoverlapping(buf.as_ptr(), data, n);
    *buf = &buf[n..];
    *written = n as i32;
    0
}

pub fn save(h: HWND, doc: &mut Document) -> Result<(), String> {
    let mut bytes = Vec::<u8>::new();
    let mut stream = EDITSTREAM {
        dwCookie: ptr(&mut bytes) as usize,
        dwError: 0,
        pfnCallback: Some(write_data),
    };
    msg(h, EM_STREAMOUT, SF_RTFNOOBJS as usize, ptr(&mut stream));
    if stream.dwError != 0 || bytes.is_empty() {
        return Err("Не удалось прочитать форматирование заметки".into());
    }
    let plain = text(h)?;
    doc.plain = plain;
    doc.rtf = STANDARD.encode(bytes);
    Ok(())
}
pub(crate) fn text(h: HWND) -> Result<String, String> {
    let mut query = GETTEXTLENGTHEX {
        flags: GTL_NUMCHARS | GTL_PRECISE,
        codepage: 1200,
    };
    let n = msg(h, EM_GETTEXTLENGTHEX, ptr(&mut query) as usize, 0);
    if !(0..=4194304).contains(&n) {
        return Err("Слишком длинная заметка".into());
    }
    let mut buf = vec![0u16; n as usize + 1];
    let mut get = GETTEXTEX {
        cb: (buf.len() * 2) as u32,
        codepage: 1200,
        ..Default::default()
    };
    let got = msg(
        h,
        EM_GETTEXTEX,
        ptr(&mut get) as usize,
        buf.as_mut_ptr() as isize,
    );
    if got < 0 || got > n || got == 0 && n != 0 {
        return Err("Текст заметки недоступен".into());
    }
    String::from_utf16(&buf[..got as usize])
        .map(|s| s.replace('\r', "\n"))
        .map_err(|e| e.to_string())
}

pub fn init(h: HWND, doc: &Document) -> Result<(), String> {
    if doc.plain.len() > 4 * 1024 * 1024 || doc.plain.contains('\0') {
        return Err("Текст слишком длинный или содержит нулевой символ".into());
    }
    msg(h, EM_EXLIMITTEXT, 0, 4194304);
    msg(h, EM_SETBKGNDCOLOR, 0, 0x0d0f10);
    let mut base = CHARFORMAT2W::default();
    base.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
    base.Base.dwMask = CFM_COLOR | CFM_SIZE | CFM_FACE;
    base.Base.crTextColor = COLORREF(0xe6edf0);
    base.Base.yHeight = 225;
    base.Base.szFaceName[..5].copy_from_slice(&[82, 117, 98, 105, 107]);
    msg(h, EM_SETCHARFORMAT, SCF_DEFAULT as usize, ptr(&mut base));
    let mut loaded = false;
    if let Ok(bytes) = STANDARD.decode(&doc.rtf) {
        if bytes.starts_with(b"{\\rtf") {
            let mut data = bytes.as_slice();
            let mut stream = EDITSTREAM {
                dwCookie: ptr(&mut data) as usize,
                dwError: 0,
                pfnCallback: Some(read_data),
            };
            msg(h, EM_STREAMIN, SF_RTF as usize, ptr(&mut stream));
            loaded = stream.dwError == 0 && text(h)? == doc.plain;
        }
    }
    if !loaded {
        let plain = doc.plain.replace("\r\n", "\n").replace('\n', "\r");
        unsafe {
            SetWindowTextW(h, &HSTRING::from(&plain)).map_err(|e| e.to_string())?;
        }
        if text(h)? != plain.replace('\r', "\n") {
            return Err("Редактор не смог загрузить весь текст".into());
        }
        if !doc.xaml.is_empty() {
            import_xaml(h, &doc.xaml, &plain)
        }
    }
    msg(h, EM_SETSEL, usize::MAX, -1);
    msg(h, EM_SCROLLCARET, 0, 0);
    msg(h, windows::Win32::UI::Controls::EM_SETMODIFY, 0, 0);
    msg(h, EM_SETEVENTMASK, 0, ENM_CHANGE as isize);
    Ok(())
}

// Импортируем только текстовые стили из старого документа. WPF-разметка
// никогда не выполняется и не получает доступа к файловой системе.
fn import_xaml(h: HWND, xaml: &str, plain: &str) {
    if xaml.len() > 8 * 1024 * 1024 {
        return;
    }
    let Ok(doc) = roxmltree::Document::parse_with_options(
        xaml,
        roxmltree::ParsingOptions {
            nodes_limit: 40000,
            ..Default::default()
        },
    ) else {
        return;
    };
    let mut rem = plain;
    let mut start = 0;
    for node in doc.descendants().filter(|n| n.is_text()).take(20000) {
        let Some(piece) = node.text().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let Some(offset) = rem.find(piece) else { break };
        start += rem[..offset].encode_utf16().count();
        let end = start + piece.encode_utf16().count();
        rem = &rem[offset + piece.len()..];
        let mut fmt = CHARFORMAT2W::default();
        fmt.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
        for parent in node.ancestors().take(32) {
            if parent.attribute("FontWeight") == Some("Bold") || parent.tag_name().name() == "Bold"
            {
                fmt.Base.dwMask |= CFM_BOLD;
                fmt.Base.dwEffects |= CFE_BOLD
            }
            if parent.attribute("FontStyle") == Some("Italic")
                || parent.tag_name().name() == "Italic"
            {
                fmt.Base.dwMask |= CFM_ITALIC;
                fmt.Base.dwEffects |= CFE_ITALIC
            }
            if parent.attribute("TextDecorations") == Some("Strikethrough") {
                fmt.Base.dwMask |= CFM_STRIKEOUT;
                fmt.Base.dwEffects |= CFE_STRIKEOUT
            }
            if parent
                .attribute("Background")
                .is_some_and(|s| s.ends_with("FFD60A"))
            {
                fmt.Base.dwMask |= CFM_BACKCOLOR;
                fmt.crBackColor = COLORREF(0x12507d)
            }
        }
        if fmt.Base.dwMask.0 != 0 {
            msg(h, EM_SETSEL, start, end as isize);
            msg(h, EM_SETCHARFORMAT, SCF_SELECTION as usize, ptr(&mut fmt));
        }
        start = end;
    }
}

pub fn format(h: HWND, which: usize) {
    match which {
        0..=3 => {
            let mut style = CHARFORMAT2W::default();
            style.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
            msg(h, EM_GETCHARFORMAT, SCF_SELECTION as usize, ptr(&mut style));
            let mask = [CFM_BOLD, CFM_ITALIC, CFM_STRIKEOUT, CFM_BACKCOLOR][which];
            style.Base.dwMask = mask;
            style.Base.dwEffects = CFE_EFFECTS(style.Base.dwEffects.0 ^ mask.0);
            style.crBackColor = COLORREF(0x12507d);
            msg(h, EM_SETCHARFORMAT, SCF_SELECTION as usize, ptr(&mut style));
        }
        4..=5 => {
            let mut style = PARAFORMAT::default();
            style.cbSize = size_of::<PARAFORMAT>() as u32;
            msg(h, EM_GETPARAFORMAT, 0, ptr(&mut style));
            let target = if which == 4 { PFN_BULLET } else { PFN_ARABIC };
            style.dwMask = PFM_NUMBERING | PFM_OFFSET;
            style.dxOffset = if style.wNumbering == target { 0 } else { 320 };
            style.wNumbering = if style.wNumbering == target {
                PARAFORMAT_NUMBERING(0)
            } else {
                target
            };
            msg(h, EM_SETPARAFORMAT, 0, ptr(&mut style));
        }
        6 => {
            task(h, true);
        }
        _ => {}
    }
}

/// Границы абзаца вокруг позиции: перенос строки по ширине окна абзац не делит.
pub(crate) fn paragraph(text: &[u16], at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let start = text[..at]
        .iter()
        .rposition(|&c| c == 10)
        .map_or(0, |i| i + 1);
    let end = text[at..]
        .iter()
        .position(|&c| c == 10)
        .map_or(text.len(), |i| at + i);
    (start, end)
}

pub fn task(h: HWND, insert: bool) -> bool {
    let mut sel = CHARRANGE::default();
    msg(h, EM_EXGETSEL, 0, ptr(&mut sel));
    let Ok(all) = text(h) else { return false };
    let all = all.encode_utf16().collect::<Vec<_>>();
    let (start, end) = paragraph(&all, sel.cpMin.max(0) as usize);
    let (start, end) = (start as i32, end as isize);
    if !insert && (sel.cpMin > start + 1 || sel.cpMin != sel.cpMax) {
        return false;
    }
    let mut buf = [0u16; 4];
    let mut range = TEXTRANGEW {
        chrg: CHARRANGE {
            cpMin: start,
            cpMax: start + 1,
        },
        lpstrText: PWSTR(buf.as_mut_ptr()),
    };
    msg(h, EM_GETTEXTRANGE, 0, ptr(&mut range));
    let current = buf[0];
    let (replace, len) = if current == 0x2610 {
        (w!("☑"), 1)
    } else if current == 0x2611 {
        (w!("☐"), 1)
    } else if insert {
        (w!("☐ "), 0)
    } else {
        return false;
    };
    msg(h, EM_SETSEL, start as usize, (start + len) as isize);
    msg(h, EM_REPLACESEL, 1, replace.0 as isize);
    if len == 1 {
        if end - start as isize > 1 {
            msg(h, EM_SETSEL, (start + 1) as usize, end);
            let mut style = CHARFORMAT2W::default();
            style.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
            style.Base.dwMask = CFM_STRIKEOUT;
            if current == 0x2610 {
                style.Base.dwEffects = CFE_STRIKEOUT;
            }
            msg(h, EM_SETCHARFORMAT, SCF_SELECTION as usize, ptr(&mut style));
        }
        msg(h, EM_EXSETSEL, 0, ptr(&mut sel));
    }
    true
}
