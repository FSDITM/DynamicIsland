use crate::calc::number;
use std::{
    collections::HashMap,
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::Networking::WinHttp::*,
};

fn degree(s: &str) -> Option<char> {
    match s {
        "c" | "с" | "°c" | "цельсий" => Some('C'),
        "f" | "°f" | "фаренгейт" => Some('F'),
        "k" | "кельвин" => Some('K'),
        _ => None,
    }
}

pub enum Conversion {
    Done(String),
    Currency(f64, String, String),
}
pub fn convert(input: &str) -> Option<Conversion> {
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^(-?[0-9]+(?:[.,][0-9]+)?)\s*([^\s\d]\S*)\s+(?:в|to|in|->|=>|→)\s+(\S+)$",
        )
        .unwrap()
    });
    let s = input.trim().to_lowercase();
    let c = RE.captures(&s)?;
    let n: f64 = c[1].replace(',', ".").parse().ok()?;
    if !n.is_finite() || n.abs() > 1e100 {
        return None;
    }
    let (a, b) = (c[2].trim_matches('.'), c[3].trim_matches('.'));
    if let (Some(a), Some(b)) = (degree(a), degree(b)) {
        let c = match a {
            'F' => (n - 32.) * 5. / 9.,
            'K' => n - 273.15,
            _ => n,
        };
        let v = match b {
            'F' => c * 9. / 5. + 32.,
            'K' => c + 273.15,
            _ => c,
        };
        return Some(Conversion::Done(format!("{} °{b}", number(v, 2))));
    }
    let lookup = |s: &str| UNITS.iter().find(|(_, _, names, _)| names.contains(&s));
    if let (Some(ua), Some(ub)) = (lookup(a), lookup(b)) {
        if ua.0 == ub.0 {
            return Some(Conversion::Done(format!(
                "{} {}",
                number(n * ua.1 / ub.1, 6),
                ub.3
            )));
        }
    }
    let code = |s: &str| {
        CODES
            .iter()
            .find(|(k, _)| *k == s)
            .map(|(_, v)| v.to_string())
            .or_else(|| {
                (s.len() == 3 && s.chars().all(|c| c.is_ascii_alphabetic()))
                    .then(|| s.to_ascii_uppercase())
            })
    };
    Some(Conversion::Currency(n, code(a)?, code(b)?))
}

struct Http(*mut c_void);
impl Http {
    fn new(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() {
            None
        } else {
            Some(Self(raw))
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

type Rates = HashMap<String, f64>;
fn rates() -> Option<Rates> {
    // В сеть уходит один и тот же запрос за полным списком курсов.
    let mut body = Vec::new();
    unsafe {
        let session = Http::new(WinHttpOpen(
            w!("DynamicIsland"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 4000).ok()?;
        let conn = Http::new(WinHttpConnect(
            session.0,
            w!("www.cbr-xml-daily.ru"),
            443,
            0,
        ))?;
        let req = Http::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            w!("/daily_json.js"),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .ok()?;
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(req.0, null_mut()).ok()?;
        let mut code = 0u32;
        let mut len = 4;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut code as *mut u32).cast()),
            &mut len,
            null_mut(),
        )
        .ok()?;
        if code != 200 {
            return None;
        }
        let start = Instant::now();
        loop {
            let mut buf = [0u8; 8192];
            let mut n = 0;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).ok()?;
            if n == 0 {
                break;
            }
            if start.elapsed() > Duration::from_secs(8) || body.len() + n as usize > 256 * 1024 {
                return None;
            }
            body.extend_from_slice(&buf[..n as usize]);
        }
    }
    parse(&body)
}

pub(crate) fn parse(body: &[u8]) -> Option<Rates> {
    let doc: serde_json::Value = serde_json::from_slice(body).ok()?;
    let mut rates = Rates::new();
    for (name, row) in doc["Valute"].as_object()? {
        let rate = row["Value"].as_f64()? / row["Nominal"].as_f64()?;
        if rate.is_finite() && rate > 0. {
            rates.insert(name.clone(), rate);
        }
    }
    rates.insert("RUB".into(), 1.);
    Some(rates)
}

pub fn currency(n: f64, a: String, b: String) -> Option<String> {
    static CACHE: Mutex<Option<(Instant, Option<Rates>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().ok()?;
    // Хранится срок следующего запроса. При неудаче остаются прежние курсы.
    if cache
        .as_ref()
        .is_none_or(|(until, _)| Instant::now() >= *until)
    {
        let fresh = rates();
        let wait = Duration::from_secs(if fresh.is_some() { 21600 } else { 30 });
        let old = cache.take().and_then(|c| c.1);
        *cache = Some((Instant::now() + wait, fresh.or(old)));
    }
    let rates = cache.as_ref()?.1.as_ref()?;
    let value = n * rates.get(&a)? / rates.get(&b)?;
    value
        .is_finite()
        .then(|| format!("{value:.2} {b}").replace('.', ","))
}

const UNITS: &[(&str, f64, &[&str], &str)] = &[
    (
        "длина",
        1f64,
        &["м", "метр", "метров", "метра", "m", "meter", "meters"],
        "м",
    ),
    (
        "длина",
        1000f64,
        &[
            "км",
            "километр",
            "километров",
            "километра",
            "km",
            "kilometer",
            "kilometers",
        ],
        "км",
    ),
    (
        "длина",
        0.01f64,
        &["см", "сантиметр", "сантиметров", "cm"],
        "см",
    ),
    (
        "длина",
        0.001f64,
        &["мм", "миллиметр", "миллиметров", "mm"],
        "мм",
    ),
    (
        "длина",
        1609.344f64,
        &["миля", "мили", "миль", "mi", "mile", "miles"],
        "миль",
    ),
    (
        "длина",
        0.3048f64,
        &["фут", "футов", "фута", "ft", "feet", "foot"],
        "фут",
    ),
    (
        "длина",
        0.0254f64,
        &["дюйм", "дюймов", "дюйма", "in", "inch", "inches"],
        "дюйм",
    ),
    (
        "длина",
        0.9144f64,
        &["ярд", "ярдов", "yd", "yard", "yards"],
        "ярд",
    ),
    (
        "масса",
        1f64,
        &["кг", "килограмм", "килограммов", "kg"],
        "кг",
    ),
    (
        "масса",
        0.001f64,
        &["г", "грамм", "граммов", "гр", "g"],
        "г",
    ),
    ("масса", 1000f64, &["т", "тонна", "тонн", "тонны"], "т"),
    (
        "масса",
        0.45359237f64,
        &["фунт", "фунтов", "lb", "lbs", "pound", "pounds"],
        "фунт",
    ),
    (
        "масса",
        0.0283495f64,
        &["унция", "унций", "oz", "ounce", "ounces"],
        "унций",
    ),
    (
        "объём",
        1f64,
        &["л", "литр", "литров", "литра", "l", "liter", "liters"],
        "л",
    ),
    (
        "объём",
        0.001f64,
        &["мл", "миллилитр", "миллилитров", "ml"],
        "мл",
    ),
    (
        "объём",
        3.785411784f64,
        &["галлон", "галлонов", "gal", "gallon", "gallons"],
        "галлон",
    ),
    (
        "данные",
        1f64,
        &["б", "байт", "байтов", "byte", "bytes"],
        "Б",
    ),
    ("данные", 1024f64, &["кб", "kb", "kib"], "КБ"),
    ("данные", 1048576f64, &["мб", "mb", "mib"], "МБ"),
    ("данные", 1073741824f64, &["гб", "gb", "gib"], "ГБ"),
    ("данные", 1099511627776f64, &["тб", "tb", "tib"], "ТБ"),
    (
        "время",
        1f64,
        &[
            "сек",
            "секунд",
            "секунды",
            "с",
            "s",
            "sec",
            "second",
            "seconds",
        ],
        "сек",
    ),
    (
        "время",
        60f64,
        &["мин", "минут", "минуты", "min", "minute", "minutes"],
        "мин",
    ),
    (
        "время",
        3600f64,
        &["час", "часов", "часа", "ч", "h", "hour", "hours"],
        "ч",
    ),
    (
        "время",
        86400f64,
        &["день", "дней", "дня", "d", "day", "days"],
        "дн.",
    ),
    (
        "время",
        604800f64,
        &["неделя", "недель", "недели", "week", "weeks"],
        "нед.",
    ),
    ("скорость", 1f64, &["мс", "м/с", "m/s"], "м/с"),
    (
        "скорость",
        0.277777778f64,
        &["км/ч", "kmh", "km/h", "кмч"],
        "км/ч",
    ),
    ("скорость", 0.44704f64, &["миль/ч", "mph"], "миль/ч"),
    ("площадь", 1f64, &["м2", "м²", "m2"], "м²"),
    (
        "площадь",
        10000f64,
        &["га", "гектар", "гектаров", "ha"],
        "га",
    ),
    ("площадь", 1000000f64, &["км2", "км²", "km2"], "км²"),
];
const CODES: &[(&str, &str)] = &[
    ("руб", "RUB"),
    ("рублей", "RUB"),
    ("рубля", "RUB"),
    ("рубль", "RUB"),
    ("₽", "RUB"),
    ("rub", "RUB"),
    ("usd", "USD"),
    ("доллар", "USD"),
    ("долларов", "USD"),
    ("доллара", "USD"),
    ("$", "USD"),
    ("eur", "EUR"),
    ("евро", "EUR"),
    ("€", "EUR"),
    ("cny", "CNY"),
    ("юань", "CNY"),
    ("юаней", "CNY"),
    ("юаня", "CNY"),
    ("gbp", "GBP"),
    ("фунт", "GBP"),
    ("фунтов", "GBP"),
    ("kzt", "KZT"),
    ("тенге", "KZT"),
    ("byn", "BYN"),
    ("uah", "UAH"),
    ("гривна", "UAH"),
    ("гривен", "UAH"),
    ("jpy", "JPY"),
    ("иена", "JPY"),
    ("иен", "JPY"),
    ("try", "TRY"),
    ("лира", "TRY"),
    ("лир", "TRY"),
    ("chf", "CHF"),
    ("франк", "CHF"),
    ("франков", "CHF"),
    ("pln", "PLN"),
    ("злотый", "PLN"),
    ("aed", "AED"),
    ("дирхам", "AED"),
    ("inr", "INR"),
    ("рупия", "INR"),
    ("amd", "AMD"),
    ("драм", "AMD"),
];
