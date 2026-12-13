use crate::{fail, Res};
use windows::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub fn all() -> Self {
        unsafe {
            Self {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        }
    }
    pub fn bounds(self) -> Self {
        Self { x: 0, y: 0, ..self }
    }
    pub fn crop(self, a: (i32, i32), b: (i32, i32)) -> Self {
        let x = a.0.min(b.0).clamp(self.x, self.x + self.w);
        let y = a.1.min(b.1).clamp(self.y, self.y + self.h);
        Self {
            x,
            y,
            w: a.0.max(b.0).clamp(x, self.x + self.w) - x,
            h: a.1.max(b.1).clamp(y, self.y + self.h) - y,
        }
    }
}
/// top-down BGRA, ресурсы GDI принадлежат одному потоку.
pub struct Frame {
    pub dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    ptr: *mut u8,
    pub w: i32,
    pub h: i32,
}
impl Frame {
    pub fn new(w: i32, h: i32) -> Res<Self> {
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 64_000_000 {
            return Err("Слишком большая область".into());
        }
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err("Нет контекста изображения".into());
            }
            let mut p = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut p, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(fail(e));
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            let frame = Self {
                dc,
                bitmap,
                previous,
                ptr: p.cast(),
                w,
                h,
            };
            if p.is_null() || previous.is_invalid() {
                return Err("Ошибка выделения кадра".into());
            }
            Ok(frame)
        }
    }
    pub fn capture(&mut self, area: Area, cursor: bool) -> Res<()> {
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("Экран недоступен".into());
            }
            let result = BitBlt(
                self.dc,
                0,
                0,
                self.w,
                self.h,
                Some(screen),
                area.x,
                area.y,
                SRCCOPY | CAPTUREBLT,
            );
            ReleaseDC(None, screen);
            result.map_err(fail)?;
            if cursor {
                let mut c = CURSORINFO {
                    cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                    ..Default::default()
                };
                let mut icon = ICONINFO::default();
                if GetCursorInfo(&mut c).is_ok()
                    && c.flags == CURSOR_SHOWING
                    && GetIconInfo(HICON(c.hCursor.0), &mut icon).is_ok()
                {
                    let _ = DrawIconEx(
                        self.dc,
                        c.ptScreenPos.x - area.x - icon.xHotspot as i32,
                        c.ptScreenPos.y - area.y - icon.yHotspot as i32,
                        HICON(c.hCursor.0),
                        0,
                        0,
                        0,
                        None,
                        DI_NORMAL,
                    );
                    for b in [icon.hbmColor, icon.hbmMask] {
                        if !b.is_invalid() {
                            let _ = DeleteObject(b.into());
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn bytes(&self) -> &[u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.ptr, (self.w * self.h * 4) as usize)
        }
    }
    pub fn pixels(&mut self) -> &mut [u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.ptr, (self.w * self.h * 4) as usize)
        }
    }
    pub fn rgba(&self) -> image::RgbaImage {
        let mut data = self.bytes().to_vec();
        for p in data.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255
        }
        image::RgbaImage::from_raw(self.w as u32, self.h as u32, data).unwrap()
    }
    pub fn copy(&self, r: Area) -> Res<Frame> {
        let target = Self::new(r.w, r.h)?;
        unsafe { BitBlt(target.dc, 0, 0, r.w, r.h, Some(self.dc), r.x, r.y, SRCCOPY) }
            .map_err(fail)?;
        Ok(target)
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
#[test]
fn reverse_crop_cross_monitor() {
    let area = Area {
        x: -1920,
        y: 0,
        w: 3840,
        h: 1080,
    };
    assert_eq!(
        area.crop((2400, 800), (-20, -2)),
        Area {
            x: -20,
            y: 0,
            w: 1940,
            h: 800
        }
    );
}
