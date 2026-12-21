//! Port fidèle de `net/minecraft/util/CubicSpline.java` (1.20.1).
//!
//! L'interpolation est faite en `f32` exactement comme Vanilla (`Mth.lerp` float,
//! coordonnée convertie en `float` avant application). `apply_multipoint` prend la
//! valeur de coordonnée déjà calculée et une closure pour les valeurs aux points,
//! ce qui permet aux splines imbriquées (`density.rs`) d'avoir leur propre
//! coordonnée, comme `CubicSpline.Multipoint.apply(C)`.

/// `CubicSpline<C, I>` — constant ou multipoint (sans coordonnée : `apply` reçoit `f`).
#[derive(Clone, Debug)]
pub enum CubicSpline {
    /// `CubicSpline.Constant`.
    Constant(f32),
    /// `CubicSpline.Multipoint`.
    Multipoint {
        locations: Vec<f32>,
        values: Vec<CubicSpline>,
        derivatives: Vec<f32>,
    },
}

impl CubicSpline {
    pub fn constant(value: f32) -> Self {
        CubicSpline::Constant(value)
    }

    /// `CubicSpline.Multipoint.create` (les bornes min/max ne servent qu'à
    /// l'optimisation et ne changent pas la valeur évaluée).
    pub fn multipoint(
        locations: Vec<f32>,
        values: Vec<CubicSpline>,
        derivatives: Vec<f32>,
    ) -> Self {
        validate_sizes(locations.len(), values.len(), derivatives.len());
        CubicSpline::Multipoint {
            locations,
            values,
            derivatives,
        }
    }

    /// `CubicSpline.apply` — `f` est la valeur de la coordonnée (déjà en `f32`).
    pub fn apply(&self, f: f32) -> f32 {
        match self {
            CubicSpline::Constant(value) => *value,
            CubicSpline::Multipoint {
                locations,
                values,
                derivatives,
            } => apply_multipoint(f, locations, derivatives, |i| values[i].apply(f)),
        }
    }
}

/// `CubicSpline.Multipoint.apply` sans coordonnée : `f` est fourni, `value_at(i)`
/// renvoie la valeur du point `i` (déjà évaluée dans son contexte).
pub fn apply_multipoint(
    f: f32,
    locations: &[f32],
    derivatives: &[f32],
    mut value_at: impl FnMut(usize) -> f32,
) -> f32 {
    let i = find_interval_start(locations, f);
    let j = locations.len() as i32 - 1;
    if i < 0 {
        return linear_extend(f, locations, value_at(0), derivatives, 0);
    }
    if i == j {
        let idx = j as usize;
        return linear_extend(f, locations, value_at(idx), derivatives, idx);
    }
    let idx = i as usize;
    let f1 = locations[idx];
    let f2 = locations[idx + 1];
    let f3 = (f - f1) / (f2 - f1);
    let f4 = derivatives[idx];
    let f5 = derivatives[idx + 1];
    let f6 = value_at(idx);
    let f7 = value_at(idx + 1);
    let f8 = f4 * (f2 - f1) - (f7 - f6);
    let f9 = -f5 * (f2 - f1) + (f7 - f6);
    // Mth.lerp(f3, f6, f7) + f3 * (1 - f3) * Mth.lerp(f3, f8, f9), en f32.
    (f6 + f3 * (f7 - f6)) + f3 * (1.0 - f3) * (f8 + f3 * (f9 - f8))
}

fn validate_sizes(locations: usize, values: usize, derivatives: usize) {
    assert_eq!(
        locations, values,
        "CubicSpline : locations/values de tailles différentes"
    );
    assert_eq!(
        locations, derivatives,
        "CubicSpline : locations/derivatives de tailles différentes"
    );
    assert!(
        locations > 0,
        "Cannot create a multipoint spline with no points"
    );
}

/// `CubicSpline.Multipoint.linearExtend`.
fn linear_extend(value: f32, locations: &[f32], val: f32, derivatives: &[f32], idx: usize) -> f32 {
    let f = derivatives[idx];
    if f == 0.0 {
        val
    } else {
        val + f * (value - locations[idx])
    }
}

/// `CubicSpline.Multipoint.findIntervalStart` : `Mth.binarySearch(0, len, f < locations[i]) - 1`.
fn find_interval_start(locations: &[f32], value: f32) -> i32 {
    binary_search(0, locations.len() as i32, |i| value < locations[i as usize]) - 1
}

/// `Mth.binarySearch`.
fn binary_search(low: i32, high: i32, predicate: impl Fn(i32) -> bool) -> i32 {
    let mut low = low;
    let mut i = high - low;
    while i > 0 {
        let j = i / 2;
        let k = low + j;
        if predicate(k) {
            i = j;
        } else {
            low = k + 1;
            i -= j + 1;
        }
    }
    low
}
