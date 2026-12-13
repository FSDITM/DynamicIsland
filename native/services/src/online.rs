use super::*;
use chrono::NaiveDateTime;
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
            if !s.playing || !s.lines.is_empty() {
                continue;
            }
            (s.artist.clone(), s.title.clone(), s.duration as u32)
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
        }
    }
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
    let days = &d["daily"];
    for (i, date) in days["time"].as_array()?.iter().take(7).enumerate() {
        let date = chrono::NaiveDate::parse_from_str(date.as_str()?, "%Y-%m-%d").ok()?;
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
            h.update(|s| {
                s.city.clear();
                s.weather.clear();
                s.hours.clear();
                s.days.clear();
                s.temp.clear();
            });
        } else {
            if location.as_ref().map(|l| l.0.as_str()) != Some(name) {
                h.update(|s| {
                    s.city = name.to_owned();
                    s.weather = "Обновление…".into();
                    s.temp.clear();
                    s.days.clear();
                    s.hours.clear();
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
                    &current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m,is_day\
                    &hourly=temperature_2m,weather_code,precipitation_probability\
                    &daily=weather_code,temperature_2m_max,temperature_2m_min\
                    &timezone=auto&forecast_days=7&wind_speed_unit=ms{unit}"
                );
                forecast(&get("api.open-meteo.com", &path)?)
            });
            let now = h.cfg();
            if now["weatherCity"] != cfg["weatherCity"] || now["fahrenheit"] != cfg["fahrenheit"] {
                continue;
            }
            if let (Some((_, (city, _, _))), Some(f)) = (&location, result) {
                if let Some((time, warning)) = f.warning {
                    let k = (city.clone(), time);
                    if h.enabled("rainWarning") && last_warning.as_ref() != Some(&k) {
                        h.card(&warning, city, 6.);
                        last_warning = Some(k);
                    }
                }
                h.update(|s| {
                    s.city = city.clone();
                    s.temp = f.temp;
                    s.weather = f.current;
                    s.hours = f.hours;
                    s.days = f.days
                });
            } else {
                h.update(|s| {
                    s.weather = "Город не найден или нет сети".into();
                    s.temp.clear();
                    s.days.clear();
                    s.hours.clear()
                });
            }
        }
        let message = if name.is_empty() {
            rx.recv().unwrap_or(Cmd::Stop)
        } else {
            rx.recv_timeout(Duration::from_secs(1800))
                .unwrap_or(Cmd::Refresh)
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
    fn local_forecast() {
        let data = serde_json::json!({"current":{"time":"2026-03-15T12:15","temperature_2m":1,"apparent_temperature":-2,"wind_speed_10m":1.5,"weather_code":0},
 "hourly":{"time":["2026-03-15T09:00","2026-03-15T13:00"],"temperature_2m":[1,2],"weather_code":[0,61],"precipitation_probability":[0,75]},"daily":{"time":[]}});
        let f = forecast(&data).unwrap();
        assert_eq!(f.hours.len(), 1);
        assert!(f.warning.unwrap().1.contains("13:00"));
        assert!(forecast(&Value::Null).is_none());
    }
}
