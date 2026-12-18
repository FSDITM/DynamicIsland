//! Предпросмотр на искусственных данных и проверка раскрытия окна.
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
    media.volume = 0.28;
    media.muted = std::env::var_os("DI_MUTED").is_some();
    let mut cfg = config::defaults();
    if let Ok(style) = std::env::var("DI_STYLE") {
        cfg["islandStyle"] = serde_json::json!(style);
    }
    cfg["weatherCity"] = serde_json::json!("Москва");
    cfg["pillMusic"] = serde_json::json!(std::env::var("DI_PILL").unwrap_or("Normal".into()));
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
    let vpn = std::env::var_os("DI_VPN").is_some();
    if vpn {
        media.chip = "VPN DE".into();
        media.charging = true;
        media.battery = Some(90);
        cfg["restWidth"] = json!(185);
    }
    if let Ok(style) = std::env::var("DI_KEY_STYLE") {
        cfg["keyStyle"] = json!(style);
        cfg["restWidth"] = json!(185);
    }
    let sequence = std::env::var("DI_MOTION").ok();
    let transition = sequence.is_some();
    if transition {
        cfg["restWidth"] = json!(185);
        cfg["animationSpeed"] = json!(0.4);
    }
    let mut motion = Motion::start(&cfg);
    if sequence.as_deref() == Some("swap") {
        for _ in 0..10 {
            motion.step(&cfg, Mode::Player, 0.08, (185., 38.), true);
        }
    }
    let data = Data {
        cfg: &cfg,
        media: &media,
        clips: &[],
        shelf: &["Пример.txt".into()],
        colors: &["#1288FF".into()],
        shape: None,
    };
    let names = [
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
        "lang-ru",
        "lang-en",
        "caps-on",
        "caps-off",
        "caps-player",
        "volume",
        "volume-player",
        "status",
        "vpn",
        "download",
        "timer",
        "message",
        "alarm",
    ];
    let mut animated = View::default();
    let count = if transition { 90 } else { names.len() };
    for frame in 0..count {
        let i = if transition { 0 } else { frame };
        let name = if transition { format!("frame-{frame:02}") } else { names[i].into() };
        let (mode, w, h) = match i {
            0 => (Mode::Player, 450, 132),
            8 => match std::env::var("DI_PILL").as_deref() {
                Ok("Wide") => (Mode::Rest, 340, 38),
                Ok("Mini") => (Mode::Rest, 400, 46),
                _ => (Mode::Rest, cfg.n("restWidth") as u32, 38),
            },
            9 => (Mode::Notch, 190, 7),
            10..=13 => (Mode::Rest, cfg.n("restWidth") as u32, 38),
            14 | 16 => (Mode::Player, 450, 132),
            15 => (Mode::Rest, cfg.n("restWidth") as u32, 38),
            17..=22 => (Mode::Rest, 450, 104),
            2 => (Mode::Panel(160), cfg.n("panelWidth") as u32, 160),
            _ => (
                Mode::Panel(cfg.n("panelHeight") as u16),
                cfg.n("panelWidth") as u32,
                cfg.n("panelHeight") as u32,
            ),
        };
        let mut view = View {
            tab: if i == 14 || i == 16 { 0 } else { i.min(7) },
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
        let (mode, w, h, reveal, view, width, height) = if transition {
            let open = (1..46).contains(&frame);
            let mode = match sequence.as_deref() {
                Some("card" | "swap") if open => {
                    if animated.card.is_none() {
                        animated.card = Some(Card {
                            kind: di_services::CardKind::Vpn(true),
                            title: "VPN подключён".into(),
                            subtitle: "Германия".into(),
                            ..Default::default()
                        });
                    }
                    Mode::Card(260, 66)
                }
                Some("card" | "swap") => {
                    animated.take_card();
                    if sequence.as_deref() == Some("swap") { Mode::Player } else { Mode::Rest }
                }
                Some("notch") if open => Mode::Notch,
                _ if open => Mode::Player,
                _ => Mode::Rest,
            };
            let rest = motion::rest_size(&cfg, &media);
            let ([w, h, _, _, reveal], _) = motion.step(&cfg, mode, 1. / 60., rest, liquid_style);
            (mode, w, h, reveal, &mut animated, 1020, 304)
        } else {
            (mode, w as f32, h as f32, 1., &mut view, (w + 60) * 2, (h + 20) * 2)
        };
        let scale = if std::env::var_os("DI_NATIVE_SIZE").is_some() { 1 } else { 2 };
        let (width, height) = (width * scale / 2, height * scale / 2);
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
                    dpiX: 96. * scale as f32,
                    dpiY: 96. * scale as f32,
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
        let (mode, w, h) = if i >= 17 {
            use di_services::CardKind::*;
            let (kind, title, subtitle) = match i {
                17 => (Info, "Вид · Чёлка", ""),
                18 => (Vpn(true), "VPN подключён", "Германия"),
                19 => (Download, "Файл загружен", "Презентация.pdf · 3,8 МБ"),
                20 => (Timer, "Время вышло", ""),
                21 => (Message, "Сообщение", "Встречаемся сегодня в 18:00"),
                _ => (Reminder, "Напоминание", "Забрать заказ"),
            };
            let mut card = Card { kind, title: title.into(), subtitle: subtitle.into(), ..Default::default() };
            if kind == Download { card.file = Some("Презентация.pdf".into()); }
            if kind == Timer { card.buttons.push(("Ещё 5 мин".into(), "timer:5".into())); }
            view.alarm = kind == Reminder;
            let mode = ui::card_mode(&card, view.alarm, &cfg, |t,s,b| c.measure(t,s,b));
            view.card = Some(card);
            let (w,h) = mode.size(&cfg, (w,h));
            (mode,w,h)
        } else { (mode,w,h) };
        let rect = Rect(width as f32 / (2. * scale as f32) - w / 2., if liquid_style { 0. } else { 10. }, w, h);
        let outline = liquid_style.then(|| liquid::outline(rect, cfg.n("cornerRadius")));
        let mut sample;
        if matches!(i, 15 | 16) {
            view.show_volume = true;
            view.volume.level = media.volume;
            view.indicator_opacity = 1.;
        }
        let media = if (10..=14).contains(&i) {
            sample = media.clone();
            sample.keyboard = Some((Instant::now(), keyboard::sample(if i == 14 { 2 } else { i - 10 })));
            view.indicator_opacity = 1.;
            &sample
        } else {
            &media
        };
        let data = Data {
            media,
            shape: outline.as_deref(),
            ..data
        };
        view.draw(
            &mut c,
            rect,
            cfg.n("cornerRadius").min(h / 2.),
            mode,
            1.,
            reveal,
            &data,
            (-1., -1.),
            frame as f32 / 60.,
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

/// Одноразовый прогон в живом окне. Подменяет только точку проверки наведения.
/// Не двигает мышь, не создаёт ввода, не сохраняет содержимое окна.
pub struct HoverTest {
    frames: Vec<(u128, Mode, Rect, bool)>,
}
impl HoverTest {
    pub fn requested() -> Option<Self> {
        (std::env::var("DI_HOVER_TEST").as_deref() == Ok("1")).then(|| Self {
            frames: Vec::with_capacity(600),
        })
    }

    pub fn pointer(&self, elapsed: D, r: Rect) -> Option<(f32, f32)> {
        match elapsed.as_millis() {
            0..=999 | 2300..=3299 | 4600..=5599 | 6900..=7999 => Some((-1e4, -1e4)),
            1000..=6899 => Some((r.0 + r.2 / 2., r.1 + r.3 / 2.)),
            _ => None,
        }
    }

    pub fn frame(&mut self, elapsed: D, mode: Mode, r: Rect, ok: bool) {
        self.frames.push((elapsed.as_micros(), mode, r, ok));
    }
}

impl Drop for HoverTest {
    fn drop(&mut self) {
        let path = format!("hover-{}.csv", std::process::id());
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
            let _ = writeln!(f, "us,mode,width,height,present");
            for (us, mode, r, ok) in &self.frames {
                let _ = writeln!(f, "{us},{mode:?},{:.2},{:.2},{ok}", r.2, r.3);
            }
        }
    }
}
