use crate::{calc, command, qr_png, time, transform, units};

/// Детерминированные проверки для --featuretest. Не читают буфер, файлы
/// пользователя, экран, реестр, системную тему и не делают сетевых запросов.
pub fn featuretest() -> Result<String, String> {
    let mut results = vec![];
    let mut failed = 0;
    let mut check = |title: &str, ok: bool| {
        if !ok {
            failed += 1
        }
        results.push(format!("{} · {title}", if ok { "OK" } else { "Ошибка" }));
    };
    for (s, v) in [
        ("2+2", 4.),
        ("10/4", 2.5),
        ("(3+4)*2", 14.),
        ("2^10", 1024.),
        ("sqrt(16)", 4.),
        ("1,5*2", 3.),
        ("200+15%", 230.),
        ("200-10%", 180.),
        ("15%", 0.15),
        ("50*20%", 10.),
        ("10%3", 1.),
        ("200+50*20%", 210.),
        ("2^3^2", 512.),
        ("sin(90)", 1.),
        ("корень(25)", 5.),
    ] {
        check(
            s,
            calc::calculate(s).is_some_and(|x| (x - v).abs() < 0.00001),
        )
    }
    for s in ["hello", "42", "firefox", "1/0", "sqrt(-1)", "22+"] {
        check(s, calc::calculate(s).is_none())
    }
    check(
        "Ограничение глубины вычислений",
        calc::calculate(&format!("{}1", "-".repeat(1500))).is_none(),
    );
    for (s, seconds) in [
        ("10", 600),
        ("25m", 1500),
        ("1:30", 90),
        ("90 сек", 90),
        ("1ч 30м", 5400),
        ("2 часа", 7200),
        ("1.5 hours", 5400),
        ("1м30с", 90),
    ] {
        check(s, time::duration(s) == Some(seconds))
    }
    for s in ["abc", "10м abc", "1:90", "0", "999999999999999999999999 ч"] {
        check(s, time::duration(s).is_none())
    }
    let now = "2026-11-07T12:00:00"
        .parse()
        .map_err(|_| "Неверная дата теста")?;
    for (s, text, at, repeat) in [
        (
            "напомни позвонить маме завтра в 9",
            "Позвонить маме",
            "08 09:00",
            0,
        ),
        ("таблетки каждый день в 23:00", "Таблетки", "07 23:00", 1),
        (
            "через 20 минут выключить плиту",
            "Выключить плиту",
            "07 12:20",
            0,
        ),
        (
            "remind me to call mum tomorrow at 7pm",
            "Call mum",
            "08 19:00",
            0,
        ),
        ("в понедельник в 10 встреча", "Встреча", "09 10:00", 0),
        ("каждый понедельник в 9 планерка", "Планерка", "09 09:00", 2),
        ("через час чай", "Чай", "07 13:00", 0),
        ("в 11 позвонить", "Позвонить", "08 11:00", 0),
        ("напомни через полчаса", "Напоминание", "07 12:30", 0),
        (
            "напомни сегодня в 9 полить цветы",
            "Полить цветы",
            "08 09:00",
            0,
        ),
        (
            "напомни в субботу в 9 выпить чай",
            "Выпить чай",
            "14 09:00",
            0,
        ),
        ("по будням в 9 созвон", "Созвон", "09 09:00", 2),
        ("remind me at 12am", "Напоминание", "08 00:00", 0),
    ] {
        let r = time::parse(s, now);
        check(
            s,
            r.as_ref().is_some_and(|r| {
                r.text == text && r.at.format("%d %H:%M").to_string() == at && r.repeat == repeat
            }),
        );
    }
    for s in [
        "просто текст",
        "напомни через 999999999999999 дней",
        "завтра в 25:00",
    ] {
        check(s, time::parse(s, now).is_none())
    }
    for (op, t, want) in [
        (0, "ghbdtn", "привет"),
        (0, "руддщ", "hello"),
        (1, "тест", "ТЕСТ"),
        (2, "ДОМ", "дом"),
        (3, "hello world", "Hello World"),
        (4, "привет. как дела? ХОРОШО", "Привет. Как дела? Хорошо"),
        (5, "Год", "гОД"),
        (6, "привет, щука", "privet, shchuka"),
        (6, "privet", "привет"),
        (7, "a\r\nb\n c", "a b c"),
        (8, "{\"a\":1}", "{\n  \"a\": 1\n}"),
        (9, "{ \"a\" : 1 }", "{\"a\":1}"),
        (9, "{\"a\": 1, \"a\":2}", "{\"a\":1,\"a\":2}"),
        (10, "Привет", "0J/RgNC40LLQtdGC"),
        (11, "0J/RgNC40LLQtdGC", "Привет"),
        (12, "а б", "%D0%B0%20%D0%B1"),
        (13, "%D0%B0%20%D0%B1", "а б"),
        (14, " a  b \n c ", "a b\nc"),
    ] {
        check(t, transform(op, t).as_deref() == Ok(want))
    }
    check("JSON с ошибкой", transform(8, "не json").is_err());
    check(
        "QR в PNG",
        qr_png("https://github.com/FSDITM/DynamicIsland")
            .is_ok_and(|v| v.starts_with(b"\x89PNG\r\n\x1a\n")),
    );
    for (s, want) in [
        ("10 км в мили", "6,213712 миль"),
        ("20 c в f", "68 °F"),
        ("1 гб в мб", "1024 МБ"),
        ("90 мин в ч", "1,5 ч"),
    ] {
        check(
            s,
            matches!(units::convert(s),Some(units::Conversion::Done(v)) if v==want),
        )
    }
    check(
        "Строка валюты без запроса к сети",
        matches!(units::convert("100 usd в руб"),Some(units::Conversion::Currency(n,a,b))if n==100.&&a=="USD"&&b=="RUB"),
    );
    let idx = command::Index::default();
    let query = |s| command::query(s, "https://yandex.ru/search/?text={0}", &[], &idx);
    check(
        "PowerShell и cmd требуют подтверждения",
        query("> echo 42")
            .iter()
            .filter(|r| r.confirm(false))
            .count()
            == 2,
    );
    check(
        "PowerShell только с префиксом",
        query("echo 42")
            .iter()
            .all(|r| !matches!(r.action, command::Action::Shell(..))),
    );
    check(
        "Содержимое буфера не попадает в поисковик",
        query("буфер нет совпадений").is_empty(),
    );
    check(
        "Сохранение повторяющегося напоминания",
        matches!(
            query("планёрка каждый день в 9").first().map(|r| &r.action),
            Some(command::Action::Reminder(_))
        ),
    );
    check(
        "Не открывать произвольный протокол",
        command::query("текст", "file:///tmp/{0}", &[], &idx)
            .iter()
            .all(|r| !matches!(r.action, command::Action::Url(_))),
    );
    let count = results.len();
    results.push(format!(
        "Инструменты · успешно {} из {count}",
        count - failed
    ));
    let report = results.join("\n");
    if failed > 0 {
        Err(report)
    } else {
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_suite() {
        if let Err(e) = featuretest() {
            panic!("{e}")
        }
    }
    #[test]
    fn currency_data() {
        let data=br#"{"Valute":{"USD":{"Nominal":1,"Value":93.5},"JPY":{"Nominal":100,"Value":60},"EUR":{"Nominal":0,"Value":52}}}"#;
        let result = units::parse(data).unwrap();
        assert_eq!(result.get("RUB"), Some(&1.0));
        assert_eq!(result.get("JPY"), Some(&0.6));
        assert!(!result.contains_key("EUR"));
        assert!(units::parse(b"[]").is_none());
    }
    #[test]
    fn protected_clipboard_lookup() {
        let rows = command::query(
            "кб второй",
            "https://yandex.ru/search/?text={0}",
            &[(7, "Первый".into()), (9, "Второй".into())],
            &command::Index::default(),
        );
        assert_eq!(rows.len(), 1);
        assert!(matches!(rows[0].action, command::Action::Paste(9)));
    }
    #[test]
    fn day_words_beat_weekday() {
        let now = "2026-11-07T12:00:00"
            .parse::<chrono::NaiveDateTime>()
            .unwrap();
        for (s, day) in [
            ("завтра в 9 отчёт за пятницу", "08"),
            ("через 2 дня отчёт в среду", "09"),
            ("в понедельник в 9 встреча", "09"),
        ] {
            let r = time::parse(s, now).unwrap();
            assert_eq!(r.at.format("%d").to_string(), day, "{s}");
        }
        assert_eq!(time::parse("по средам в 9 завтра", now).unwrap().repeat, 2);
    }
    #[test]
    fn rows_keep_search_and_plain_words() {
        let idx = command::Index::default();
        let url = "https://yandex.ru/search/?text={0}";
        for q in ["every breath you take", "github every.to"] {
            let rows = command::query(q, url, &[], &idx);
            assert!(rows.last().unwrap().title.starts_with("Искать в интернете"));
        }
    }
    #[test]
    fn paragraph_bounds() {
        let t: Vec<u16> = "один\nдва три\nx".encode_utf16().collect();
        assert_eq!(crate::rich::paragraph(&t, 9), (5, 12));
        assert_eq!(crate::rich::paragraph(&t, 0), (0, 4));
        assert_eq!(crate::rich::paragraph(&t, 14), (13, 14));
    }
    #[test]
    fn dates() {
        for iso in [
            "2026-11-07T12:00:00",
            "2026-11-07T12:00:00.1234567+03:00",
            "2026-11-07T12:00:00Z",
        ] {
            let v =
                serde_json::json!({"Id":"1","Text":"Напомнить","At":iso,"Repeat":2,"DaysMask":31});
            let entry: time::Entry = serde_json::from_value(v).unwrap();
            let copy: time::Entry =
                serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
            assert_eq!(copy.at, entry.at);
        }
    }
    #[test]
    fn repeats_after_exact_due_time() {
        let now = "2026-11-07T12:00:00"
            .parse::<chrono::NaiveDateTime>()
            .unwrap();
        let next = time::next(now, 32, now.time()).unwrap();
        assert_eq!((next - now).num_days(), 7);
    }
    #[test]
    fn rich_note_is_preserved() {
        let v = serde_json::json!({"Id":"1","Plain":"Привет","Xaml":"<Run>Привет</Run>","Folder":"Идеи","Updated":"2026-11-07","Extra":3});
        let entry: crate::Document = serde_json::from_value(v.clone()).unwrap();
        let next = serde_json::to_value(entry).unwrap();
        for k in ["Id", "Xaml", "Plain", "Folder", "Updated", "Extra"] {
            assert_eq!(next[k], v[k]);
        }
    }
    #[test]
    fn failed_load_blocks_overwrite() {
        let mut store = crate::Store::<String> {
            path: std::path::PathBuf::new(),
            items: vec![],
            error: Some("Ошибка чтения".into()),
        };
        assert!(store
            .change(|_| panic!("Не должны изменять данные"))
            .is_err());
    }
    #[test]
    fn validates_escapes() {
        let src = r#"{ "строка": " [0, 1] \" { } ", "другое":[[],{},{}] }"#;
        let formatted = transform(8, src).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&formatted).unwrap(),
            serde_json::from_str::<serde_json::Value>(src).unwrap()
        );
    }
}
