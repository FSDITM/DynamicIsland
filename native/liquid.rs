//! Жидкий нижний край острова: тянется к курсору, шипами идёт под музыку,
//! провисает, когда за компьютером никого нет, и всплёскивает от событий.
use crate::gpu::Rect;
use std::f32::consts::PI;

const N: usize = 40;
const IDLE_SAG_SECONDS: f32 = 180.;

pub struct Liquid {
    pos: [f32; N],
    vel: [f32; N],
    /// Края ещё колеблются: нужны кадры в такт экрану.
    pub moving: bool,
}
impl Default for Liquid {
    fn default() -> Self {
        Self {
            pos: [0.; N],
            vel: [0.; N],
            moving: false,
        }
    }
}
impl Liquid {
    /// Всплеск от события: волна по всему краю.
    pub fn near(r:Rect,cursor:(f32,f32))->bool {
        cursor.1 > r.1 && cursor.1 < r.1+r.3+90. && cursor.0 > r.0-60. && cursor.0 < r.0+r.2+60.
    }
    pub fn kick(&mut self) {
        for i in 1..N - 1 {
            self.vel[i] += 20. * (PI * i as f32 / (N - 1) as f32).sin()
        }
        self.moving = true
    }
    /// `cursor` в координатах сцены, `idle` — секунд без ввода, `t` — время в секундах.
    pub fn step(&mut self, dt: f32, r: Rect, cursor: (f32, f32), music: bool, idle: f32, t: f32) {
        let dt = dt.clamp(0.001, 0.033);
        let below = cursor.1 - (r.1 + r.3);
        let near = Self::near(r,cursor);
        let sag = ((idle - IDLE_SAG_SECONDS) / 60.).clamp(0., 1.);
        let mut energy = 0.;
        for i in 0..N {
            let u = i as f32 / (N - 1) as f32;
            let x = r.0 + r.2 * u;
            let mut goal = 0.;
            if near {
                let pull = 1. - below.max(0.) / 90.;
                let d = (x - cursor.0) / 46.;
                goal += 3.5 * pull * (-d * d).exp()
            }
            if music {
                let wave = (u*PI*2. - t*2.8).sin();
                goal += 1.1 + wave*0.85;
            }
            goal += 1.5 * sag * (PI * u).sin();
            if i == 0 || i == N - 1 {
                goal = 0.
            }
            let left = if i > 0 { self.pos[i - 1] } else { self.pos[i] };
            let right = if i + 1 < N { self.pos[i + 1] } else { self.pos[i] };
            let accel = 220. * (goal - self.pos[i]) + 90. * (left + right - 2. * self.pos[i])
                - 14. * self.vel[i];
            self.vel[i] += accel * dt;
            self.pos[i] = (self.pos[i] + self.vel[i] * dt).clamp(-3., 16.);
            energy += self.vel[i].abs() + accel.abs() * 0.01
        }
        self.moving = music || energy > 0.25
    }
    fn offset(&self, u: f32) -> f32 {
        let f = u.clamp(0., 1.) * (N - 1) as f32;
        let i = (f as usize).min(N - 2);
        self.pos[i] + (self.pos[i + 1] - self.pos[i]) * (f - i as f32)
    }
    /// Контур по часовой стрелке и нижняя кромка отдельно (для цветной линии).
    pub fn outline(&self, r: Rect, rad: f32) -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
        let rad = rad.min(r.3 / 2.).min(r.2 / 2.).max(1.);
        let (x0, y0, x1, y1) = (r.0, r.1, r.0 + r.2, r.1 + r.3);
        let ear = (r.3 / 2.).min(14.);
        let mut shape = vec![];
        let arc = |shape: &mut Vec<(f32, f32)>, cx: f32, cy: f32, radius: f32, from: f32, to: f32| {
            for k in 0..=8 {
                let a = (from + (to - from) * k as f32 / 8.).to_radians();
                shape.push((cx + radius * a.cos(), cy + radius * a.sin()))
            }
        };
        // Челка растёт из верхнего края экрана: наверху вогнутые «ушки».
        shape.push((x0 - ear, y0));
        shape.push((x1 + ear, y0));
        arc(&mut shape, x1 + ear, y0 + ear, ear, 270., 180.);
        arc(&mut shape, x1 - rad, y1 - rad, rad, 0., 90.);
        let mut edge = vec![];
        let steps = 80;
        for k in 0..=steps {
            let x = (x1 - rad) + (x0 + rad - (x1 - rad)) * k as f32 / steps as f32;
            let u = (x - x0) / r.2;
            // Нулевой наклон и смещение на стыках со скруглениями.
            let weight = (PI * k as f32 / steps as f32).sin().powi(2);
            edge.push((x, y1 + self.offset(u).clamp(-1.,5.) * weight))
        }
        shape.extend(edge.iter().copied());
        arc(&mut shape, x0 + rad, y1 - rad, rad, 90., 180.);
        arc(&mut shape, x0 - ear, y0 + ear, ear, 360., 270.);
        (shape, edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stationary_pointer_stops_requesting_frames() {
        let r = Rect(100.,8.,250.,38.);
        let mut l=Liquid::default();
        for i in 0..600 {
            l.step(1./60.,r,(200.,60.),false,400.,i as f32/60.);
        }
        assert!(!l.moving);
        l.step(1./60.,r,(320.,60.),false,400.,10.);
        assert!(l.moving);
    }
    #[test]
    fn stays_bounded_and_settles() {
        let r = Rect(100., 8., 250., 38.);
        let mut l = Liquid::default();
        for step in 0..600 {
            l.step(1. / 60., r, (200., 80.), true, 400., step as f32 / 60.);
            let (shape, edge) = l.outline(r, 30.);
            assert_eq!(edge.first().unwrap().1,r.1+r.3);
            assert_eq!(edge.last().unwrap().1,r.1+r.3);
            assert!(shape.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
            assert!(edge.iter().all(|p| p.1 >= r.1 + r.3 - 3.5 && p.1 <= r.1 + r.3 + 5.01));
        }
        l.kick();
        for step in 0..1200 {
            l.step(1. / 60., r, (-1e4, -1e4), false, 0., step as f32 / 60.);
        }
        assert!(!l.moving);
        let (_, edge) = l.outline(r, 30.);
        assert!(edge.iter().all(|p| (p.1 - (r.1 + r.3)).abs() < 0.2));
    }
}
