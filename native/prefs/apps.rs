//! Application selection is a draft until Apply. The original spelling and
//! ordering of saved names survive discovery, filtering and cancellation.
use super::{
    app_sources::{self, Candidate, Discovery, FileResult},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc::{Receiver, TryRecvError},
};

#[path = "app_sheet.rs"]
mod sheet;
pub(super) use sheet::choose_button;
use sheet::{Bounds, Target};

fn stem(value: &str) -> &str {
    let name = value
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim();
    if name
        .get(name.len().saturating_sub(4)..)
        .is_some_and(|s| s.eq_ignore_ascii_case(".exe"))
    {
        &name[..name.len() - 4]
    } else {
        name
    }
}

fn key(exe: &str) -> String {
    crate::platform::app_key(exe)
}

fn typed_exe(input: &str) -> Option<String> {
    let input = input.trim().trim_matches('"');
    let name = stem(input);
    let explicit = input.to_ascii_lowercase().ends_with(".exe");
    if (!explicit && input.contains(['\\', '/']))
        || name.trim_matches('.').is_empty()
        || name.ends_with(['.', ' '])
        || name.encode_utf16().count() > 251
        || name.contains(['<', '>', ':', '"', '|', '?', '*', ',', ';'])
        || name.chars().any(char::is_control)
        || [
            "dll", "bat", "msi", "txt", "lnk", "cmd", "com", "ps1", "zip",
        ]
        .iter()
        .any(|ext| !explicit && name.to_ascii_lowercase().ends_with(&format!(".{ext}")))
    {
        return None;
    }
    Some(format!("{name}.exe"))
}

fn saved(cfg: &Value) -> impl Iterator<Item = &str> {
    cfg["collapseApps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn title(exe: &str) -> String {
    let name = stem(exe);
    match key(exe).as_str() {
        "chrome" => "Google Chrome",
        "msedge" => "Microsoft Edge",
        "firefox" => "Mozilla Firefox",
        "opera_gx" => "Opera GX",
        "code" => "Visual Studio Code",
        "iexplore" => "Internet Explorer",
        "explorer" => "Проводник",
        "notepad" => "Блокнот",
        "mspaint" => "Paint",
        "winword" => "Microsoft Word",
        "excel" => "Microsoft Excel",
        "powerpnt" => "Microsoft PowerPoint",
        "windowsterminal" => "Терминал Windows",
        "obs64" => "OBS Studio",
        _ => {
            let mut letters = name.chars();
            return letters
                .next()
                .map(|ch| format!("{}{}", ch.to_uppercase(), letters.as_str()))
                .unwrap_or_default();
        }
    }
    .into()
}

#[derive(Default)]
struct Model {
    apps: BTreeMap<String, Candidate>,
    chosen: BTreeSet<String>,
    hidden: bool,
    activates_list: bool,
    only_chosen: bool,
    query: String,
    visible: Vec<String>,
    current: usize,
    offset: usize,
}

impl Model {
    fn new(cfg: &Value) -> Self {
        let mut model = Self {
            hidden: cfg.str("collapsedLook") == "Hidden",
            activates_list: cfg.str("collapseMode") != "ListedApps",
            ..Default::default()
        };
        for name in saved(cfg) {
            let id = key(name);
            if id.is_empty() {
                continue;
            }
            model.chosen.insert(id);
            model.merge(Candidate {
                exe: format!("{}.exe", stem(name)),
                title: title(name),
                icon: None,
                running: false,
            });
        }
        model.filter();
        model
    }

    fn merge(&mut self, mut app: Candidate) {
        let id = key(&app.exe);
        if id.is_empty() {
            return;
        }
        if app.title.trim().is_empty() {
            app.title = title(&app.exe);
        }
        if let Some(old) = self.apps.get_mut(&id) {
            old.running |= app.running;
            if old.icon.is_none() {
                old.icon = app.icon.take();
            }
            if app.title != title(&app.exe) {
                old.title = app.title;
            }
            old.exe = app.exe;
        } else {
            self.apps.insert(id, app);
        }
    }

    fn filter(&mut self) {
        let q = self.query.to_lowercase().replace('ё', "е");
        let mut rows = self
            .apps
            .iter()
            .filter(|(id, app)| {
                if self.only_chosen && !self.chosen.contains(*id) {
                    return false;
                }
                let terms = format!("{} {}", app.title, app.exe)
                    .to_lowercase()
                    .replace('ё', "е");
                q.split_whitespace().all(|word| terms.contains(word))
            })
            .map(|(id, app)| (!app.running, app.title.to_lowercase(), id.clone()))
            .collect::<Vec<_>>();
        rows.sort_unstable();
        self.visible = rows.into_iter().map(|(_, _, id)| id).collect();
        self.current = self.current.min(self.visible.len().saturating_sub(1));
    }

    fn search(&mut self, query: String) {
        self.query = query;
        self.offset = 0;
        self.current = 0;
        self.filter();
    }

    fn toggle(&mut self) {
        if let Some(id) = self.visible.get(self.current) {
            if !self.chosen.remove(id) {
                self.chosen.insert(id.clone());
            }
            if self.only_chosen {
                self.filter();
            }
        }
    }

    fn manual(&self) -> Option<String> {
        let exe = typed_exe(&self.query)?;
        (!self.chosen.contains(&key(&exe))).then_some(exe)
    }

    fn add(&mut self, candidate: Candidate) {
        let id = key(&candidate.exe);
        if id.is_empty() {
            return;
        }
        self.merge(candidate);
        self.chosen.insert(id.clone());
        self.search(String::new());
        self.current = self
            .visible
            .iter()
            .position(|v| *v == id)
            .unwrap_or_default();
    }

    fn reveal(&mut self, page: usize) {
        self.current = self.current.min(self.visible.len().saturating_sub(1));
        self.offset = self
            .offset
            .min(self.current)
            .max((self.current + 1).saturating_sub(page))
            .min(self.visible.len().saturating_sub(page));
    }

    fn scroll(&mut self, offset: usize, page: usize) {
        self.offset = offset.min(self.visible.len().saturating_sub(page));
        self.current = self
            .current
            .clamp(self.offset, self.offset + page - 1)
            .min(self.visible.len().saturating_sub(1));
    }

    fn apply(&self, cfg: &mut Value) {
        let mut remaining = self.chosen.clone();
        let mut names = Vec::<String>::new();
        for original in saved(cfg) {
            let id = key(original);
            if remaining.remove(&id) {
                names.push(original.to_owned());
            }
        }
        names.extend(
            remaining
                .into_iter()
                .filter_map(|id| self.apps.get(&id).map(|app| stem(&app.exe).to_owned())),
        );
        cfg["collapseApps"] = json!(names);
        cfg["collapsedLook"] = json!(if self.hidden { "Hidden" } else { "Notch" });
        // Applying an empty list must also stop the previous "All windows" rule.
        cfg["collapseMode"] = json!(if self.chosen.is_empty() {
            "Never"
        } else {
            "ListedApps"
        });
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Focus {
    #[default]
    Search,
    Filter,
    List,
    Add,
    Cancel,
    Apply,
    Look,
}
impl Focus {
    fn step(self, backward: bool) -> Self {
        let tab = [
            Self::Search,
            Self::Filter,
            Self::List,
            Self::Add,
            Self::Cancel,
            Self::Apply,
            Self::Look,
        ];
        let i = tab.iter().position(|s| *s == self).unwrap_or_default();
        tab[(i + if backward { tab.len() - 1 } else { 1 }) % tab.len()]
    }
}

#[derive(Default)]
pub(super) struct Panel {
    model: Model,
    focus: Focus,
    outline: bool,
    hover: Target,
    drag: Option<f32>,
    discovery: Option<Receiver<Discovery>>,
    browser: Option<Receiver<FileResult>>,
    failed: bool,
    reset_query: bool,
}

impl Panel {
    fn new(cfg: &Value, window: HWND) -> Self {
        Self {
            model: Model::new(cfg),
            discovery: app_sources::discover(window),
            ..Default::default()
        }
    }

    fn add(&mut self, app: Candidate) {
        self.model.add(app);
        self.focus = Focus::List;
        self.reset_query = true;
        self.failed = false;
        self.outline = true;
    }

    pub(super) fn sync(&mut self, edit: HWND) -> bool {
        let mut dirty = false;
        let mut refresh = false;
        if let Some(rx) = &self.discovery {
            loop {
                match rx.try_recv() {
                    Ok(Discovery::Apps(rows)) => {
                        for row in rows {
                            self.model.merge(row);
                        }
                        refresh = true;
                    }
                    Ok(Discovery::Icon(name, icon)) => {
                        if let Some(app) = self.model.apps.get_mut(&key(&name)) {
                            app.icon = Some(icon);
                        }
                    }
                    Ok(Discovery::Done) | Err(TryRecvError::Disconnected) => {
                        self.discovery = None;
                        dirty = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
                dirty = true;
            }
        }
        if refresh {
            let old = self.model.visible.get(self.model.current).cloned();
            self.model.filter();
            if self.focus == Focus::List {
                if let Some(i) = self
                    .model
                    .visible
                    .iter()
                    .position(|id| Some(id) == old.as_ref())
                {
                    self.model.current = i;
                }
            }
        }
        if let Some(rx) = &self.browser {
            let result = match rx.try_recv() {
                Ok(chosen) => Some(chosen),
                Err(TryRecvError::Disconnected) => Some(Err(())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.browser = None;
                match result {
                    Ok(Some(app)) => self.add(app),
                    Ok(None) => (),
                    Err(_) => self.failed = true,
                }
                dirty = true;
            }
        }
        if std::mem::take(&mut self.reset_query) {
            unsafe {
                let _ = SetWindowTextW(edit, w!(""));
            }
            dirty = true;
        }
        let query = read(edit);
        if self.model.query != query {
            self.model.search(query);
            self.failed = false;
            dirty = true;
        }
        dirty
    }

    fn command(&mut self, target: Target, window: HWND) {
        use Target::{Add, Clear, Filter, Look, Manual, Row, Search};
        self.failed = false;
        match target {
            Filter(chosen) => {
                self.focus = Focus::Filter;
                self.model.only_chosen = chosen;
                self.model.search(self.model.query.clone());
            }
            Row(index) => {
                self.focus = Focus::List;
                self.model.current = index;
                self.model.toggle();
            }
            Look(hidden) => {
                self.focus = Focus::Look;
                self.model.hidden = hidden;
            }
            Add => {
                self.focus = Focus::Add;
                self.browser = app_sources::browse(window);
                self.failed = self.browser.is_none();
            }
            Manual => {
                if let Some(exe) = self.model.manual() {
                    self.add(Candidate {
                        title: title(&exe),
                        exe,
                        running: false,
                        icon: Option::None,
                    });
                }
            }
            Search => self.focus = Focus::Search,
            Clear => {
                self.focus = Focus::Search;
                self.model.search(String::new());
                self.reset_query = true;
            }
            _ => {}
        }
    }

    fn press(&mut self, vk: u32, shift: bool, ctrl: bool, page: usize) -> Target {
        let m = &mut self.model;
        let search = self.focus == Focus::Search;
        match vk {
            27 => return Target::Cancel,
            70 if ctrl => return Target::Search,
            13 if ctrl => return Target::Apply,
            9 => self.focus = self.focus.step(shift),
            37 | 39 if self.focus == Focus::Look => return Target::Look(vk == 39),
            37 | 39 if self.focus == Focus::Filter => return Target::Filter(vk == 39),
            33 | 34 | 38 | 40 | 35 | 36 if !search || !matches!(vk, 35 | 36) => {
                if !search || vk != 40 {
                    m.current = match vk {
                        36 => 0,
                        35 => m.visible.len().saturating_sub(1),
                        33 => m.current.saturating_sub(page),
                        34 => m.current + page,
                        38 => m.current.saturating_sub(1),
                        _ => m.current + 1,
                    };
                }
                self.focus = Focus::List;
                m.reveal(page);
            }
            13 | 32 if !search || vk == 13 => {
                return match self.focus {
                    Focus::Look => Target::Look(!m.hidden),
                    Focus::Filter => Target::Filter(!m.only_chosen),
                    Focus::Add => Target::Add,
                    Focus::Cancel => Target::Cancel,
                    Focus::Apply => Target::Apply,
                    Focus::List | Focus::Search if m.visible.is_empty() => sheet::empty_target(m),
                    _ => Target::Row(m.current),
                }
            }
            _ => return Target::None,
        }
        Target::Focus
    }
}

impl Prefs {
    pub(super) unsafe fn open_apps(&mut self, cfg: &Value) {
        self.apps = Some(Panel::new(cfg, self.h));
        let _ = ShowWindow(self.search, SW_HIDE);
        let _ = SetFocus(Some(self.h));
        let _ = SetWindowTextW(self.edit, w!(""));
        self.dirty = true;
    }

    pub(super) unsafe fn apps_input(&mut self, msg: &MSG, cfg: &mut Value) -> bool {
        let m = msg.message;
        let key = msg.wParam.0 as u32;
        let mut size = RECT::default();
        let _ = GetClientRect(self.h, &mut size);
        let b = Bounds::new(
            size.right as f32 / self.scale,
            size.bottom as f32 / self.scale,
        );
        let Some(panel) = self.apps.as_mut() else {
            return false;
        };
        let mut target;
        if panel.browser.is_some() {
            return matches!(m, WM_LBUTTONDOWN | WM_KEYDOWN | WM_MOUSEWHEEL);
        }
        let is_edit = msg.hwnd == self.edit;
        if m == WM_KEYDOWN {
            let ctrl = GetKeyState(17) < 0;
            if key == 65 && ctrl && is_edit {
                SendMessageW(self.edit, 0xB1, Some(WPARAM(0)), Some(LPARAM(-1)));
                return true;
            }
            let query = read(self.edit);
            if query != panel.model.query && !panel.reset_query {
                panel.model.search(query);
            }
            target = panel.press(key, GetKeyState(16) < 0, ctrl, b.page);
            if target == Target::None {
                // Starting to type on the list goes straight into search.
                if !is_edit && !ctrl && matches!(key, 48..=90 | 96..=111 | 186..=222) {
                    target = Target::Search;
                } else {
                    return false;
                }
            }
            panel.outline = true;
        } else if m == WM_MOUSEWHEEL {
            let delta = (msg.wParam.0 >> 16) as i16;
            let pos = panel
                .model
                .offset
                .saturating_add_signed(-3 * delta.signum() as isize);
            panel.model.scroll(pos, b.page);
            panel.hover = Target::None;
            self.dirty = true;
            return true;
        } else if msg.hwnd == self.h && matches!(m, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP) {
            let x = msg.lParam.0 as i16 as f32 / self.scale;
            let y = (msg.lParam.0 >> 16) as i16 as f32 / self.scale;
            if m == WM_LBUTTONUP {
                if panel.drag.take().is_some() {
                    let _ = ReleaseCapture();
                    return true;
                }
                return false;
            }
            if let Some(offset) = panel.drag {
                if GetCapture() == self.h {
                    b.drag(&mut panel.model, y - offset);
                    self.dirty = true;
                    return true;
                }
                panel.drag = None;
            }
            let hit = b.hit(&panel.model, x, y);
            if m == WM_MOUSEMOVE {
                self.dirty |= panel.hover != hit;
                panel.hover = hit;
                return false;
            }
            if hit == Target::Scroll {
                if let Some(thumb) = b.thumb(&panel.model) {
                    let offset = if (thumb.1..=thumb.1 + thumb.3).contains(&y) {
                        y - thumb.1
                    } else {
                        thumb.3 / 2.
                    };
                    let _ = SetCapture(self.h);
                    panel.drag = Some(offset);
                    b.drag(&mut panel.model, y - offset);
                    self.dirty = true;
                }
                return true;
            }
            target = hit;
            panel.outline = false;
        } else if is_edit && m == WM_LBUTTONDOWN {
            panel.focus = Focus::Search;
            self.dirty = true;
            return false;
        } else {
            return false;
        }
        self.dirty = true;
        match target {
            Target::Apply | Target::Cancel => {
                if target == Target::Apply {
                    panel.model.apply(cfg);
                }
                self.cancel();
                let _ = SetFocus(Some(self.h));
            }
            Target::None => (),
            _ => {
                panel.command(target, self.h);
                if panel.focus == Focus::Search {
                    if panel.reset_query {
                        let _ = SetWindowTextW(self.edit, w!(""));
                        panel.reset_query = false;
                    }
                    self.show_editor(b.input(), true);
                    if m == WM_KEYDOWN
                        && !is_edit
                        && target == Target::Search
                        && GetKeyState(17) >= 0
                    {
                        let mut forwarded = *msg;
                        forwarded.hwnd = self.edit;
                        let _ = TranslateMessage(&forwarded);
                        DispatchMessageW(&forwarded);
                    }
                } else {
                    let _ = SetFocus(Some(self.h));
                }
            }
        }
        true
    }
}

#[cfg(test)]
pub(super) fn sample(cfg: &Value, case: usize) -> Panel {
    let mut options = cfg.clone();
    options["collapseApps"] = json!(["notepad", "msedge", "code"]);
    options["collapsedLook"] = json!("Hidden");
    let mut model = Model::new(&options);
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default());
    let wic = app_sources::factory().ok();
    for (name, label, running) in [
        ("explorer.exe", "Проводник", true),
        ("notepad.exe", "Блокнот", true),
        ("msedge.exe", "Microsoft Edge", true),
        ("Code.exe", "Visual Studio Code", false),
        ("calc.exe", "Калькулятор", false),
        ("mspaint.exe", "Paint", false),
        ("SnippingTool.exe", "Ножницы", false),
        ("WindowsTerminal.exe", "Терминал Windows", false),
        (
            "Acme.exe",
            "Редактор панорам и сверхшироких изображений с очень длинным названием программы",
            false,
        ),
        ("Aurora.exe", "Аврора", false),
    ] {
        let path = if name == "explorer.exe" {
            system.join(name)
        } else {
            system.join("System32").join(name)
        };
        let icon = wic
            .as_ref()
            .and_then(|wic| app_sources::load_icon(wic, &path));
        model.merge(Candidate {
            exe: name.to_owned(),
            title: label.to_owned(),
            icon,
            running,
        });
    }
    match case {
        1 => model.search("Блок".into()),
        2 => model.search("Мой плеер.exe".into()),
        _ => model.filter(),
    }
    Panel {
        model,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(exe: &str, name: &str, running: bool) -> Candidate {
        Candidate {
            exe: exe.into(),
            title: name.into(),
            icon: None,
            running,
        }
    }

    #[test]
    fn drafts_preserve_legacy_names_and_cancel_never_writes() {
        let mut cfg = config::defaults();
        cfg["collapseMode"] = json!("AllWindows");
        cfg["collapseApps"] = json!([r"C:\Apps\Блокнот.EXE", "code", "CODE.exe", "game"]);
        let original = cfg.clone();
        let mut m = Model::new(&cfg);
        m.merge(app("Code.exe", "Visual Studio Code", true));
        m.merge(app("code.exe", "", false));
        m.search("studio CODE".into());
        assert_eq!(m.visible, ["code"]);
        assert!(m.apps["code"].running);
        assert_eq!(m.chosen.len(), 3);
        m.hidden = true;
        m.add(app("synth.EXE", "Музыка", false));
        assert_eq!(cfg, original);
        m.apply(&mut cfg);
        assert_eq!(cfg["collapseMode"], "ListedApps");
        assert_eq!(cfg["collapsedLook"], "Hidden");
        assert_eq!(
            cfg["collapseApps"],
            json!([r"C:\Apps\Блокнот.EXE", "code", "game", "synth"])
        );
        let applied = cfg.clone();
        Model::new(&cfg).apply(&mut cfg);
        assert_eq!(cfg, applied);
    }

    #[test]
    fn clearing_the_list_cannot_leave_all_windows_enabled() {
        for mode in ["Never", "ListedApps", "AllWindows"] {
            let mut cfg = config::defaults();
            cfg["collapseMode"] = json!(mode);
            cfg["collapseApps"] = json!(["firefox"]);
            let mut m = Model::new(&cfg);
            m.only_chosen = true;
            m.toggle();
            assert!(m.visible.is_empty());
            m.apply(&mut cfg);
            assert_eq!(cfg["collapseMode"], "Never");
            assert_eq!(cfg["collapseApps"], json!([]));
        }
    }

    #[test]
    fn manual_input_accepts_paths_dotted_stems_and_unicode() {
        assert_eq!(
            typed_exe(r#""D:\Игры\Ёжик 2.EXE""#).as_deref(),
            Some("Ёжик 2.exe")
        );
        assert_eq!(
            typed_exe("Code.Insiders").as_deref(),
            Some("Code.Insiders.exe")
        );
        for name in [
            "",
            ".exe",
            "one;two",
            "bad*",
            r"C:\folder",
            "invalid.",
            "a.cmd",
            "app.bat",
            "game.DLL",
            "test.exe /q",
        ] {
            assert!(typed_exe(name).is_none(), "{name}");
        }
        let mut m = Model::default();
        m.add(app("Ёжик.exe", "Музыкальный плеер", false));
        m.search("Ежик МУЗЫК".into());
        assert_eq!(m.visible, ["ёжик"]);
        m.search("ЁЖИК.exe".into());
        assert!(m.manual().is_none());
    }

    #[test]
    fn keyboard_filtering_paging_and_actions_follow_focus() {
        let mut p = Panel::default();
        for i in 0..21 {
            p.model.merge(app(&format!("p{i}.exe"), "", false));
        }
        p.model.filter();
        let press = |p: &mut Panel, vk| p.press(vk, false, false, 4);
        assert_eq!(press(&mut p, 40), Target::Focus);
        assert_eq!(press(&mut p, 35), Target::Focus);
        assert_eq!((p.model.current, p.model.offset), (20, 17));
        assert_eq!(press(&mut p, 32), Target::Row(20));
        p.command(Target::Row(20), HWND::default());
        p.command(Target::Filter(true), HWND::default());
        assert_eq!(p.model.visible.len(), 1);
        assert_eq!(p.model.offset, 0);
        assert_eq!(press(&mut p, 37), Target::Filter(false));
        assert_eq!(p.press(70, false, true, 4), Target::Search);
        assert_eq!(p.press(13, false, true, 4), Target::Apply);
        assert_eq!(press(&mut p, 27), Target::Cancel);
        for _ in 0..7 {
            press(&mut p, 9);
        }
        assert!(p.focus == Focus::Filter);
    }
}
