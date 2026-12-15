//! Одна очередь D3D12 и две поверхности композиции. D3D11On12 выполняет
//! переходы состояний при передаче буфера между Direct2D и DXGI.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use windows::{
    core::*,
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            Direct3D11on12::*,
            Direct3D12::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
        },
    },
};

pub struct Gpu {
    chain: IDXGISwapChain3,
    bridge: ID3D11On12Device,
    immediate: ID3D11DeviceContext,
    dc: ID2D1DeviceContext,
    frames: Vec<(Option<ID3D11Resource>, ID2D1Bitmap1)>,
    _composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    _queue: ID3D12CommandQueue,
    pub canvas: Canvas,
}
fn format() -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
    }
}
impl Gpu {
    pub fn new(hwnd: HWND, w: u32, h: u32, scale: f32, family: &str) -> Result<Self> {
        unsafe {
            let mut dev: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut dev)?;
            let dev = dev.ok_or_else(Error::from_thread)?;
            let queue: ID3D12CommandQueue = dev.CreateCommandQueue(&Default::default())?;
            let (mut d11, mut ctx) = (None, None);
            D3D11On12CreateDevice(
                &dev,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT.0,
                None,
                Some(&[Some(queue.cast()?)]),
                0,
                Some(&mut d11),
                Some(&mut ctx),
                None,
            )?;
            let d11 = d11.ok_or_else(Error::from_thread)?;
            let dxgi: IDXGIDevice = d11.cast()?;
            let bridge: ID3D11On12Device = d11.cast()?;
            let immediate = ctx.ok_or_else(Error::from_thread)?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let chain: IDXGISwapChain3 = factory
                .CreateSwapChainForComposition(
                    &queue,
                    &DXGI_SWAP_CHAIN_DESC1 {
                        Width: w,
                        Height: h,
                        Format: format().format,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        Scaling: DXGI_SCALING_STRETCH,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                        ..Default::default()
                    },
                    None,
                )?
                .cast()?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            let dc = D2D1CreateDevice(&dxgi, None)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetDpi(96. * scale, 96. * scale);
            let mut frames = Vec::new();
            for index in 0..2 {
                let buffer: ID3D12Resource = chain.GetBuffer(index)?;
                let mut wrap: Option<ID3D11Resource> = None;
                bridge.CreateWrappedResource(
                    &buffer,
                    &D3D11_RESOURCE_FLAGS {
                        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_PRESENT,
                    &mut wrap,
                )?;
                let surface: IDXGISurface = wrap.as_ref().ok_or_else(Error::from_thread)?.cast()?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: format(),
                    dpiX: 96. * scale,
                    dpiY: 96. * scale,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                };
                let bitmap = dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                frames.push((wrap, bitmap));
            }
            let canvas = Canvas::new(dc.cast()?, family)?;
            Ok(Self {
                chain,
                bridge,
                immediate,
                dc,
                frames,
                _composition: composition,
                _target: target,
                _visual: visual,
                _queue: queue,
                canvas,
            })
        }
    }
    pub fn draw(&mut self, paint: impl FnOnce(&mut Canvas)) -> Result<()> {
        unsafe {
            let (buffer, target) = &self.frames[self.chain.GetCurrentBackBufferIndex() as usize];
            let slice = std::slice::from_ref(buffer);
            self.bridge.AcquireWrappedResources(slice);
            self.dc.SetTarget(target);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&D2D1_COLOR_F::default()));
            paint(&mut self.canvas);
            let result = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            self.bridge.ReleaseWrappedResources(slice);
            self.immediate.Flush();
            result?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect(pub f32, pub f32, pub f32, pub f32);
impl Rect {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
    fn native(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.0,
            top: self.1,
            right: self.0 + self.2.max(0.),
            bottom: self.1 + self.3.max(0.),
        }
    }
}
pub struct Canvas {
    pub rt: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    factory: IDWriteFactory,
    fonts: Option<IDWriteFontCollection>,
    family: String,
    formats: HashMap<(u16, u8, u8), IDWriteTextFormat>,
    pub alpha: f32,
    /// Последняя обложка в видеопамяти: без этого она загружается каждый кадр.
    image: RefCell<Option<(Arc<di_services::Image>, ID2D1Bitmap)>>,
    /// Последняя измеренная строка: бегущий текст меряется каждый кадр.
    measured: RefCell<HashMap<(String, u32, bool), f32>>,
    /// Segoe Fluent Icons есть не на всех Windows 10.
    icons: &'static str,
}
fn rubik(factory: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    unsafe {
        let f: IDWriteFactory5 = factory.cast()?;
        let b = f.CreateFontSetBuilder()?;
        let root = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.join("Resources/Fonts")))
            .unwrap_or_default();
        let dir = if root.join("Rubik-Regular.ttf").is_file() {
            root
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/DynamicIsland.App/Resources/Fonts")
        };
        for weight in ["Regular", "Medium", "SemiBold"] {
            let path = dir.join(format!("Rubik-{weight}.ttf"));
            b.AddFontFile(
                &factory.CreateFontFileReference(&HSTRING::from(path.as_os_str()), None)?,
            )?;
        }
        f.CreateFontCollectionFromFontSet(&b.CreateFontSet()?)?
            .cast()
    }
}
impl Canvas {
    pub fn new(rt: ID2D1RenderTarget, family: &str) -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let fonts = rubik(&factory).ok();
            let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let mut system = None;
            factory.GetSystemFontCollection(&mut system, false)?;
            let (mut index, mut found) = (0, Default::default());
            if let Some(s) = system {
                s.FindFamilyName(w!("Segoe Fluent Icons"), &mut index, &mut found)?;
            }
            let icons = if found.as_bool() {
                "Segoe Fluent Icons"
            } else {
                "Segoe MDL2 Assets"
            };
            Ok(Self {
                rt,
                factory,
                brush,
                fonts,
                family: family.to_owned(),
                formats: HashMap::new(),
                alpha: 1.,
                image: RefCell::default(),
                measured: RefCell::default(),
                icons,
            })
        }
    }
    fn color(&self, argb: u32) {
        unsafe {
            let channel = |shift: u32| ((argb >> shift) & 255) as f32 / 255.;
            self.brush.SetColor(&D2D1_COLOR_F {
                r: channel(16),
                g: channel(8),
                b: channel(0),
                a: channel(24) * self.alpha,
            });
        }
    }
    pub fn round(&self, r: Rect, radius: f32, color: u32, border: f32) {
        unsafe {
            if r.2 <= 0. || r.3 <= 0. {
                return;
            }
            self.color(color);
            let shape = D2D1_ROUNDED_RECT {
                rect: r.native(),
                radiusX: radius,
                radiusY: radius,
            };
            if border > 0. {
                self.rt
                    .DrawRoundedRectangle(&shape, &self.brush, border, None)
            } else {
                self.rt.FillRoundedRectangle(&shape, &self.brush)
            }
        }
    }
    pub fn clip(&self, r: Rect) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&r.native(), D2D1_ANTIALIAS_MODE_ALIASED)
        }
    }
    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }
    fn font(&mut self, size: u16, style: u8, align: u8) -> Result<&IDWriteTextFormat> {
        unsafe {
            let key = (size, style, align);
            if !self.formats.contains_key(&key) {
                let family = match style {
                    2 => self.icons,
                    3 => "Segoe UI Emoji",
                    _ if !self.family.is_empty() => &self.family,
                    _ => "Rubik",
                };
                let collection = if family == "Rubik" {
                    self.fonts.as_ref()
                } else {
                    None
                };
                let format = self.factory.CreateTextFormat(
                    &HSTRING::from(family),
                    collection,
                    if style == 1 {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size as f32 / 10.,
                    w!("ru-RU"),
                )?;
                format.SetWordWrapping(if style == 4 {
                    DWRITE_WORD_WRAPPING_WRAP
                } else {
                    DWRITE_WORD_WRAPPING_NO_WRAP
                })?;
                format.SetParagraphAlignment(if style == 4 {
                    DWRITE_PARAGRAPH_ALIGNMENT_NEAR
                } else {
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER
                })?;
                format.SetTextAlignment(match align {
                    1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                    2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    _ => DWRITE_TEXT_ALIGNMENT_LEADING,
                })?;
                let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                format.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &sign,
                )?;
                self.formats.insert(key, format);
            }
            Ok(&self.formats[&key])
        }
    }
    pub fn text(&mut self, r: Rect, text: &str, size: f32, style: u8, align: u8, color: u32) {
        unsafe {
            if r.2 < 2. || r.3 < 2. || text.is_empty() {
                return;
            }
            let Ok(font) = self
                .font((size * 10.).round() as u16, style, align)
                .cloned()
            else {
                return;
            };
            let utf: Vec<u16> = text
                .chars()
                .take(512)
                .map(|c| if c.is_control() && style != 4 { ' ' } else { c })
                .collect::<String>()
                .encode_utf16()
                .collect();
            self.color(color);
            self.rt.DrawText(
                &utf,
                &font,
                &r.native(),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    pub fn image(&self, r: Rect, image: &Arc<di_services::Image>) {
        let mut cache = self.image.borrow_mut();
        // Arc в кэше держит картинку живой, поэтому адрес не может достаться другой.
        if !cache.as_ref().is_some_and(|(i, _)| Arc::ptr_eq(i, image)) {
            *cache = self
                .upload(image.width, image.height, &image.bgra)
                .map(|b| (image.clone(), b));
        }
        if let Some((_, bitmap)) = cache.as_ref() {
            self.draw_bitmap(r, bitmap)
        }
    }
    pub fn bitmap(&self, r: Rect, w: u32, h: u32, bgra: &[u8]) {
        if let Some(bitmap) = self.upload(w, h, bgra) {
            self.draw_bitmap(r, &bitmap)
        }
    }
    fn draw_bitmap(&self, r: Rect, bitmap: &ID2D1Bitmap) {
        unsafe {
            self.rt.DrawBitmap(
                bitmap,
                Some(&r.native()),
                self.alpha,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        }
    }
    fn upload(&self, w: u32, h: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
        unsafe {
            if w == 0 || h == 0 || w > 8192 || h > 8192 || bgra.len() != (w * h * 4) as usize {
                return None;
            }
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: format(),
                dpiX: 96.,
                dpiY: 96.,
            };
            self.rt
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: w,
                        height: h,
                    },
                    Some(bgra.as_ptr().cast()),
                    w * 4,
                    &props,
                )
                .ok()
        }
    }
}
impl Canvas {
    /// Заливка многоугольника (значки плеера).
    pub fn poly(&self, points: &[(f32, f32)], color: u32) {
        self.polygon(points, color, None);
    }
    pub fn notch(&self, points: &[(f32, f32)], color: u32, edge: u32) {
        self.polygon(points, color, Some(edge));
    }
    fn polygon(&self, points: &[(f32, f32)], color: u32, edge: Option<u32>) {
        unsafe {
            if points.len() < 3 {
                return;
            }
            let Ok(factory) = self.rt.GetFactory() else {
                return;
            };
            let Ok(path) = factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            let at = |p: (f32, f32)| windows_numerics::Vector2 { X: p.0, Y: p.1 };
            sink.BeginFigure(at(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for p in &points[1..] {
                sink.AddLine(at(*p));
            }
            // Заливка автоматически замыкается. У чёлки верхняя грань остаётся без обводки.
            sink.EndFigure(if edge.is_some() { D2D1_FIGURE_END_OPEN } else { D2D1_FIGURE_END_CLOSED });
            if sink.Close().is_err() {
                return;
            }
            self.color(color);
            self.rt.FillGeometry(&path, &self.brush, None);
            if let Some(edge) = edge {
                self.color(edge);
                self.rt.DrawGeometry(&path, &self.brush, 1.5, None);
            }
        }
    }
    /// Ломаная линия (цветная кромка жидкого острова).
    pub fn polyline(&self, points: &[(f32, f32)], width: f32, color: u32) {
        unsafe {
            self.color(color);
            let at = |p: (f32, f32)| windows_numerics::Vector2 { X: p.0, Y: p.1 };
            for pair in points.windows(2) {
                self.rt
                    .DrawLine(at(pair[0]), at(pair[1]), &self.brush, width, None)
            }
        }
    }
    pub fn measure(&self, text: &str, size: f32, bold: bool) -> f32 {
        let key = (text.to_string(), size.to_bits(), bold);
        if let Some(width) = self.measured.borrow().get(&key) {
            return *width;
        }
        unsafe {
            let family = if self.family.is_empty() {
                "Rubik"
            } else {
                &self.family
            };
            let Ok(f) = self.factory.CreateTextFormat(
                &HSTRING::from(family),
                if family == "Rubik" {
                    self.fonts.as_ref()
                } else {
                    None
                },
                if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("ru-RU"),
            ) else {
                return 0.;
            };
            let Ok(layout) = self.factory.CreateTextLayout(
                &text
                    .chars()
                    .take(512)
                    .collect::<String>()
                    .encode_utf16()
                    .collect::<Vec<_>>(),
                &f,
                32000.,
                50.,
            ) else {
                return 0.;
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = layout.GetMetrics(&mut m);
            let mut cache = self.measured.borrow_mut();
            if cache.len() > 600 {
                cache.clear()
            }
            cache.insert(key, m.widthIncludingTrailingWhitespace);
            m.widthIncludingTrailingWhitespace
        }
    }
}
