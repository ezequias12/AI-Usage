//! The tray gauge. Like the system icons beside it, it is a plain glyph that
//! follows the taskbar color. The needle shows how much of the budget is used.

pub type Rgba = [u8; 4];

// Coordinates on a 16 x 16 grid, y pointing down.
const CENTER: (f32, f32) = (8., 8.9);
const RADIUS: f32 = 6.3;
const STROKE: f32 = 0.95;
const SWEEP: f32 = 135.;
const SAMPLES: u32 = 5;

fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy);
    let t = t.clamp(0., 1.);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Point at an angle in degrees, clockwise from the top.
fn polar(angle: f32, radius: f32) -> (f32, f32) {
    let (sin, cos) = angle.to_radians().sin_cos();
    (CENTER.0 + radius * sin, CENTER.1 - radius * cos)
}

/// Opacity of the drawing at one point.
fn cover(p: (f32, f32), needle: f32) -> f32 {
    let (x, y) = (p.0 - CENTER.0, p.1 - CENTER.1);
    let angle = x.atan2(-y).to_degrees();
    let nearest = polar(angle.clamp(-SWEEP, SWEEP), RADIUS);
    let hand = segment(p, CENTER, polar(needle, 3.6)) <= STROKE;
    let arc = (p.0 - nearest.0).hypot(p.1 - nearest.1) <= STROKE;
    if hand || arc && angle <= needle {
        1.
    } else if arc {
        0.55
    } else {
        0.
    }
}

/// Square RGBA image. `used` is the fraction of the budget, from 0 to 1.
pub fn gauge(ink: Rgba, used: f32, size: u32) -> Vec<u8> {
    let needle = SWEEP * (2. * used.clamp(0., 1.) - 1.);
    let scale = 16. / (size * SAMPLES) as f32;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for i in 0..size * size {
        let (left, top) = (i % size * SAMPLES, i / size * SAMPLES);
        let sum: f32 = (0..SAMPLES * SAMPLES)
            .map(|s| {
                let x = (left + s % SAMPLES) as f32 + 0.5;
                let y = (top + s / SAMPLES) as f32 + 0.5;
                cover((x * scale, y * scale), needle)
            })
            .sum();
        let alpha = sum / (SAMPLES * SAMPLES) as f32 * ink[3] as f32;
        pixels.extend([ink[0], ink[1], ink[2], alpha.round() as u8]);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needle_follows_usage_and_corners_stay_transparent() {
        let ink = [255, 255, 255, 255];
        let opacity = |used| {
            let image = gauge(ink, used, 32);
            assert_eq!(image.len(), 32 * 32 * 4);
            assert_eq!(image[3], 0);
            image
                .iter()
                .skip(3)
                .step_by(4)
                .map(|&a| a as u32)
                .sum::<u32>()
        };
        assert!(opacity(0.) < opacity(0.5) && opacity(0.5) < opacity(1.));
        assert_eq!(gauge(ink, 1., 16), gauge(ink, 7., 16));
    }
}
