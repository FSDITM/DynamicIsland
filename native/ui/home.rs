use super::*;
use chrono::Timelike;
use std::sync::{Arc, OnceLock};

type Picture = Arc<di_services::Image>;

fn picture(which: usize) -> &'static Picture {
    static IMAGES: [OnceLock<Picture>; 4] = [const { OnceLock::new() }; 4];
    IMAGES[which].get_or_init(|| {
        let png: &[u8] = match which {
            0 => include_bytes!("art/day.png"),
            1 => include_bytes!("art/dusk.png"),
            2 => include_bytes!("art/night.png"),
            _ => include_bytes!("art/sleeve.png"),
        };
        let raster = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .expect("Встроенная иллюстрация")
            .into_rgba8();
        let (width, height) = raster.dimensions();
        let mut bgra = raster.into_raw();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Arc::new(di_services::Image {
            width,
            height,
            bgra,
        })
    })
}

pub(crate) fn scenery() -> &'static Picture {
    picture(landscape(Local::now().hour()))
}

fn landscape(hour: u32) -> usize {
    match hour {
        8..=15 => 0,
        6..=7 | 16..=19 => 1,
        _ => 2,
    }
}

pub(super) fn idle(m: &State) -> bool {
    !m.playing
        && m.title.trim().is_empty()
        && m.artist.trim().is_empty()
        && m.art.is_none()
        && m.duration <= 0.
}

fn weather_button(width: f32, height: f32) -> R {
    let padding = if width < 340. { 6. } else { 10. };
    let block = (width * 0.39).min(260. + 23.);
    R(width - block - padding, 39., block, height - 46.)
}

impl Paint<'_> {
    pub(super) fn art(&mut self, r: R, img: Option<&Picture>) {
        let radius = r.2 * 0.21;
        self.c.artwork(
            self.rect(r),
            radius,
            img.unwrap_or_else(|| picture(3)),
            false,
        );
        self.outline(r, radius, 0x24ffffff);
    }

    /// Карточка сегодняшнего дня появляется только при отсутствии медиасессии.
    pub(super) fn today(
        &mut self,
        w: f32,
        h: f32,
        m: &State,
        clock: &str,
        date: &str,
        cfg: &Value,
    ) {
        let inset = if w < 340. { 16. } else { 23. };
        let area = R(0., 39., w, h - 39.);
        let y = area.1 + area.3 * 0.48;
        let edge = inset;
        let white = 0xffffffff;
        let secondary = 0xffe3e5e9;
        let available = (w * 0.39 - edge).min(260.);
        let time_size = (area.3 * 0.42)
            .min(40.)
            .min(if w < 340. { 24. } else { 33. });
        if !clock.is_empty() {
            let ratio = (available / self.c.measure(clock, time_size, true).max(1.)).min(1.);
            let size = time_size * ratio;
            self.text(
                clock,
                edge,
                y + size * 0.35 - if date.is_empty() { 0. } else { 9. },
                size,
                true,
                LEFT,
                white,
            );
        }
        if !date.is_empty() {
            let base = if clock.is_empty() {
                y + 4.
            } else {
                y + time_size * 0.5 + 5.
            };
            self.fit(
                date,
                edge + 1.,
                base,
                available,
                if w < 340. { 10.5 } else { 12. },
                false,
                secondary,
            );
        }
        let right = w - edge;
        let button = weather_button(w, h);
        if self.over(button) {
            self.fill(button, 17., 0x18ffffff);
        }
        let city = if !m.city.is_empty() {
            m.city.as_str()
        } else {
            cfg.str("weatherCity")
        };
        if !m.temp.is_empty() {
            let size = if w < 340. { 20. } else { 27. };
            let text = self.c.measure(&m.temp, size, true);
            let cy = if city.is_empty() { y } else { y - 8. };
            if text + 30. < available {
                if let Some(wx) = &m.wx {
                    self.wicon(wx.code, wx.is_day, right - text - 19., cy, 24.);
                }
            }
            self.text(&m.temp, right, cy + size * 0.35, size, true, RIGHT, white);
            self.c.text(
                self.rect(R(right - available, y + 9., available, 21.)),
                city,
                12.,
                0,
                RIGHT,
                secondary,
            );
            self.hit(button, "tab6");
        } else {
            // До первого прогноза оставляем полезное действие даже без доступа к сети.
            let (glyph, label, op) = if city.is_empty() {
                ("\u{e753}", "Мой город", "city")
            } else {
                ("\u{e753}", city, "tab6")
            };
            self.glyph(glyph, right - 15., y - 7., 22., white);
            self.c.text(
                self.rect(R(right - available, y + 8., available, 20.)),
                label,
                11.5,
                0,
                RIGHT,
                secondary,
            );
            self.hit(button, op);
        }
    }

    pub(super) fn transport(&mut self, r: R, kind: &str, playing: bool) {
        let level = self.response(kind, self.over(r));
        let (cx, cy) = (r.0 + r.2 * 0.5, r.1 + r.3 * 0.5);
        let side = r.2.min(r.3);
        if kind == "play" {
            let radius = side * (0.465 + level * 0.035);
            self.dot(cx, cy, radius, self.fg);
            let ink = if self.light { 0xffffffff } else { 0xff121318 };
            if playing {
                let b = side * 0.095;
                for x in [-1.04, 1.04] {
                    self.fill(
                        R(cx + x * b - b / 2., cy - side * 0.19, b, side * 0.38),
                        b * 0.34,
                        ink,
                    )
                }
            } else {
                self.play_triangle(cx + side * 0.026, cy, side * 0.424, 1., ink);
            }
        } else {
            if level > 0. {
                self.dot(
                    cx,
                    cy,
                    side * (0.425 + 0.045 * level),
                    blend(alpha(self.hover, 0), self.hover, level),
                );
            }
            let dir = if kind == "prev" { -1. } else { 1. };
            let press = self.feedback.skip_amount(kind);
            let cx = cx + dir * side * 0.095 * press;
            let side = side * (1. - 0.16 * press);
            for offset in [-0.125, 0.125] {
                self.play_triangle(cx + offset * side, cy, side * 0.36, dir, self.fg);
            }
        }
        self.hit(r, kind);
    }

    fn play_triangle(&self, x: f32, y: f32, h: f32, dir: f32, ink: u32) {
        let pts = [
            (-0.4, -0.38),
            (-0.38, -0.455),
            (-0.32, -0.489),
            (-0.26, -0.472),
            (0.394, -0.09),
            (0.449, -0.045),
            (0.456, 0.),
            (0.449, 0.045),
            (0.394, 0.09),
            (-0.26, 0.472),
            (-0.32, 0.489),
            (-0.38, 0.455),
            (-0.4, 0.38),
        ];
        self.c.poly(
            &pts.map(|(dx, dy)| (self.x + x + dx * dir * h, self.y + y + dy * h)),
            ink,
        );
    }

    pub(super) fn player(
        &mut self,
        w: f32,
        h: f32,
        m: &State,
        cfg: &Value,
        scrub: Option<f32>,
        phase: f32,
    ) {
        let compact = w < 360.;
        let inset = if compact { 13. } else { 17. };
        let seek = m.duration > 0.;
        let top = 42.;
        let bottom = h - if seek { 32. } else { 13. };
        let side = (bottom - top).min(if compact { 46. } else { 92. });
        let cy = (top + bottom) / 2.;
        let size = if compact { 30. } else { 38. };
        let split = compact && seek;
        let controls = w - inset - size * if split { 1. } else { 3. };
        let left = inset + side + if compact { 9. } else { 13. };
        let avail = controls - left - 4.;
        self.art(R(inset, cy - side / 2., side, side), m.art.as_ref());
        for (i, key) in ["prev", "play", "next"].iter().enumerate() {
            let button = if split {
                match i {
                    0 => R(inset - 3., h - 33., 28., 28.),
                    2 => R(w - inset - 25., h - 33., 28., 28.),
                    _ => R(controls, cy - size / 2., size, size),
                }
            } else {
                R(controls + i as f32 * size, cy - size / 2., size, size)
            };
            self.transport(button, key, m.playing);
        }
        let line = m.lyric().filter(|_| cfg.on("showLyrics") && m.playing);
        let title = if m.title.trim().is_empty() {
            "Плеер"
        } else {
            m.title.as_str()
        };
        let artist = if m.artist.trim().is_empty() {
            if m.playing {
                "Сейчас играет"
            } else {
                "Пауза"
            }
        } else {
            m.artist.as_str()
        };
        let ty = cy - if line.is_some() { 12. } else { 3. };
        let artist_size = if compact { 11. } else { 12.5 };
        let artist_width = self.c.measure(artist, artist_size, false);
        if cfg.on("showEqualizer") && m.playing && artist_width + 24. <= avail {
            let color = match cfg.color("equalizerColor") {
                0 => self.accent,
                c => c,
            };
            let t = if cfg.on("animateEqualizer") {
                *self.media_motion = true;
                phase
            } else {
                0.5
            };
            self.equalizer(left + artist_width + 8., ty + 12.5, 14., 12., color, t);
        }
        self.fit(
            title,
            left,
            ty,
            avail,
            if compact { 13. } else { 15. },
            true,
            self.fg,
        );
        self.fit(
            artist,
            left,
            ty + 17.,
            avail,
            artist_size,
            false,
            self.muted,
        );
        if let Some(lyric) = line {
            self.marquee(left, ty + 32., avail, 11., lyric)
        }
        if seek {
            *self.media_motion |= m.playing && scrub.is_none() && m.position() < m.duration;
            let pos = scrub
                .map_or_else(|| m.position(), |v| v * m.duration)
                .clamp(0., m.duration);
            let (current, total) = (time(pos), time(m.duration));
            let inset = if split { inset + 29. } else { inset };
            let (x, right) = (
                inset + self.c.measure(&current, 11., false) + 10.,
                w - inset - self.c.measure(&total, 11., false) - 10.,
            );
            let y = h - 18.;
            self.text(&current, inset, y + 4., 11., false, LEFT, self.muted);
            self.text(&total, w - inset, y + 4., 11., false, RIGHT, self.muted);
            if right > x {
                let rect = R(x, y - 11., right - x, 22.);
                let engaged = m.can_seek && (scrub.is_some() || self.over(rect));
                let level = self.response("seek", engaged);
                let width = 4. + 2. * level;
                let progress = (right - x) * (pos / m.duration);
                self.fill(
                    R(x, y - width / 2., right - x, width),
                    width / 2.,
                    self.hover,
                );
                self.fill(
                    R(x, y - width / 2., progress, width),
                    width / 2.,
                    self.accent,
                );
                if level > 0. {
                    self.dot(x + progress, y, 5. * level, self.fg);
                }
                if m.can_seek {
                    self.hit(rect, "seek")
                }
            }
        }
    }

    pub(super) fn equalizer(&self, x: f32, cy: f32, width: f32, height: f32, color: u32, t: f32) {
        let step = width / 9.;
        for (i, (speed, offset)) in [(6.1, 0.), (8.3, 1.9), (4.7, 3.4), (7.2, 5.1), (8.2, 0.7)]
            .iter()
            .enumerate()
        {
            let peak = if i == 0 || i == 4 { 0.69 } else { 1. };
            let h = height * (0.30 + peak * (0.36 + 0.34 * (t * speed + offset).sin()));
            self.fill(
                R(x + 2. * step * i as f32, cy - h / 2., step, h),
                step / 2.,
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_weather_block_opens_the_forecast() {
        for width in [260., 340., 450., 900.] {
            for h in [124., 132., 400.] {
                let b = weather_button(width, h);
                assert!(b.contains(width - 28., (h + 39.) / 2.));
                assert!(!b.contains(26., (h + 39.) / 2.));
                assert!(!b.contains(width / 2., (h + 39.) / 2.));
                assert!(!b.contains(width - 28., 21.));
            }
        }
    }
    #[test]
    fn embedded_images_are_opaque_and_cached() {
        for i in 0..4 {
            let a = picture(i);
            assert!(a.width >= 240 && a.height >= 240);
            assert!(Arc::ptr_eq(a, picture(i)));
            assert!(a.bgra.chunks_exact(4).all(|p| p[3] == 255));
        }
    }
    #[test]
    fn paused_session_stays_on_screen() {
        let mut state = State::default();
        assert!(idle(&state));
        state.title = "Запись".into();
        assert!(!idle(&state));
        state.title.clear();
        state.playing = true;
        assert!(!idle(&state));
    }
}
