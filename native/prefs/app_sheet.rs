use super::*;

pub(in crate::prefs) fn choose_button(c: &mut Canvas, cfg: &Value, b: Rect, t: Theme) {
    let count = saved(cfg)
        .map(key)
        .filter(|id| !id.is_empty())
        .collect::<BTreeSet<_>>()
        .len();
    c.round(b, 9., if t.light { 0xffe6f0ff } else { 0xff22364e }, 0.);
    let icon = if b.2 >= 220. { 29. } else { 8. };
    if icon > 8. {
        c.text(
            Rect(b.0 + 5., b.1, 24., b.3),
            "\u{e71d}",
            14.,
            2,
            1,
            t.accent,
        );
    }
    let label = "Выбрать приложения";
    let size = if b.2 > 212. { 12.8 } else { 12. };
    c.text(
        Rect(b.0 + icon, b.1, b.2 - icon - 48., b.3),
        label,
        size,
        1,
        0,
        t.accent,
    );
    c.text(
        Rect(b.0 + b.2 - 54., b.1, 30., b.3),
        &count.to_string(),
        12.,
        1,
        2,
        t.accent,
    );
    c.text(
        Rect(b.0 + b.2 - 22., b.1, 18., b.3),
        "\u{e76c}",
        10.,
        2,
        1,
        t.accent,
    );
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    #[default]
    None,
    Focus,
    Search,
    Clear,
    Look(bool),
    Filter(bool),
    Row(usize),
    Add,
    Manual,
    Cancel,
    Apply,
    Scroll,
}

pub(super) struct Bounds {
    frame: Rect,
    look: [Rect; 2],
    search: Rect,
    clear: Rect,
    filter: Rect,
    list: Rect,
    row: f32,
    pub page: usize,
    add: Rect,
    cancel: Rect,
    apply: Rect,
    close: Rect,
    empty_action: Rect,
}

impl Bounds {
    pub fn new(w: f32, h: f32) -> Self {
        let width = (w - 40.).clamp(592., 650.);
        let height = (h - 32.).clamp(430., 684.);
        let x = ((w - width) * 0.5).round();
        let y = ((h - height) * 0.5).round();
        let inner = width - 44.;
        let left = x + 22.;
        let split = (inner - 12.) / 2.;
        let top = y + 74.;
        let search = Rect(left, top + 78., inner - 247., 35.);
        let list = Rect(left, search.1 + 48., inner, height - 266.);
        let page = ((list.3 / 48.).floor() as usize).max(1);
        let row = (list.3 / page as f32).min(55.);
        let footer = y + height - 50.;
        let end = left + inner;
        Self {
            frame: Rect(x, y, width, height),
            look: [
                Rect(left, top, split, 64.),
                Rect(left + split + 12., top, split, 64.),
            ],
            search,
            clear: Rect(search.0 + search.2 - 31., search.1, 30., search.3),
            filter: Rect(end - 235., search.1, 235., search.3),
            list,
            row,
            page,
            add: Rect(left, footer, 158., 34.),
            cancel: Rect(end - 230., footer, 102., 34.),
            apply: Rect(end - 119., footer, 119., 34.),
            close: Rect(x + width - 49., y + 17., 28., 28.),
            empty_action: Rect(w / 2. - 126., list.1 + list.3 / 2. + 31., 252., 31.),
        }
    }

    pub fn input(&self) -> Rect {
        let Rect(x, y, w, h) = self.search;
        Rect(x + 21., y, w - 45., h)
    }

    fn row(&self, index: usize) -> Rect {
        let Rect(x, y, w, _) = self.list;
        Rect(x, y + self.row * index as f32, w, self.row)
    }

    pub fn thumb(&self, model: &Model) -> Option<Rect> {
        let n = model.visible.len();
        if n <= self.page {
            return None;
        }
        let Rect(x, y, w, h) = self.list;
        let height = ((h - 16.) * self.page as f32 / n as f32).max(26.);
        let offset = (h - 16. - height) * model.offset as f32 / (n - self.page) as f32;
        Some(Rect(x + w - 7., y + 8. + offset, 3.5, height))
    }

    pub fn drag(&self, m: &mut Model, y: f32) {
        if let Some(thumb) = self.thumb(m) {
            let frac = ((y - self.list.1 - 8.) / (self.list.3 - 16. - thumb.3)).clamp(0., 1.);
            m.scroll(
                (frac * (m.visible.len() - self.page) as f32).round() as usize,
                self.page,
            );
        }
    }
}

pub(super) fn empty_target(m: &Model) -> Target {
    if m.manual().is_some() {
        Target::Manual
    } else if m.only_chosen {
        Target::Filter(false)
    } else if !m.query.is_empty() {
        Target::Clear
    } else {
        Target::Add
    }
}

impl Bounds {
    pub fn hit(&self, m: &Model, x: f32, y: f32) -> Target {
        for (area, target) in [
            (self.add, Target::Add),
            (self.apply, Target::Apply),
            (self.cancel, Target::Cancel),
            (self.close, Target::Cancel),
            (self.look[0], Target::Look(false)),
            (self.look[1], Target::Look(true)),
        ] {
            if area.contains(x, y) {
                return target;
            }
        }
        if self.search.contains(x, y) {
            return if self.clear.contains(x, y) && !m.query.is_empty() {
                Target::Clear
            } else {
                Target::Search
            };
        }
        if self.filter.contains(x, y) {
            return Target::Filter(segment_at(self.filter, x, 2) == 1);
        }
        if self.list.contains(x, y) {
            if self.thumb(m).is_some() && x >= self.list.0 + self.list.2 - 13. {
                return Target::Scroll;
            }
            if m.visible.is_empty() && self.empty_action.contains(x, y) {
                return empty_target(m);
            }
            let slot = ((y - self.list.1) / self.row) as usize;
            if slot < self.page && slot + m.offset < m.visible.len() {
                return Target::Row(m.offset + slot);
            }
        }
        Target::None
    }
}

fn ring(c: &Canvas, r: Rect, radius: f32, t: Theme) {
    c.round(
        Rect(r.0 - 2., r.1 - 2., r.2 + 4., r.3 + 4.),
        radius + 2.,
        t.accent,
        1.4,
    );
}

fn check(c: &mut Canvas, x: f32, y: f32, on: bool, t: Theme) {
    let r = Rect(x - 10., y - 10., 20., 20.);
    if on {
        c.round(r, 10., 0xff1680ed, 0.);
        c.text(r, "\u{e73e}", 12., 2, 1, 0xffffffff);
    } else {
        c.round(r, 10., t.inactive, 1.3);
    }
}

fn mini(c: &mut Canvas, x: f32, y: f32, hidden: bool) {
    let area = Rect(x, y, 68., 42.);
    c.artwork(area, 7., crate::ui::scenery(), true);
    c.round(area, 7., 0x30ffffff, 0.8);
    if !hidden {
        c.round(Rect(x + 20., y, 28., 4.5), 2., 0xff101015, 0.);
        c.round(Rect(x + 20., y, 28., 2.), 0., 0xff101015, 0.);
    }
    c.round(Rect(x + 7., y + 35., 54., 4.), 2., 0x5effffff, 0.);
    for i in 0..5 {
        c.round(
            Rect(x + 24. + i as f32 * 4.5, y + 35.5, 3., 3.),
            0.8,
            0xccffffff,
            0.,
        );
    }
}

fn tile(c: &mut Canvas, r: Rect, name: &str) {
    let colors = [
        (0xff5eb9f5, 0xff1460d3),
        (0xffb28afa, 0xff7241bb),
        (0xfff98967, 0xffd73e42),
        (0xff48c6ac, 0xff148170),
        (0xff8e9bb8, 0xff566382),
        (0xfff7a94b, 0xffd46629),
    ];
    let hash = name.to_lowercase().bytes().fold(0usize, |acc, v| {
        acc.wrapping_mul(31).wrapping_add(v as usize)
    });
    let (a, b) = colors[hash % colors.len()];
    c.gradient(r, r.2 * 0.24, a, b);
    c.round(r, r.2 * 0.24, 0x33ffffff, 0.8);
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .collect::<String>();
    c.text(r, &initial, r.2 * 0.50, 1, 1, 0xffffffff);
}

fn compact(c: &Canvas, text: &str, w: f32, size: f32, bold: bool) -> String {
    let mut s: String = text.chars().take(128).collect();
    if c.measure(&s, size, bold) <= w {
        return s;
    }
    let mut n = 0;
    let mut end = s.chars().count();
    while n < end {
        let mid = (n + end).div_ceil(2);
        let part: String = s.chars().take(mid).collect();
        if c.measure(&format!("{part}…"), size, bold) <= w {
            n = mid;
        } else {
            end = mid - 1;
        }
    }
    s = s.chars().take(n).collect();
    s.push('…');
    s
}

impl Panel {
    pub(in crate::prefs) fn draw(
        &mut self,
        c: &mut Canvas,
        w: f32,
        h: f32,
        t: Theme,
        native: bool,
    ) -> Option<Rect> {
        let b = Bounds::new(w, h);
        let m = &mut self.model;
        m.reveal(b.page);
        let Rect(x, y, width, _) = b.frame;
        let left = x + 22.;
        let focused = |id| self.outline && self.focus == id;
        c.round(
            Rect(0., 0., w, h),
            0.,
            if t.light { 0x55202332 } else { 0x9d000000 },
            0.,
        );
        for i in 1..=12 {
            let pad = i as f32;
            c.round(
                Rect(
                    x - pad,
                    y + 5. - pad,
                    width + 2. * pad,
                    b.frame.3 + 2. * pad,
                ),
                20. + pad,
                0x05000000,
                0.,
            );
        }
        c.round(
            b.frame,
            20.,
            if t.light { 0xfff6f6f9 } else { 0xff202022 },
            0.,
        );
        c.round(b.frame, 20., t.line, 1.);
        c.text(
            Rect(left, y + 13., width - 78., 27.),
            "Остров в приложениях",
            20.,
            1,
            0,
            t.ink,
        );
        let caption = if self.failed {
            "Не удалось открыть файл. Введите имя .exe в поиске."
        } else if m.chosen.is_empty() {
            "Список пуст. После применения остров перестанет сворачиваться из-за окон."
        } else if m.activates_list {
            "После применения включится режим «По списку» только для выбранных окон."
        } else if m.hidden {
            "Остров скроется, когда окно из списка его перекроет."
        } else {
            "Остров свернётся в полоску, когда окно из списка его перекроет."
        };
        c.text(
            Rect(left, y + 39., width - 60., 22.),
            caption,
            12.5,
            0,
            0,
            if self.failed { t.danger } else { t.secondary },
        );
        c.round(b.close, 14., t.control, 0.);
        c.text(b.close, "\u{e711}", 11., 2, 1, t.detail);
        for (i, &r) in b.look.iter().enumerate() {
            let hidden = i == 1;
            let on = m.hidden == hidden;
            c.round(
                r,
                12.,
                if on {
                    if t.light {
                        0xffe4f0ff
                    } else {
                        0xff223449
                    }
                } else {
                    t.group
                },
                0.,
            );
            if self.hover == Target::Look(hidden) {
                c.round(r, 12., t.hover, 0.);
            }
            c.round(
                r,
                12.,
                if on { t.accent } else { t.line },
                if on { 1.3 } else { 0.9 },
            );
            if on && focused(Focus::Look) {
                ring(c, r, 12., t);
            }
            mini(c, r.0 + 11., r.1 + 11., hidden);
            let name = if hidden {
                "Скрыть"
            } else {
                "Полоска"
            };
            let note = if hidden {
                "Остров исчезнет"
            } else {
                "Останется тонкая линия"
            };
            c.text(
                Rect(r.0 + 91., r.1 + 10., r.2 - 126., 23.),
                name,
                13.8,
                1,
                0,
                t.ink,
            );
            c.text(
                Rect(r.0 + 91., r.1 + 31., r.2 - 121., 20.),
                note,
                11.8,
                0,
                0,
                t.secondary,
            );
            check(c, r.0 + r.2 - 21., r.1 + 32., on, t);
        }
        let Rect(sx, sy, sw, sh) = b.search;
        c.round(b.search, 10., t.control, 0.);
        c.round(
            b.search,
            10.,
            if native { t.accent } else { t.line },
            if native { 1.35 } else { 0.9 },
        );
        c.text(
            Rect(sx + 4., sy, 26., sh),
            "\u{e721}",
            14.,
            2,
            1,
            t.secondary,
        );
        if !native {
            let text = if m.query.is_empty() {
                "Поиск или имя .exe"
            } else {
                &m.query
            };
            c.text(
                Rect(sx + 30., sy, sw - 60., sh),
                text,
                13.,
                0,
                0,
                if m.query.is_empty() {
                    t.secondary
                } else {
                    t.ink
                },
            );
        }
        if !m.query.is_empty() {
            c.text(b.clear, "\u{e711}", 11., 2, 1, t.secondary);
        }
        let chosen = format!("Выбрано  {}", m.chosen.len());
        segmented(
            c,
            b.filter,
            &[("", "Все"), ("", &chosen)],
            usize::from(m.only_chosen),
            t,
        );
        if focused(Focus::Filter) {
            ring(c, b.filter, 10., t);
        }
        let list = b.list;
        c.round(list, 13., if t.light { 0xffffffff } else { 0xff28282b }, 0.);
        c.round(list, 13., t.line, 0.8);
        if m.visible.is_empty() {
            let cx = list.0 + list.2 / 2.;
            let cy = list.1 + list.3 / 2.;
            let searching = !m.query.is_empty();
            let waiting = self.discovery.is_some() && !searching && !m.only_chosen;
            if searching || waiting {
                c.text(
                    Rect(cx - 25., cy - 62., 50., 41.),
                    "\u{e721}",
                    30.,
                    2,
                    1,
                    t.secondary,
                );
            } else {
                for (i, label) in ["B", "A", "C"].into_iter().enumerate() {
                    let r = Rect(
                        cx - 39. + i as f32 * 25.,
                        cy - 52. - if i == 1 { 7. } else { 0. },
                        28.,
                        28.,
                    );
                    tile(c, r, label);
                }
            }
            let headline = if waiting {
                "Ищем приложения…"
            } else if searching {
                "Ничего не найдено"
            } else if m.only_chosen {
                "Пока ничего не выбрано"
            } else {
                "Список приложений пуст"
            };
            c.text(
                Rect(left, cy - 17., list.2, 25.),
                headline,
                16.,
                1,
                1,
                t.ink,
            );
            let action = empty_target(m);
            let note = if action == Target::Manual {
                "Можно добавить программу по имени файла."
            } else if searching {
                "Попробуйте другое название или выберите файл."
            } else if m.only_chosen {
                "Отметьте нужные программы в списке «Все»."
            } else {
                "Программу можно добавить с диска."
            };
            c.text(
                Rect(left, cy + 6., list.2, 21.),
                note,
                12.,
                0,
                1,
                t.secondary,
            );
            let title = match action {
                Target::Manual => format!(
                    "Добавить «{}»",
                    compact(c, &m.manual().unwrap_or_default(), 151., 12.5, true)
                ),
                Target::Filter(_) => "Показать все".into(),
                Target::Add => "Выбрать файл".into(),
                _ => "Очистить поиск".into(),
            };
            c.round(b.empty_action, 9., t.control, 0.);
            c.text(b.empty_action, &title, 12.5, 1, 1, t.accent);
            if focused(Focus::List) {
                ring(c, b.empty_action, 9., t);
            }
        }
        for (slot, id) in m.visible.iter().skip(m.offset).take(b.page).enumerate() {
            let index = m.offset + slot;
            let row = b.row(slot);
            let cy = row.1 + row.3 / 2.;
            let inset = Rect(row.0 + 4., row.1 + 2., row.2 - 8., row.3 - 4.);
            let app = &m.apps[id];
            if slot > 0 {
                c.round(Rect(left + 58., row.1, row.2 - 73., 0.8), 0., t.line, 0.);
            }
            if self.hover == Target::Row(index) {
                c.round(inset, 9., t.hover, 0.);
            }
            if index == m.current && focused(Focus::List) {
                c.round(inset, 9., t.accent, 1.3);
            }
            let icon = Rect(row.0 + 14., cy - 15., 30., 30.);
            if let Some(image) = &app.icon {
                c.bitmap(icon, image.width, image.height, &image.bgra);
            } else {
                tile(c, icon, &app.title);
            }
            let room = row.2 - if app.running { 228. } else { 124. };
            let title = compact(c, &app.title, room, 13.5, true);
            let caption = compact(c, &app.exe, room, 11.5, false);
            c.text(
                Rect(left + 57., cy - 19., room, 21.),
                &title,
                13.5,
                1,
                0,
                t.ink,
            );
            c.text(
                Rect(left + 57., cy + 1., room, 18.),
                &caption,
                11.5,
                0,
                0,
                t.secondary,
            );
            let end = row.0 + row.2;
            if app.running {
                c.round(
                    Rect(end - 144., cy - 3., 6., 6.),
                    3.,
                    if t.light { 0xff159965 } else { 0xff64d19b },
                    0.,
                );
                c.text(
                    Rect(end - 131., cy - 10., 77., 20.),
                    "Запущено",
                    11.8,
                    0,
                    0,
                    t.secondary,
                );
            }
            check(c, end - 30., cy, m.chosen.contains(id), t);
        }
        if let Some(thumb) = b.thumb(m) {
            c.round(thumb, 2., t.inactive, 0.);
        }
        for (area, id, focus) in [
            (b.add, Target::Add, Focus::Add),
            (b.cancel, Target::Cancel, Focus::Cancel),
            (b.apply, Target::Apply, Focus::Apply),
        ] {
            if id == Target::Apply {
                c.round(
                    area,
                    10.,
                    if self.hover == id {
                        0xff308bf5
                    } else {
                        0xff1276e6
                    },
                    0.,
                );
            } else if id == Target::Cancel {
                c.round(area, 10., t.control, 0.);
            }
            if self.hover == id && id != Target::Apply {
                c.round(area, 10., t.hover, 0.);
            }
            if focused(focus) {
                ring(c, area, 10., t);
            }
        }
        c.text(
            Rect(left, b.add.1, 23., 34.),
            "\u{e710}",
            14.,
            2,
            1,
            t.accent,
        );
        c.text(
            Rect(left + 26., b.add.1, 133., 34.),
            if self.browser.is_some() {
                "Выбор файла…"
            } else {
                "Добавить .exe"
            },
            13.,
            1,
            0,
            t.accent,
        );
        c.text(b.cancel, "Отмена", 13., 1, 1, t.ink);
        c.text(b.apply, "Применить", 13., 1, 1, 0xffffffff);
        native.then_some(b.input())
    }
}

#[test]
fn all_sheet_targets_remain_reachable_after_scroll_and_resize() {
    for (w, h) in [(710., 470.), (740., 580.), (920., 720.), (1280., 880.)] {
        let b = Bounds::new(w, h);
        let mut m = Model::default();
        let center = |m: &Model, r: Rect| b.hit(m, r.0 + r.2 / 2., r.1 + r.3 / 2.);
        assert_eq!(center(&m, b.empty_action), Target::Add);
        assert_eq!(center(&m, b.input()), Target::Search);
        assert_eq!(center(&m, b.apply), Target::Apply);
        assert_eq!(center(&m, b.cancel), Target::Cancel);
        assert_eq!(center(&m, b.look[1]), Target::Look(true));
        assert!(b.frame.0 > 0. && b.frame.1 > 0. && b.list.1 + b.list.3 < b.add.1);
        assert!(b.add.0 + b.add.2 < b.cancel.0 && b.cancel.0 + b.cancel.2 < b.apply.0);
        m.search("game.exe".into());
        assert_eq!(center(&m, b.empty_action), Target::Manual);
        m.visible = (0..1000).map(|i| i.to_string()).collect();
        b.drag(&mut m, h);
        assert_eq!(m.offset, 1000 - b.page);
        assert_eq!(center(&m, b.row(b.page - 1)), Target::Row(999));
        assert_eq!(center(&m, b.thumb(&m).unwrap()), Target::Scroll);
        b.drag(&mut m, 0.);
        assert_eq!(center(&m, b.row(0)), Target::Row(0));
    }
}
