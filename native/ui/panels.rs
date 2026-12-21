//! Панели раскрытого островка. Все координаты здесь локальны для рабочей
//! области под вкладками, включая прямоугольники нажатий и ползунков.
use super::*;

const ORANGE: u32 = 0xffe77619;
const CORAL: u32 = 0xffe64953;
const WHITE: u32 = 0xffffffff;

fn note_date(value: &str, today: chrono::NaiveDate) -> String {
    let date = chrono::DateTime::parse_from_rfc3339(value)
        .map(|t| t.with_timezone(&Local).date_naive())
        .or_else(|_| chrono::NaiveDate::parse_from_str(value.get(..10).unwrap_or(""), "%Y-%m-%d"));
    let Ok(date) = date else { return String::new() };
    match (today - date).num_days() {
        0 => "Сегодня".into(),
        1 => "Вчера".into(),
        _ if date.year() == today.year() => {
            format!("{} {}", date.day(), MONTHS[date.month0() as usize])
        }
        _ => format!(
            "{} {} {}",
            date.day(),
            MONTHS[date.month0() as usize],
            date.year()
        ),
    }
}

/// Фильтр «Все» доступен на каждой странице. Перелистывание выбирает первую
/// папку на соседней странице обычным действием folder: и сбрасывает прокрутку.
#[derive(Debug, PartialEq)]
struct FolderPage {
    visible: std::ops::Range<usize>,
    previous: Option<usize>,
    next: Option<usize>,
}

const ARROW_SPACE: f32 = 24.;

fn folder_page(widths: &[f32], active: usize, room: f32) -> FolderPage {
    let paging = widths.iter().sum::<f32>() > room;
    let limit = room - if paging { 2. * ARROW_SPACE } else { 0. };
    let mut previous = None;
    let mut first = 0;
    loop {
        let mut end = first;
        let mut used = 0.;
        while let Some(&size) = widths.get(end) {
            if end > first && used + size > limit {
                break;
            }
            used += size;
            end += 1;
        }
        let next = (end < widths.len()).then_some(end);
        if active < end || next.is_none() {
            return FolderPage {
                visible: first..end,
                previous,
                next,
            };
        }
        previous = Some(first);
        first = end;
    }
}

fn sky_daylight(time: &str, sunrise: &str, sunset: &str, current: bool) -> bool {
    let minutes = |value: &str| {
        let (h, m) = value.split_once(':')?;
        let (h, m) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?);
        if h < 24 && m < 60 {
            Some(60 * h + m)
        } else {
            None
        }
    };
    match (minutes(time), minutes(sunrise), minutes(sunset)) {
        (Some(t), Some(start), Some(end)) if start < end => (start..end).contains(&t),
        _ => current,
    }
}

fn weather_title(description: &str) -> &str {
    // Полный ответ службы содержит также ветер и ощущаемую температуру.
    description.split('·').next().unwrap_or("").trim()
}

struct Rows {
    start: usize,
    capacity: usize,
    step: f32,
    width: f32,
    top: f32,
}

impl Rows {
    fn new(area: R, count: usize, first: &mut usize, spacing: f32) -> Self {
        let capacity = ((area.3 / spacing).floor() as usize).max(1);
        *first = (*first).min(count.saturating_sub(capacity));
        // Одноимённые строки остаются компактными даже на высоких панелях.
        let step = (area.3 / capacity.min(count).max(1) as f32).min(spacing + 9.);
        Self {
            start: *first,
            capacity,
            step,
            width: area.2 - if count > capacity { 8. } else { 0. },
            top: area.1,
        }
    }

    fn rect(&self, index: usize) -> R {
        R(
            0.,
            self.top + index as f32 * self.step,
            self.width,
            self.step,
        )
    }
}

/// В расчёт входят интервалы между командами и поля над первой строкой.
/// Видимая подсветка и область нажатия всегда используют один прямоугольник.
fn text_commands(w: f32, h: f32) -> (R, [R; 16]) {
    let gap = if h < 190. { 4. } else { 6. };
    let row_h = ((h - 65. - 4. * gap) / 4.).clamp(20., 35.);
    let start_y = h - 2. - 4. * row_h - 3. * gap;
    let preview = R(0., 31., w, start_y - 31. - gap - 2.);
    let width = (w - gap * 3.) / 4.;
    let commands = std::array::from_fn(|i| {
        R(
            (i % 4) as f32 * (width + gap),
            start_y + (i / 4) as f32 * (row_h + gap),
            width,
            row_h,
        )
    });
    (preview, commands)
}

impl Paint<'_> {
    fn panel_ink(&self, dark: u32, light: u32) -> u32 {
        if self.light {
            light
        } else {
            dark
        }
    }

    fn group(&self, b: R) {
        self.fill(b, 12., self.panel_ink(0x10d4deff, 0x9cffffff));
    }

    fn hover_fill(&self, b: R) -> bool {
        let over = self.over(b);
        if over {
            self.fill(b, 8., self.surface);
        }
        over
    }

    fn panel_action(&mut self, b: R, label: &str, glyph: &str, op: &str, color: u32) {
        let over = self.hover_fill(b);
        let cy = b.1 + b.3 * 0.5;
        let size = 11.5;
        let icon = if glyph.is_empty() || label.is_empty() {
            0.
        } else {
            19.
        };
        let text = self.c.measure(label, size, false).min(b.2 - icon - 4.);
        let cx = b.0 + (b.2 - text - icon) * 0.5;
        let ink = if over && color == self.muted {
            self.fg
        } else {
            color
        };
        if !glyph.is_empty() {
            self.glyph(glyph, cx + icon * 0.35, cy, 13., ink);
        }
        if !label.is_empty() {
            self.fit(label, cx + icon, cy + 4., text + 2., size, false, ink);
        }
        self.hit(b, op);
    }

    fn group_rows(&mut self, rows: &Rows, count: usize) {
        let height = rows.step * rows.capacity.min(count) as f32;
        self.scrollbar(
            rows.width + 3.,
            rows.top,
            height,
            rows.start,
            count,
            rows.capacity,
        );
    }

    fn group_row(&self, b: R, first: bool, indent: f32) -> bool {
        let over = self.over(b);
        if !first {
            self.fill(R(b.0 + indent, b.1, b.2 - indent - 12., 0.7), 0., self.line);
        }
        if over {
            self.fill(R(b.0 + 2., b.1 + 1.5, b.2 - 4., b.3 - 3.), 11., self.hover);
        }
        over
    }

    fn panel_heading(&mut self, title: &str, count: Option<usize>) {
        self.text(title, 2., 17., 15., true, LEFT, self.fg);
        if let Some(n) = count.filter(|n| *n > 0) {
            let x = self.c.measure(title, 15., true) + 10.;
            let label = n.to_string();
            let width = (self.c.measure(&label, 11., true) + 12.).max(20.);
            self.fill(R(x, 2.5, width, 18.), 9., self.surface);
            self.text(&label, x + width * 0.5, 15.5, 11., true, CENTER, self.muted);
        }
    }

    // Короткие подписи здесь рисуются в пределах самой кнопки, даже если
    // пользователь заменил штатный шрифт более широким.
    fn centered_label(&mut self, b: R, label: &str, size: f32, bold: bool, color: u32) {
        let at = self.rect(R(b.0 + 2., b.1, b.2 - 4., b.3));
        self.c.text(at, label, size, bold as u8, CENTER, color);
    }

    pub(super) fn history(&mut self, w: f32, h: f32, d: &Data, scroll: &mut usize) {
        let count = d.clips.len();
        self.panel_heading("Буфер обмена", Some(count));
        if count == 0 {
            *scroll = 0;
            let x = w / 2.;
            let y = h / 2. - 9.;
            self.glyph("\u{E77F}", x, y, 35., self.muted);
            let enabled = d.cfg.on("clipboardHistory");
            self.text(
                if enabled {
                    "История пуста"
                } else {
                    "История отключена"
                },
                x,
                y + 44.,
                15.,
                true,
                CENTER,
                self.fg,
            );
            if enabled {
                self.text(
                    "Скопируйте текст, изображение или файл",
                    x,
                    y + 64.,
                    11.5,
                    false,
                    CENTER,
                    self.muted,
                );
            } else {
                self.button(
                    R(x - 80., y + 51., 160., 26.),
                    "Открыть настройки",
                    "settings",
                    "\u{E713}",
                    false,
                    false,
                );
            }
            return;
        }
        self.panel_action(
            R(w - 86., 0., 86., 24.),
            "Очистить",
            "",
            "clear",
            self.muted,
        );
        let rows = Rows::new(R(0., 32., w, h - 34.), count, scroll, 39.);
        self.group_rows(&rows, count);
        for (j, v) in d
            .clips
            .iter()
            .skip(rows.start)
            .take(rows.capacity)
            .enumerate()
        {
            let b = rows.rect(j);
            let over = self.group_row(b, j == 0, 48.);
            let cy = b.1 + b.3 * 0.5;
            let glyph = match v.kind {
                "files" => "\u{E8B7}",
                "image" => "\u{EB9F}",
                _ => "\u{E8D2}",
            };
            self.glyph(
                glyph,
                23.,
                cy,
                18.,
                if over { self.accent } else { self.muted },
            );
            let width = b.2 - 47. - if over { 101. } else { 89. };
            self.fit(&v.preview, 47., cy + 4.5, width, 12.5, false, self.fg);
            self.hit(b, &format!("paste:{}", v.id));
            if over {
                let pin = if v.pinned { "\u{E840}" } else { "\u{E718}" };
                for (i, (g, key)) in [(pin, "pin"), ("\u{E8C8}", "copy"), ("\u{E74D}", "remove")]
                    .iter()
                    .enumerate()
                {
                    let at = R(b.2 - 91. + 28. * i as f32, cy - 13., 26., 26.);
                    self.icon(
                        at,
                        g,
                        &format!("{key}:{}", v.id),
                        i == 0 && v.pinned,
                        if i == 2 && self.over(at) { CORAL } else { 0 },
                    );
                }
            } else {
                self.text(
                    &ago(v.time),
                    b.2 - 12.,
                    cy + 4.,
                    10.5,
                    false,
                    RIGHT,
                    self.muted,
                );
                if v.pinned {
                    self.glyph("\u{E718}", b.2 - 77., cy, 12., self.accent);
                }
            }
        }
    }

    pub(super) fn shelf_panel(&mut self, w: f32, h: f32, files: &[String], scroll: &mut usize) {
        let count = files.len();
        self.panel_heading("Полка", Some(count));
        if count == 0 {
            *scroll = 0;
            self.group(R(0., 31., w, h - 33.));
            let cy = (31. + h - 2.) / 2.;
            self.glyph("\u{E8B7}", 32., cy, 25., self.muted);
            self.fit(
                "Перетащите файлы сюда",
                64.,
                cy - 2.,
                w - 76.,
                13.,
                true,
                self.fg,
            );
            self.fit(
                "Их можно забрать из любого окна",
                64.,
                cy + 15.,
                w - 76.,
                11.5,
                false,
                self.muted,
            );
            return;
        }
        self.panel_action(
            R(w - 86., 0., 86., 24.),
            "Очистить",
            "",
            "empty",
            self.muted,
        );
        self.panel_action(
            R(w - 226., 0., 132., 24.),
            "Перетащить всё",
            "\u{E896}",
            "drag",
            self.accent,
        );
        let rows = Rows::new(R(0., 32., w, h - 34.), count, scroll, 34.);
        self.group_rows(&rows, count);
        for (j, path) in files
            .iter()
            .skip(rows.start)
            .take(rows.capacity)
            .enumerate()
        {
            let b = rows.rect(j);
            let cy = b.1 + b.3 / 2.;
            let over = self.group_row(b, j == 0, 47.);
            let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
            let suffix = name
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_ascii_lowercase())
                .unwrap_or_default();
            let glyph = match suffix.as_str() {
                "png" | "webp" | "jpeg" | "jpg" | "bmp" | "gif" => "\u{EB9F}",
                "mov" | "mp4" | "mkv" | "avi" => "\u{E714}",
                "mp3" | "flac" | "wav" | "m4a" => "\u{E8D6}",
                "zip" | "7z" | "rar" => "\u{E8B7}",
                _ => "\u{E7C3}",
            };
            self.glyph(
                glyph,
                23.,
                cy,
                18.,
                if over { self.accent } else { self.muted },
            );
            self.fit(name, 46., cy + 4., b.2 - 104., 12.5, false, self.fg);
            self.hit(b, &format!("drag:{}", rows.start + j));
            if over {
                self.icon(
                    R(b.2 - 36., cy - 13., 26., 26.),
                    "\u{E711}",
                    &format!("remove:{}", rows.start + j),
                    false,
                    0,
                );
            } else {
                for dx in [0., 4.] {
                    for dy in [-4., 0., 4.] {
                        self.dot(b.2 - 24. + dx, cy + dy, 1.1, self.muted);
                    }
                }
            }
        }
        if count == 1 && h >= 102. {
            self.text(
                "Перетащите файл в нужное окно",
                w / 2.,
                h - 7.,
                11.,
                false,
                CENTER,
                self.muted,
            );
        }
    }

    pub(super) fn text_panel(
        &mut self,
        w: f32,
        h: f32,
        text: &str,
        undo: bool,
        qr: Option<&(Vec<u8>, Vec<u8>, u32)>,
    ) {
        if let Some((_, pixels, n)) = qr {
            let side = (h - 8.).min(w * 0.45).min(210.);
            let top = (h - side) / 2.;
            self.fill(R(0., top, side, side), 13., WHITE);
            let at = self.rect(R(8., top + 8., side - 16., side - 16.));
            self.c.bitmap(at, *n, *n, pixels);
            let x = side + 16.;
            let y = (h - 152.) / 2.;
            self.text("QR-код", x, y + 15., 15., true, LEFT, self.fg);
            self.fit(text, x, y + 33., w - x, 11.5, false, self.muted);
            for (i, (label, id, g)) in [
                ("Скопировать", "qrCopy", "\u{E8C8}"),
                ("Сохранить PNG", "qrSave", "\u{E74E}"),
                ("Назад", "back", "\u{E72B}"),
            ]
            .iter()
            .enumerate()
            {
                self.button(
                    R(x, y + 48. + i as f32 * 36., w - x, 30.),
                    label,
                    id,
                    g,
                    i == 0,
                    false,
                );
            }
            return;
        }
        self.panel_heading("Текст из буфера", None);
        self.panel_action(
            R(w - 32., 0., 32., 24.),
            "",
            "\u{E72C}",
            "refresh",
            self.muted,
        );
        if undo {
            self.panel_action(
                R(w - 136., 0., 96., 24.),
                "Отменить",
                "\u{E7A7}",
                "undo",
                self.accent,
            );
        }
        let (preview, commands) = text_commands(w, h);
        self.group(preview);
        if text.is_empty() {
            self.centered_label(
                preview,
                "Скопируйте текст, чтобы изменить его",
                11.5,
                false,
                self.muted,
            );
        } else {
            let show_count = preview.3 > 46.;
            let body = self.rect(R(
                11.,
                37.,
                w - 22.,
                preview.3 - if show_count { 26. } else { 10. },
            ));
            self.c.text(body, text, 12., 4, LEFT, self.fg);
            if show_count {
                self.text(
                    &format!("{} симв.", text.chars().count()),
                    11.,
                    preview.1 + preview.3 - 7.,
                    10.5,
                    false,
                    LEFT,
                    self.muted,
                );
            }
        }
        let small = commands[0].2 < 100.;
        let labels = [
            "Раскладка",
            "ВЕРХНИЙ",
            "нижний",
            "Заглавные",
            "Предложения",
            "Инверсия",
            "Транслит",
            "В одну строку",
            if small {
                "Формат JSON"
            } else {
                "Оформить JSON"
            },
            "Сжать JSON",
            "В Base64",
            "Из Base64",
            "В URL",
            "Из URL",
            if small {
                "Пробелы"
            } else {
                "Чистка пробелов"
            },
            "QR-код",
        ];
        for (i, label) in labels.iter().enumerate() {
            let b = commands[i];
            if i % 4 == 0 && i > 0 {
                let prev = commands[i - 4];
                self.fill(
                    R(6., (b.1 + prev.1 + prev.3) / 2., w - 12., 0.6),
                    0.,
                    self.line,
                );
            }
            let over = self.hover_fill(b);
            let ink = if over {
                self.accent
            } else if text.is_empty() {
                self.muted
            } else {
                self.fg
            };
            self.centered_label(b, label, if small { 10.5 } else { 11.5 }, false, ink);
            self.hit(b, &format!("text:{i}"));
        }
    }

    fn folder_option(&mut self, b: R, name: &str, selected: bool) {
        let label = if name.is_empty() { "Все" } else { name };
        let ink = if selected {
            let mark = (b.2 - 12.).clamp(12., 40.);
            self.fill(
                R(b.0 + (b.2 - mark) / 2., b.1 + b.3 - 1.5, mark, 1.5),
                0.75,
                self.accent,
            );
            self.accent
        } else if self.hover_fill(b) {
            self.fg
        } else {
            self.muted
        };
        self.centered_label(b, label, 11., false, ink);
        self.hit(b, &format!("folder:{name}"));
    }

    pub(super) fn notebook(
        &mut self,
        w: f32,
        h: f32,
        notes: &[Note],
        folder: &mut String,
        scroll: &mut usize,
    ) {
        let compact = w < 214.;
        self.panel_heading("Заметки", None);
        let width = if compact { 32. } else { 80. };
        self.panel_action(
            R(w - width, 0., width, 24.),
            if compact { "" } else { "Новая" },
            "\u{E710}",
            "new",
            self.accent,
        );
        let mut folders = vec![""];
        for n in notes {
            if !folders.contains(&n.folder.as_str()) {
                folders.push(n.folder.as_str());
            }
        }
        if !folders.contains(&folder.as_str()) {
            folder.clear();
        }
        let mut top = 33.;
        if folders.len() > 1 {
            let names = &folders[1..];
            let widths: Vec<_> = names
                .iter()
                .map(|name| (self.c.measure(name, 11., false) + 13.).max(32.))
                .collect();
            let selected = names
                .iter()
                .position(|name| *name == folder.as_str())
                .unwrap_or(0);
            let all = 35.;
            let page = folder_page(&widths, selected, w - all);
            let paging = page.previous.is_some() || page.next.is_some();
            let mut x = all;
            let mut edge = w;
            if paging {
                x += ARROW_SPACE;
                edge -= ARROW_SPACE;
                for (offset, action, glyph) in [
                    (all, page.previous, "\u{E76B}"),
                    (edge, page.next, "\u{E76C}"),
                ] {
                    let b = R(offset, 28., ARROW_SPACE, 24.);
                    if let Some(i) = action {
                        self.panel_action(
                            b,
                            "",
                            glyph,
                            &format!("folder:{}", names[i]),
                            self.accent,
                        );
                    } else {
                        self.glyph(
                            glyph,
                            offset + ARROW_SPACE / 2.,
                            40.,
                            12.,
                            alpha(self.muted, 90),
                        );
                    }
                }
            }
            self.folder_option(R(0., 28., all, 24.), "", folder.is_empty());
            for i in page.visible {
                let width = widths[i].min(edge - x);
                self.folder_option(R(x, 28., width, 24.), names[i], names[i] == folder.as_str());
                x += width;
            }
            top = 58.;
        }
        let items: Vec<_> = notes
            .iter()
            .filter(|n| folder.is_empty() || n.folder == *folder)
            .collect();
        if items.is_empty() {
            *scroll = 0;
            let b = R(0., top, w, h - top - 2.);
            self.group(b);
            let cx = w / 2.;
            let cy = top + b.3 / 2.;
            self.glyph("\u{E70B}", cx, cy - 15., 23., self.muted);
            self.text(
                "Создать заметку",
                cx,
                cy + 23.,
                12.,
                true,
                CENTER,
                self.accent,
            );
            self.hit(b, "new");
            return;
        }
        let rows = Rows::new(R(0., top, w, h - top - 2.), items.len(), scroll, 39.);
        self.group_rows(&rows, items.len());
        let today = Local::now().date_naive();
        for (i, n) in items
            .iter()
            .skip(rows.start)
            .take(rows.capacity)
            .enumerate()
        {
            let b = rows.rect(i);
            let over = self.group_row(b, i == 0, 13.);
            let cy = b.1 + b.3 / 2.;
            let date = note_date(&n.updated, today);
            let sub = if n.folder.is_empty() || compact || !folder.is_empty() {
                date
            } else if date.is_empty() {
                n.folder.clone()
            } else {
                format!("{} · {date}", n.folder)
            };
            let baseline = if sub.is_empty() { cy + 4. } else { cy - 2. };
            self.fit(&n.title, 13., baseline, b.2 - 36., 12.5, true, self.fg);
            self.fit(&sub, 13., cy + 12., b.2 - 30., 10.5, false, self.muted);
            if over {
                self.glyph("\u{E70F}", b.2 - 15., cy, 12., self.accent);
            }
            self.hit(b, &format!("edit:{}", n.id));
        }
    }

    pub(super) fn schedule(&mut self, b: R, timer: Option<&(String, f32)>, reminders: &[Reminder]) {
        let R(x, _, w, h) = b;
        let compact = h < 210.;
        let th = if compact { 84. } else { 99. };
        let orange = self.panel_ink(0xffffb052, 0xffae5200);
        self.fill(R(x - 5., 5., 0.7, h - 10.), 0., self.line);
        self.glyph(
            "\u{E916}",
            x + 17.,
            13.,
            14.,
            if timer.is_some() { orange } else { self.muted },
        );
        self.text("Таймер", x + 30., 17., 13., true, LEFT, self.fg);
        if let Some((label, progress)) = timer {
            let bw = w - 20.;
            self.fit(label, x + 10., 49., bw - 46., 20., true, orange);
            self.button(
                R(x + w - 45., 28., 35., 27.),
                "",
                "stop",
                "\u{E71A}",
                false,
                true,
            );
            self.fill(R(x + 10., th - 17., bw, 5.), 2.5, self.hover);
            self.fill(
                R(x + 10., th - 17., bw * progress.clamp(0., 1.), 5.),
                2.5,
                orange,
            );
        } else {
            let cw = (w - 24.) / 3.;
            let rh = (th - 40.) / 2.;
            for (i, minutes) in [5, 10, 15, 25, 45, 0].iter().enumerate() {
                let label = if *minutes == 0 {
                    "Свой…".into()
                } else {
                    format!("{minutes} мин")
                };
                let at = R(
                    x + 8. + (i % 3) as f32 * (cw + 4.),
                    28. + (i / 3) as f32 * (rh + 4.),
                    cw,
                    rh,
                );
                if i == 3 {
                    self.fill(R(x + 12., at.1 - 2., w - 24., 0.6), 0., self.line);
                }
                let over = self.hover_fill(at);
                self.centered_label(
                    at,
                    &label,
                    11.,
                    false,
                    if over { self.accent } else { self.fg },
                );
                self.hit(at, &format!("timer:{minutes}"));
            }
        }
        let y = th + 8.;
        self.fill(R(x + 10., y - 3., w - 20., 0.7), 0., self.line);
        self.fit("Напоминания", x + 10., y + 20., w - 49., 12., true, self.fg);
        self.panel_action(
            R(x + w - 33., y + 3., 27., 25.),
            "",
            "\u{E710}",
            "remind",
            self.accent,
        );
        let available = h - y - 35.;
        if reminders.is_empty() {
            self.fit(
                "Пока пусто",
                x + 10.,
                y + 42.,
                w - 20.,
                11.5,
                false,
                self.muted,
            );
        } else {
            let rows = ((available / 34.).floor() as usize).max(1);
            let step = (available / rows as f32).min(38.);
            for (j, a) in reminders.iter().take(rows).enumerate() {
                let b = R(x + 3., y + 30. + j as f32 * step, w - 6., step);
                let over = self.group_row(b, j == 0, 8.);
                let cy = b.1 + b.3 / 2.;
                let width = w - if over { 43. } else { 20. };
                self.fit(&a.text, x + 10., cy - 2., width, 11.5, false, self.fg);
                self.fit(&a.when, x + 10., cy + 11., width, 10., false, self.muted);
                if over {
                    self.icon(
                        R(x + w - 31., cy - 12., 24., 24.),
                        "\u{E711}",
                        &format!("forget:{}", a.id),
                        false,
                        0,
                    );
                }
            }
        }
    }

    pub(super) fn controls_panel(&mut self, w: f32, h: f32, m: &State, tint: u32) {
        let header = if h < 190. { 1. } else { 29. };
        if header > 1. {
            self.panel_heading("Управление", None);
        }
        if header > 1. && m.vpn && !m.vpn_info.is_empty() {
            let at = self.rect(R(130., 0., w - 134., 23.));
            self.c.text(
                at,
                &m.vpn_info,
                11.,
                0,
                RIGHT,
                self.panel_ink(0xff6cdfae, 0xff057348),
            );
        }
        let compact = h < 221.;
        let cw = (w - 18.) / 4.;
        let ch = ((h - 110.) * 0.53).clamp(59., 84.);
        let state = |v: Option<bool>| match v {
            Some(true) => "Включён",
            Some(false) => "Выключен",
            None => "Недоступен",
        };
        let narrow = cw < 97.;
        self.group(R(0., header, w, ch));
        for (i, (glyph, label, value, on, id)) in [
            (
                "\u{E701}",
                "Wi-Fi",
                state(m.wifi),
                m.wifi == Some(true),
                "wifi",
            ),
            (
                "\u{E702}",
                "Bluetooth",
                state(m.bluetooth),
                m.bluetooth == Some(true),
                "bluetooth",
            ),
            (
                "\u{E708}",
                "Тема",
                if m.dark {
                    "Тёмная"
                } else {
                    "Светлая"
                },
                m.dark,
                "theme",
            ),
            (
                "\u{EA18}",
                "VPN",
                if m.vpn {
                    "Подключён"
                } else {
                    "Отключён"
                },
                m.vpn,
                "vpn",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let b = R(i as f32 * (cw + 6.), header, cw, ch);
            if i > 0 {
                self.fill(R(b.0 - 3., header + 14., 0.6, ch - 28.), 0., self.line);
            }
            self.hover_fill(b);
            let cx = b.0 + cw / 2.;
            let cy = b.1 + (ch - 28.) / 2.;
            let active = if tint == 0 { self.accent } else { tint };
            self.glyph(
                glyph,
                cx,
                cy,
                if ch < 66. { 17. } else { 20. },
                if on { active } else { self.muted },
            );
            let y = b.1 + ch - 34.;
            self.centered_label(
                R(b.0, y, cw, 16.),
                label,
                if narrow { 11. } else { 12. },
                true,
                self.fg,
            );
            self.centered_label(
                R(b.0, y + 15., cw, 15.),
                value,
                if narrow { 10. } else { 10.5 },
                false,
                self.muted,
            );
            self.hit(b, id);
        }
        let y = header + 7. + ch;
        let height = if compact { 29. } else { 38. };
        let cy = y + height / 2.;
        let mic_w = if w < 410. { 94. } else { 110. };
        let v = R(0., y, w - mic_w - 7., height);
        self.fill(R(v.2 + 3., y + 6., 0.7, height - 12.), 0., self.line);
        self.icon(
            R(3., cy - 13., 28., 26.),
            if m.muted { "\u{E74F}" } else { "\u{E767}" },
            "mute",
            false,
            self.fg,
        );
        let (from, to) = (38., v.2 - 54.);
        let done = (to - from) * m.volume.clamp(0., 1.);
        let color = if m.muted { self.muted } else { self.accent };
        let track = R(from, y, to - from, height);
        self.fill(R(from, cy - 3., to - from, 6.), 3., self.hover);
        self.fill(R(from, cy - 3., done, 6.), 3., color);
        self.dot(
            from + done,
            cy,
            if self.over(track) { 7. } else { 5. },
            self.fg,
        );
        self.hit(track, "volume");
        self.text(
            &format!("{:.0}%", m.volume * 100.),
            v.2 - 11.,
            cy + 4.,
            11.5,
            false,
            RIGHT,
            self.fg,
        );
        self.panel_action(
            R(w - mic_w, y, mic_w, height),
            if m.mic_muted {
                "Микр. выкл."
            } else {
                "Микрофон"
            },
            if m.mic_muted { "\u{EC54}" } else { "\u{E720}" },
            "mic",
            if m.mic_muted {
                self.panel_ink(0xffff848d, 0xffbc2c3c)
            } else {
                self.fg
            },
        );
        let power = [
            ("Блокировка", "\u{E72E}", "lock"),
            ("Сон", "\u{E708}", "sleep"),
            ("Перезапуск", "\u{E777}", "restart"),
            ("Выключить", "\u{E7E8}", "shutdown"),
        ];
        let top = y + height + 8.;
        let available = h - top - 2.;
        let narrow_power = w < 457.;
        let power_w = if narrow_power { 140. } else { 203. };
        let device_w = w - power_w - 8.;
        self.fill(R(5., top - 4., w - 10., 0.7), 0., self.line);
        self.fill(
            R(device_w + 4., top + 6., 0.7, available - 12.),
            0.,
            self.line,
        );
        let head = if available >= 65. || m.bt.is_empty() && available >= 43. {
            21.
        } else {
            0.
        };
        if head > 0. {
            self.fit(
                "Устройства Bluetooth",
                12.,
                top + 18.,
                device_w - 24.,
                11.5,
                true,
                self.fg,
            );
        }
        if m.bt.is_empty() {
            let none = if m.bluetooth == Some(false) {
                "Bluetooth выключен"
            } else {
                "Нет сопряжённых устройств"
            };
            self.fit(
                none,
                12.,
                top + head + 17.,
                device_w - 20.,
                11.,
                false,
                self.muted,
            );
        } else {
            let step = ((available - head) / m.bt.len().min(3) as f32).min(27.);
            for (i, name) in m.bt.iter().take(3).enumerate() {
                let cy = top + head + (i as f32 + 0.5) * step;
                if step >= 16. {
                    self.glyph("\u{E702}", 17., cy, 12., self.accent);
                }
                self.fit(
                    name,
                    if step >= 16. { 31. } else { 9. },
                    cy + 4.,
                    device_w - 38.,
                    11.5,
                    false,
                    self.fg,
                );
            }
        }
        let gap = if available < 55. { 4. } else { 6. };
        let pw = (power_w - gap) / 2.;
        let ph = (available - gap) / 2.;
        for (i, (label, g, id)) in power.iter().enumerate() {
            let b = R(
                w - power_w + (i % 2) as f32 * (pw + gap),
                top + (i / 2) as f32 * (ph + gap),
                pw,
                ph,
            );
            let ink = if i == 3 {
                self.panel_ink(0xffff848d, 0xffbc2c3c)
            } else {
                self.fg
            };
            self.hover_fill(b);
            if ph >= 39. {
                self.glyph(g, b.0 + pw / 2., b.1 + ph / 2. - 7., 13., ink);
                self.centered_label(
                    R(b.0, b.1 + ph / 2., pw, 16.),
                    label,
                    if narrow_power { 10. } else { 11. },
                    false,
                    ink,
                );
            } else {
                self.centered_label(b, label, if narrow_power { 10. } else { 11. }, false, ink);
            }
            self.hit(b, id);
        }
    }

    pub(super) fn tools_panel(
        &mut self,
        w: f32,
        h: f32,
        d: &Data,
        recording: Option<Duration>,
        tint: u32,
    ) {
        self.panel_heading("Инструменты", None);
        let compact = h < 220.;
        let footer = if compact { 23. } else { 28. };
        let color_h = if compact { 28. } else { 39. };
        let by = h - footer - 2.;
        let group_h = by - color_h - 30.;
        let cw = (w - 8.) / 2.;
        let row_h = group_h / 3.;
        let size = (row_h - 7.).clamp(18., 25.);
        self.group(R(0., 30., w, group_h));
        self.fill(R(w / 2., 40., 0.7, group_h - 20.), 0., self.line);
        for (i, (icon, label, op)) in [
            ("\u{E722}", "Снимок области", 2),
            ("\u{E790}", "Пипетка", 5),
            ("\u{E8D2}", "Текст с экрана", 3),
            ("\u{E714}", "Запись экрана", 6),
            ("\u{E71E}", "Считать QR-код", 4),
            ("\u{E77F}", "Без оформления", 7),
        ]
        .into_iter()
        .enumerate()
        {
            let b = R(
                (i % 2) as f32 * (cw + 8.),
                30. + (i / 2) as f32 * row_h,
                cw,
                row_h,
            );
            let rec = recording.filter(|_| op == 6);
            let cy = b.1 + row_h / 2.;
            let left = b.0 + 8. + size + 8.;
            let over = self.group_row(b, i < 2, left - b.0);
            let hint = rec.map(|t| time(t.as_secs_f32())).unwrap_or_else(|| {
                crate::platform::key_hint(d.cfg, op, d.unavailable_keys).to_owned()
            });
            let show_hint = !hint.is_empty() && row_h >= 35.;
            let glyph = if rec.is_some() { "\u{E71A}" } else { icon };
            let glyph_color = if rec.is_some() {
                CORAL
            } else if tint != 0 {
                tint
            } else if over {
                self.accent
            } else {
                self.muted
            };
            self.glyph(glyph, b.0 + 8. + size / 2., cy, size * 0.74, glyph_color);
            let label = if rec.is_some() {
                "Остановить"
            } else {
                label
            };
            let ink = if rec.is_some() {
                self.panel_ink(0xffff8085, 0xffb52a31)
            } else {
                self.fg
            };
            let space = b.0 + cw - left - 12.;
            if show_hint {
                self.fit(label, left, cy - 2., space, 12.5, false, ink);
                self.fit(&hint, left, cy + 12., space, 10.5, false, self.muted);
            } else {
                self.fit(label, left, cy + 4., space, 11.5, false, ink);
                if over && !hint.is_empty() {
                    let at = self.rect(R(141., 0., w - 145., 24.));
                    self.c.text(
                        at,
                        &hint,
                        11.,
                        0,
                        RIGHT,
                        if rec.is_some() { ink } else { self.muted },
                    );
                }
            }
            self.hit(b, crate::platform::OPS[op]);
        }
        let cy = by - color_h / 2.;
        let caption = if w < 425. {
            "Цвета"
        } else {
            "Недавние цвета"
        };
        let left = (self.c.measure(caption, 11., true) + 13.).max(67.);
        let mut label = caption;
        if d.colors.is_empty() {
            self.fit(
                "Выберите цвет пипеткой",
                left,
                cy + 4.,
                w - left,
                11.,
                false,
                self.muted,
            );
        } else {
            let span = ((w - left) / 12.).min(28.);
            let size = (span - 4.).min(19.);
            for (i, s) in d.colors.iter().take(12).enumerate() {
                let x = left + span * (i as f32 + 0.5);
                let b = R(x - span / 2., cy - span / 2., span, span);
                let color = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
                self.dot(x, cy, size / 2., 0xff000000 | color);
                let over = self.over(b);
                let r = size / 2. + if over { 2. } else { 0. };
                self.outline(
                    R(x - r, cy - r, 2. * r, 2. * r),
                    r,
                    if over { self.fg } else { self.line },
                );
                if over {
                    label = s;
                }
                self.hit(b, &format!("color:{s}"));
            }
        }
        self.fit(
            label,
            3.,
            cy + 4.,
            left - 5.,
            11.,
            true,
            if label == caption {
                self.muted
            } else {
                self.fg
            },
        );
        let bw = (w - 12.) / 3.;
        self.fill(R(3., by - 1., w - 6., 0.7), 0., self.line);
        for (i, (label, g, id)) in [
            ("Снимки", "\u{E8B7}", "cap:shots_folder"),
            ("Записи", "\u{E714}", "cap:records_folder"),
            ("Настройки", "\u{E713}", "settings"),
        ]
        .into_iter()
        .enumerate()
        {
            self.panel_action(
                R(i as f32 * (bw + 6.), by, bw, footer),
                label,
                g,
                id,
                self.fg,
            );
        }
    }

    pub(super) fn forecast(&mut self, w: f32, h: f32, d: &Data) {
        let m = d.media;
        if d.cfg.str("weatherCity").is_empty() {
            let cy = h / 2.;
            self.group(R(0., 0., w, h - 2.));
            self.wicon(2, true, w / 2., cy - 46., 38.);
            self.text(
                "Погода в вашем городе",
                w / 2.,
                cy - 4.,
                15.,
                true,
                CENTER,
                self.fg,
            );
            self.text(
                "Укажите город для местного прогноза",
                w / 2.,
                cy + 16.,
                11.5,
                false,
                CENTER,
                self.muted,
            );
            self.button(
                R(w / 2. - 80., cy + 32., 160., 30.),
                "Выбрать город",
                "city",
                "\u{E707}",
                true,
                false,
            );
            return;
        }
        let Some(wx) = m.wx.as_ref() else {
            self.group(R(0., 0., w, h - 2.));
            self.fit(&m.city, 14., 24., w - 98., 15., true, self.fg);
            self.icon(R(w - 40., 5., 30., 30.), "\u{E70F}", "city", false, 0);
            self.icon(R(w - 74., 5., 30., 30.), "\u{E72C}", "weather", false, 0);
            let loading = m.weather.is_empty() || m.weather == "Обновление…";
            let message = if loading {
                "Получаем прогноз…"
            } else {
                m.weather.as_str()
            };
            self.glyph("\u{E753}", w / 2., h / 2. - 19., 26., self.muted);
            self.centered_label(
                R(8., h / 2. + 2., w - 16., 21.),
                message,
                12.5,
                true,
                self.fg,
            );
            if !loading {
                self.panel_action(
                    R(w / 2. - 67., h / 2. + 30., 134., 28.),
                    "Повторить",
                    "\u{E72C}",
                    "weather",
                    self.accent,
                );
            }
            return;
        };
        let city_w = (w * 0.32).clamp(119., 206.);
        let sky = R(0., 0., city_w, h - 2.);
        let (top, bottom) = match (wx.is_day, wx.code) {
            (false, _) => (0xff172441, 0xff3f426c),
            (true, 0..=2) => (0xff1762a9, 0xff235882),
            (true, 71..=77 | 85 | 86) => (0xff4a6486, 0xff24364e),
            (true, _) => (0xff405d7a, 0xff254260),
        };
        self.c.gradient(self.rect(sky), 15., top, bottom);
        self.outline(sky, 15., 0x24ffffff);
        let compact = h < 207.;
        let forecast_height = if compact { 67. } else { 77. };
        let center = city_w / 2.;
        let city = R(0., 3., city_w - 33., 27.);
        if self.over(city) {
            self.fill(city, 10., 0x22000000);
        }
        self.fit(&m.city, 10., 21., city_w - 43., 12.5, true, WHITE);
        self.icon(
            R(city_w - 31., 3., 27., 27.),
            "\u{E72C}",
            "weather",
            false,
            WHITE,
        );
        self.hit(city, "city");

        let cy = if compact { 47. } else { (h * 0.245).min(98.) };
        if !wx.is_day || matches!(wx.code, 71..=77 | 85 | 86) {
            for i in 0..15 {
                let px = 9. + ((i * 53 + 7) % 103) as f32 / 103. * (city_w - 18.);
                let py = 33. + ((i * 17 + 2) % 47) as f32 / 47. * (cy - 6.);
                if (px - center).abs() > 25. {
                    self.dot(px, py, 0.55 + (i % 3) as f32 * 0.24, 0x82ffffff);
                }
            }
        }
        // У неба собственный тёмный фон даже при светлой теме острова.
        let light = self.light;
        self.light = false;
        self.wicon(
            wx.code,
            wx.is_day,
            center,
            cy,
            if compact { 30. } else { 43. },
        );
        self.light = light;
        let temp_y = cy + if compact { 32. } else { 48. };
        let temp_size = if compact { 26. } else { 35. };
        self.centered_label(
            R(3., temp_y - 21., city_w - 6., 42.),
            &m.temp,
            temp_size,
            true,
            WHITE,
        );
        let weather_y = temp_y + if compact { 22. } else { 32. };
        self.centered_label(
            R(3., weather_y - 8., city_w - 6., 16.),
            weather_title(&m.weather),
            if compact { 11. } else { 12.5 },
            true,
            WHITE,
        );
        let feels_y = weather_y + if compact { 15. } else { 18. };
        self.centered_label(
            R(3., feels_y - 8., city_w - 6., 16.),
            &format!("Ощущается {}°", wx.feels),
            10.5,
            false,
            0xedffffff,
        );
        let hint = if !wx.hint.is_empty() {
            wx.hint.clone()
        } else if let Some(today) = wx.daily.first() {
            format!("↓ {}°     ↑ {}°", today.min, today.max)
        } else {
            String::new()
        };
        if !hint.is_empty() {
            let below = feels_y + 12.;
            let hint_y = (h - 48.).max(below);
            if hint_y - below >= 8. {
                self.fill(R(14., hint_y - 6., city_w - 28., 0.7), 0., 0x50ffffff);
            }
            let size = if compact { 10. } else { 10.5 };
            if self.c.measure(&hint, size, false) <= city_w - 16. {
                self.centered_label(
                    R(6., hint_y, city_w - 12., h - hint_y - 7.),
                    &hint,
                    size,
                    false,
                    WHITE,
                );
            } else {
                let y = hint_y + (h - hint_y - 33.).max(0.) * 0.5;
                self.c.text(
                    self.rect(R(8., y, city_w - 16., h - y - 4.)),
                    &hint,
                    size,
                    4,
                    CENTER,
                    WHITE,
                );
            }
        }
        let x = city_w + 8.;
        let width = w - x;
        let hours = (((width - 8.) / 41.).floor().clamp(4., 7.) as usize)
            .min(wx.hourly.len())
            .max(1);
        let step = (width - 8.) / hours as f32;
        self.fill(
            R(x + 4., forecast_height + 3., width - 8., 0.7),
            0.,
            self.line,
        );
        if wx.hourly.is_empty() {
            self.centered_label(
                R(x, 0., width, forecast_height),
                "Нет почасовых данных",
                11.5,
                false,
                self.muted,
            );
        }
        for (i, hour) in wx.hourly.iter().take(hours).enumerate() {
            let cx = x + 4. + (i as f32 + 0.5) * step;
            let label = if i == 0 {
                "Сейчас"
            } else {
                hour.time.as_str()
            };
            self.text(
                label,
                cx,
                15.,
                10.,
                i == 0,
                CENTER,
                if i == 0 { self.fg } else { self.muted },
            );
            self.wicon(
                if i == 0 { wx.code } else { hour.code },
                if i == 0 {
                    wx.is_day
                } else {
                    sky_daylight(&hour.time, &wx.sunrise, &wx.sunset, wx.is_day)
                },
                cx,
                forecast_height * 0.43,
                if compact { 15. } else { 18. },
            );
            self.text(
                &if i == 0 && !m.temp.is_empty() {
                    m.temp.clone()
                } else {
                    format!("{}°", hour.temp)
                },
                cx,
                forecast_height - 19.,
                12.,
                true,
                CENTER,
                self.fg,
            );
            if hour.precip >= 30. {
                self.text(
                    &format!("{:.0}%", hour.precip),
                    cx,
                    forecast_height - 7.,
                    9.,
                    false,
                    CENTER,
                    self.panel_ink(0xff7ac9ff, 0xff0864a9),
                );
            }
        }
        let cell = (width - 12.) / 3.;
        let short = cell < 90.;
        let y = forecast_height + 8.;
        let show_days = h >= 338. && !wx.daily.is_empty();
        let bottom = if show_days { h - 81. } else { h - 2. };
        let height = (bottom - y - 6.) / 2.;
        let tight = height < 61.;
        let compass = ((wx.wind_dir / 45.).round() as usize) % 8;
        let dir = ["С", "СВ", "В", "ЮВ", "Ю", "ЮЗ", "З", "СЗ"][compass];
        let direction = [
            "Северный",
            "Северо-вост.",
            "Восточный",
            "Юго-вост.",
            "Южный",
            "Юго-зап.",
            "Западный",
            "Северо-зап.",
        ][compass];
        let trend = match wx.pressure_trend {
            -1 => "↓ Падает",
            1 => "↑ Растёт",
            _ => "Стабильно",
        };
        let uv = match wx.uv {
            u if u < 3. => "Низкий",
            u if u < 6. => "Средний",
            u if u < 8. => "Высокий",
            _ => "Очень высокий",
        };
        let sun_times = !wx.sunrise.is_empty() && !wx.sunset.is_empty();
        let wind = format!("{:.0} м/с", wx.wind);
        let pressure = if wx.pressure_mmhg > 0. {
            format!("{:.0}", wx.pressure_mmhg)
        } else {
            "—".into()
        };
        let precip = format!("{:.1}", wx.precip_day).replace('.', ",");
        let labels = [
            (
                "Ветер",
                if tight { format!("{wind} {dir}") } else { wind },
                if short {
                    format!("Напр. {dir}")
                } else {
                    direction.to_owned()
                },
            ),
            (
                "Влажность",
                format!("{:.0}%", wx.humidity),
                format!("Роса {}°", wx.dew),
            ),
            (
                "Давление",
                if (short || tight) && wx.pressure_mmhg > 0. {
                    format!("{pressure} мм")
                } else {
                    pressure
                },
                trend.into(),
            ),
            (
                if tight { "Закат" } else { "Солнце" },
                if !sun_times {
                    "—".to_owned()
                } else if tight {
                    wx.sunset.clone()
                } else {
                    format!("↑ {}", wx.sunrise)
                },
                if sun_times {
                    format!("↓ {}", wx.sunset)
                } else {
                    String::new()
                },
            ),
            ("Осадки", format!("{precip} мм"), "За сутки".into()),
            (
                "УФ-индекс",
                format!("{:.0}", wx.uv),
                format!("Завтра {:.0}", wx.uv_tomorrow),
            ),
        ];
        for (i, (title, value, subtitle)) in labels.iter().enumerate() {
            let b = R(
                x + (i % 3) as f32 * (cell + 6.),
                y + (i / 3) as f32 * (height + 6.),
                cell,
                height,
            );
            if i == 3 {
                self.fill(R(x + 4., b.1 - 3., width - 8., 0.7), 0., self.line);
            }
            let left = b.0 + if short { 3. } else { 9. };
            let tw = b.2 - if short { 6. } else { 17. };
            self.fit(
                title,
                left,
                b.1 + if tight { 13. } else { 16. },
                tw,
                if short { 9.5 } else { 10.5 },
                true,
                self.muted,
            );
            let mid = b.1 + height * 0.49;
            let vs = if short {
                12.
            } else if tight {
                13.
            } else {
                16.
            };
            if tight {
                self.fit(value, left, b.1 + height - 7., tw, vs, true, self.fg);
                continue;
            }
            if i != 3 || short || !sun_times {
                self.fit(value, left, mid + 4., tw, vs, true, self.fg);
                self.fit(
                    subtitle,
                    left,
                    b.1 + height - 8.,
                    tw,
                    if short { 9. } else { 10.5 },
                    false,
                    self.muted,
                );
            }
            if i == 0 && tw > self.c.measure(value, vs, true) + 32. {
                let (cx, cy) = (b.0 + b.2 - 21., mid);
                self.outline(R(cx - 13., cy - 13., 26., 26.), 13., self.line);
                let a = (wx.wind_dir + 180.).to_radians();
                self.line(
                    cx - 8. * a.sin(),
                    cy + 8. * a.cos(),
                    cx + 8. * a.sin(),
                    cy - 8. * a.cos(),
                    1.7,
                    self.accent,
                );
                self.dot(cx + 8. * a.sin(), cy - 8. * a.cos(), 2.3, self.accent);
            } else if i == 1 && height >= 72. {
                self.fill(R(left, mid + 10., tw, 3.), 1.5, self.hover);
                self.fill(
                    R(left, mid + 10., tw * (wx.humidity / 100.).clamp(0., 1.), 3.),
                    1.5,
                    self.accent,
                );
            } else if i == 2 && !short && wx.pressure_mmhg > 0. {
                let after = self.c.measure(value, vs, true) + 4.;
                self.fit(
                    "мм рт. ст.",
                    left + after,
                    mid + 4.,
                    tw - after,
                    9.,
                    false,
                    self.muted,
                );
            } else if i == 3 && !short && sun_times {
                let (ax, ay, ar) = (b.0 + b.2 / 2., b.1 + height - 23., tw / 2. - 5.);
                let point = |v: f32| {
                    let t = std::f32::consts::PI * v;
                    (ax - ar * t.cos(), ay - (height - 51.).min(45.) * t.sin())
                };
                let arc: Vec<_> = (0..=24)
                    .map(|k| {
                        let (x, y) = point(k as f32 / 24.);
                        (self.x + x, self.y + y)
                    })
                    .collect();
                self.c
                    .polyline(&arc, 1.5, self.panel_ink(0xaaffc15a, ORANGE));
                if (0. ..=1.).contains(&wx.sun_progress) {
                    let (sx, sy) = point(wx.sun_progress);
                    self.dot(sx, sy, 4., self.panel_ink(0xffffcc33, ORANGE));
                }
                self.text(
                    &wx.sunrise,
                    left,
                    b.1 + height - 8.,
                    10.,
                    false,
                    LEFT,
                    self.muted,
                );
                self.text(
                    &wx.sunset,
                    left + tw,
                    b.1 + height - 8.,
                    10.,
                    false,
                    RIGHT,
                    self.muted,
                );
            } else if i == 5 && height >= 72. {
                let after = self.c.measure(value, vs, true) + 5.;
                if !short {
                    self.fit(
                        uv,
                        left + after,
                        mid + 4.,
                        tw - after,
                        9.,
                        false,
                        self.muted,
                    );
                }
                self.fill(R(left, mid + 10., tw, 3.), 1.5, self.hover);
                let progress = (wx.uv / 11.).clamp(0., 1.);
                let uv_ink = if wx.uv >= 6. {
                    self.panel_ink(0xffffae58, ORANGE)
                } else {
                    self.accent
                };
                self.fill(R(left, mid + 10., tw * progress, 3.), 1.5, uv_ink);
                self.dot(
                    left + tw * (wx.uv / 11.).clamp(0., 1.),
                    mid + 11.5,
                    2.7,
                    self.fg,
                );
            }
        }
        if show_days {
            self.fill(R(x + 4., bottom + 3., width - 8., 0.7), 0., self.line);
            let count = wx.daily.len().min(((width - 8.) / 40.).floor() as usize);
            let step = (width - 8.) / count.max(1) as f32;
            for (i, day) in wx.daily.iter().take(count).enumerate() {
                let cx = x + 4. + (i as f32 + 0.5) * step;
                self.text(&day.name, cx, bottom + 19., 10.5, true, CENTER, self.muted);
                self.wicon(day.code, true, cx, bottom + 34., 18.);
                self.text(
                    &format!("{}°", day.max),
                    cx,
                    bottom + 57.,
                    11.5,
                    true,
                    CENTER,
                    self.fg,
                );
                self.text(
                    &format!("{}°", day.min),
                    cx,
                    bottom + 71.,
                    10.5,
                    false,
                    CENTER,
                    self.muted,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notebook_pages_expose_every_folder_in_both_directions() {
        let widths = [
            42., 1000., 33., 65., 40., 110., 550., 88., 33., 66., 110., 55.,
        ];
        for room in (153..=614).step_by(5) {
            let room = room as f32;
            let mut active = 0;
            let mut previous = None;
            let mut seen = Vec::new();
            loop {
                let page = folder_page(&widths, active, room);
                assert_eq!(page.previous, previous);
                assert!(page.visible.contains(&active));
                for idx in page.visible.clone() {
                    assert_eq!(folder_page(&widths, idx, room), page);
                    seen.push(idx);
                }
                let Some(next) = page.next else {
                    break;
                };
                assert!(next > active);
                previous = Some(active);
                active = next;
            }
            assert_eq!(seen, (0..widths.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn notebook_avoids_paging_when_all_names_fit() {
        assert_eq!(
            folder_page(&[30., 40., 70.], 2, 140.),
            FolderPage {
                visible: 0..3,
                previous: None,
                next: None
            }
        );
        assert_eq!(folder_page(&[1000.], 0, 153.).visible, 0..1);
        assert!(folder_page(&[], 0, 153.).visible.is_empty());
    }

    #[test]
    fn weather_shows_local_daylight_for_each_forecast_hour() {
        assert!(sky_daylight("08:22", "8:22", "16:10", false));
        assert!(!sky_daylight("16:10", "08:22", "16:10", true));
        assert!(!sky_daylight("00:00", "08:22", "16:10", true));
        assert!(sky_daylight("10:00", "", "", true));
        assert!(!sky_daylight("10:00", "", "", false));
        assert!(sky_daylight("29:77", "08:22", "16:10", true));
        assert_eq!(weather_title("Снег · ощущается -3° · 4 м/с"), "Снег");
        assert_eq!(weather_title("Малооблачно"), "Малооблачно");
    }

    #[test]
    fn dates_are_local_and_handle_calendar_boundaries() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert_eq!(note_date("2026-01-01", today), "Сегодня");
        assert_eq!(note_date("2025-12-31", today), "Вчера");
        assert_eq!(note_date("2025-12-29", today), "29 дек. 2025");
        assert_eq!(note_date("нет даты", today), "");
        assert_eq!(note_date("2026-02-29", today), "");
        let now = Local::now();
        assert_eq!(
            note_date(&now.to_utc().to_rfc3339(), now.date_naive()),
            "Сегодня"
        );
        assert_eq!(
            note_date("2026-01-01", today + chrono::Days::new(4)),
            "1 янв."
        );
    }
    #[test]
    fn text_commands_fit_and_do_not_overlap_at_all_sizes() {
        for w in (348..=868).step_by(10) {
            for h in (164..=544).step_by(10) {
                let (preview, commands) = text_commands(w as f32, h as f32);
                assert!(preview.3 >= 27.);
                for (i, b) in commands.iter().enumerate() {
                    assert!(b.0 >= 0. && b.1 >= preview.1 + preview.3);
                    assert!(b.0 + b.2 <= w as f32 && b.1 + b.3 <= h as f32);
                    assert!(b.2 >= 82. && b.3 >= 20.);
                    for other in &commands[..i] {
                        assert!(other.0 + other.2 < b.0 || other.1 + other.3 < b.1);
                    }
                }
            }
        }
    }

    #[test]
    fn list_geometry_covers_last_item_without_crossing_panel() {
        for h in [70., 130., 220., 510.] {
            for count in [1, 2, 3, 7, 30, 300] {
                let mut first = usize::MAX;
                let rows = Rows::new(R(0., 32., 348., h), count, &mut first, 34.);
                let shown = count.min(rows.capacity);
                assert_eq!(first + shown, count);
                let last = rows.rect(shown - 1);
                assert!(last.1 + last.3 <= h + 32.01);
                assert_eq!(last.2 < 348., count > shown);
            }
        }
    }
}
