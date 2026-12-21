//! Port ciblé de `util/Mth.java` (1.20.1) utilisé par les carvers et les
//! features : table `SIN` (65536 entrées, `sin`/`cos` de Vanilla), arrondis,
//! `lerp`, `sqrt`, `abs`, `clamp`.
//!
//! La table `SIN` est **indispensable** à la fidélité des tunnels de grottes et
//! des troncs « fancy » : Vanilla n'utilise pas `Math.sin` mais
//! `SIN[(int)(f * 10430.378F) & 65535]` (table construite avec
//! `(float)Math.sin(i * 2π / 65536)`).

use std::sync::OnceLock;

/// `Mth.SIN` (65536 entrées).
fn sin_table() -> &'static [f32; 65536] {
    static TABLE: OnceLock<Box<[f32; 65536]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Box::new([0.0f32; 65536]);
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = ((i as f64) * std::f64::consts::TAU / 65536.0).sin() as f32;
        }
        table
    })
}

/// `Mth.sin(float)`.
#[inline]
pub fn sin(f: f32) -> f32 {
    sin_table()[(f * 10430.378f32) as i32 as usize & 65535]
}

/// `Mth.cos(float)`.
#[inline]
pub fn cos(f: f32) -> f32 {
    sin_table()[(f * 10430.378f32 + 16384.0f32) as i32 as usize & 65535]
}

/// `Mth.floor(double)`.
#[inline]
pub fn floor(v: f64) -> i32 {
    v.floor() as i32
}

/// `Mth.ceil(double)`.
#[inline]
pub fn ceil(v: f64) -> i32 {
    v.ceil() as i32
}

/// `Mth.ceil(float)`.
#[inline]
pub fn ceil_f(v: f32) -> i32 {
    (v as f64).ceil() as i32
}

/// `Mth.floor(float)`.
#[inline]
pub fn floor_f(v: f32) -> i32 {
    (v as f64).floor() as i32
}

/// `Mth.abs(int)`.
#[inline]
pub fn abs_i(v: i32) -> i32 {
    v.abs()
}

/// `Mth.abs(float)`.
#[inline]
pub fn abs_f(v: f32) -> f32 {
    v.abs()
}

/// `Mth.square(float)`.
#[inline]
pub fn square_f(v: f32) -> f32 {
    v * v
}

/// `Mth.sqrt(float)`.
#[inline]
pub fn sqrt_f(v: f32) -> f32 {
    v.sqrt()
}

/// `Mth.lerp(double, double, double)`.
#[inline]
pub fn lerp_f64(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

/// `Mth.clamp(float, float, float)`.
#[inline]
pub fn clamp_f(v: f32, min: f32, max: f32) -> f32 {
    if v < min {
        min
    } else if v > max {
        max
    } else {
        v
    }
}

/// `Mth.clamp(int, int, int)`.
#[inline]
pub fn clamp_i(v: i32, min: i32, max: i32) -> i32 {
    v.clamp(min, max)
}

/// `Direction.Axis.getRandom(random)` : X, Y, Z.
#[inline]
pub fn random_axis(rng: &mut super::rng::Rng) -> &'static str {
    match rng.next_int_bounded(3) {
        0 => "x",
        1 => "y",
        _ => "z",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La table reproduit `Mth.sin`/`Mth.cos` de Vanilla (angles remarquables).
    #[test]
    fn sin_table_matches_vanilla_identities() {
        assert!((sin(0.0) - 0.0).abs() < 1e-6);
        assert!((sin(std::f32::consts::FRAC_PI_2) - 1.0).abs() < 1e-6);
        assert!((cos(0.0) - 1.0).abs() < 1e-6);
        assert!((cos(std::f32::consts::PI) + 1.0).abs() < 1e-6);
        // `sin`/`cos` sont décalés d'un quart de tour (16384 entrées).
        assert_eq!(sin(0.3), cos(0.3 - std::f32::consts::FRAC_PI_2));
    }

    #[test]
    fn rounding_matches_java_cast() {
        assert_eq!(floor(-1.5), -2);
        assert_eq!(ceil(-1.5), -1);
        assert_eq!(floor_f(2.0f32), 2);
        assert_eq!(ceil_f(2.0f32), 2);
    }
}
