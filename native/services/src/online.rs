use super::*;
use chrono::{Datelike, NaiveDateTime};
use std::ptr::{null, null_mut};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::Networking::WinHttp::*,
};

struct Http(*mut std::ffi::c_void);
impl Http {
    fn new(p: *mut std::ffi::c_void) -> Option<Self> {
        if p.is_null() {
            None
        } else {
            Some(Self(p))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
pub(super) fn get(host: &'static str, path: &str) -> Option<Value> {
    if path.len() > 8192 {
        return None;
    }
    let clock = Instant::now();
    unsafe {
        let s = Http::new(WinHttpOpen(
            w!("DynamicIsland/2.1.1 (+https://github.com/FSDITM/DynamicIsland)"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(s.0, 3000, 3500, 3500, 6000).ok()?;
        let c = Http::new(WinHttpConnect(s.0, &HSTRING::from(host), 443, 0))?;
        let r = Http::new(WinHttpOpenRequest(
            c.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(r.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&(WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES).to_ne_bytes()),
        )
        .ok()?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, null_mut()).ok()?;
        let mut status = 0u32;
        WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut 4,
            null_mut(),
        )
        .ok()?;
        if status != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            if clock.elapsed().as_secs() > 15 {
                return None;
            }
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).ok()?;
            if n == 0 {
                break;
            }
            if bytes.len() + n as usize > 1024 * 1024 {
                return None;
            }
            bytes.extend_from_slice(&buf[..n as usize]);
        }
        serde_json::from_slice(&bytes).ok()
    }
}
fn encode(v: &str) -> String {
    percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC).to_string()
}
fn parse_lrc(text: &str) -> Vec<(f32, String)> {
    let mut lines = vec![];
    for raw in text.lines().take(5000) {
        let mut times = vec![];
        let mut rest = raw.trim();
        while let Some((stamp, tail)) = rest.strip_prefix('[').and_then(|v| v.split_once(']')) {
            let Some((m, s)) = stamp.split_once(':') else {
                break;
            };
            let (Ok(m), Ok(s)) = (m.parse::<u16>(), s.parse::<f32>()) else {
                break;
            };
            if !(0.0..60.).contains(&s) || times.len() >= 8 {
                break;
            }
            times.push(m as f32 * 60. + s);
            rest = tail;
        }
        for at in times {
            lines.push((at, rest.trim().chars().take(1024).collect()));
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines
}
pub(super) fn lyrics(h: Hub, rx: Rx, _: Tx) {
    let mut failed = None;
    let mut retry = false;
    // Ключ (с длительностью), для которого получен текущий текст.
    let mut done = None;
    while !h.stopped() {
        if retry {
            if let Ok(Cmd::Stop) = rx.recv_timeout(Duration::from_secs(30)) {
                return;
            }
        } else if matches!(rx.recv(), Ok(Cmd::Stop) | Err(_)) {
            return;
        }
        retry = false;
        if !h.enabled("showLyrics") {
            failed = None;
            h.update(|s| s.lines = Default::default());
            continue;
        }
        let key = {
            let s = h.state.lock().unwrap();
            if !s.playing {
                continue;
            }
            let key = (s.artist.clone(), s.title.clone(), s.duration as u32);
            if !s.lines.is_empty() && done.as_ref() == Some(&key) {
                continue;
            }
            key
        };
        if key.1.is_empty() {
            continue;
        }
        let mut path = format!(
            "/api/get?artist_name={}&track_name={}",
            encode(&key.0),
            encode(&key.1)
        );
        if key.2 > 0 {
            path.push_str(&format!("&duration={}", key.2));
        }
        let Some(data) = get("lrclib.net", &path) else {
            retry = Some(&key) != failed.as_ref();
            failed = Some(key);
            continue;
        };
        let lines = parse_lrc(data["syncedLyrics"].as_str().unwrap_or(""));
        if h.enabled("showLyrics") {
            h.update(|s| {
                if s.artist == key.0 && s.title == key.1 {
                    s.lines = Arc::new(lines)
                }
            });
            failed = None;
            done = Some(key);
        }
    }
}
fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs((30u64 << failures.saturating_sub(1).min(6)).min(1800))
}
fn describe(code: u64) -> &'static str {
    match code {
        0 => "Ясно",
        1 => "Преимущественно ясно",
        2 => "Переменная облачность",
        3 => "Пасмурно",
        45 | 48 => "Туман",
        51..=57 => "Морось",
        61 | 63 => "Дождь",
        65..=67 => "Сильный дождь",
        71 | 73 => "Снег",
        75 | 77 => "Сильный снег",
        80..=82 => "Ливень",
        85 | 86 => "Снегопад",
        95 => "Гроза",
        96 | 99 => "Гроза с градом",
        _ => "—",
    }
}
fn temp(n: f64) -> String {
    let v = n.round() as i32;
    if v == 0 {
        "0°".to_owned()
    } else {
        format!("{v:+}°")
    }
}
#[derive(Default)]
struct Forecast {
    current: String,
    temp: String,
    hours: Vec<String>,
    days: Vec<String>,
    warning: Option<(String, String)>,
    wx: Wx,
}
fn trend(delta_hpa: f32) -> i8 {
    // За 3 часа: больше 1 гПа — заметное изменение.
    if delta_hpa > 1. {
        1
    } else if delta_hpa < -1. {
        -1
    } else {
        0
    }
}
fn hint(hours: &[HourWx], code: u64) -> String {
    let kind = |c: i32| match c {
        71..=77 | 85 | 86 => "Снег",
        95..=99 => "Гроза",
        _ => "Дождь",
    };
    if code >= 51 {
        let first = hours.iter().find(|h| h.code < 51);
        return first
            .map(|h| format!("{} закончится к {}", kind(code as i32), h.time))
            .unwrap_or_default();
    }
    hours
        .iter()
        .skip(1)
        .take(6)
        .find(|h| h.code >= 51 && h.precip >= 50.)
        .map(|h| format!("{} начнётся в {}", kind(h.code), h.time))
        .unwrap_or_default()
}
fn forecast(d: &Value) -> Option<Forecast> {
    let now = &d["current"];
    let parse = |v: &Value| NaiveDateTime::parse_from_str(v.as_str()?, "%Y-%m-%dT%H:%M").ok();
    let city_time = parse(&now["time"])?;
    let code = now["weather_code"].as_u64()?;
    let mut result = Forecast {
        current: format!(
            "{} · ощущается {} · {:.1} м/с",
            describe(code),
            temp(now["apparent_temperature"].as_f64()?),
            now["wind_speed_10m"].as_f64()?
        ),
        temp: temp(now["temperature_2m"].as_f64()?),
        ..Default::default()
    };
    let hpa = |v: &Value| v.as_f64().map(|p| (p * 0.750062) as f32);
    result.wx = Wx {
        code: code as i32,
        is_day: now["is_day"].as_i64().unwrap_or(1) != 0,
        feels: now["apparent_temperature"].as_f64()?.round() as i32,
        wind: now["wind_speed_10m"].as_f64()? as f32,
        wind_dir: now["wind_direction_10m"].as_f64().unwrap_or(0.) as f32,
        humidity: now["relative_humidity_2m"].as_f64().unwrap_or(0.) as f32,
        dew: now["dew_point_2m"].as_f64().unwrap_or(0.).round() as i32,
        pressure_mmhg: hpa(&now["pressure_msl"]).unwrap_or(0.),
        ..Default::default()
    };
    let mut cur = None;
    let h = &d["hourly"];
    for (i, t) in h["time"].as_array()?.iter().enumerate() {
        let Some(time) = parse(t) else { continue };
        let minutes = (time - city_time).num_minutes();
        if minutes < -30 {
            continue;
        }
        let (Some(c), Some(v)) = (
            h["weather_code"][i].as_u64(),
            h["temperature_2m"][i].as_f64(),
        ) else {
            continue;
        };
        let chance = h["precipitation_probability"][i].as_u64().unwrap_or(0);
        let hm = time.format("%H:%M");
        if cur.is_none() {
            cur = Some(i);
            result.wx.uv = h["uv_index"][i].as_f64().unwrap_or(0.) as f32;
            if let (Some(a), Some(b)) = (
                hpa(&h["pressure_msl"][i]),
                hpa(&h["pressure_msl"][i.saturating_sub(3)]).filter(|_| i >= 3),
            ) {
                // Меньше 3 часов истории (начало суток) — смотрим вперёд.
                result.wx.pressure_trend = trend(a - b);
            } else if let (Some(a), Some(b)) = (hpa(&h["pressure_msl"][i]), hpa(&h["pressure_msl"][i + 3])) {
                result.wx.pressure_trend = trend(b - a);
            }
        }
        result.wx.hourly.push(HourWx {
            time: hm.to_string(),
            temp: v.round() as i32,
            code: c as i32,
            precip: chance as f32,
        });
        result
            .hours
            .push(format!("{hm}  {}  {}", temp(v), describe(c)));
        if code < 51
            && c >= 51
            && chance >= 50
            && (1..=120).contains(&minutes)
            && result.warning.is_none()
        {
            let kind = if matches!(c, 71..=77 | 85 | 86) {
                "снег"
            } else {
                "дождь"
            };
            result.warning = Some((
                time.to_string(),
                format!("Скоро пойдёт {kind} · {hm}, {chance}%"),
            ));
        }
        if result.hours.len() == 24 {
            break;
        }
    }
    result.wx.hint = hint(&result.wx.hourly, code);
    let days = &d["daily"];
    result.wx.precip_day = days["precipitation_sum"][0].as_f64().unwrap_or(0.) as f32;
    result.wx.uv_tomorrow = days["uv_index_max"][1].as_f64().unwrap_or(0.) as f32;
    let sun = |k: &str| {
        days[k][0]
            .as_str()
            .and_then(|v| NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M").ok())
    };
    if let (Some(rise), Some(set)) = (sun("sunrise"), sun("sunset")) {
        result.wx.sunrise = rise.format("%H:%M").to_string();
        result.wx.sunset = set.format("%H:%M").to_string();
        let span = (set - rise).num_seconds() as f32;
        if span > 0. {
            result.wx.sun_progress = (city_time - rise).num_seconds() as f32 / span;
        }
    }
    for (i, date) in days["time"].as_array()?.iter().take(7).enumerate() {
        let date = chrono::NaiveDate::parse_from_str(date.as_str()?, "%Y-%m-%d").ok()?;
        let (lo, hi) = (
            days["temperature_2m_min"][i].as_f64()?,
            days["temperature_2m_max"][i].as_f64()?,
        );
        result.wx.daily.push(DayWx {
            name: ["пн", "вт", "ср", "чт", "пт", "сб", "вс"]
                [date.weekday().num_days_from_monday() as usize]
                .into(),
            min: lo.round() as i32,
            max: hi.round() as i32,
            code: days["weather_code"][i].as_u64()? as i32,
        });
        result.days.push(format!(
            "{}   {} / {}   {}",
            date.format("%d.%m"),
            temp(days["temperature_2m_min"][i].as_f64()?),
            temp(days["temperature_2m_max"][i].as_f64()?),
            describe(days["weather_code"][i].as_u64()?)
        ));
    }
    Some(result)
}
fn lookup(name: &str) -> Option<(String, f64, f64)> {
    let d = get(
        "geocoding-api.open-meteo.com",
        &format!(
            "/v1/search?name={}&count=1&language=ru&format=json",
            encode(name)
        ),
    )?;
    let place = &d["results"][0];
    let mut city = place["name"].as_str()?.to_owned();
    if let Some(country) = place["country"].as_str() {
        city.push_str(", ");
        city.push_str(country)
    }
    Some((
        city,
        place["latitude"].as_f64()?,
        place["longitude"].as_f64()?,
    ))
}
pub(super) fn weather(h: Hub, rx: Rx, _: Tx) {
    let mut location: Option<(String, (String, f64, f64))> = None;
    let mut last_warning = None;
    let mut failures = 0u32;
    while !h.stopped() {
        // Несколько запросов за время загрузки сводим к одному с новыми настройками.
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, Cmd::Stop) {
                return;
            }
        }
        let cfg = h.cfg();
        let name = cfg["weatherCity"].as_str().unwrap_or("").trim();
        let fahrenheit = cfg["fahrenheit"] == true;
        if name.is_empty() {
            failures = 0;
            h.update(|s| {
                s.city.clear();
                s.weather.clear();
                s.hours.clear();
                s.days.clear();
                s.temp.clear();
                s.wx = None;
            });
        } else {
            if location.as_ref().map(|l| l.0.as_str()) != Some(name) {
                h.update(|s| {
                    s.city = name.to_owned();
                    s.weather = "Обновление…".into();
                    s.temp.clear();
                    s.days.clear();
                    s.hours.clear();
                    s.wx = None;
                });
                location = lookup(name).map(|p| (name.to_string(), p));
            }
            if h.stopped() || h.cfg()["weatherCity"] != cfg["weatherCity"] {
                continue;
            }
            let result = location.as_ref().and_then(|(_, (_, lat, lon))| {
                let unit = if fahrenheit {
                    "&temperature_unit=fahrenheit"
                } else {
                    ""
                };
                let path = format!(
                    "/v1/forecast?latitude={lat}&longitude={lon}\
                    &current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m,is_day,\
                    wind_direction_10m,relative_humidity_2m,dew_point_2m,pressure_msl\
                    &hourly=temperature_2m,weather_code,precipitation_probability,pressure_msl,uv_index\
                    &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,\
                    uv_index_max,precipitation_sum\
                    &timezone=auto&forecast_days=7&wind_speed_unit=ms{unit}"
                );
                forecast(&get("api.open-meteo.com", &path)?)
            });
            let now = h.cfg();
            if now["weatherCity"] != cfg["weatherCity"] || now["fahrenheit"] != cfg["fahrenheit"] {
                continue;
            }
            if let (Some((_, (city, _, _))), Some(f)) = (&location, result) {
                failures = 0;
                if let Some((time, warning)) = f.warning {
                    let k = (city.clone(), time);
                    if h.enabled("rainWarning") && last_warning.as_ref() != Some(&k) {
                        h.post(Card {
                            kind: CardKind::Weather,
                            title: warning.to_string(),
                            subtitle: city.to_string(),
                            seconds: 6.,
                            ..Default::default()
                        });
                        last_warning = Some(k);
                    }
                }
                h.update(|s| {
                    s.city = city.clone();
                    s.temp = f.temp;
                    s.weather = f.current;
                    s.hours = f.hours;
                    s.days = f.days;
                    s.wx = Some(f.wx);
                });
            } else {
                failures = failures.saturating_add(1);
                h.update(|s| {
                    s.weather = "Город не найден или нет сети".into();
                    s.temp.clear();
                    s.days.clear();
                    s.hours.clear();
                    s.wx = None;
                });
            }
        }
        let message = if name.is_empty() {
            rx.recv().unwrap_or(Cmd::Stop)
        } else {
            let wait = if failures == 0 {
                Duration::from_secs(1800)
            } else {
                retry_delay(failures)
            };
            rx.recv_timeout(wait).unwrap_or(Cmd::Refresh)
        };
        if matches!(message, Cmd::Stop) {
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lrc() {
        assert_eq!(
            parse_lrc("[00:30.1]\n[00:12.50][00:20]Раз\n[ar:test]\n[0:NaN]bad"),
            vec![(12.5, "Раз".into()), (20., "Раз".into()), (30.1, "".into())]
        );
    }
    #[test]
    fn retry_backoff() {
        assert_eq!(
            [1, 2, 3, 99].map(|n| retry_delay(n).as_secs()),
            [30, 60, 120, 1800]
        );
    }
    #[test]
    fn local_forecast() {
        let data = serde_json::json!({"current":{"time":"2026-03-15T12:15","temperature_2m":1,"apparent_temperature":-2,"wind_speed_10m":1.5,"weather_code":0},
 "hourly":{"time":["2026-03-15T09:00","2026-03-15T13:00"],"temperature_2m":[1,2],"weather_code":[0,61],"precipitation_probability":[0,75]},"daily":{"time":[]}});
        let f = forecast(&data).unwrap();
        assert_eq!(f.hours.len(), 1);
        assert!(f.warning.unwrap().1.contains("13:00"));
        assert!(forecast(&Value::Null).is_none());
    }
    #[test]
    fn detailed_forecast() {
        let data = serde_json::json!({
 "current":{"time":"2026-03-15T12:15","temperature_2m":1.2,"apparent_temperature":-2.4,"wind_speed_10m":3.5,"weather_code":71,"is_day":1,
  "wind_direction_10m":270,"relative_humidity_2m":80,"dew_point_2m":-1.6,"pressure_msl":1013.25},
 "hourly":{"time":["2026-03-15T09:00","2026-03-15T10:00","2026-03-15T11:00","2026-03-15T12:00","2026-03-15T13:00","2026-03-15T14:00"],
  "temperature_2m":[0,0,1,1.4,2,3],"weather_code":[0,0,71,71,3,61],"precipitation_probability":[0,0,60,70,10,80],
  "pressure_msl":[1020,1019,1018,1016,1015,1014],"uv_index":[0,0,0,1.5,1,1]},
 "daily":{"time":["2026-03-15","2026-03-16"],"weather_code":[71,3],"temperature_2m_max":[3.4,5],"temperature_2m_min":[-3.6,0],
  "sunrise":["2026-03-15T06:00","2026-03-16T06:00"],"sunset":["2026-03-15T18:00","2026-03-16T18:00"],
  "uv_index_max":[2.5,4.0],"precipitation_sum":[1.2,0]}});
        let f = forecast(&data).unwrap();
        let w = f.wx;
        assert_eq!((w.code, w.is_day, w.feels, w.dew), (71, true, -2, -2));
        assert_eq!((w.wind, w.wind_dir, w.humidity), (3.5, 270., 80.));
        assert!((w.pressure_mmhg - 760.0).abs() < 0.1);
        assert_eq!(w.pressure_trend, -1);
        assert_eq!((w.uv, w.uv_tomorrow, w.precip_day), (1.5, 4., 1.2));
        assert_eq!((w.sunrise.as_str(), w.sunset.as_str()), ("06:00", "18:00"));
        assert!((w.sun_progress - 0.5208).abs() < 0.01);
        assert_eq!(w.hourly.len(), 3);
        assert_eq!(w.hourly[0], HourWx { time: "12:00".into(), temp: 1, code: 71, precip: 70. });
        assert_eq!(w.daily.len(), 2);
        assert_eq!(w.daily[0], DayWx { name: "вс".into(), min: -4, max: 3, code: 71 });
        assert_eq!(w.hint, "Снег закончится к 13:00");
    }
    #[test]
    fn rain_start_hint() {
        let h = |t: &str, code, precip| HourWx { time: t.into(), temp: 0, code, precip };
        let hours = [h("12:00", 3, 0.), h("13:00", 3, 10.), h("14:00", 61, 80.)];
        assert_eq!(hint(&hours, 3), "Дождь начнётся в 14:00");
        assert_eq!(hint(&hours[..2], 3), "");
    }
}
