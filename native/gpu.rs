//! Одна очередь D3D12 и две поверхности композиции. D3D11On12 выполняет
//! переходы состояний при передаче буфера между Direct2D и DXGI.
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::{Arc, OnceLock};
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
            // The UI's high-resolution clock owns pacing. A sync interval
            // of zero lets DWM pick the most recent complete frame even if
            // the island moves between outputs with different refresh rates.
            self.chain.Present(0, DXGI_PRESENT(0)).ok()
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
#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    size: u16,
    style: u8,
    align: u8,
    width: u32,
    height: u32,
}

/// Keep one recent layout per label. Position, transform and colour are
/// applied at paint time and do not require new font shaping.
struct CachedLayout {
    key: LayoutKey,
    layout: IDWriteTextLayout,
}

pub struct Canvas {
    pub rt: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    factory: IDWriteFactory,
    family: String,
    formats: HashMap<(u16, u8, u8), IDWriteTextFormat>,
    layouts: HashMap<String, CachedLayout>,
    fonts: Option<Rc<IslandFonts>>,
    pub alpha: f32,
    mark_bitmap: OnceCell<ID2D1Bitmap>,
    // Кисти привязаны к текущей поверхности, сбрасываются вместе с Canvas.
    rounded_image: RefCell<Option<(Arc<di_services::Image>, ID2D1BitmapBrush)>>,
    light_wash: RefCell<Option<(u32, ID2D1RadialGradientBrush)>>,
    sky_shade: RefCell<Option<ID2D1LinearGradientBrush>>,
    gradients: RefCell<HashMap<(u32, u32), ID2D1LinearGradientBrush>>,
    /// Последняя измеренная строка: бегущий текст меряется каждый кадр.
    measured: RefCell<HashMap<String, (u32, bool, f32)>>,
    /// Segoe Fluent Icons есть не на всех Windows 10.
    icons: &'static str,
}

// Декодированные пиксели общие для меню и настроек. Сама текстура
// Direct2D принадлежит конкретной поверхности и живёт вместе с Canvas.
fn app_icon() -> &'static di_services::Image {
    static ICON: OnceLock<di_services::Image> = OnceLock::new();
    ICON.get_or_init(|| {
        let rgba = image::load_from_memory_with_format(
            include_bytes!("ui/art/app-icon.png"),
            image::ImageFormat::Png,
        )
        .expect("Встроенный значок приложения")
        .into_rgba8();
        let (width, height) = rgba.dimensions();
        let mut bgra = rgba.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            let alpha = u16::from(px[3]);
            for ch in &mut px[..3] {
                *ch = ((u16::from(*ch) * alpha + 127) / 255) as u8;
            }
        }
        di_services::Image {
            width,
            height,
            bgra,
        }
    })
}

#[test]
fn cached_icon_has_transparent_corners_and_premultiplied_edges() {
    let icon = app_icon();
    assert!(std::ptr::eq(icon, app_icon()));
    assert_eq!((icon.width, icon.height), (96, 96));
    assert_eq!(&icon.bgra[..4], &[0; 4]);
    let mut pixels = icon.bgra.chunks_exact(4);
    assert!(pixels.clone().any(|px| (1..255).contains(&px[3])));
    assert!(pixels.all(|px| px[..3].iter().all(|&ch| ch <= px[3])));
}

// Регистрация переживает форматы текста и коллекцию, включая ранний выход
// при ошибке сборки набора. Общая фабрика DirectWrite удерживает загрузчик
// до явного вызова UnregisterFontFileLoader.
struct FontRegistration {
    factory: IDWriteFactory,
    loader: IDWriteInMemoryFontFileLoader,
}

impl Drop for FontRegistration {
    fn drop(&mut self) {
        unsafe {
            let _ = self.factory.UnregisterFontFileLoader(&self.loader);
        }
    }
}

struct IslandFonts {
    collection: IDWriteFontCollection,
    _registration: FontRegistration,
}

fn rubik(factory: &IDWriteFactory) -> Result<Rc<IslandFonts>> {
    thread_local! {
        static CACHE: RefCell<Weak<IslandFonts>> = const { RefCell::new(Weak::new()) };
    }
    if let Some(fonts) = CACHE.with(|cache| cache.borrow().upgrade()) {
        return Ok(fonts);
    }
    const FILES: [&[u8]; 3] = [
        include_bytes!("../src/DynamicIsland.App/Resources/Fonts/Rubik-Regular.ttf"),
        include_bytes!("../src/DynamicIsland.App/Resources/Fonts/Rubik-Medium.ttf"),
        include_bytes!("../src/DynamicIsland.App/Resources/Fonts/Rubik-SemiBold.ttf"),
    ];
    unsafe {
        let f: IDWriteFactory5 = factory.cast()?;
        let loader = f.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let registration = FontRegistration {
            factory: factory.clone(),
            loader,
        };
        let builder = f.CreateFontSetBuilder()?;
        for bytes in FILES {
            let file = registration.loader.CreateInMemoryFontFileReference(
                factory,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                None,
            )?;
            builder.AddFontFile(&file)?;
        }
        let collection = f
            .CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?
            .cast()?;
        let fonts = Rc::new(IslandFonts {
            collection,
            _registration: registration,
        });
        CACHE.with(|cache| cache.replace(Rc::downgrade(&fonts)));
        Ok(fonts)
    }
}

#[test]
fn embedded_fonts_are_shared_and_released_with_the_last_canvas() -> Result<()> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        for _ in 0..2 {
            let fonts = rubik(&factory)?;
            let other = rubik(&factory)?;
            assert!(Rc::ptr_eq(&fonts, &other));
            let weak = Rc::downgrade(&fonts);
            drop(fonts);
            let (mut index, mut found) = (0, Default::default());
            other
                .collection
                .FindFamilyName(w!("Rubik"), &mut index, &mut found)?;
            assert!(found.as_bool());
            let family = other.collection.GetFontFamily(index)?;
            // DirectWrite также добавляет синтетические наклонные начертания.
            assert_eq!(other._registration.loader.GetFileCount(), 3);
            for weight in [
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
            ] {
                let font = family.GetFirstMatchingFont(
                    weight,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )?;
                assert_eq!(font.GetWeight(), weight);
                assert_eq!(font.GetSimulations(), DWRITE_FONT_SIMULATIONS_NONE);
                assert!(font.HasCharacter('Я' as u32)?.as_bool());
            }
            drop(family);
            drop(other);
            assert!(weak.upgrade().is_none());
        }
        Ok(())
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
                layouts: HashMap::new(),
                alpha: 1.,
                mark_bitmap: OnceCell::new(),
                rounded_image: RefCell::default(),
                light_wash: RefCell::default(),
                sky_shade: RefCell::default(),
                gradients: RefCell::default(),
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
    /// Используем тот же рисунок, что и в 96-пиксельном слое AppIcon.ico.
    pub fn mark(&self, x: f32, y: f32, side: f32) {
        if self.mark_bitmap.get().is_none() {
            let src = app_icon();
            if let Some(bitmap) = self.upload(src.width, src.height, &src.bgra) {
                let _ = self.mark_bitmap.set(bitmap);
            }
        }
        if let Some(bitmap) = self.mark_bitmap.get() {
            self.draw_bitmap(Rect(x, y, side, side), bitmap);
        }
    }
    pub fn gradient(&self, r: Rect, radius: f32, top: u32, bottom: u32) {
        if r.2 <= 0. || r.3 <= 0. {
            return;
        }
        let mut cache = self.gradients.borrow_mut();
        let start = windows_numerics::Vector2 { X: r.0, Y: r.1 };
        let end = windows_numerics::Vector2 {
            X: r.0,
            Y: r.1 + r.3,
        };
        unsafe {
            if cache.len() > 64 {
                cache.clear();
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry((top, bottom)) {
                let stop = |position, rgb: u32| {
                    let [a, red, green, blue] = rgb.to_be_bytes();
                    D2D1_GRADIENT_STOP {
                        position,
                        color: D2D1_COLOR_F {
                            r: red as f32 / 255.,
                            g: green as f32 / 255.,
                            b: blue as f32 / 255.,
                            a: a as f32 / 255.,
                        },
                    }
                };
                let brush = self
                    .rt
                    .CreateGradientStopCollection(
                        &[stop(0., top), stop(1., bottom)],
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )
                    .and_then(|stops| {
                        self.rt.CreateLinearGradientBrush(
                            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: start,
                                endPoint: end,
                            },
                            None,
                            &stops,
                        )
                    });
                let Ok(brush) = brush else {
                    return self.round(r, radius, top, 0.);
                };
                slot.insert(brush);
            }
            let brush = &cache[&(top, bottom)];
            brush.SetStartPoint(start);
            brush.SetEndPoint(end);
            brush.SetOpacity(self.alpha);
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r.native(),
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
            );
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
                    self.fonts.as_ref().map(|f| &f.collection)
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
            let key = LayoutKey {
                size: (size * 10.).round() as u16,
                style,
                align,
                width: r.2.to_bits(),
                height: r.3.to_bits(),
            };
            self.color(color);
            let origin = windows_numerics::Vector2 { X: r.0, Y: r.1 };
            let options = D2D1_DRAW_TEXT_OPTIONS_CLIP
                | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT
                | D2D1_DRAW_TEXT_OPTIONS_NO_SNAP;
            let cacheable = text.len() <= 256 && style != 4;
            if cacheable {
                if let Some(item) = self.layouts.get(text).filter(|e| e.key == key) {
                    self.rt
                        .DrawTextLayout(origin, &item.layout, &self.brush, options);
                    return;
                }
            }
            let Ok(font) = self.font(key.size, style, align).cloned() else {
                return;
            };
            let mut utf = Vec::with_capacity(text.len().min(1024));
            for mut ch in text.chars().take(512) {
                if ch.is_control() && style != 4 {
                    ch = ' ';
                }
                utf.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
            }
            let Ok(layout) = self.factory.CreateTextLayout(&utf, &font, r.2, r.3) else {
                return;
            };
            self.rt
                .DrawTextLayout(origin, &layout, &self.brush, options);
            if cacheable {
                if self.layouts.len() >= 256 && !self.layouts.contains_key(text) {
                    self.layouts.clear();
                }
                self.layouts
                    .insert(text.to_owned(), CachedLayout { key, layout });
            }
        }
    }
    /// Обложка заполняет квадрат без растяжения. У панорамы сохраняем горизонт.
    pub fn artwork(&self, r: Rect, radius: f32, src: &Arc<di_services::Image>, scenic: bool) {
        self.draw_picture(r, radius, src, scenic, None, false);
    }

    /// The island and its backdrop share the Liquid outline, including the
    /// small concave shoulders. Nothing square sticks out in the light theme.
    pub fn panorama(
        &self,
        rect: Rect,
        radius: f32,
        src: &Arc<di_services::Image>,
        outline: Option<&[(f32, f32)]>,
    ) {
        self.draw_picture(rect, radius, src, true, outline, true);
    }

    fn draw_picture(
        &self,
        r: Rect,
        radius: f32,
        src: &Arc<di_services::Image>,
        scenic: bool,
        outline: Option<&[(f32, f32)]>,
        dashboard: bool,
    ) {
        if r.2 < 1. || r.3 < 1. {
            return;
        }
        let mut slot = self.rounded_image.borrow_mut();
        if !slot.as_ref().is_some_and(|(img, _)| Arc::ptr_eq(img, src)) {
            *slot = self
                .upload(src.width, src.height, &src.bgra)
                .and_then(|bmp| unsafe { self.rt.CreateBitmapBrush(&bmp, None, None).ok() })
                .map(|brush| (src.clone(), brush));
        }
        let Some((_, brush)) = slot.as_ref() else {
            return;
        };
        let (w, h) = (src.width as f32, src.height as f32);
        // Keep the sun circular. A little extra sky at the top separates
        // controls from the horizon. Clamped pixels are under the dark shade.
        let sky = if dashboard { (r.3 * 0.26).min(35.) } else { 0. };
        let scale = (r.2 / w).max((r.3 - sky) / h);
        let dy = r.3 - h * scale;
        let y = if scenic {
            dy.min(0.) * 0.36 + dy.max(0.)
        } else {
            dy * 0.5
        };
        let transform = windows_numerics::Matrix3x2 {
            M11: scale,
            M22: scale,
            M31: r.0 + (r.2 - w * scale) * 0.5,
            M32: r.1 + y,
            ..Default::default()
        };
        let path = outline.and_then(|points| self.path(points, true).ok());
        let surface = D2D1_ROUNDED_RECT {
            rect: r.native(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            let paint = |material: &ID2D1Brush| {
                material.SetOpacity(self.alpha);
                if let Some(path) = &path {
                    self.rt.FillGeometry(path, material, None);
                } else {
                    self.rt.FillRoundedRectangle(&surface, material);
                }
            };
            brush.SetTransform(&transform);
            paint(brush);
            if dashboard {
                let mut shade = self.sky_shade.borrow_mut();
                let top = windows_numerics::Vector2 { X: r.0, Y: r.1 };
                let end = windows_numerics::Vector2 {
                    X: r.0,
                    Y: r.1 + 76_f32.min(r.3 * 0.6),
                };
                if shade.is_none() {
                    let stop = |position, a| D2D1_GRADIENT_STOP {
                        position,
                        color: D2D1_COLOR_F {
                            r: 0.034,
                            g: 0.037,
                            b: 0.058,
                            a,
                        },
                    };
                    let Ok(stops) = self.rt.CreateGradientStopCollection(
                        &[
                            stop(0., 0.985),
                            stop(0.35, 0.905),
                            stop(0.6, 0.59),
                            stop(0.82, 0.139),
                            stop(1., 0.028),
                        ],
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    ) else {
                        return;
                    };
                    let Ok(material) = self.rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: top,
                            endPoint: end,
                        },
                        None,
                        &stops,
                    ) else {
                        return;
                    };
                    *shade = Some(material);
                }
                if let Some(material) = shade.as_ref() {
                    material.SetStartPoint(top);
                    material.SetEndPoint(end);
                    paint(material);
                }
            }
        }
    }

    /// Свет от обложки, ограниченный геометрией корпуса.
    pub fn wash(
        &self,
        r: Rect,
        radius: f32,
        rgb: u32,
        opacity: f32,
        outline: Option<&[(f32, f32)]>,
    ) {
        if opacity <= 0.001 {
            return;
        }
        let mut slot = self.light_wash.borrow_mut();
        let center = windows_numerics::Vector2 {
            X: r.0 + r.2 * 0.11,
            Y: r.1 + r.3 * 0.91,
        };
        unsafe {
            if !slot.as_ref().is_some_and(|(color, _)| *color == rgb) {
                let [_, red, green, blue] = rgb.to_be_bytes();
                let stop = |position, a| D2D1_GRADIENT_STOP {
                    position,
                    color: D2D1_COLOR_F {
                        r: red as f32 / 255.,
                        g: green as f32 / 255.,
                        b: blue as f32 / 255.,
                        a,
                    },
                };
                let Ok(stops) = self.rt.CreateGradientStopCollection(
                    &[stop(0., 1.), stop(0.5, 0.42), stop(1., 0.)],
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                ) else {
                    return;
                };
                let Ok(brush) = self.rt.CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center,
                        radiusX: 1.,
                        radiusY: 1.,
                        ..Default::default()
                    },
                    None,
                    &stops,
                ) else {
                    return;
                };
                *slot = Some((rgb, brush));
            }
            if let Some((_, brush)) = slot.as_ref() {
                brush.SetCenter(center);
                brush.SetRadiusX(r.2 * 0.74);
                brush.SetRadiusY(r.3 * 1.25);
                brush.SetOpacity(opacity * self.alpha);
                if let Some(points) = outline {
                    if let Ok(path) = self.path(points, true) {
                        self.rt.FillGeometry(&path, brush, None);
                    }
                    return;
                }
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r.native(),
                        radiusX: radius,
                        radiusY: radius,
                    },
                    brush,
                );
            }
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
    fn path(&self, points: &[(f32, f32)], closed: bool) -> Result<ID2D1PathGeometry> {
        if points.len() < 3 {
            return Err(Error::from(windows::Win32::Foundation::E_INVALIDARG));
        }
        unsafe {
            let path = self.rt.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            let at = |p: (f32, f32)| windows_numerics::Vector2 { X: p.0, Y: p.1 };
            sink.BeginFigure(at(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            // A Liquid outline is 52 vertices. Batch the COM call without
            // an extra heap allocation on each contour of the soft shadow.
            let mut batch = [windows_numerics::Vector2::default(); 64];
            for chunk in points[1..].chunks(batch.len()) {
                for (dest, point) in batch.iter_mut().zip(chunk) {
                    *dest = at(*point);
                }
                sink.AddLines(&batch[..chunk.len()]);
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close()?;
            Ok(path)
        }
    }
    fn polygon(&self, points: &[(f32, f32)], color: u32, edge: Option<u32>) {
        // Заливка автоматически замыкается. Грань вдоль экрана оставляем без обводки.
        let Ok(path) = self.path(points, edge.is_none()) else {
            return;
        };
        unsafe {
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
        if let Some(&(sz, heavy, width)) = self.measured.borrow().get(text) {
            if sz == size.to_bits() && heavy == bold {
                return width;
            }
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
                    self.fonts.as_ref().map(|f| &f.collection)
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
            if text.len() <= 256 {
                let mut cache = self.measured.borrow_mut();
                if cache.len() >= 512 {
                    cache.clear()
                }
                cache.insert(
                    text.to_owned(),
                    (size.to_bits(), bold, m.widthIncludingTrailingWhitespace),
                );
            }
            m.widthIncludingTrailingWhitespace
        }
    }
}
