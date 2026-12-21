//! Only translate the app's two reserved colours. Other RTF colours are user data.
//! TOM works on ranges without moving the caret or overwriting mixed formatting.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use windows::core::Interface;

impl Theme {
    pub(in crate::windows_ui) fn paper(self) -> COLORREF {
        self.tone(0x232325, 0xffffff)
    }
    pub(in crate::windows_ui) fn ink(self) -> COLORREF {
        self.tone(0xf0ede6, 0x1d1d21)
    }
    pub(super) fn marker(self) -> COLORREF {
        self.tone(0x7d5012, 0xffe589)
    }
}

unsafe fn translate(edit: HWND, theme: Theme) -> windows::core::Result<()> {
    let mut ole: Option<IRichEditOle> = None;
    send(edit, EM_GETOLEINTERFACE, 0, ptr(&mut ole));
    let ole = ole.ok_or_else(windows::core::Error::from_thread)?;
    let document: ITextDocument = ole.cast()?;
    let was_dirty = send(edit, EM_GETMODIFY, 0, 0);
    let events = send(edit, EM_SETEVENTMASK, 0, 0);
    let frozen = document.Freeze().is_ok();
    let suspended = document.Undo(tomSuspend.0).is_ok();
    let result = (|| -> windows::core::Result<()> {
        if !suspended {
            return Err(windows::core::Error::from_thread());
        }
        let range = document.Range(0, 0)?;
        let end = range.GetStoryLength()?;
        let mut start = 0;
        let old = Theme(!theme.0);
        while start < end {
            range.SetRange(start, start)?;
            range.MoveEnd(tomCharFormat.0, 1)?;
            let next = range.GetEnd()?;
            if next <= start {
                break;
            }
            let font = range.GetFont()?;
            if font.GetForeColor()? == old.ink().0 as i32 {
                font.SetForeColor(theme.ink().0 as i32)?;
            }
            if font.GetBackColor()? == old.marker().0 as i32 {
                font.SetBackColor(theme.marker().0 as i32)?;
            }
            start = next;
        }
        let mut fmt = CHARFORMAT2W::default();
        fmt.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
        fmt.Base.dwMask = CFM_COLOR;
        fmt.Base.crTextColor = theme.ink();
        send(edit, EM_SETCHARFORMAT, SCF_DEFAULT as usize, ptr(&mut fmt));
        Ok(())
    })();
    if suspended {
        let _ = document.Undo(tomResume.0);
    }
    send(edit, EM_SETMODIFY, was_dirty as usize, 0);
    send(edit, EM_SETEVENTMASK, 0, events);
    if frozen {
        let _ = document.Unfreeze();
    }
    result
}

pub(in crate::windows_ui) unsafe fn apply_paper(edit: HWND, theme: Theme) {
    let effective = if translate(edit, theme).is_ok() {
        theme
    } else {
        Theme(false)
    };
    send(edit, EM_SETBKGNDCOLOR, 0, effective.paper().0 as isize);
}

// RichEdit emits ASCII colour tables. Rewrite only these entries, never the
// body (which may contain arbitrary text or binary data) or the live selection.
fn canonical(rtf: &[u8]) -> Option<Vec<u8>> {
    let start = rtf.windows(10).position(|w| w == b"{\\colortbl")?;
    let end = start + rtf[start..].iter().position(|&b| b == b'}')?;
    let colors = std::str::from_utf8(&rtf[start..end]).ok()?;
    let adjusted = colors
        .replace(r"\red29\green29\blue33;", r"\red240\green237\blue230;")
        .replace(r"\red255\green229\blue137;", r"\red125\green80\blue18;");
    if adjusted == colors {
        return None;
    }
    Some([&rtf[..start], adjusted.as_bytes(), &rtf[end..]].concat())
}

pub(super) fn save(edit: HWND, doc: &mut Document) -> Result<(), String> {
    rich::save(edit, doc)?;
    if let Some(bytes) = STANDARD.decode(&doc.rtf).ok().and_then(|b| canonical(&b)) {
        doc.rtf = STANDARD.encode(bytes);
    }
    Ok(())
}
