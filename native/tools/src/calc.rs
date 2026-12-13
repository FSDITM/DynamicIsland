pub(crate) fn calculate(input: &str) -> Option<f64> {
    if input.len() > 2048 {
        return None;
    }
    let s = input
        .trim()
        .trim_start_matches('=')
        .to_lowercase()
        .replace(',', ".")
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace(' ', "");
    if !s
        .chars()
        .any(|c| c.is_alphabetic() || "+-*/^%(".contains(c))
    {
        return None;
    }
    let mut p = Parser(&s);
    let v = p.parse(0, 0)?.0;
    (v.is_finite() && p.0.is_empty()).then_some(v)
}

pub(crate) fn number(v: f64, precision: usize) -> String {
    let s = format!("{v:.precision$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.replace('.', ",")
    }
}

struct Parser<'a>(&'a str);
impl<'a> Parser<'a> {
    fn eat(&mut self, c: char) -> bool {
        if let Some(rest) = self.0.strip_prefix(c) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn word(&mut self, pred: impl Fn(char) -> bool) -> &'a str {
        let rest = self.0.trim_start_matches(pred);
        let out = &self.0[..self.0.len() - rest.len()];
        self.0 = rest;
        out
    }
    // Отдельный признак процента для каждого операнда. Он не выходит
    // из скобок или функции в следующее слагаемое.
    fn parse(&mut self, min: u8, depth: u8) -> Option<(f64, bool)> {
        if depth >= 60 {
            return None;
        }
        let mut v = if self.eat('-') {
            -self.parse(4, depth + 1)?.0
        } else if self.eat('+') {
            self.parse(4, depth + 1)?.0
        } else if self.eat('(') {
            let v = self.parse(0, depth + 1)?.0;
            if !self.eat(')') {
                return None;
            }
            v
        } else if self.0.starts_with(char::is_alphabetic) {
            let name = self.word(char::is_alphabetic);
            match name {
                "пи" | "pi" => std::f64::consts::PI,
                "e" => std::f64::consts::E,
                _ => {
                    if !self.eat('(') {
                        return None;
                    }
                    let x = self.parse(0, depth + 1)?.0;
                    if !self.eat(')') {
                        return None;
                    }
                    match name {
                        "sqrt" | "корень" => x.sqrt(),
                        "sin" => x.to_radians().sin(),
                        "cos" => x.to_radians().cos(),
                        "tan" | "tg" => x.to_radians().tan(),
                        "ln" => x.ln(),
                        "log" => x.log10(),
                        "abs" => x.abs(),
                        "round" => x.round_ties_even(),
                        "floor" => x.floor(),
                        "ceil" => x.ceil(),
                        _ => return None,
                    }
                }
            }
        } else {
            self.word(|c| c.is_ascii_digit() || c == '.').parse().ok()?
        };
        let mut percent = false;
        while let Some(op) = self.0.chars().next() {
            if op == '%'
                && !self.0[1..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '('))
            {
                if min > 3 {
                    break;
                }
                self.eat('%');
                v /= 100.;
                percent = true;
                continue;
            }
            let (lb, rb) = match op {
                '+' | '-' => (1, 2),
                '*' | '/' | '%' => (2, 3),
                '^' => (3, 3),
                _ => break,
            };
            if lb < min {
                break;
            }
            self.eat(op);
            let (mut rhs, p) = self.parse(rb, depth + 1)?;
            if p && lb == 1 {
                rhs *= v
            }
            percent = false;
            v = match op {
                '+' => v + rhs,
                '-' => v - rhs,
                '*' => v * rhs,
                '/' => v / rhs,
                '%' => v % rhs,
                _ => v.powf(rhs),
            };
        }
        Some((v, percent))
    }
}
