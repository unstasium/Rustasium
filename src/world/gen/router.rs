//! `NoiseRouter` 1.20.1 : parse `noise_settings/<preset>.json` et expose tous les
//! champs nommés du routeur avec une évaluation ponctuelle mémoïsée.
//!
//! Sources décompilées de référence :
//! - `world/level/levelgen/NoiseRouter.java` (ordre et noms des champs)
//! - `world/level/levelgen/NoiseGeneratorSettings.java` (JSON `noise_settings`)
//! - `world/level/levelgen/NoiseSettings.java` (`noise` : min_y/height/size_*)
//! - `world/level/levelgen/RandomState.java` (chaîne d'instanciation des bruits)
//! - `world/level/levelgen/Noises.java` (`Noises.instantiate`)
//! - `world/level/levelgen/synth/BlendedNoise.java` (source `"terrain"`)

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;

use super::density::{DfParser, DfRef, NoiseSource, Point};
use super::noise::{BlendedNoise, EndIslandNoise, NoiseParameters, NormalNoise};
use super::rng::{LegacyRandomSource, PositionalFactory, RandomSource};

/// Dossier de données par défaut (structure `data/minecraft/` préservée sous
/// `minecraft_data_json/worldgen/`, cf. `src/world/gen/README.md`).
pub const DEFAULT_DATA_ROOT: &str = "./minecraft_data_json/worldgen/worldgen";

/// `NoiseSettings` (bloc `noise` du JSON).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoiseSettings {
    pub min_y: i32,
    pub height: i32,
    pub size_horizontal: i32,
    pub size_vertical: i32,
}

impl NoiseSettings {
    /// `NoiseSettings.getCellWidth()` (`QuartPos.toBlock(size_horizontal)`).
    pub fn cell_width(&self) -> i32 {
        self.size_horizontal * 4
    }
    /// `NoiseSettings.getCellHeight()`.
    pub fn cell_height(&self) -> i32 {
        self.size_vertical * 4
    }
}

/// Valeurs des 15 champs du `NoiseRouter` pour un point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouterValues {
    pub barrier: f64,
    pub fluid_level_floodedness: f64,
    pub fluid_level_spread: f64,
    pub lava: f64,
    pub temperature: f64,
    pub vegetation: f64,
    pub continents: f64,
    pub erosion: f64,
    pub depth: f64,
    pub ridges: f64,
    pub initial_density_without_jaggedness: f64,
    pub final_density: f64,
    pub vein_toggle: f64,
    pub vein_ridged: f64,
    pub vein_gap: f64,
}

/// Routeur de bruits + fonctions de densité (équivalent `RandomState.router()`).
pub struct NoiseRouter {
    /// Graine du monde (`RandomState` la réutilise pour `aquifer`/`ore`…).
    pub seed: i64,
    /// `NoiseGeneratorSettings.useLegacyRandomSource` (Nether : `true`).
    pub legacy_random_source: bool,
    pub noise_settings: NoiseSettings,
    pub barrier: DfRef,
    pub fluid_level_floodedness: DfRef,
    pub fluid_level_spread: DfRef,
    pub lava: DfRef,
    pub temperature: DfRef,
    pub vegetation: DfRef,
    pub continents: DfRef,
    pub erosion: DfRef,
    pub depth: DfRef,
    pub ridges: DfRef,
    pub initial_density_without_jaggedness: DfRef,
    pub final_density: DfRef,
    pub vein_toggle: DfRef,
    pub vein_ridged: DfRef,
    pub vein_gap: DfRef,
}

impl NoiseRouter {
    /// Charge `noise_settings/<settings>.json` sous `root` et construit le routeur.
    pub fn from_data_root(root: &Path, settings: &str, seed: i64) -> Result<Self, String> {
        let path = root
            .join("noise_settings")
            .join(format!("{}.json", settings));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
        Self::from_settings_json(root, &json, seed)
    }

    /// Construit le routeur depuis le JSON de `noise_settings` déjà parsé.
    pub fn from_settings_json(root: &Path, json: &Value, seed: i64) -> Result<Self, String> {
        let legacy = json
            .get("legacy_random_source")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let noise_json = json
            .get("noise")
            .ok_or_else(|| "noise_settings: champ \"noise\" manquant".to_string())?;
        let noise_settings = NoiseSettings {
            min_y: noise_json
                .get("min_y")
                .and_then(|v| v.as_i64())
                .ok_or("noise: min_y manquant")? as i32,
            height: noise_json
                .get("height")
                .and_then(|v| v.as_i64())
                .ok_or("noise: height manquant")? as i32,
            size_horizontal: noise_json
                .get("size_horizontal")
                .and_then(|v| v.as_i64())
                .ok_or("noise: size_horizontal manquant")? as i32,
            size_vertical: noise_json
                .get("size_vertical")
                .and_then(|v| v.as_i64())
                .ok_or("noise: size_vertical manquant")? as i32,
        };

        let router_json = json
            .get("noise_router")
            .and_then(|v| v.as_object())
            .ok_or_else(|| "noise_settings: champ \"noise_router\" manquant".to_string())?;

        let mut factory = NoiseFactory::new(root.to_path_buf(), seed, legacy);
        let mut parser = DfParser::new(root, &mut factory);
        let mut field = |name: &str| -> Result<DfRef, String> {
            let v = router_json
                .get(name)
                .ok_or_else(|| format!("noise_router: champ {:?} manquant", name))?;
            parser.parse_value(v)
        };

        Ok(NoiseRouter {
            seed,
            legacy_random_source: legacy,
            noise_settings,
            barrier: field("barrier")?,
            fluid_level_floodedness: field("fluid_level_floodedness")?,
            fluid_level_spread: field("fluid_level_spread")?,
            lava: field("lava")?,
            temperature: field("temperature")?,
            vegetation: field("vegetation")?,
            continents: field("continents")?,
            erosion: field("erosion")?,
            depth: field("depth")?,
            ridges: field("ridges")?,
            initial_density_without_jaggedness: field("initial_density_without_jaggedness")?,
            final_density: field("final_density")?,
            vein_toggle: field("vein_toggle")?,
            vein_ridged: field("vein_ridged")?,
            vein_gap: field("vein_gap")?,
        })
    }

    /// `RandomState.random` : `settings.getRandomSource().newInstance(seed)
    /// .forkPositional()` (Legacy si `legacy_random_source`).
    pub fn positional_random(&self) -> PositionalFactory {
        PositionalFactory::from_seed(self.seed, self.legacy_random_source)
    }

    /// Évalue les 15 champs du routeur au point `(x, y, z)` (blocs).
    pub fn compute(&self, x: i32, y: i32, z: i32) -> RouterValues {
        let p = Point { x, y, z };
        RouterValues {
            barrier: self.barrier.compute(p),
            fluid_level_floodedness: self.fluid_level_floodedness.compute(p),
            fluid_level_spread: self.fluid_level_spread.compute(p),
            lava: self.lava.compute(p),
            temperature: self.temperature.compute(p),
            vegetation: self.vegetation.compute(p),
            continents: self.continents.compute(p),
            erosion: self.erosion.compute(p),
            depth: self.depth.compute(p),
            ridges: self.ridges.compute(p),
            initial_density_without_jaggedness: self.initial_density_without_jaggedness.compute(p),
            final_density: self.final_density.compute(p),
            vein_toggle: self.vein_toggle.compute(p),
            vein_ridged: self.vein_ridged.compute(p),
            vein_gap: self.vein_gap.compute(p),
        }
    }
}

/// Création des bruits avec la même chaîne que `RandomState` (graine → forkPositional
/// → `fromHashOf(<clé>)` → `NormalNoise.create` ; le mode
/// `legacy_random_source` remplace la source et câble les bruits du Nether,
/// cf. `RandomState.NoiseWiringHelper`). Exposé pour les phases suivantes
/// (aquifères, filons, surface) qui réutilisent les mêmes instances.
pub struct NoiseFactory {
    root: PathBuf,
    seed: i64,
    /// `NoiseGeneratorSettings.useLegacyRandomSource`.
    legacy: bool,
    positional: PositionalFactory,
    normal: HashMap<String, Rc<NormalNoise>>,
    blended: HashMap<[u64; 5], Rc<BlendedNoise>>,
    end_islands: Option<Rc<EndIslandNoise>>,
}

impl NoiseFactory {
    /// `root` = dossier `worldgen/` (contient `noise/`, `density_function/`, …).
    pub fn new(root: PathBuf, seed: i64, legacy: bool) -> Self {
        // RandomState : `settings.getRandomSource().newInstance(seed).forkPositional()`.
        let positional = PositionalFactory::from_seed(seed, legacy);
        Self {
            root,
            seed,
            legacy,
            positional,
            normal: HashMap::new(),
            blended: HashMap::new(),
            end_islands: None,
        }
    }

    /// Graine du monde.
    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// `useLegacyRandomSource` des `noise_settings`.
    pub fn is_legacy(&self) -> bool {
        self.legacy
    }

    /// Fabrique positionnelle `RandomState.random` (aquifères/filons/surface).
    pub fn positional(&self) -> PositionalFactory {
        self.positional.clone()
    }

    fn load_noise_parameters(&self, name: &str) -> Result<NoiseParameters, String> {
        let path = self.root.join("noise").join(format!("{}.json", name));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
        let first_octave = json
            .get("firstOctave")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| format!("{}: firstOctave manquant", path.display()))?
            as i32;
        let amplitudes = json
            .get("amplitudes")
            .and_then(|v| v.as_array())
            .ok_or_else(|| format!("{}: amplitudes manquantes", path.display()))?
            .iter()
            .map(|v| {
                v.as_f64()
                    .ok_or_else(|| format!("{}: amplitude non numérique", path.display()))
            })
            .collect::<Result<Vec<f64>, String>>()?;
        Ok(NoiseParameters {
            first_octave,
            amplitudes,
        })
    }
}

impl NoiseSource for NoiseFactory {
    fn normal_noise(&mut self, key: &str) -> Result<Rc<NormalNoise>, String> {
        if let Some(n) = self.normal.get(key) {
            return Ok(n.clone());
        }
        let name = key.strip_prefix("minecraft:").unwrap_or(key);
        // `RandomState.NoiseWiringHelper.visitNoise` : en mode legacy, les
        // bruits de température/végétation du Nether sont construits depuis
        // `new LegacyRandomSource(seed + 0|1)` avec `(-7, 1.0, 1.0)`, et le
        // bruit `shift` est **nul** (amplitude 0.0) — c'est ce qui distingue
        // bit-à-bit le Nether de l'Overworld.
        if self.legacy {
            match name {
                "temperature" => {
                    let mut src = LegacyRandomSource::new(self.seed);
                    let noise = Rc::new(NormalNoise::create_legacy_nether_biome(
                        &mut src,
                        NoiseParameters {
                            first_octave: -7,
                            amplitudes: vec![1.0, 1.0],
                        },
                    ));
                    self.normal.insert(key.to_string(), noise.clone());
                    return Ok(noise);
                }
                "vegetation" => {
                    let mut src = LegacyRandomSource::new(self.seed.wrapping_add(1));
                    let noise = Rc::new(NormalNoise::create_legacy_nether_biome(
                        &mut src,
                        NoiseParameters {
                            first_octave: -7,
                            amplitudes: vec![1.0, 1.0],
                        },
                    ));
                    self.normal.insert(key.to_string(), noise.clone());
                    return Ok(noise);
                }
                "shift" => {
                    let mut src = self.positional.from_hash_of("minecraft:shift");
                    let noise = Rc::new(NormalNoise::create(
                        &mut src,
                        NoiseParameters {
                            first_octave: 0,
                            amplitudes: vec![0.0],
                        },
                    ));
                    self.normal.insert(key.to_string(), noise.clone());
                    return Ok(noise);
                }
                _ => {}
            }
        }
        let params = self.load_noise_parameters(name)?;
        // Noises.instantiate : `randomFactory.fromHashOf(holder.location())`.
        let mut src = self.positional.from_hash_of(&format!("minecraft:{}", name));
        let noise = Rc::new(NormalNoise::create(&mut src, params));
        self.normal.insert(key.to_string(), noise.clone());
        Ok(noise)
    }

    fn blended_noise(
        &mut self,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> Result<Rc<BlendedNoise>, String> {
        let cache_key = [
            xz_scale.to_bits(),
            y_scale.to_bits(),
            xz_factor.to_bits(),
            y_factor.to_bits(),
            smear_scale_multiplier.to_bits(),
        ];
        if let Some(n) = self.blended.get(&cache_key) {
            return Ok(n.clone());
        }
        // RandomState : mode moderne `random.fromHashOf("minecraft:terrain")`,
        // mode legacy `newLegacyInstance(0L)` = `new LegacyRandomSource(seed)`.
        let noise = if self.legacy {
            let mut src = LegacyRandomSource::new(self.seed);
            Rc::new(BlendedNoise::new(
                &mut src,
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            ))
        } else {
            let mut src = self.positional.from_hash_of("minecraft:terrain");
            Rc::new(BlendedNoise::new(
                &mut src,
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            ))
        };
        self.blended.insert(cache_key, noise.clone());
        Ok(noise)
    }

    fn end_islands(&mut self) -> Rc<EndIslandNoise> {
        if let Some(n) = &self.end_islands {
            return n.clone();
        }
        let noise = Rc::new(EndIslandNoise::new(self.seed));
        self.end_islands = Some(noise.clone());
        noise
    }
}
