use crate::{
    create_file, fail,
    frame::{Area, Frame},
    recognize, record, Event, Notice, Payload, Res,
};
use serde_json::Value;
use std::{
    io::{Cursor, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

type Pos = (i32, i32);
/// Окно закрывают извне: WM_CLOSE или смена мониторов.
const CLOSING: u32 = WM_APP + 1;
const PAPER: u32 = 0xf0ede6;
const DARK: u32 = 0x100f0d;
const PALETTE: [u32; 6] = [0xff453a, 0xffd60a, 0x30d158, 0x0a84ff, 0xffffff, 0];
fn color(c: u32) -> COLORREF {
    COLORREF(c.swap_bytes() >> 8)
}
fn rect(a: Area) -> RECT {
    RECT {
        left: a.x,
        top: a.y,
        right: a.x + a.w,
        bottom: a.y + a.h,
    }
}
fn fill(dc: HDC, r: Area, c: u32, outline: bool) {
    unsafe {
        let brush = CreateSolidBrush(color(c));
        if outline {
            FrameRect(dc, &rect(r), brush);
        } else {
            FillRect(dc, &rect(r), brush);
        }
        let _ = DeleteObject(brush.into());
    }
}
fn text(dc: HDC, x: i32, y: i32, s: &str, size: i32, c: u32) {
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let previous = SelectObject(dc, font.into());
        SetTextColor(dc, color(c));
        SetBkMode(dc, TRANSPARENT);
        let _ = TextOutW(dc, x, y, &s.encode_utf16().collect::<Vec<_>>());
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
    }
}

unsafe extern "system" fn proc_window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE | WM_DISPLAYCHANGE => {
            let _ = PostMessageW(Some(hwnd), CLOSING, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
struct Window(HWND);
impl Window {
    fn open(area: Area) -> Res<Self> {
        unsafe {
            let instance = GetModuleHandleW(None).map_err(fail)?.into();
            let class = w!("DynamicIsland.Native.Capture");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc_window),
                lpszClassName: class,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_CROSS).map_err(fail)?,
                ..Default::default()
            });
            let h = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class,
                w!("Снимок — DynamicIsland"),
                WS_POPUP,
                area.x,
                area.y,
                area.w,
                area.h,
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(fail)?;
            let window = Self(h);
            if SetTimer(Some(h), 1, 150, None) == 0 {
                return Err("Не создан таймер выделения".into());
            }
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
            Ok(window)
        }
    }
    fn show(&self, f: &Frame) -> Res<()> {
        unsafe {
            let dc = GetDC(Some(self.0));
            if dc.is_invalid() {
                return Err("Нет контекста окна захвата".into());
            }
            let r = BitBlt(dc, 0, 0, f.w, f.h, Some(f.dc), 0, 0, SRCCOPY);
            ReleaseDC(Some(self.0), dc);
            r.map_err(fail)
        }
    }
    fn message(&self, stop: &AtomicBool) -> Option<MSG> {
        unsafe {
            while !stop.load(Ordering::Acquire) {
                let mut m = MSG::default();
                if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                    return None;
                }
                match m.message {
                    WM_TIMER => continue,
                    WM_RBUTTONDOWN | CLOSING => return Some(m),
                    WM_KEYDOWN => {
                        let _ = TranslateMessage(&m);
                        return Some(m);
                    }
                    WM_CHAR | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => return Some(m),
                    _ => {
                        DispatchMessageW(&m);
                    }
                }
                if m.message == WM_PAINT {
                    return Some(m);
                }
            }
        }
        None
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.0), 1);
            let _ = DestroyWindow(self.0);
        }
    }
}

fn mouse(m: &MSG) -> Pos {
    (
        (m.lParam.0 as i16) as i32,
        ((m.lParam.0 >> 16) as i16) as i32,
    )
}
fn hex_at(img: &Frame, (x, y): Pos) -> String {
    let offset = ((y * img.w + x) * 4) as usize;
    let p = &img.bytes()[offset..];
    format!("#{:02X}{:02X}{:02X}", p[2], p[1], p[0])
}
fn loupe(dc: HDC, img: &Frame, (x, y): Pos) {
    let left = (x - 5).clamp(0, (img.w - 11).max(0));
    let top = (y - 5).clamp(0, (img.h - 11).max(0));
    let lx = if x + 170 > img.w { x - 158 } else { x + 24 };
    let ly = if y + 200 > img.h { y - 188 } else { y + 24 };
    fill(
        dc,
        Area {
            x: lx - 2,
            y: ly - 2,
            w: 136,
            h: 166,
        },
        DARK,
        false,
    );
    unsafe {
        let _ = StretchBlt(
            dc,
            lx,
            ly,
            132,
            132,
            Some(img.dc),
            left,
            top,
            11,
            11,
            SRCCOPY,
        );
    }
    fill(
        dc,
        Area {
            x: lx + (x - left) * 12,
            y: ly + (y - top) * 12,
            w: 12,
            h: 12,
        },
        0xffffff,
        true,
    );
    text(dc, lx + 26, ly + 136, &hex_at(img, (x, y)), 20, PAPER);
}
fn region(img: &Frame, area: Area, tool: &str, stop: &AtomicBool) -> Res<Option<Area>> {
    let view = area.bounds();
    let mut dim = img.copy(view)?;
    for v in dim.pixels() {
        *v = (*v as u16 * 3 / 5) as u8
    }
    let buffer = Frame::new(view.w, view.h)?;
    let hint = match tool {
        "qr" => "Выделите QR-код",
        "ocr" => "Выделите текст",
        "color" => "Выберите цвет",
        "record" => "Выделите область записи",
        _ => "Выделите область снимка",
    };
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    let r = info.rcMonitor;
    let mut cursor = (
        (p.x - area.x).clamp(0, area.w - 1),
        (p.y - area.y).clamp(0, area.h - 1),
    );
    let mut start = None;
    let window = Window::open(area)?;
    loop {
        unsafe {
            BitBlt(buffer.dc, 0, 0, view.w, view.h, Some(dim.dc), 0, 0, SRCCOPY).map_err(fail)?;
        }
        if let Some(a) = start {
            let rect = view.crop(a, cursor);
            if rect.w > 0 && rect.h > 0 {
                unsafe {
                    BitBlt(
                        buffer.dc,
                        rect.x,
                        rect.y,
                        rect.w,
                        rect.h,
                        Some(img.dc),
                        rect.x,
                        rect.y,
                        SRCCOPY,
                    )
                    .map_err(fail)?;
                }
                fill(buffer.dc, rect, PAPER, true);
                let top = (rect.y - 28).max(0);
                fill(
                    buffer.dc,
                    Area {
                        x: rect.x,
                        y: top,
                        w: 132,
                        h: 26,
                    },
                    DARK,
                    false,
                );
                text(
                    buffer.dc,
                    rect.x + 7,
                    top + 2,
                    &format!("{} × {}", rect.w, rect.h),
                    17,
                    PAPER,
                );
            }
        } else {
            let x = (r.left + r.right) / 2 - area.x - 205;
            let y = r.top - area.y + 22;
            fill(
                buffer.dc,
                Area {
                    x,
                    y,
                    w: 410,
                    h: 38,
                },
                DARK,
                false,
            );
            text(
                buffer.dc,
                x + 26,
                y + 8,
                &format!("{hint}  ·  Esc — отмена"),
                17,
                PAPER,
            );
            if tool == "color" {
                loupe(buffer.dc, img, cursor)
            }
        }
        window.show(&buffer)?;
        let Some(m) = window.message(stop) else {
            return Ok(None);
        };
        if matches!(m.message, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP) {
            let (x, y) = mouse(&m);
            cursor = (x.clamp(0, area.w), y.clamp(0, area.h));
        }
        match m.message {
            WM_RBUTTONDOWN | CLOSING => return Ok(None),
            WM_KEYDOWN if m.wParam.0 == 27 => return Ok(None),
            WM_LBUTTONDOWN if tool == "color" => {
                return Ok(Some(Area {
                    x: cursor.0.min(view.w - 1),
                    y: cursor.1.min(view.h - 1),
                    w: 1,
                    h: 1,
                }))
            }
            WM_LBUTTONDOWN => {
                start = Some(cursor);
                unsafe {
                    SetCapture(window.0);
                }
            }
            WM_LBUTTONUP if start.is_some() => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let result = view.crop(start.unwrap(), cursor);
                return Ok((result.w >= 6 && result.h >= 6).then_some(result));
            }
            _ => {}
        }
    }
}

pub(crate) fn select(
    tool: &str,
    cfg: &Value,
    events: &Sender<Event>,
    stop: &AtomicBool,
) -> Res<()> {
    let area = Area::all();
    let mut img = Frame::new(area.w, area.h)?;
    img.capture(area, false)?;
    if tool == "qr" {
        if let Some(s) = recognize::qr(&img) {
            let notice = Notice {
                open: link(&s),
                text: "QR-код скопирован".into(),
            };
            let _ = events.send(Event::Copy(Payload::Text(s), notice));
            return Ok(());
        }
    }
    let Some(rect) = region(&img, area, tool, stop)? else {
        return Ok(());
    };
    if tool == "color" {
        let _ = events.send(Event::Color(hex_at(&img, (rect.x, rect.y))));
        return Ok(());
    }
    let abs = Area {
        x: area.x + rect.x,
        y: area.y + rect.y,
        ..rect
    };
    if tool == "record" {
        drop(img);
        return record::run(abs, cfg, events, stop);
    }
    let crop = img.copy(rect)?;
    drop(img);
    if tool == "shot" {
        return edit(crop, abs, cfg, events, stop);
    }
    let output = if tool == "ocr" {
        recognize::ocr(&crop).map_err(fail)?
    } else {
        recognize::qr(&crop).ok_or("QR-код не найден")?
    };
    if output.is_empty() {
        return Err("Текст не найден".into());
    }
    let notice = Notice {
        open: (tool == "qr").then(|| link(&output)).flatten(),
        text: format!("Скопировано символов · {}", output.chars().count()),
    };
    let _ = events.send(Event::Copy(Payload::Text(output), notice));
    Ok(())
}

/// Открывать из QR разрешаем только https-ссылку без пробелов и служебных знаков.
fn link(s: &str) -> Option<String> {
    let s = s.trim();
    (s.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        && s.len() > 8
        && !s.chars().any(|c| c.is_whitespace() || c.is_control()))
    .then(|| s.to_string())
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Arrow,
    Box,
    Marker,
    Text,
    Blur,
}
const TOOLS: [Tool; 5] = [Tool::Arrow, Tool::Box, Tool::Marker, Tool::Text, Tool::Blur];
const LABELS: [&str; 5] = ["Стрелка", "Рамка", "Маркер", "Текст", "Размыть"];
struct Mark {
    tool: Tool,
    color: u32,
    start: Pos,
    end: Pos,
    label: String,
}
impl Mark {
    fn draw(&self, img: &mut Frame) {
        let dc = img.dc;
        let size = (img.w / 900).clamp(1, 3);
        let (x, y) = self.start;
        let (u, v) = self.end;
        let r = Area {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
        .crop(self.start, self.end);
        match self.tool {
            Tool::Text => text(dc, x, y, &self.label, (img.h / 28).max(18), self.color),
            Tool::Box => {
                for i in 0..(3 * size).min(r.w / 2).min(r.h / 2) {
                    fill(
                        dc,
                        Area {
                            x: r.x + i,
                            y: r.y + i,
                            w: r.w - i * 2,
                            h: r.h - i * 2,
                        },
                        self.color,
                        true,
                    );
                }
            }
            Tool::Arrow => unsafe {
                let pen = CreatePen(PS_SOLID, 4 * size, color(self.color));
                let prev = SelectObject(dc, pen.into());
                let _ = MoveToEx(dc, x, y, None);
                let _ = LineTo(dc, u, v);
                let angle = ((v - y) as f32).atan2((u - x) as f32);
                for a in [angle - 0.5, angle + 0.5] {
                    let _ = MoveToEx(dc, u, v, None);
                    let _ = LineTo(
                        dc,
                        u - (16. * size as f32 * a.cos()) as i32,
                        v - (16. * size as f32 * a.sin()) as i32,
                    );
                }
                SelectObject(dc, prev);
                let _ = DeleteObject(pen.into());
            },
            Tool::Marker | Tool::Blur => {
                let width = img.w;
                let data = img.pixels();
                let step = if self.tool == Tool::Blur {
                    10 * size
                } else {
                    1
                };
                let c = self.color.to_le_bytes();
                for j in (r.y..r.y + r.h).step_by(step as usize) {
                    for i in (r.x..r.x + r.w).step_by(step as usize) {
                        let index = ((j * width + i) * 4) as usize;
                        let mut block = [0; 3];
                        if self.tool == Tool::Blur {
                            block.copy_from_slice(&data[index..index + 3]);
                        } else {
                            for k in 0..3 {
                                block[k] =
                                    ((data[index + k] as u16 * 62 + c[k] as u16 * 38) / 100) as u8
                            }
                        }
                        for b in j..(j + step).min(r.y + r.h) {
                            for a in i..(i + step).min(r.x + r.w) {
                                let pos = ((b * width + a) * 4) as usize;
                                data[pos..pos + 3].copy_from_slice(&block);
                            }
                        }
                    }
                }
            }
        }
    }
}
fn export(img: &Frame, cfg: &Value, events: &Sender<Event>, copy: bool, save: bool) -> Res<()> {
    let mut png = Cursor::new(Vec::new());
    img.rgba()
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(fail)?;
    let bytes = png.into_inner();
    let mut saved = None;
    if save {
        let (path, mut file) = create_file(cfg, "png")?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(fail)?;
        saved = Some(path.display().to_string());
        let _ = events.send(Event::Notice(Notice {
            text: format!("Снимок сохранён · {}", path.display()),
            open: saved.clone(),
        }));
    }
    if copy {
        let _ = events.send(Event::Copy(
            Payload::Image(bytes, img.w as u32, img.h as u32),
            Notice {
                text: "Снимок скопирован".into(),
                open: saved,
            },
        ));
    }
    Ok(())
}
fn confirm(owner: HWND) -> bool {
    unsafe {
        let _ = ReleaseCapture();
        MessageBoxW(
            Some(owner),
            w!("Закрыть без сохранения? Разметка будет потеряна."),
            w!("DynamicIsland"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST,
        ) == IDYES
    }
}
fn edit(img: Frame, abs: Area, cfg: &Value, events: &Sender<Event>, stop: &AtomicBool) -> Res<()> {
    let center = POINT {
        x: abs.x + abs.w / 2,
        y: abs.y + abs.h / 2,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
        .ok()
        .map_err(fail)?;
    }
    let r = info.rcWork;
    let (mut dpi, mut other) = (96, 96);
    unsafe {
        let monitor = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
    }
    // 620 — ширина панели вместе с надписью о состоянии.
    let k = (dpi as f32 / 96.)
        .min((r.right - r.left - 16) as f32 / 620.)
        .max(1.);
    let p = |v: i32| (v as f32 * k).round() as i32;
    let area = |x, y, w, h| Area {
        x: p(x),
        y: p(y),
        w: p(w),
        h: p(h),
    };
    let width = (img.w + p(24)).max(p(940)).min(r.right - r.left - 16);
    let height = (img.h + p(114)).min(r.bottom - r.top - 16);
    // Ширина панели в единицах 96 DPI.
    let panel = (width as f32 / k) as i32;
    if width < p(520) || height < p(110) {
        return Err("Мало места для редактирования".into());
    }
    let window = Window::open(Area {
        x: (r.left + r.right - width) / 2,
        y: (r.top + r.bottom - height) / 2,
        w: width,
        h: height,
    })?;
    let buffer = Frame::new(width, height)?;
    let scale = ((width - p(24)) as f64 / img.w as f64)
        .min((height - p(110)) as f64 / img.h as f64)
        .min(1.);
    let w = (img.w as f64 * scale).round().max(1.) as i32;
    let h = (img.h as f64 * scale).round().max(1.) as i32;
    let ox = (width - w) / 2;
    let oy = p(98);
    let mut tool = 0usize;
    let mut swatch = 0usize;
    let mut marks: Vec<Mark> = vec![];
    let mut current: Option<Mark> = None;
    let mut committed = img.copy(abs.bounds())?;
    let mut preview = img.copy(abs.bounds())?;
    let mut rebuild = false;
    let mut status = String::new();
    loop {
        if rebuild {
            unsafe {
                BitBlt(
                    committed.dc,
                    0,
                    0,
                    img.w,
                    img.h,
                    Some(img.dc),
                    0,
                    0,
                    SRCCOPY,
                )
                .map_err(fail)?;
            }
            for m in &marks {
                m.draw(&mut committed)
            }
            rebuild = false;
        }
        unsafe {
            BitBlt(
                preview.dc,
                0,
                0,
                img.w,
                img.h,
                Some(committed.dc),
                0,
                0,
                SRCCOPY,
            )
            .map_err(fail)?;
        }
        if let Some(mark) = &current {
            mark.draw(&mut preview)
        }
        fill(
            buffer.dc,
            Area {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
            DARK,
            false,
        );
        for (i, s) in LABELS.iter().enumerate() {
            let x = 10 + i as i32 * 84;
            fill(
                buffer.dc,
                area(x, 10, 80, 32),
                if tool == i { PAPER } else { 0x282728 },
                false,
            );
            text(
                buffer.dc,
                p(x + 9),
                p(16),
                s,
                p(16),
                if tool == i { DARK } else { PAPER },
            );
        }
        for (i, c) in PALETTE.iter().enumerate() {
            let x = 12 + i as i32 * 32;
            fill(buffer.dc, area(x, 56, 26, 26), *c, false);
            if i == swatch {
                fill(buffer.dc, area(x - 2, 54, 30, 30), PAPER, true)
            }
        }
        for (i, s) in ["Отмена", "Копировать", "Сохранить", "Готово"]
            .iter()
            .enumerate()
        {
            let step = ((panel - 216) / 4).min(108);
            let x = 206 + i as i32 * step;
            fill(
                buffer.dc,
                area(x, 52, step - 4, 34),
                if i == 3 { PAPER } else { 0x282728 },
                false,
            );
            text(
                buffer.dc,
                p(x + 6),
                p(60),
                s,
                p(if step < 96 { 12 } else { 16 }),
                if i == 3 { DARK } else { PAPER },
            );
        }
        text(buffer.dc, p(panel - 58), p(16), "Esc", p(16), PAPER);
        text(buffer.dc, p(436), p(16), &status, p(16), 0xff756a);
        unsafe {
            SetStretchBltMode(buffer.dc, HALFTONE);
            StretchBlt(
                buffer.dc,
                ox,
                oy,
                w,
                h,
                Some(preview.dc),
                0,
                0,
                img.w,
                img.h,
                SRCCOPY,
            )
            .ok()
            .map_err(fail)?;
        }
        window.show(&buffer)?;
        let Some(m) = window.message(stop) else {
            return Ok(());
        };
        let (x, y) = mouse(&m);
        let pos = (
            ((x - ox) as f64 / scale).round().clamp(0., img.w as f64) as i32,
            ((y - oy) as f64 / scale).round().clamp(0., img.h as f64) as i32,
        );
        let mut action = None;
        let mut close = false;
        // Координаты панели в единицах 96 DPI.
        let (tx, ty) = ((x as f32 / k) as i32, (y as f32 / k) as i32);
        match m.message {
            CLOSING | WM_RBUTTONDOWN => close = true,
            WM_KEYDOWN if m.wParam.0 == 27 => {
                // При наборе подписи Esc отменяет только её.
                if current.as_ref().is_some_and(|v| v.tool == Tool::Text) {
                    current = None;
                } else {
                    close = true;
                }
            }
            WM_KEYDOWN if m.wParam.0 == 90 && unsafe { GetKeyState(17) } < 0 => action = Some(0),
            WM_KEYDOWN if m.wParam.0 == 13 => {
                if let Some(mark) = current.take() {
                    marks.push(mark);
                    rebuild = true
                } else {
                    action = Some(3)
                }
            }
            WM_CHAR => {
                if let Some(mark) = current.as_mut().filter(|v| v.tool == Tool::Text) {
                    if m.wParam.0 == 8 {
                        mark.label.pop();
                    } else if let Some(ch) =
                        char::from_u32(m.wParam.0 as u32).filter(|c| !c.is_control())
                    {
                        if mark.label.len() < 4096 {
                            mark.label.push(ch)
                        }
                    }
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(mark) = current.take() {
                    marks.push(mark);
                    rebuild = true
                }
                if (10..42).contains(&ty) {
                    if (10..430).contains(&tx) {
                        tool = ((tx - 10) / 84) as usize
                    }
                    if tx >= panel - 62 {
                        close = true;
                    }
                } else if (52..86).contains(&ty) {
                    if (12..204).contains(&tx) {
                        swatch = ((tx - 12) / 32) as usize
                    }
                    if tx >= 206 {
                        let index = (tx - 206) / ((panel - 216) / 4).min(108);
                        if index < 4 {
                            action = Some(index)
                        }
                    }
                } else if (ox..ox + w).contains(&x) && (oy..oy + h).contains(&y) {
                    current = Some(Mark {
                        tool: TOOLS[tool],
                        color: PALETTE[swatch],
                        start: pos,
                        end: pos,
                        label: String::new(),
                    });
                    if TOOLS[tool] != Tool::Text {
                        unsafe {
                            SetCapture(window.0);
                        }
                    }
                }
            }
            WM_MOUSEMOVE if TOOLS[tool] != Tool::Text => {
                if let Some(mark) = current.as_mut() {
                    mark.end = pos
                } else {
                    continue;
                }
            }
            WM_LBUTTONUP if TOOLS[tool] != Tool::Text => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(mut mark) = current.take() {
                    mark.end = pos;
                    marks.push(mark);
                    rebuild = true
                }
            }
            _ => {}
        }
        if close {
            let labelled = current
                .as_ref()
                .is_some_and(|v| v.tool == Tool::Text && !v.label.is_empty());
            if (marks.is_empty() && !labelled) || confirm(window.0) {
                return Ok(());
            }
        }
        if let Some(a) = action {
            if a == 0 {
                if current.take().is_none() {
                    marks.pop();
                    rebuild = true
                }
            } else {
                match export(&preview, cfg, events, a != 2, a != 1) {
                    Ok(()) if a == 3 => return Ok(()),
                    Ok(()) => {
                        status = if a == 1 {
                            "Отправлено в буфер"
                        } else {
                            "Сохранено"
                        }
                        .into()
                    }
                    Err(e) => {
                        status = "Ошибка сохранения".into();
                        let _ = events.send(Event::Message(e));
                    }
                }
            }
        }
    }
}
