//! `IcebergFeature` (1.20.1) : icebergs des océans gelés
//! (`configured_feature/iceberg_blue.json`/`iceberg_packed.json`).
//!
//! Port fidèle de `world/level/levelgen/feature/IcebergFeature.java`
//! (décompilé 1.20.1) : double dôme (partie émergée + partie immergée),
//! `placeAt`/`placeBlockOrSnow`, nettoyage des glaces flottantes et
//! décoration du pied de l'iceberg. L'ordre des tirages du RNG et les
//! conversions `float`/`double` suivent Java.

use super::super::rng::Rng;
use super::{Pos, WorldGenRegion};
use crate::world::block::{block_of_state, default_state};

fn is_air(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    crate::world::block::is_air_state(region.get_state(x, y, z))
}

fn block_is(region: &WorldGenRegion, x: i32, y: i32, z: i32, name: &str) -> bool {
    crate::minecraft_data::block_name(block_of_state(region.get_state(x, y, z))) == name
}

fn set(region: &mut WorldGenRegion, x: i32, y: i32, z: i32, name: &str) {
    region.set_state(
        x,
        y,
        z,
        crate::minecraft_data::id_by_name(name)
            .map(default_state)
            .unwrap_or(0),
    );
}

fn is_snow_or_ice(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(region.get_state(x, y, z))),
        "packed_ice" | "snow_block" | "blue_ice"
    )
}

/// `IcebergFeature.place`.
pub fn place_iceberg(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    state: u16,
) -> bool {
    let sea_level = region.generator().gen_settings.sea_level;
    let origin = Pos::new(origin.x, sea_level, origin.z);
    let stalactite = rng.next_double() > 0.7;
    let random_sine = rng.next_double() * 2.0 * std::f64::consts::PI;
    let d7 = 11 - rng.next_int_bounded(5);
    let d8 = 3 + rng.next_int_bounded(3);
    let flag = rng.next_double() > 0.7;
    let mut d11 = if flag {
        rng.next_int_bounded(6) + 6
    } else {
        rng.next_int_bounded(15) + 3
    };
    if !flag && rng.next_double() > 0.9 {
        d11 += rng.next_int_bounded(19) + 7;
    }
    let d12 = (d11 + rng.next_int_bounded(11)).min(18);
    let d13 = (d11 + rng.next_int_bounded(7) - rng.next_int_bounded(5)).min(11);
    let d14 = if stalactite { d7 } else { 11 };

    for dx in -d14..d14 {
        for dz in -d14..d14 {
            for y in 0..d11 {
                let width = if stalactite {
                    method_13417(y, d11, d13)
                } else {
                    method_13419(rng, y, d11, d13)
                };
                if stalactite || dx < width {
                    place_at(
                        region,
                        rng,
                        origin,
                        d11,
                        dx,
                        y,
                        dz,
                        width,
                        d14,
                        stalactite,
                        d8,
                        random_sine,
                        flag,
                        state,
                    );
                }
            }
        }
    }

    method_13418(region, origin, d13, d11, stalactite, d7);

    let mut y = -1i32;
    while y > -d12 {
        let width = if stalactite {
            (d14 as f32 * (1.0 - (y * y) as f32 / (d12 as f32 * 8.0))).ceil() as i32
        } else {
            d14
        };
        for dx in -d14..d14 {
            for dz in -d14..d14 {
                let height = method_13427(rng, -y, d12, d13);
                if dx < height {
                    place_at(
                        region,
                        rng,
                        origin,
                        d12,
                        dx,
                        y,
                        dz,
                        height,
                        width,
                        stalactite,
                        d8,
                        random_sine,
                        flag,
                        state,
                    );
                }
            }
        }
        y -= 1;
    }

    let decorate = if stalactite {
        rng.next_double() > 0.1
    } else {
        rng.next_double() > 0.7
    };
    if decorate {
        method_13428(region, rng, d13, d11, origin, stalactite, d7, random_sine, d8);
    }
    true
}

/// `IcebergFeature.method_13428` (décoration du pied).
#[allow(clippy::too_many_arguments)]
fn method_13428(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    d13: i32,
    d11: i32,
    origin: Pos,
    stalactite: bool,
    d7: i32,
    random_sine: f64,
    d8: i32,
) {
    let d9 = if rng.next_boolean() { -1 } else { 1 };
    let d10 = if rng.next_boolean() { -1 } else { 1 };
    let mut d11x = rng.next_int_bounded((d13 / 2 - 2).max(1));
    if rng.next_boolean() {
        d11x = d13 / 2 + 1 - rng.next_int_bounded((d13 - d13 / 2 - 1).max(1));
    }
    let mut d12 = rng.next_int_bounded((d13 / 2 - 2).max(1));
    if rng.next_boolean() {
        d12 = d13 / 2 + 1 - rng.next_int_bounded((d13 - d13 / 2 - 1).max(1));
    }
    if stalactite {
        d11x = rng.next_int_bounded((d7 - 5).max(1));
        d12 = d11x;
    }
    let d13x = Pos::new(d9 * d11x, 0, d10 * d12);
    let d14 = if stalactite {
        random_sine + std::f64::consts::FRAC_PI_2
    } else {
        rng.next_double() * 2.0 * std::f64::consts::PI
    };

    for d15 in 0..(d11 - 3) {
        let d16 = method_13419(rng, d15, d11, d13);
        method_13415(
            region, d16, d15, origin, false, d14, d13x, d7, d8,
        );
    }
    let mut d17 = -1i32;
    let limit = -d11 + rng.next_int_bounded(5);
    while d17 > limit {
        let d18 = method_13427(rng, -d17, d11, d13);
        method_13415(region, d18, d17, origin, true, d14, d13x, d7, d8);
        d17 -= 1;
    }
}

/// `IcebergFeature.method_13415`.
#[allow(clippy::too_many_arguments)]
fn method_13415(
    region: &mut WorldGenRegion,
    width: i32,
    y: i32,
    origin: Pos,
    place_water: bool,
    random_sine: f64,
    offset: Pos,
    d7: i32,
    d8: i32,
) {
    let d9 = width + 1 + d7 / 3;
    let d10 = (width - 3).min(3) + d8 / 2 - 1;
    for dx in -d9..d9 {
        for dz in -d9..d9 {
            let dist = get_distance(dx, dz, offset, d9, d10, random_sine);
            if dist < 0.0 {
                let p = origin.offset(dx, y, dz);
                let state = region.get_state(p.x, p.y, p.z);
                let name = crate::minecraft_data::block_name(block_of_state(state));
                if is_snow_or_ice(region, p.x, p.y, p.z) || name == "snow_block" {
                    if place_water {
                        set(region, p.x, p.y, p.z, "water");
                    } else {
                        set(region, p.x, p.y, p.z, "air");
                        clear_snow_above(region, p);
                    }
                }
            }
        }
    }
}

fn clear_snow_above(region: &mut WorldGenRegion, pos: Pos) {
    if block_is(region, pos.x, pos.y + 1, pos.z, "snow") {
        set(region, pos.x, pos.y + 1, pos.z, "air");
    }
}

/// `IcebergFeature.placeAt`.
#[allow(clippy::too_many_arguments)]
fn place_at(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    height: i32,
    offset_x: i32,
    offset_y: i32,
    offset_z: i32,
    width: i32,
    d8: i32,
    stalactite: bool,
    d10: i32,
    random_sine: f64,
    place_snow: bool,
    state: u16,
) {
    let dist = if stalactite {
        get_distance(
            offset_x,
            offset_z,
            Pos::new(0, 0, 0),
            d8,
            decrease_value_near_top(offset_y, height, d10),
            random_sine,
        )
    } else {
        method_13421(offset_x, offset_z, Pos::new(0, 0, 0), width, rng)
    };
    if dist < 0.0 {
        let p = origin.offset(offset_x, offset_y, offset_z);
        let threshold = if stalactite {
            -0.5
        } else {
            -(6 + rng.next_int_bounded(3)) as f64
        };
        if dist > threshold && rng.next_double() > 0.9 {
            return;
        }
        place_block_or_snow(region, rng, p, height - offset_y, height, stalactite, place_snow, state);
    }
}

/// `IcebergFeature.placeBlockOrSnow`.
#[allow(clippy::too_many_arguments)]
fn place_block_or_snow(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    height_remaining: i32,
    height: i32,
    less_snow: bool,
    place_snow: bool,
    state: u16,
) {
    let current = region.get_state(pos.x, pos.y, pos.z);
    let name = crate::minecraft_data::block_name(block_of_state(current));
    if !(is_air(region, pos.x, pos.y, pos.z)
        || matches!(name, "snow_block" | "ice" | "water"))
    {
        return;
    }
    let flag = !less_snow || rng.next_double() > 0.05;
    let divisor = if less_snow { 3 } else { 2 };
    if place_snow
        && name != "water"
        && height_remaining as f64
            <= rng.next_int_bounded((height / divisor).max(1)) as f64 + height as f64 * 0.6
        && flag
    {
        set(region, pos.x, pos.y, pos.z, "snow_block");
    } else {
        region.set_state(pos.x, pos.y, pos.z, state);
    }
}

/// `IcebergFeature.decreaseValueNearTop`.
fn decrease_value_near_top(y: i32, height: i32, value: i32) -> i32 {
    if y > 0 && height - y <= 3 {
        value - (4 - (height - y))
    } else {
        value
    }
}

/// `IcebergFeature.method_13421`.
fn method_13421(x: i32, z: i32, pos: Pos, divisor: i32, rng: &mut Rng) -> f64 {
    let f = 10.0f32 * rng.next_float().clamp(0.2, 0.8) / divisor as f32;
    f as f64 + ((x - pos.x) * (x - pos.x)) as f64 + ((z - pos.z) * (z - pos.z)) as f64
        - (divisor * divisor) as f64
}

/// `IcebergFeature.getDistance`.
fn get_distance(x: i32, z: i32, pos: Pos, divisor1: i32, divisor2: i32, random_sine: f64) -> f64 {
    let dx = (x - pos.x) as f64;
    let dz = (z - pos.z) as f64;
    let a = (dx * random_sine.cos() - dz * random_sine.sin()) / divisor1 as f64;
    let b = (dx * random_sine.sin() + dz * random_sine.cos()) / divisor2 as f64;
    a * a + b * b - 1.0
}

/// `IcebergFeature.method_13419`.
fn method_13419(rng: &mut Rng, y: i32, height: i32, factor: i32) -> i32 {
    let f = 3.5f32 - rng.next_float();
    let mut f1 = (1.0 - (y * y) as f32 / (height as f32 * f)) * factor as f32;
    if height > 15 + rng.next_int_bounded(5) {
        let i = if y < 3 + rng.next_int_bounded(6) {
            y / 2
        } else {
            y
        };
        f1 = (1.0 - i as f32 / (height as f32 * f * 0.4f32)) * factor as f32;
    }
    (f1 / 2.0).ceil() as i32
}

/// `IcebergFeature.method_13417`.
fn method_13417(y: i32, height: i32, factor: i32) -> i32 {
    let f = (1.0 - (y * y) as f32 / height as f32) * factor as f32;
    (f / 2.0).ceil() as i32
}

/// `IcebergFeature.method_13427`.
fn method_13427(rng: &mut Rng, y: i32, height: i32, factor: i32) -> i32 {
    let f = 1.0 + rng.next_float() / 2.0;
    let f1 = (1.0 - y as f32 / (height as f32 * f)) * factor as f32;
    (f1 / 2.0).ceil() as i32
}

/// `IcebergFeature.method_13418` (glaces flottantes / neige isolée).
fn method_13418(
    region: &mut WorldGenRegion,
    pos: Pos,
    d13: i32,
    height: i32,
    stalactite: bool,
    d7: i32,
) {
    let d6 = if stalactite { d7 } else { d13 / 2 };
    for dx in -d6..=d6 {
        for dz in -d6..=d6 {
            for y in 0..=height {
                let p = pos.offset(dx, y, dz);
                let name = crate::minecraft_data::block_name(block_of_state(region.get_state(
                    p.x, p.y, p.z,
                )));
                if !(matches!(name, "packed_ice" | "snow_block" | "blue_ice") || name == "snow") {
                    continue;
                }
                if is_air(region, p.x, p.y - 1, p.z) {
                    set(region, p.x, p.y, p.z, "air");
                    set(region, p.x, p.y + 1, p.z, "air");
                } else if is_snow_or_ice(region, p.x, p.y, p.z) {
                    let neighbors = [
                        (p.x - 1, p.y, p.z),
                        (p.x + 1, p.y, p.z),
                        (p.x, p.y, p.z - 1),
                        (p.x, p.y, p.z + 1),
                    ];
                    let count = neighbors
                        .iter()
                        .filter(|(x, y, z)| !is_snow_or_ice(region, *x, *y, *z))
                        .count();
                    if count >= 3 {
                        set(region, p.x, p.y, p.z, "air");
                    }
                }
            }
        }
    }
}
