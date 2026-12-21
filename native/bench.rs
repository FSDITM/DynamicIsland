//! Opt-in, finite measurement of the actual swap chain, window region and
//! layered shadow. No media services, clipboard, hotkeys or preferences.
use super::*;
use std::io::BufWriter;
use windows::Win32::Foundation::HWND;

/// Check the actual Win32 overlap path with an unactivated 16-pixel window.
/// The test's process is the only selected executable. No settings are saved.
#[test]
#[ignore = "uses a temporary topmost window on the interactive desktop"]
fn desktop_app_rule() -> Res<()> {
    struct Probe(HWND);
    impl Drop for Probe {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    let exe = std::env::current_exe().map_err(err)?;
    let mut cfg = config::defaults();
    cfg["hideInFullscreen"] = json!(false);
    cfg["islandStyle"] = json!("Liquid");
    cfg["horizontalOffset"] = json!(-475);
    cfg["collapseApps"] = json!([exe.to_string_lossy()]);
    cfg["collapsedLook"] = json!("Hidden");
    let stage = Stage::new(&cfg).map_err(err)?;
    let Rect(x, y, w, _) = stage.rect(cfg.n("restWidth"), cfg.n("restHeight"), 0.);
    let left = stage.left + ((x + w / 2.) * stage.scale) as i32;
    let top = stage.top + (y * stage.scale) as i32;
    let probe = Probe(unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("STATIC"),
            w!("DynamicIsland test"),
            WS_POPUP,
            left,
            top,
            16,
            16,
            None,
            None,
            None,
            None,
        )
        .map_err(err)?
    });
    let scan = |own, values: &Value| {
        let mut watch = Watch::default();
        watch.poll(own, &stage, values);
        watch
    };
    unsafe {
        SetWindowPos(
            probe.0,
            Some(HWND_TOPMOST),
            left,
            top,
            16,
            16,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
        .map_err(err)?;
    }
    let selected = scan(HWND::default(), &cfg);
    assert!(selected.covered && selected.notch && selected.hides_island(&cfg));
    assert!(!scan(probe.0, &cfg).hides_island(&cfg));
    cfg["collapsedLook"] = json!("Notch");
    let strip = scan(HWND::default(), &cfg);
    assert!(strip.notch && !strip.hides_island(&cfg));
    cfg["collapsedLook"] = json!("Hidden");
    cfg["collapseMode"] = json!("Never");
    assert!(!scan(HWND::default(), &cfg).hides_island(&cfg));
    cfg["collapseMode"] = json!("ListedApps");
    drop(probe);
    assert!(!scan(HWND::default(), &cfg).hides_island(&cfg));
    Ok(())
}

#[test]
#[ignore = "briefly displays a separate non-activating test island on the desktop"]
fn desktop_motion() -> Res<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).map_err(err)?;
        let result = sample();
        OleUninitialize();
        result
    }
}

fn sample() -> Res<()> {
    let mut cfg = config::defaults();
    cfg["islandStyle"] = json!("Liquid");
    cfg["restWidth"] = json!(185);
    cfg["animationSpeed"] = json!(0.4);
    cfg["horizontalOffset"] = json!(-475);
    cfg["islandInCapture"] = json!(true);
    let mut window = Window::motion_probe().map_err(err)?;
    let stage = Stage::new(&cfg).map_err(err)?;
    let mut gpu = Gpu::new(window.hwnd, stage.width, stage.height, stage.scale, "").map_err(err)?;
    window.place(&stage, &cfg).map_err(err)?;
    let mut layer = passive::Passive::default();
    let mut motion = Motion::start(&cfg);
    let mut view = View::default();
    let mut media = State::default();
    media.playing = true;
    media.title = "Прогулка у моря".into();
    media.artist = "Декабрь".into();
    media.duration = 180.;
    media.battery = Some(68);
    media.volume = 0.32;
    media.dark = true;
    let changes = di_services::track_change_frames();
    let mut skipped = [false; 2];
    let rate = std::env::var("DI_BENCH_RATE").unwrap_or_else(|_| "120".to_owned());
    let hz = pacing::rate(&rate, stage.refresh_hz);
    let mut waiter = pacing::Waiter::new();
    let mut rows = Vec::with_capacity(1500);
    let begin = Instant::now();
    let mut clock = pacing::Clock::new(begin, hz);
    loop {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if matches!(msg.message, WM_QUIT | WM_CLOSE) {
                    return Err("interrupted".into());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let now = Instant::now();
        if !clock.due(now) {
            waiter.wait(clock.deadline());
            continue;
        }
        let t = now.duration_since(begin);
        let mode = match t.as_millis() {
            0..=499 => Mode::Rest,
            500..=4099 if (t.as_millis() - 500) % 900 >= 475 => Mode::Rest,
            500..=5199 => Mode::Player,
            5200..=6199 => Mode::Rest,
            _ => break,
        };
        let dt = clock.begin(now, !rows.is_empty());
        // The last full second stays expanded. Exercise a skip, an empty
        // session list and a return to the original track within that window.
        if (4350..5100).contains(&t.as_millis()) {
            let frame = ((t.as_micros() - 4_350_000) * 120 / 1_000_000) as usize;
            media = changes[frame].clone();
            for (i, (at, op)) in [(6, "next"), (56, "prev")].into_iter().enumerate() {
                if frame >= at && !skipped[i] {
                    view.feedback.press_skip(op);
                    skipped[i] = true;
                }
            }
        }
        let ([w, h, y, fade, reveal], moving) = motion.step(&cfg, mode, dt, (185., 38.), true);
        let rect = stage.rect(w, h, y);
        let radius = cfg.n("cornerRadius").min(h / 2.).min(w / 2.);
        let shape = liquid::outline(rect, radius, stage.bottom);
        let data = Data {
            shape: Some(&shape),
            unavailable_keys: &[],
            cfg: &cfg,
            media: &media,
            clips: &[],
            shelf: &[],
            colors: &[],
        };
        gpu.draw(|canvas| {
            view.draw(
                canvas,
                rect,
                radius,
                mode,
                fade,
                reveal,
                &data,
                (-1e4, -1e4),
                t.as_secs_f32(),
            );
        })
        .map_err(err)?;
        let drawn = now.elapsed();
        if (4400..5100).contains(&t.as_millis()) {
            for button in ["next", "prev", "play", "seek"] {
                assert!(
                    view.hits.iter().any(|(_, id)| id == button),
                    "missing {button} at {t:?}"
                );
            }
        }
        window.shape_poly(&shape, stage.scale).map_err(err)?;
        let shaped = now.elapsed();
        let shadow = passive::Shadow::new(&cfg, rect, fade);
        if !layer.draw(window.hwnd, &stage, &cfg, shadow, Some(&shape), None) {
            return Err("shadow unavailable".into());
        }
        let total = now.elapsed();
        rows.push((
            t.as_micros(),
            mode,
            moving,
            w,
            drawn.as_micros(),
            (shaped - drawn).as_micros(),
            (total - shaped).as_micros(),
            total.as_micros(),
        ));
    }
    assert_eq!(skipped, [true, true]);
    let file =
        std::path::PathBuf::from("target").join(format!("frames-{}.csv", std::process::id()));
    let mut out = BufWriter::new(
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&file)
            .map_err(err)?,
    );
    writeln!(
        out,
        "us,mode,moving,width,gpu_us,region_us,shadow_us,total_us"
    )
    .map_err(err)?;
    for (us, mode, moving, w, draw, shape, shadow, total) in &rows {
        writeln!(
            out,
            "{us},{mode:?},{moving},{w:.2},{draw},{shape},{shadow},{total}"
        )
        .map_err(err)?;
    }
    out.flush().map_err(err)?;
    println!(
        "{} frames, target {hz} Hz, output {} Hz, scale {}, {}",
        rows.len(),
        stage.refresh_hz,
        stage.scale,
        file.display()
    );
    Ok(())
}
