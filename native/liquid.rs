//! Чёлка прилегает к краю экрана. Один контур для заливки и региона окна.
use crate::gpu::Rect;

pub fn outline(r: Rect, radius: f32, bottom_edge: bool) -> Vec<(f32, f32)> {
    let mut shape = Vec::with_capacity(52);
    trace(&mut shape, r, radius, bottom_edge);
    shape
}

pub fn trace(shape: &mut Vec<(f32, f32)>, r: Rect, radius: f32, bottom_edge: bool) {
    // The four arcs are identical at every size. Precompute unit vectors once
    // and reuse them for both the island and its twelve shadow contours.
    static ARCS: std::sync::OnceLock<[[(f32, f32); 13]; 4]> = std::sync::OnceLock::new();
    let arcs = ARCS.get_or_init(|| {
        [(270_f32, -90.), (0., 90.), (90., 90.), (0., -90.)].map(|(start, sweep)| {
            std::array::from_fn(|k| (start + sweep * k as f32 / 12.).to_radians().sin_cos())
        })
    });
    // Скругление постепенно приближается к заданному радиусу без резкого излома.
    let limit = radius.min(r.2 * 0.5).max(0.);
    let radius = limit * (0.48 * r.3 / limit.max(0.01)).tanh();
    let shoulder = (r.3 * 0.26).min(11.);
    let (left, top, right, bottom) = (r.0, r.1, r.0 + r.2, r.1 + r.3);
    shape.clear();
    // Вогнутые плечи сверху, выпуклые углы снизу. Между дугами прямая.
    for ((cx, cy, r), arc) in [
        (right + shoulder, top + shoulder, shoulder),
        (right - radius, bottom - radius, radius),
        (left + radius, bottom - radius, radius),
        (left - shoulder, top + shoulder, shoulder),
    ]
    .into_iter()
    .zip(arcs)
    {
        for &(sin, cos) in arc {
            let y = cy + r * sin;
            shape.push((
                cx + r * cos,
                if bottom_edge { bottom - (y - top) } else { y },
            ));
        }
    }
}

#[test]
fn flush_symmetric_notch_has_a_flat_base() {
    for h in [2., 7., 38., 46., 132., 310.] {
        let shape = outline(Rect(30., 0., 185., h), 30., false);
        for ((x, y), (opposite, other_y)) in shape.iter().zip(shape.iter().rev()) {
            assert!((x + opposite - 245.).abs() < 0.001);
            assert!((y - other_y).abs() < 0.001);
            assert!(*y >= -0.001 && *y <= h + 0.001);
        }
        assert_eq!(shape[25].1, h);
        assert_eq!(shape[26].1, h);
        assert!(shape[25].0 - shape[26].0 >= 125.);
    }
}

#[test]
fn bottom_notch_keeps_its_shoulders_flush_across_stage_offsets() {
    for height in [2., 7., 38., 132., 310.] {
        let r = Rect(36., 418. - height, 450., height);
        let top = outline(r, 30., false);
        let bottom = outline(r, 30., true);
        assert_eq!(top.len(), bottom.len());
        assert!((bottom[0].1 - 418.).abs() < 0.001);
        for ((x, y), (mirrored_x, mirrored_y)) in top.into_iter().zip(bottom) {
            assert_eq!(x, mirrored_x);
            assert!((y - r.1 + mirrored_y - 418.).abs() < 0.001);
        }
    }
}
