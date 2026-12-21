use super::*;

pub(super) struct Brush<'a> {
    pub(super) dc: HDC,
    pub(super) v: &'a View,
    state: i32,
}
impl Drop for Brush<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = RestoreDC(self.dc, self.state);
        }
    }
}

impl<'a> Brush<'a> {
    pub(super) unsafe fn new(v: &'a View, dc: HDC) -> Self {
        let state = SaveDC(dc);
        SelectObject(dc, GetStockObject(NULL_PEN));
        SelectObject(dc, GetStockObject(DC_BRUSH));
        SetBkMode(dc, TRANSPARENT);
        Self { dc, v, state }
    }
    pub(super) fn block(&self, r: RECT, radius: i32, ink: COLORREF) {
        unsafe {
            SetDCBrushColor(self.dc, ink);
            let d = px(2 * radius, self.v.scale);
            if radius > 0 {
                let _ = RoundRect(self.dc, r.left, r.top, r.right + 1, r.bottom + 1, d, d);
            } else {
                FillRect(self.dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
            }
        }
    }
    pub(super) fn text(
        &self,
        mut r: RECT,
        label: &str,
        font: usize,
        ink: COLORREF,
        align: DRAW_TEXT_FORMAT,
    ) {
        unsafe {
            let prev = SelectObject(self.dc, self.v.fonts[font].into());
            SetTextColor(self.dc, ink);
            let mut s = label
                .chars()
                .take(240)
                .collect::<String>()
                .encode_utf16()
                .collect::<Vec<_>>();
            DrawTextW(
                self.dc,
                &mut s,
                &mut r,
                align | DT_NOPREFIX | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            SelectObject(self.dc, prev);
        }
    }
    pub(super) fn icon(&self, command: Cmd, r: RECT, ink: COLORREF) {
        let v = self.v;
        let s = &v.editor;
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let at = |x: i32, y: i32, w: i32, h: i32| {
            let x0 = cx + px(x, v.scale);
            let y0 = cy + px(y, v.scale);
            RECT {
                left: x0,
                top: y0,
                right: x0 + px(w, v.scale).max(1),
                bottom: y0 + px(h, v.scale).max(1),
            }
        };
        let glyph = match command {
            Folders | Move(_) => "\u{f12b}",
            More => "\u{e712}",
            Pin if s.pinned => "\u{e842}",
            Pin => "\u{e840}",
            Minimize => "\u{e921}",
            Maximize if s.maximized => "\u{e923}",
            Maximize => "\u{e922}",
            Close => "\u{e8bb}",
            Undo => "\u{e7a7}",
            Redo => "\u{e7a6}",
            Bold => "\u{e8dd}",
            Italic => "\u{e8db}",
            Underline => "\u{e8dc}",
            Strike => {
                self.text(r, "S", 1, ink, DT_CENTER);
                self.block(at(-7, 0, 14, 1), 0, ink);
                return;
            }
            Marker => {
                self.text(at(-11, -12, 22, 20), "\u{e70f}", 4, ink, DT_CENTER);
                self.block(at(-8, 8, 16, 3), 1, v.theme.tone(0xffcc53, 0xe29d02));
                return;
            }
            Bullets => "\u{e8fd}",
            Numbers => {
                for i in 0..3 {
                    let y = -7 + 6 * i;
                    self.block(at(-2, y, 11, 1), 0, ink);
                }
                // Numbered list glyph, drawn as two small figures and three baselines.
                self.block(at(-7, -8, 1, 4), 0, ink);
                self.block(at(-8, -8, 2, 1), 0, ink);
                for (x, y, w, h) in [
                    (-9, 0, 4, 1),
                    (-6, 0, 1, 3),
                    (-9, 2, 4, 1),
                    (-9, 2, 1, 3),
                    (-9, 4, 4, 1),
                ] {
                    self.block(at(x, y, w, h), 0, ink);
                }
                return;
            }
            Task => "\u{e930}",
            Save => "\u{e74e}",
            Smaller => "\u{e738}",
            Larger => "\u{e710}",
            New => "\u{e710}",
            Copy | CopyText => "\u{e8c8}",
            Clear => "\u{e75c}",
            Cut => "\u{e8c6}",
            Paste => "\u{e77f}",
            SelectAll => "\u{e8b3}",
            Delete => "\u{e74d}",
            Zoom => "\u{e71e}",
        };
        let small = matches!(command, Minimize | Maximize | Close | Smaller | Larger);
        self.text(r, glyph, if small { 6 } else { 4 }, ink, DT_CENTER);
    }
}

fn plural(n: usize, forms: [&'static str; 3]) -> String {
    let i = if (11..=14).contains(&(n % 100)) {
        2
    } else {
        match n % 10 {
            1 => 0,
            2..=4 => 1,
            _ => 2,
        }
    };
    format!("{n} {}", forms[i])
}

unsafe fn draw(v: &View, dc: HDC) {
    let brush = Brush::new(v, dc);
    let r = |x, y, w, h| v.rect(x, y, w, h);
    let block = |b, rad, c| brush.block(b, rad, c);
    let text = |b, s: &str, f, c, a| brush.text(b, s, f, c, a);
    let (w, h) = (v.width, v.height);
    let t = v.theme;
    let s = &v.editor;
    let base = t.tone(0x19191b, 0xf3f3f6);
    let line = t.tone(0x37373b, 0xdedee3);
    block(r(0, 0, w + 1, h + 1), 0, base);
    block(r(0, HEADER - 1, w, 1), 0, line);
    block(r(10, TOOLBAR, w - 20, h - TOOLBAR - FOOTER), 13, line);
    block(
        r(11, TOOLBAR + 1, w - 22, h - TOOLBAR - FOOTER - 2),
        12,
        t.paper(),
    );
    let title = r(160, 6, w - 386, 34);
    text(title, &s.title, 7, t.fg(), DT_LEFT);
    let mut hint = None;
    for (cmd, b) in cells(w, h) {
        let enabled = s.enabled(cmd);
        let focused = s.keyboard == Some(cmd);
        let hover = s.keyboard.is_none() && v.hover == Some(Hover::Editor(cmd));
        let active = s.active(cmd);
        let pressed = s.pressed == Some(cmd);
        let mut ink = if !enabled {
            t.tone(0x68686e, 0xabadb5)
        } else if active {
            t.accent()
        } else {
            t.tone(0xe4e4e9, 0x34353a)
        };
        let mut area = b.rect(v);
        if matches!(cmd, Bold | Bullets | Minimize) {
            let mut divider = r(b.0 - 6, b.1 + 8, 1, 18);
            divider.right = divider.left + 1;
            block(divider, 0, line);
        }
        if hover || focused {
            hint = Some(cmd);
        }
        if focused {
            block(r(b.0, b.1, b.2, b.3), 10, t.accent());
        }
        if enabled && (active || hover || pressed || focused || cmd == Folders || cmd == Save) {
            let shade = if cmd == Close && hover {
                ink = rgb(0xffffff);
                rgb(0xcb3540)
            } else if pressed || active && hover {
                t.tone(0x314d6c, 0xc1dbff)
            } else if active {
                t.selected()
            } else if hover {
                t.tone(0x39393f, 0xe0e1e6)
            } else if cmd == Save {
                t.tone(0x242427, 0xe9eaee)
            } else {
                t.surface()
            };
            let pad = if matches!(cmd, Save | Folders) && !focused {
                0
            } else {
                2
            };
            let y = if focused { 2 } else { 1 };
            block(r(b.0 + pad, b.1 + y, b.2 - 2 * pad, b.3 - 2 * y), 9, shade);
        }
        match cmd {
            Folders => {
                brush.icon(cmd, r(b.0 + 4, b.1, 29, b.3), t.tone(0xffcb58, 0xb36a06));
                text(
                    r(b.0 + 36, b.1, b.2 - 59, b.3),
                    &s.folder,
                    5,
                    t.fg(),
                    DT_LEFT,
                );
                text(
                    r(b.0 + b.2 - 21, b.1, 16, b.3),
                    "\u{e70d}",
                    6,
                    t.muted(),
                    DT_CENTER,
                );
            }
            Save => {
                let (glyph, label, accent) = match v.save {
                    SaveState::Pending => ("\u{e895}", "Сохранить", t.accent()),
                    SaveState::Saved => ("\u{e73e}", "Сохранено", t.tone(0x65ce9b, 0x177747)),
                    SaveState::Failed => ("\u{e7ba}", "Повторить", t.alert()),
                    SaveState::Blank => ("\u{e74e}", "Сохранить", t.muted()),
                };
                text(r(b.0 + 6, b.1, 25, b.3), glyph, 4, accent, DT_CENTER);
                text(
                    r(b.0 + 33, b.1, b.2 - 37, b.3),
                    label,
                    2,
                    if v.save == SaveState::Failed {
                        accent
                    } else {
                        t.fg()
                    },
                    DT_LEFT,
                );
            }
            Zoom => text(area, &format!("{}%", s.zoom), 2, t.muted(), DT_CENTER),
            _ => {
                if pressed {
                    area.top += 1;
                }
                brush.icon(cmd, area, ink)
            }
        }
    }
    let footer = if v.save == SaveState::Failed {
        "Не удалось сохранить заметку".into()
    } else if let Some(cmd) = hint {
        let (action, key) = s.description(cmd);
        if key.is_empty() {
            action.to_string()
        } else {
            format!("{action}    {key}")
        }
    } else if s.selection.length > 0 {
        format!(
            "Выделено  ·  {}",
            plural(s.selection.length as usize, ["знак", "знака", "знаков"])
        )
    } else if s.letters == 0 {
        "Первая строка станет заголовком".into()
    } else {
        format!(
            "{}   ·   {}",
            plural(s.words, ["слово", "слова", "слов"]),
            plural(s.letters, ["знак", "знака", "знаков"])
        )
    };
    text(
        r(22, h - FOOTER, w - 166, FOOTER),
        &footer,
        2,
        if v.save == SaveState::Failed {
            t.alert()
        } else {
            t.muted()
        },
        DT_LEFT,
    );
}

pub(in crate::windows_ui) unsafe fn paint(v: &View, dc: HDC) {
    // One blit keeps the chrome steady when crossing buttons or resizing.
    let width = px(v.width + 1, v.scale);
    let height = px(v.height + 1, v.scale);
    let buf = CreateCompatibleDC(Some(dc));
    if buf.is_invalid() {
        return draw(v, dc);
    }
    let bitmap = CreateCompatibleBitmap(dc, width, height);
    if bitmap.is_invalid() {
        let _ = DeleteDC(buf);
        return draw(v, dc);
    }
    let old = SelectObject(buf, bitmap.into());
    draw(v, buf);
    let _ = BitBlt(dc, 0, 0, width, height, Some(buf), 0, 0, SRCCOPY);
    SelectObject(buf, old);
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(buf);
}
