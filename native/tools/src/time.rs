use chrono::{Datelike, Days, Local, NaiveDateTime, NaiveTime, TimeDelta};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

macro_rules! re {
    ($s:literal) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!("(?i)", $s)).unwrap());
        &*RE
    }};
}
pub fn duration(raw: &str) -> Option<u64> {
    let input = raw.trim().to_lowercase();
    if let Some(c) = re!(r"^([0-9]{1,3}):([0-5][0-9])$").captures(&input) {
        let n = c[1].parse::<u64>().ok()? * 60 + c[2].parse::<u64>().ok()?;
        return (n > 0).then_some(n);
    }
    let mut rest = input.as_str();
    let mut total = 0.;
    while !rest.is_empty() {
        let c=re!(r"^([0-9]+(?:[.,][0-9]+)?)\s*(часов|часа|час|ч|hours?|hrs?|h|минут[ыуа]?|мин|м|minutes?|mins?|m|секунд[ыуа]?|сек|с|seconds?|secs?|s)?").captures(rest)?;
        let n: f64 = c[1].replace(',', ".").parse().ok()?;
        let u = c.get(2).map(|m| m.as_str());
        rest = rest[c[0].len()..].trim_start();
        if u.is_none() && !rest.is_empty() {
            return None;
        }
        total += n * match u.and_then(|s| s.chars().next()) {
            Some('ч' | 'h') => 3600.,
            Some('с' | 's') => 1.,
            _ => 60.,
        };
    }
    (total > 0. && total <= 315360000.).then_some(total.ceil() as u64)
}

pub fn span(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Entry {
    pub id: String,
    pub text: String,
    #[serde(deserialize_with = "read_at")]
    pub at: NaiveDateTime,
    #[serde(rename = "Repeat")]
    pub repeat: u8,
    pub days_mask: u8,
}
fn read_at<'de, D: serde::Deserializer<'de>>(d: D) -> Result<NaiveDateTime, D::Error> {
    let s = String::deserialize(d)?;
    // C# DateTimeKind.Local сериализуется с часовым поясом, Unspecified — без него.
    s.parse()
        .or_else(|_| {
            chrono::DateTime::parse_from_rfc3339(&s).map(|x| x.with_timezone(&Local).naive_local())
        })
        .map_err(serde::de::Error::custom)
}
pub fn next(now: NaiveDateTime, mask: u8, t: NaiveTime) -> Option<NaiveDateTime> {
    for i in 0..=7 {
        let at = now.date().checked_add_days(Days::new(i))?.and_time(t);
        if at > now && mask & (1 << at.weekday().num_days_from_monday()) != 0 {
            return Some(at);
        }
    }
    None
}
impl Entry {
    pub fn when(&self) -> String {
        let now = Local::now().date_naive();
        let day = match self.repeat {
            1 => "каждый день".into(),
            2 if self.days_mask == 31 => "по будням".into(),
            2 => format!(
                "по {}",
                ["пн", "вт", "ср", "чт", "пт", "сб", "вс"]
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, s)| (self.days_mask & (1 << i) != 0).then_some(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ if now == self.at.date() => "сегодня".into(),
            _ if now.succ_opt() == Some(self.at.date()) => "завтра".into(),
            _ => self.at.format("%d.%m.%Y").to_string(),
        };
        format!("{day} в {}", self.at.format("%H:%M"))
    }
}

pub fn suggest(s: &str) -> bool {
    re!(r"^(?:напомни\w*|напоминание|remind|через|in\s+\d+|завтра|послезавтра|сегодня|tomorrow)\b|\b(?:кажд(?:ый|ую|ое|ые)|every|ежедневно|daily|по будням)\b").is_match(s)
}

/// Запрос начинается со слова-команды: только тогда вместо поиска показываем подсказку.
pub fn explicit(s: &str) -> bool {
    re!(r"^(?:напомни\w*|напоминание|remind)\b").is_match(s)
}

pub fn parse(input: &str, now: NaiveDateTime) -> Option<Entry> {
    if input.len() > 4096 {
        return None;
    }
    let mut s =
        re!(r"^(?:напомни(?:ть)?(?:\s+мне)?|напоминание|remind(?:\s+me)?(?:\s+to)?)\b\s*[:,-]?\s*")
            .replace(input.trim(), "")
            .to_string();
    let mut rel = None;
    let relative = re!(
        r"\b(?:через|in)\s+([0-9]+|пол|an?|один|одну|два|две|три|пять|десять)?\s*(полчаса|секунд\w*|сек|минут\w*|мин|час\w*|ч|дн\w*|день|сут\w*|недел\w*|seconds?|secs?|minutes?|mins?|hours?|hrs?|days?|weeks?)\b"
    );
    if let Some(c) = relative.captures(&s) {
        let count = match c
            .get(1)
            .map(|m| m.as_str().to_lowercase())
            .unwrap_or_default()
            .as_str()
        {
            "" | "a" | "an" | "один" | "одну" => 1.,
            "пол" => 0.5,
            "два" | "две" => 2.,
            "три" => 3.,
            "пять" => 5.,
            "десять" => 10.,
            x => x.parse::<f64>().ok()?,
        };
        let secs = count
            * match c[2].to_lowercase().chars().next()? {
                'п' => 1800.,
                'с' if c[2].to_lowercase().starts_with("сут") => 86400.,
                'с' | 's' => 1.,
                'м' | 'm' => 60.,
                'ч' | 'h' => 3600.,
                'д' | 'd' => 86400.,
                _ => 604800.,
            };
        if !(1.0..=3153600000.).contains(&secs) {
            return None;
        }
        rel = Some(now.checked_add_signed(TimeDelta::seconds(secs as i64))?);
        s.replace_range(c.get(0)?.range(), " ");
    }
    let mut mask = 0;
    let mut repeat = 0;
    let mut date = None;
    let mut time = None;
    if let Some(m) =
        re!(r"\b(?:каждый\s+день|ежедневно|каждые?\s+сутки|every\s*day|daily)\b").find(&s)
    {
        repeat = 1;
        s.replace_range(m.range(), " ");
    } else if let Some(m) = re!(r"\b(?:по\s+будням|every\s+weekdays?|в\s+будни)\b").find(&s)
    {
        repeat = 2;
        mask = 31;
        s.replace_range(m.range(), " ");
    } else {
        static DAYS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
            [
                r"понедельни\w*|пн|monday|mon",
                r"вторни\w*|вт|tuesday|tue",
                r"сред[ауы]\w*|ср|wednesday|wed",
                r"четвер\w*|чт|thursday|thu",
                r"пятниц\w*|пт|friday|fri",
                r"суббот\w*|сб|saturday|sat",
                r"воскресень\w*|вс|sunday|sun",
            ]
            .iter()
            .map(|day| {
                Regex::new(&format!(
                    r"(?i)\b(?:(?:(кажд(?:ый|ую|ое|ые)|every|по)|в|во|on|next)\s+)?(?:{day})\b"
                ))
                .unwrap()
            })
            .collect()
        });
        // «Завтра», «сегодня» и «через» важнее дня недели без «каждый»/«по».
        let every = DAYS
            .iter()
            .any(|re| re.captures(&s).is_some_and(|c| c.get(1).is_some()));
        let dated = !every
            && (rel.is_some()
                || re!(
                    r"\b(?:послезавтра|day\s+after\s+tomorrow|завтра|tomorrow|сегодня|today)\b"
                )
                .is_match(&s));
        for (i, re) in DAYS.iter().enumerate().filter(|_| !dated) {
            if let Some(c) = re.captures(&s) {
                if c.get(1).is_some() {
                    repeat = 2;
                }
                mask |= 1u8 << i;
                s.replace_range(c.get(0)?.range(), " ");
            }
        }
    }
    if let Some(m) =
        re!(r"\b(?:послезавтра|day\s+after\s+tomorrow|завтра|tomorrow|сегодня|today)\b").find(&s)
    {
        let delta = match m.as_str().to_lowercase().as_str() {
            "завтра" | "tomorrow" => 1,
            "сегодня" | "today" => 0,
            _ => 2,
        };
        date = Some(now.date().checked_add_days(Days::new(delta))?);
        s.replace_range(m.range(), " ");
    }
    if let Some(c) = re!(
        r"(?:\b(?:в|к|at)|@)\s*([0-9]+)(?:[:.]([0-9]+))?\s*(утра|вечера|дня|ночи|am|pm|час\w*)?"
    )
    .captures(&s)
    {
        if c[1].len() > 2 || c.get(2).is_some_and(|m| m.len() != 2) {
            return None;
        }
        let mut h = c[1].parse::<u32>().ok()?;
        let min = c.get(2).map_or(Some(0), |m| m.as_str().parse().ok())?;
        match c
            .get(3)
            .map(|m| m.as_str().to_lowercase())
            .unwrap_or_default()
            .as_str()
        {
            "pm" | "вечера" | "дня" if h < 12 => h += 12,
            "am" | "ночи" | "утра" if h == 12 => h = 0,
            _ => {}
        }
        time = Some(NaiveTime::from_hms_opt(h, min, 0)?);
        s.replace_range(c.get(0)?.range(), " ");
    }
    if rel.is_some() && (repeat != 0 || date.is_some() || time.is_some() || mask != 0) {
        return None;
    }
    let t = time.unwrap_or(NaiveTime::from_hms_opt(9, 0, 0)?);
    let at = if let Some(dt) = rel {
        dt
    } else if mask != 0 {
        next(now, mask, t)?
    } else if let Some(d) = date {
        let a = d.and_time(t);
        if a <= now {
            a.checked_add_days(Days::new(1))?
        } else {
            a
        }
    } else if repeat == 1 || time.is_some() {
        next(now, 127, t)?
    } else {
        return None;
    };
    let rest = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let rest = re!(r"^(?:что|чтобы|to|that)\s+")
        .replace(rest.trim_matches([' ', ',', '.', '-', ':', ';']), "");
    let mut chars = rest.chars();
    let text = if let Some(first) = chars.next() {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    } else {
        "Напоминание".into()
    };
    Some(Entry {
        id: String::new(),
        text,
        at,
        repeat,
        days_mask: mask,
    })
}
