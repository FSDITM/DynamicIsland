use super::*;
use di_services::CardKind;

fn actions(card: &Card, alarm: bool) -> Vec<(&str, &str)> {
    let mut list = Vec::new();
    if alarm {
        list.push(("Через 10 мин", "snooze"));
    }
    if card.file.is_some() {
        list.push(("Показать файл", "reveal"));
    }
    for (label, command) in &card.buttons {
        if list.len() >= 2 {
            break;
        }
        list.push((label.as_str(), command.as_str()));
    }
    list
}

fn has_actions(card: &Card, alarm: bool) -> bool {
    alarm || card.file.is_some() || !card.buttons.is_empty()
}

pub fn card_mode(
    card: &Card,
    alarm: bool,
    cfg: &Value,
    measure: impl Fn(&str, f32, bool) -> f32,
) -> Mode {
    let two_lines = !card.subtitle.trim().is_empty();
    let controls = has_actions(card, alarm);
    let title = measure(&card.title, 13.5, true);
    let detail = if two_lines {
        measure(&card.subtitle, 12., false)
    } else {
        0.
    };
    let min = if controls {
        316.
    } else if two_lines {
        260.
    } else {
        188.
    };
    let width = (title.max(detail) + 108.)
        .ceil()
        .clamp(min, cfg.n("expandedWidth").max(355.));
    let height = if two_lines { 66 } else { 50 };
    Mode::Card(width as u16, height + if controls { 38 } else { 0 })
}

// Иконка появляется чуть раньше заголовка, чтобы две надписи не сливались.
fn card_weights(t: f32) -> (f32, f32) {
    (1. - smooth((t - 0.06) / 0.32), smooth((t - 0.20) / 0.42))
}

fn caption(weight: f32) -> f32 {
    smooth((weight - 0.4) / 0.5)
}

impl Paint<'_> {
    pub(super) fn level(&mut self, r: R, volume: f32, level: f32, muted: bool) {
        let volume = volume.clamp(0., 1.);
        let cy = r.1 + r.3 / 2.;
        let label = format!("{:.0}%", volume * 100.);
        let glyph = match volume {
            _ if muted => "\u{E74F}",
            0. => "\u{E74F}",
            v if v < 0.34 => "\u{E993}",
            v if v < 0.67 => "\u{E994}",
            _ => "\u{E995}",
        };
        let width = r.2.min(240.);
        let left = r.0 + (r.2 - width) / 2.;
        let right = left + width;
        let ink = if muted { self.muted } else { self.fg };
        self.glyph(glyph, left + 9., cy, 16., ink);
        let tw = self
            .c
            .measure("100%", 12., true)
            .max(self.c.measure(&label, 12., true));
        if width >= tw + 25. {
            self.text(&label, right, cy + 4., 12., true, RIGHT, ink);
        }
        let length = width - tw - 35.;
        if length >= 18. {
            let start = left + 26.;
            self.fill(R(start, cy - 2.5, length, 5.), 2.5, self.hover);
            if level > 0. {
                let fill = (length * level.clamp(0., 1.)).max(1.);
                self.fill(R(start, cy - 2.5, fill, 5.), 2.5f32.min(fill / 2.), ink);
            }
        }
    }

    pub(super) fn notice(&mut self, card: &Card, alarm: bool, w: f32, h: f32, weight: f32) {
        if let Some(command) = &card.click {
            self.hit(R(0., 0., w, h), command);
        }
        let controls = has_actions(card, alarm);
        let cy = (h - if controls { 38. } else { 0. }) * 0.5;
        let (icon, tone) = match card.kind {
            CardKind::Vpn(true) => ("\u{E72E}", 0xff65dca1),
            CardKind::Vpn(false) => ("\u{E785}", self.muted),
            CardKind::Timer => ("\u{E916}", 0xffffb452),
            CardKind::Reminder => ("\u{E823}", 0xffffb452),
            CardKind::Download => ("\u{E896}", 0xff70dca6),
            CardKind::Capture => ("\u{E722}", 0xffc7afff),
            CardKind::Message => ("\u{E8BD}", 0xff92bdff),
            CardKind::Weather => ("\u{E753}", 0xff8ad1ff),
            CardKind::Info => ("\u{E946}", 0xff92bdff),
        };
        let size = if cy < 30. { 28. } else { 34. };
        let tile = R(15., cy - size / 2., size, size);
        if card.image.is_some() {
            self.art(tile, card.image.as_ref());
        } else {
            let ink = if self.light { 0xff274061 } else { tone };
            self.fill(
                tile,
                size * 0.34,
                alpha(tone, if self.light { 63 } else { 34 }),
            );
            self.glyph(icon, tile.0 + size / 2., cy, 16., ink);
        }
        self.c.alpha *= caption(weight);
        let x = tile.0 + size + 11.;
        let room = w - x - 46.;
        let single = card.subtitle.trim().is_empty();
        let base = cy + if single { 4.5 } else { -5. };
        self.fit(&card.title, x, base, room, 13.5, true, self.fg);
        if !single {
            self.fit(&card.subtitle, x, cy + 14., room, 12., false, self.muted);
        }
        let close = R(w - 38., cy - 13., 26., 26.);
        self.icon(close, "\u{E711}", "dismiss", false, 0);
        if controls {
            let list = actions(card, alarm);
            let bw = if list.len() > 1 {
                (w - 40.) / 2.
            } else {
                w - 32.
            };
            for (i, (label, action)) in list.into_iter().enumerate() {
                let b = R(w - 16. - bw - i as f32 * (bw + 8.), h - 40., bw, 28.);
                let color = if self.over(b) {
                    self.hover
                } else {
                    self.surface
                };
                self.fill(b, 11., color);
                let text = self.rect(b);
                self.c.text(text, label, 12., 1, CENTER, self.fg);
                self.hit(b, action);
            }
        }
    }
}

impl View {
    // Раскрытие, смена двух уже раскрытых видов и переход к узкой полоске
    // имеют разные шкалы. Последний флаг помечает уходящий, уже неактивный слой.
    pub(super) fn layers(
        &mut self,
        mode: Mode,
        phase: f32,
        reveal: f32,
        height: f32,
        rest_height: f32,
        cfg: &Value,
    ) -> [(Mode, f32, bool); 2] {
        let compact = matches!(mode, Mode::Rest | Mode::Notch);
        if compact {
            self.last_compact = Some(mode);
            self.swap = None;
            if reveal == 0. {
                self.last_expanded = None;
                self.retiring = None;
                let notch = cfg.n("notchHeight");
                let t = if (rest_height - notch).abs() < 0.01 {
                    if mode == Mode::Rest {
                        1.
                    } else {
                        0.
                    }
                } else {
                    ((height - notch) / (rest_height - notch)).clamp(0., 1.)
                };
                // Не ужимать часы в нечитаемые буквы внутри полоски.
                let a = smooth((t - 0.48) / 0.46);
                return [
                    (Mode::Notch, 1. - a, mode != Mode::Notch),
                    (Mode::Rest, a, mode != Mode::Rest),
                ];
            }
        } else {
            let previous = self.last_expanded.replace(mode);
            if let Some(old) = previous {
                let was_card = matches!(old, Mode::Card(..));
                let is_card = matches!(mode, Mode::Card(..));
                let exchanged = was_card != is_card
                    || (is_card && self.retiring.is_some() && self.swap.is_none());
                if exchanged && reveal >= 0.999 && cfg.str("motionStyle") != "None" {
                    self.swap = Some((old, phase));
                }
            }
            if let Some((from, start)) = self.swap {
                let speed = cfg.n("animationSpeed").clamp(0.3, 3.).cbrt();
                let duration = if cfg.str("motionStyle") == "Fast" {
                    0.16
                } else {
                    0.235
                };
                let t = (phase - start) * speed / duration;
                if t < 1. {
                    let (old, new) = match (from, mode) {
                        (Mode::Card(..), Mode::Card(..)) => {
                            (smooth((0.75 - t) / 0.58), smooth((t - 0.25) / 0.58))
                        }
                        (Mode::Card(..), _) => {
                            let (player, card) = card_weights((1. - t) * 0.8);
                            (card, player)
                        }
                        _ => card_weights(t * 0.8),
                    };
                    return [(from, old, true), (mode, new, false)];
                }
                self.swap = None;
            }
            self.retiring = None;
        }
        let small = self.last_compact.unwrap_or(Mode::Rest);
        let big = self.last_expanded.unwrap_or(mode);
        let (a, b) = if matches!(big, Mode::Card(..)) {
            card_weights(reveal)
        } else {
            content_weights(reveal)
        };
        [(small, a, !compact), (big, b, compact)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notice_text_waits_for_the_previous_label() {
        for step in 0..=1000 {
            let (old, card) = card_weights(step as f32 / 1000.);
            assert_eq!(old * caption(card), 0.);
            assert!(card + old > 0.2);
        }
    }

    #[test]
    fn cards_of_the_same_size_change_without_a_flash_or_stale_clicks() {
        let mut v = View::default();
        let cfg = crate::config::defaults();
        let mode = Mode::Card(260, 66);
        let frame = |v: &mut View, t| v.layers(mode, t, 1., 66., 38., &cfg);
        v.card = Some(Card::default());
        frame(&mut v, 0.);
        v.take_card();
        v.card = Some(Card::default());
        assert_eq!(frame(&mut v, 1.), [(mode, 1., true), (mode, 0., false)]);
        assert!(v.retiring.is_some());
        assert_eq!(frame(&mut v, 2.)[1], (mode, 1., false));
        assert!(v.swap.is_none() && v.retiring.is_none());
    }

    #[test]
    fn closing_keeps_the_notice_only_until_the_clock_returns() {
        let mut v = View::default();
        let cfg = crate::config::defaults();
        let mode = Mode::Card(188, 50);
        v.card = Some(Card::default());
        v.layers(mode, 0., 1., 50., 38., &cfg);
        v.take_card();
        let layers = v.layers(Mode::Rest, 1., 0.8, 48., 38., &cfg);
        assert_eq!(layers[1], (mode, 1., true));
        assert!(v.retiring.is_some());
        v.layers(Mode::Rest, 2., 0., 38., 38., &cfg);
        assert!(v.retiring.is_none());
    }

    #[test]
    fn size_depends_on_content_and_actions_never_share_a_slot() {
        let cfg = crate::config::defaults();
        let size = |card: &Card, alarm| card_mode(card, alarm, &cfg, |s, _, _| s.len() as f32);
        let mut card = Card {
            title: "VPN отключён".into(),
            ..Default::default()
        };
        assert_eq!(size(&card, false), Mode::Card(188, 50));
        card.subtitle = "X".repeat(900);
        assert_eq!(size(&card, false), Mode::Card(450, 66));
        card.buttons.push(("Открыть".into(), "open".into()));
        assert_eq!(size(&card, true), Mode::Card(450, 104));
        assert_eq!(
            actions(&card, true),
            [("Через 10 мин", "snooze"), ("Открыть", "open")]
        );
    }
}
