//! Кадры в памяти на искусственных данных. Нет окон, доступа к экрану, профилю или буферу.
use super::*;
use windows::Win32::{
    Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::*,
        Imaging::*,
    },
    System::Com::*,
};
pub fn render(dir: &std::path::Path) -> Res<()> {
    std::fs::create_dir_all(dir).map_err(err)?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(err)?;
        let result = frames(dir);
        CoUninitialize();
        result
    }
}
unsafe fn frames(dir: &std::path::Path) -> Res<()> {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(err)?;
    let factory: ID2D1Factory =
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).map_err(err)?;
    let mut media = State::default();
    media.title = "Вечер".into();
    media.artist = "Проверка плеера".into();
    media.battery = Some(72);
    media.duration = 180.;
    media.volume = 0.6;
    let mut cfg = config::defaults();
    if let Ok(style) = std::env::var("DI_STYLE") {
        cfg["islandStyle"] = serde_json::json!(style);
    }
    cfg["weatherCity"] = serde_json::json!("Москва");
    cfg["pillMusic"] = serde_json::json!(std::env::var("DI_PILL").unwrap_or("Normal".into()));
    cfg["eyes"] = serde_json::json!(true);
    media.playing = std::env::var("DI_PILL").is_ok();
    media.cpu = 0.23;
    media.ram = 0.58;
    media.city = "Москва".into();
    media.temp = "0°".into();
    media.weather = "Снег".into();
    media.wx = Some(di_services::Wx {
        code: 73,
        is_day: true,
        feels: -5,
        wind: 6.,
        wind_dir: 350.,
        humidity: 88.,
        dew: -2,
        pressure_mmhg: 751.,
        pressure_trend: -1,
        uv: 0.,
        uv_tomorrow: 1.,
        sunrise: "8:22".into(),
        sunset: "16:10".into(),
        sun_progress: 0.6,
        precip_day: 7.8,
        hint: "Снег закончится к 13:00".into(),
        hourly: (0..8)
            .map(|i| di_services::HourWx { time: format!("{}:00", 16 + i), temp: -i / 3, code: 71 + (i % 2) * 2, precip: 40. + i as f32 * 5. })
            .collect(),
        ..Default::default()
    });
    media.bluetooth = Some(true);
    media.wifi = Some(true);
    media.dark = true;
    let mut liquid = crate::liquid::Liquid::default();
    let data = Data {
        cfg: &cfg,
        media: &media,
        clips: &[],
        shelf: &["Пример.txt".into()],
        colors: &["#1288FF".into()],
        shape: None,
        edge: None,
    };
    for (i, name) in [
        "player",
        "clipboard",
        "shelf",
        "text",
        "notes",
        "controls",
        "weather",
        "tools",
        "rest",
        "notch",
    ]
    .iter()
    .enumerate()
    {
        let (mode, w, h) = match i {
            0 => (Mode::Player, 450, 132),
            8 => match std::env::var("DI_PILL").as_deref() {
                Ok("Wide") => (Mode::Rest, 340, 38),
                Ok("Mini") => (Mode::Rest, 400, 46),
                _ => (Mode::Rest, 250, 38),
            },
            9 => (Mode::Notch, 190, 7),
            _ => (
                Mode::Panel,
                cfg.n("panelWidth") as u32,
                cfg.n("panelHeight") as u32,
            ),
        };
        let mut view = View {
            tab: i.min(7),
            notes: [("План релиза", "Заметки"), ("Купить кофе", "Задачи"), ("Темы для виджета", "Идеи")]
                .iter()
                .enumerate()
                .map(|(i, (title, folder))| di_tools::Note {
                    id: i.to_string(),
                    title: (*title).into(),
                    folder: (*folder).into(),
                    updated: "2026-12-13".into(),
                })
                .collect(),
            ..Default::default()
        };
        let liquid_style = std::env::var("DI_STYLE").as_deref() == Ok("Liquid");
        let (width, height) = ((w + 60) * 2, (h + 20) * 2);
        let bm = wic
            .CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .map_err(err)?;
        let rt = factory
            .CreateWicBitmapRenderTarget(
                &bm,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 192.,
                    dpiY: 192.,
                    ..Default::default()
                },
            )
            .map_err(err)?;
        let mut c = gpu::Canvas::new(rt, "").map_err(err)?;
        c.rt.BeginDraw();
        c.rt.Clear(Some(&D2D1_COLOR_F {
            r: 0.14,
            g: 0.14,
            b: 0.16,
            a: 1.,
        }));
        let rect = Rect(30., if liquid_style { 0. } else { 10. }, w as f32, h as f32);
        let outline = (cfg.str("islandStyle") == "Liquid" && i != 9).then(|| {
            for step in 0..120 {
                liquid.step(1. / 60., rect, (w as f32 * 0.7, h as f32 + 25.), true, 0., step as f32 / 60.);
            }
            liquid.outline(rect, 30f32.min(h as f32 / 2.))
        });
        let data = Data {
            shape: outline.as_ref().map(|o| o.0.as_slice()),
            edge: outline.as_ref().map(|o| o.1.as_slice()),
            ..data
        };
        view.eyes = (i == 8).then_some(crate::ui::Eyes { dx: 0.6, dy: 0.2, blink: 0., asleep: false });
        view.draw(
            &mut c,
            rect,
            30f32.min(h as f32 / 2.),
            mode,
            1.,
            &data,
            (-1., -1.),
            0.,
        );
        c.rt.EndDraw(None, None).map_err(err)?;
        let mut pixels = vec![0; (width * height * 4) as usize];
        bm.CopyPixels(std::ptr::null(), width * 4, &mut pixels)
            .map_err(err)?;
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2)
        }
        image::save_buffer(
            dir.join(format!("{name}.png")),
            &pixels,
            width,
            height,
            image::ColorType::Rgba8,
        )
        .map_err(err)?;
    }
    Ok(())
}
