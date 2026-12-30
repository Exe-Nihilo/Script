//! The icon: a scroll with a prompt on it.

use icon::*;

/// The scroll: paper between two rolls, and `>_` written on it.
fn script() -> Vec<Shape> {
    let mut v = vec![
        (11.0, 10.0, 53.0, 54.0, 0.0, 0.0, FLAP, FLAP_LOW),
        // The shadow of the upper roll.
        (11.0, 16.0, 53.0, 21.0, 0.0, 0.0, FLAP_LOW, FLAP_LOW),
        (4.0, 5.0, 60.0, 18.0, 6.5, 6.5, BODY, DARK),
        (4.0, 46.0, 60.0, 59.0, 6.5, 6.5, BODY, DARK),
        (10.0, 7.5, 54.0, 9.0, 0.7, 0.7, FLAP, FLAP),
        (10.0, 48.5, 54.0, 50.0, 0.7, 0.7, FLAP, FLAP),
        (34.0, 37.5, 45.0, 42.5, 2.0, 2.0, DARK, DARK),
    ];
    // Boxes can't be slanted, so the arrow is a row of dots.
    for n in 0..=40 {
        let t = (n as f32 / 20.0 - 1.0).abs();
        let (x, y) = (29.0 - 9.0 * t, 24.5 + n as f32 * 0.4);
        v.push((x - 2.7, y - 2.7, x + 2.7, y + 2.7, 2.7, 2.7, DARK, DARK));
    }
    v
}

fn main() {
    icon("script", &script());
}
