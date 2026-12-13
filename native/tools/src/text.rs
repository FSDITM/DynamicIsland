use base64::{engine::general_purpose::STANDARD, Engine};
use qrcode::{Color, QrCode};

const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,./\x60QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>?~@#$^&";
const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбю.ёЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ,Ё\"№;:?";

fn language(t: &str) -> std::cmp::Ordering {
    let ru = t
        .chars()
        .filter(|c| matches!(c,'а'..='я'|'А'..='Я'|'ё'|'Ё'))
        .count();
    ru.cmp(&t.chars().filter(char::is_ascii_alphabetic).count())
}

fn layout(t: &str) -> String {
    let (src, dst) = if language(t).is_gt() {
        (RU, EN)
    } else {
        (EN, RU)
    };
    let pairs = src
        .chars()
        .zip(dst.chars())
        .collect::<std::collections::HashMap<_, _>>();
    t.chars().map(|c| *pairs.get(&c).unwrap_or(&c)).collect()
}

fn capitalize(t: &str, sentences: bool) -> String {
    let mut start = true;
    let mut out = String::new();
    for c in t.to_lowercase().chars() {
        if start && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            start = false;
        } else {
            out.push(c);
            if (!sentences && !c.is_alphanumeric()) || matches!(c, '.' | '!' | '?' | '\n') {
                start = true
            }
        }
    }
    out
}

fn translit(t: &str) -> String {
    const ALPHA: &str = "абвгдеёжзийклмнопрстуфхцчшщъыьэюя";
    const LAT: [&str; 33] = [
        "a", "b", "v", "g", "d", "e", "yo", "zh", "z", "i", "y", "k", "l", "m", "n", "o", "p", "r",
        "s", "t", "u", "f", "kh", "ts", "ch", "sh", "shch", "", "y", "", "e", "yu", "ya",
    ];
    let mut out = String::new();
    if !language(t).is_lt() {
        for c in t.chars() {
            if let Some(i) = ALPHA
                .chars()
                .position(|k| c.to_lowercase().next() == Some(k))
            {
                if c.is_uppercase() {
                    out.push_str(&capitalize(LAT[i], false));
                } else {
                    out.push_str(LAT[i]);
                }
            } else {
                out.push(c)
            }
        }
    } else {
        let mut pairs = ALPHA
            .chars()
            .zip(LAT)
            .filter(|(_, l)| !l.is_empty())
            .collect::<Vec<_>>();
        pairs.sort_by_key(|(_, l)| std::cmp::Reverse(l.len()));
        let mut rem = t;
        while let Some(c) = rem.chars().next() {
            if let Some((r, l)) = pairs.iter().find(|(_, l)| {
                rem.get(..l.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(l))
            }) {
                if c.is_uppercase() {
                    out.extend(r.to_uppercase())
                } else {
                    out.push(*r)
                }
                rem = &rem[l.len()..]
            } else {
                out.push(c);
                rem = &rem[c.len_utf8()..]
            }
        }
    }
    out
}

pub fn transform(index: usize, text: &str) -> Result<String, String> {
    if text.len() > 4 * 1024 * 1024 {
        return Err("Текст больше 4 МБ".into());
    }
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(match index {
        0 => layout(text),
        1 => text.to_uppercase(),
        2 => text.to_lowercase(),
        3 => capitalize(text, false),
        4 => capitalize(text, true),
        5 => {
            let mut out = String::new();
            for c in text.chars() {
                if c.is_uppercase() {
                    out.extend(c.to_lowercase())
                } else {
                    out.extend(c.to_uppercase())
                }
            }
            out
        }
        6 => translit(text),
        7 => line(text),
        8 | 9 => {
            // Проверка синтаксиса отдельно от форматирования. Повторяющиеся ключи,
            // исходная запись чисел и порядок полей должны сохраниться.
            serde_json::from_str::<serde::de::IgnoredAny>(text)
                .map_err(|e| format!("Ошибка JSON: {e}"))?;
            let pretty = index == 8;
            let mut out = String::new();
            let mut depth = 0;
            let mut quoted = false;
            let mut escaped = false;
            let mut prev = ' ';
            let mut chars = text.chars().peekable();
            let indent = |out: &mut String, n: usize| {
                out.push('\n');
                for _ in 0..n {
                    out.push_str("  ")
                }
            };
            while let Some(c) = chars.next() {
                if out.len() > 16 * 1024 * 1024 {
                    return Err("Отформатированный JSON больше 16 МБ".into());
                }
                if quoted {
                    out.push(c);
                    if escaped {
                        escaped = false
                    } else if c == '\\' {
                        escaped = true
                    } else if c == '"' {
                        quoted = false
                    }
                    continue;
                }
                if c.is_whitespace() {
                    continue;
                }
                if pretty && matches!(c, ']' | '}') {
                    depth -= 1;
                    if !matches!(prev, '[' | '{') {
                        indent(&mut out, depth)
                    }
                }
                out.push(c);
                if c == '"' {
                    quoted = true
                }
                if pretty {
                    match c {
                        '[' | '{' => {
                            depth += 1;
                            if depth > 256 {
                                return Err("Слишком глубокая вложенность JSON".into());
                            }
                            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                                chars.next();
                            }
                            if !matches!(chars.peek(), Some(']' | '}')) {
                                indent(&mut out, depth)
                            }
                        }
                        ',' => indent(&mut out, depth),
                        ':' => out.push(' '),
                        _ => {}
                    }
                }
                prev = c;
            }
            out
        }
        10 => STANDARD.encode(text),
        11 => String::from_utf8(
            STANDARD
                .decode(text.split_whitespace().collect::<String>())
                .map_err(|_| "Неверный Base64")?,
        )
        .map_err(|_| "В Base64 нет текста UTF-8")?,
        12 => urlencoding::encode(text).into_owned(),
        13 => urlencoding::decode(text)
            .map_err(|_| "Неверная кодировка URL")?
            .into_owned(),
        14 => text.split('\n').map(line).collect::<Vec<_>>().join("\n"),
        _ => return Err("Нет такой операции".into()),
    })
}

pub fn qr_png(text: &str) -> Result<Vec<u8>, String> {
    if text.len() > 2953 {
        return Err("Текст слишком длинный для QR".into());
    }
    let qr = QrCode::new(text).map_err(|e| e.to_string())?;
    const SCALE: usize = 6;
    let size = (qr.width() + 8) * SCALE;
    let mut pixels = vec![255u8; size * size];
    for y in 0..qr.width() {
        for x in 0..qr.width() {
            if qr[(x, y)] == Color::Dark {
                for line in 0..SCALE {
                    let start = ((y + 4) * SCALE + line) * size + (x + 4) * SCALE;
                    pixels[start..start + SCALE].fill(0);
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, size as u32, size as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&pixels))
        .map_err(|e| e.to_string())?;
    Ok(out)
}
