//! A DirectComposition window's region controls visibility and input together.
//! A non-activating layer just behind it carries the shadow outside the hit
//! region. In click-through mode the same layer also carries the compact body.
use crate::{
    config::Options,
    gpu::{Canvas, Rect},
    motion::Mode,
    platform::Stage,
};
use serde_json::Value;
use std::time::{Duration, Instant};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
            Imaging::*,
        },
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    },
};

pub fn requested(cfg: &Value, mode: Mode) -> bool {
    cfg.on("passThrough") && matches!(mode, Mode::Rest | Mode::Notch)
}

// Only the outline changes the shadow. A moving equalizer, the clock and
// playback progress should never require another UpdateLayeredWindow for it.
#[derive(Clone, Copy, PartialEq)]
pub struct Shadow {
    body: [f32; 4],
    radius: f32,
    strength: f32,
    bottom: bool,
    liquid: bool,
}

impl Shadow {
    pub fn new(cfg: &Value, r: Rect, fade: f32) -> Self {
        Self {
            body: [r.0, r.1, r.2, r.3],
            radius: cfg.n("cornerRadius").min(r.3 / 2.).min(r.2 / 2.),
            strength: cfg.n("shadowStrength").clamp(0., 2.)
                * cfg.n("opacity").clamp(0., 1.)
                * fade.clamp(0., 1.)
                * ((r.3 - 6.) / 24.).clamp(0., 1.),
            bottom: cfg.str("anchor") == "Bottom",
            liquid: cfg.str("islandStyle") == "Liquid",
        }
    }

    fn enabled(self) -> bool {
        self.strength > 0.001
    }

    /// Concentric strokes soften the edge without a blur pass over the
    /// entire window. The direction follows the monitor edge.
    pub fn paint(self, c: &mut Canvas) {
        if !self.enabled() {
            return;
        }
        let [x, y, w, h] = self.body;
        let old_alpha = c.alpha;
        c.alpha = 1.;
        let shift = if self.bottom { -1. } else { 1. };
        let profile = [14., 12., 10., 8., 7., 6., 5., 4., 3., 2., 1., 0.65];
        let mut points = Vec::with_capacity(if self.liquid { 52 } else { 0 });
        for (i, opacity) in profile.into_iter().enumerate() {
            let spread = 0.45 + i as f32 * 0.74;
            let color = ((opacity * self.strength).round() as u32) << 24;
            if color == 0 {
                continue;
            }
            let dy = shift * (1.3 + spread * 0.22);
            let r = Rect(
                x - spread,
                y + dy - spread,
                w + spread * 2.,
                h + spread * 2.,
            );
            if self.liquid {
                crate::liquid::trace(&mut points, r, self.radius + spread, self.bottom);
                c.poly(&points, color);
            } else {
                c.round(r, self.radius + spread, color, 0.);
            }
        }
        c.alpha = old_alpha;
    }
}

#[derive(Default)]
pub struct Passive {
    layer: Option<Layer>,
    retry: Option<Instant>,
    cached: Option<Shadow>,
}

impl Passive {
    pub fn retry_due(&self, now: Instant) -> bool {
        self.retry.is_some_and(|at| now >= at)
    }

    pub fn hide(&mut self, enabled: bool) {
        self.cached = None;
        if self.retry_due(Instant::now()) {
            self.retry = None;
        }
        if !enabled {
            *self = Self::default();
        } else if let Some(layer) = self.layer.as_mut() {
            if layer.visible {
                unsafe {
                    let _ = ShowWindow(layer.hwnd, SW_HIDE);
                }
                layer.visible = false;
            }
        }
    }

    /// Keep a normal visible GPU island if a layered window cannot be shown.
    /// Do not recreate a failed surface on every frame of the equalizer.
    pub fn draw(
        &mut self,
        owner: HWND,
        stage: &Stage,
        cfg: &Value,
        shadow: Shadow,
        outline: Option<&[(f32, f32)]>,
        body: Option<&mut dyn FnMut(&mut Canvas)>,
    ) -> bool {
        let shadow_only = body.is_none();
        if shadow_only && !shadow.enabled() {
            self.hide(cfg.on("passThrough") || cfg.n("shadowStrength") > 0.);
            return false;
        }
        if shadow_only && self.cached == Some(shadow) {
            return true;
        }
        self.cached = None;
        if self.retry.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        let [x, y, w, h] = shadow.body;
        let pad = if shadow.enabled() { 13. } else { 0. };
        let rect = Rect(x - pad, y - pad, w + 2. * pad, h + 2. * pad);
        let Some(area) = bounds(stage, rect, outline) else {
            self.hide(true);
            return false;
        };
        let result = (|| -> Result<()> {
            let layer = match &mut self.layer {
                Some(layer) => layer,
                empty => empty.insert(Layer::new(stage, cfg)?),
            };
            layer.present(owner, stage, area, |canvas| {
                shadow.paint(canvas);
                if let Some(paint) = body {
                    paint(canvas);
                }
            })
        })();
        if let Err(e) = result {
            eprintln!("Не удалось обновить прозрачный слой острова: {e}");
            self.layer = None;
            self.retry = Some(Instant::now() + Duration::from_secs(3));
            return false;
        }
        self.retry = None;
        self.cached = shadow_only.then_some(shadow);
        true
    }
}

// Include the outward-curved shoulders of Liquid and the antialiased edge.
// The crop is local to the stage even on monitors with negative origins.
fn bounds(stage: &Stage, r: Rect, outline: Option<&[(f32, f32)]>) -> Option<WICRect> {
    let (mut left, mut top, mut right, mut bottom) = (r.0, r.1, r.0 + r.2, r.1 + r.3);
    for &(x, y) in outline.unwrap_or_default() {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
    }
    let scale = stage.scale;
    let padding = (scale * 0.8).ceil() as i32 + 1;
    let x = ((left * scale).floor() as i32 - padding).max(0);
    let y = ((top * scale).floor() as i32 - padding).max(0);
    let end_x = ((right * scale).ceil() as i32 + padding).min(stage.width as i32);
    let end_y = ((bottom * scale).ceil() as i32 + padding).min(stage.height as i32);
    (x < end_x && y < end_y).then_some(WICRect {
        X: x,
        Y: y,
        Width: end_x - x,
        Height: end_y - y,
    })
}

fn styles() -> WINDOW_EX_STYLE {
    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        // The owner handles shutdown. Never post WM_QUIT when a cached
        // surface is released during a monitor, scale or font change.
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(h, msg, w, l),
    }
}

struct Layer {
    hwnd: HWND,
    visible: bool,
    canvas: Canvas,
    bitmap: IWICBitmap,
    dib: Dib,
}

unsafe fn surface(
    width: u32,
    height: u32,
    scale: f32,
    family: &str,
) -> Result<(Canvas, IWICBitmap)> {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let bitmap = wic.CreateBitmap(
        width,
        height,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapCacheOnLoad,
    )?;
    let rt = factory.CreateWicBitmapRenderTarget(
        &bitmap,
        &D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96. * scale,
            dpiY: 96. * scale,
            ..Default::default()
        },
    )?;
    let canvas = Canvas::new(rt, family)?;
    Ok((canvas, bitmap))
}

impl Layer {
    fn new(stage: &Stage, cfg: &Value) -> Result<Self> {
        unsafe {
            let (canvas, bitmap) = surface(
                stage.width,
                stage.height,
                stage.scale,
                cfg.str("fontFamily"),
            )?;
            let dib = Dib::new(stage.width, stage.height)?;
            let instance = GetModuleHandleW(None)?;
            let class = w!("DynamicIsland.Passive");
            let wc = WNDCLASSW {
                hInstance: instance.into(),
                lpfnWndProc: Some(proc),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(Error::from_thread());
            }
            let hwnd = CreateWindowExW(
                styles(),
                class,
                None,
                WS_POPUP,
                stage.left,
                stage.top,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let layer = Self {
                hwnd,
                visible: false,
                canvas,
                bitmap,
                dib,
            };
            // Apply the capture policy before the first visible frame. A new
            // window already defaults to WDA_NONE when capture is allowed.
            if !cfg.on("islandInCapture") {
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            }
            Ok(layer)
        }
    }

    fn present(
        &mut self,
        owner: HWND,
        stage: &Stage,
        area: WICRect,
        paint: impl FnOnce(&mut Canvas),
    ) -> Result<()> {
        let scale = stage.scale;
        unsafe {
            self.canvas.rt.BeginDraw();
            self.canvas.clip(Rect(
                area.X as f32 / scale,
                area.Y as f32 / scale,
                area.Width as f32 / scale,
                area.Height as f32 / scale,
            ));
            self.canvas.rt.Clear(Some(&D2D1_COLOR_F::default()));
            paint(&mut self.canvas);
            self.canvas.unclip();
            self.canvas.rt.EndDraw(None, None)?;
            self.dib.copy(&self.bitmap, &area)?;
            let dst = POINT {
                x: stage.left + area.X,
                y: stage.top + area.Y,
            };
            let size = SIZE {
                cx: area.Width,
                cy: area.Height,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&dst),
                Some(&size),
                Some(self.dib.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
            if !self.visible {
                SetWindowPos(
                    self.hwnd,
                    Some(owner),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                )?;
                self.visible = true;
            }
        }
        Ok(())
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// A single top-down PBGRA staging buffer per monitor configuration. Only the
/// visible rectangle is copied and composited, even during animated resizing.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut u8,
    stride: u32,
    len: usize,
}

impl Dib {
    fn new(width: u32, height: u32) -> Result<Self> {
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let len = stride
            .checked_mul(height)
            .filter(|&n| n > 0 && n as usize <= isize::MAX as usize)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Error::from_thread());
            }
            let mut pixels = std::ptr::null_mut();
            let bitmap =
                match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut pixels, None, 0) {
                    Ok(bitmap) => bitmap,
                    Err(e) => {
                        let _ = DeleteDC(dc);
                        return Err(e);
                    }
                };
            let old = SelectObject(dc, bitmap.into());
            let dib = Self {
                dc,
                bitmap,
                old,
                pixels: pixels.cast(),
                stride,
                len: len as usize,
            };
            if old.is_invalid() || pixels.is_null() {
                return Err(Error::from(E_FAIL));
            }
            Ok(dib)
        }
    }

    fn copy(&mut self, source: &IWICBitmap, area: &WICRect) -> Result<()> {
        unsafe {
            // Complete GDI access before writing through CreateDIBSection's
            // pointer. Exclusive access and its allocation are owned by self.
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts_mut(self.pixels, self.len);
            source.CopyPixels(area, self.stride, pixels)
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.dc, self.old);
            }
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stage() -> Stage {
        Stage {
            refresh_hz: 120,
            left: -1200,
            top: -900,
            width: 750,
            height: 425,
            scale: 1.25,
            screen: RECT::default(),
            center: 300.,
            bottom: false,
        }
    }
    #[test]
    fn only_visible_compact_modes_use_passive_surface() {
        let cfg = serde_json::json!({"passThrough":true});
        assert!(requested(&cfg, Mode::Rest) && requested(&cfg, Mode::Notch));
        for mode in [
            Mode::Player,
            Mode::Card(220, 60),
            Mode::Panel(280),
            Mode::Hidden,
        ] {
            assert!(!requested(&cfg, mode));
        }
        assert!(!requested(
            &serde_json::json!({"passThrough":false}),
            Mode::Rest
        ));
        assert!(styles().contains(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE));
        assert!(!styles().contains(WS_EX_NOREDIRECTIONBITMAP));
    }
    #[test]
    fn shadow_is_soft_mirrored_and_respects_the_slider() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let result = (|| -> Result<()> {
                let (mut canvas, bitmap) = surface(240, 110, 1.25, "")?;
                let mut cfg = crate::config::defaults();
                let body = Rect(24., 24., 144., 40.);
                let mut render = |strength: f32, bottom: bool, liquid: bool| -> Result<Vec<u8>> {
                    cfg["anchor"] = if bottom { "Bottom" } else { "Top" }.into();
                    cfg["islandStyle"] = if liquid { "Liquid" } else { "Classic" }.into();
                    cfg["shadowStrength"] = serde_json::json!(strength);
                    canvas.rt.BeginDraw();
                    canvas.rt.Clear(Some(&D2D1_COLOR_F::default()));
                    canvas.alpha = 0.6;
                    Shadow::new(&cfg, body, 1.).paint(&mut canvas);
                    assert_eq!(canvas.alpha, 0.6);
                    canvas.rt.EndDraw(None, None)?;
                    let mut pixels = vec![0; 240 * 110 * 4];
                    bitmap.CopyPixels(std::ptr::null(), 240 * 4, &mut pixels)?;
                    Ok(pixels.chunks_exact(4).map(|p| p[3]).collect())
                };
                for liquid in [false, true] {
                    let off = render(0., false, liquid)?;
                    assert!(off.iter().all(|&a| a == 0));
                    let regular = render(1., false, liquid)?;
                    let intense = render(2., false, liquid)?;
                    let mirrored = render(1., true, liquid)?;
                    let near = 81 * 240 + 120;
                    let far = 89 * 240 + 120;
                    assert!(intense[near] > regular[near] && regular[near] > regular[far]);
                    assert!(regular[far] > 0 && regular[109 * 240 + 120] == 0);
                    assert!(regular[near].abs_diff(mirrored[28 * 240 + 120]) <= 3);
                }
                Ok(())
            })();
            CoUninitialize();
            result.unwrap();
        }
    }

    #[test]
    fn crop_includes_both_shoulders_at_fractional_scale() {
        let s = stage();
        let r = s.rect(185., 38., 0.);
        let shape = crate::liquid::outline(r, 20., false);
        let a = bounds(&s, r, Some(&shape)).unwrap();
        assert_eq!(a.Y, 0);
        assert!(a.Width < 300 && a.Height < 55);
        for (x, y) in shape {
            assert!((a.X as f32) <= x * s.scale && (a.X + a.Width) as f32 >= x * s.scale);
            assert!(y * s.scale <= (a.Y + a.Height) as f32);
        }
    }
    #[test]
    fn cropped_frame_preserves_premultiplied_alpha_and_stride() {
        // The DIB remains stage-sized. Verify the actual WIC-to-GDI copy at
        // a nonzero offset, including a transparent pixel and a row boundary.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let result = (|| -> Result<()> {
                let (canvas, bitmap) = surface(8, 8, 1., "")?;
                canvas.rt.BeginDraw();
                canvas.rt.Clear(Some(&D2D1_COLOR_F::default()));
                canvas.round(Rect(2., 3., 1., 1.), 0., 0x80ff0000, 0.);
                canvas.round(Rect(3., 4., 1., 1.), 0., 0xff00ff00, 0.);
                canvas.rt.EndDraw(None, None)?;
                let mut dib = Dib::new(8, 8)?;
                dib.copy(
                    &bitmap,
                    &WICRect {
                        X: 2,
                        Y: 3,
                        Width: 2,
                        Height: 2,
                    },
                )?;
                let bytes = std::slice::from_raw_parts(dib.pixels, dib.len);
                assert_eq!(&bytes[..8], &[0, 0, 128, 128, 0, 0, 0, 0]);
                assert_eq!(&bytes[32..40], &[0, 0, 0, 0, 0, 255, 0, 255]);
                Ok(())
            })();
            CoUninitialize();
            result.unwrap();
        }
    }

    #[test]
    fn crop_stays_inside_stage_at_bottom_and_during_exit() {
        let mut s = stage();
        s.bottom = true;
        s.center = 0.;
        let a = bounds(&s, s.rect(190., 36., 0.), None).unwrap();
        assert_eq!(a.X, 0);
        assert_eq!(a.Y + a.Height, s.height as i32);
        assert!(bounds(&s, s.rect(190., 36., -100.), None).is_none());
    }
}
