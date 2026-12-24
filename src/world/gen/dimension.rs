//! Dimensions du moteur (P7/P8) : `Dimension` + paramètres de génération
//! associés.
//!
//! Sources Vanilla 1.20.1 :
//! - `world/level/dimension/LevelStem.java` / `worldgen/presets/WorldPresets.java`
//!   (chaque dimension référence un `NoiseGeneratorSettings` et une source de
//!   biomes) ;
//! - `data/minecraft/dimension/*.json` (export datapack des définitions,
//!   cf. `minecraft_data_json/worldgen/dimension/`) ;
//! - `client/renderer/DimensionSpecialEffects.java`
//!   (`NetherEffects` : brouillard constant, `constantAmbientLight = true` ;
//!   `EndEffects` : `hasGround = false`, `forceBrightLightmap = true`) et
//!   `client/renderer/FogRenderer.java` (couleur de brouillard des biomes :
//!   `nether_wastes` → `0x330808`, biomes de l'End → `0xA080A0` × 0.15).
//!
//! L'Overworld est la dimension **historique** du moteur : son stockage reste
//! à la racine du monde (`saves/<monde>/{level.json, states.json}`), le Nether
//! et l'End vivent dans `saves/<monde>/dimensions/<nom>/` (cf. `saves.rs`).

/// Preset de monde (`saves::WORLD_TYPES` : `normal`, `flat`, `large_biomes`,
/// `amplified`, `single_biome_surface`).
///
/// Référence Vanilla 1.20.1 : `worldgen/presets/WorldPresets.java` et les
/// fichiers `worldgen/world_preset/*.json` exportés du client. Seul
/// l'Overworld change de générateur/preset ; le Nether et l'End gardent leurs
/// `noise_settings` (`nether`/`end`) et leurs sources de biomes respectives
/// pour tous les presets (`WorldPresets.Bootstrap.netherStem`/`endStem`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorldPreset {
    /// `world_preset/normal.json` (index 0).
    #[default]
    Normal,
    /// `world_preset/flat.json` (index 1) : superflat, sans worldgen.
    Flat,
    /// `world_preset/large_biomes.json` (index 2) : Overworld avec
    /// `noise_settings/large_biomes.json` (`temperature_large`,
    /// `vegetation_large`, `overworld_large_biomes/*`) et la même source
    /// `MultiNoiseBiomeSource` que `normal` (`preset: minecraft:overworld`).
    LargeBiomes,
    /// `world_preset/amplified.json` (index 3) : Overworld avec
    /// `noise_settings/amplified.json` (`overworld_amplified/*`, facteurs
    /// d'amplitude élargis) et la même source `MultiNoiseBiomeSource` que
    /// `normal`.
    Amplified,
    /// `world_preset/single_biome_surface.json` (index 4) : Overworld avec
    /// `noise_settings/overworld.json` mais une `FixedBiomeSource`
    /// (`World::single_biome`).
    SingleBiomeSurface,
}

impl WorldPreset {
    /// Index `saves::WORLD_TYPES` → preset (les index hors bornes retombent
    /// sur `Normal`, comme les lectures de `WorldSave::world_type`).
    pub fn from_world_type(world_type: usize) -> Self {
        match world_type {
            1 => WorldPreset::Flat,
            2 => WorldPreset::LargeBiomes,
            3 => WorldPreset::Amplified,
            4 => WorldPreset::SingleBiomeSurface,
            _ => WorldPreset::Normal,
        }
    }

    /// Nom du fichier `worldgen/world_preset/<nom>.json` (et de
    /// `saves::WORLD_TYPES`).
    pub fn as_str(self) -> &'static str {
        match self {
            WorldPreset::Normal => "normal",
            WorldPreset::Flat => "flat",
            WorldPreset::LargeBiomes => "large_biomes",
            WorldPreset::Amplified => "amplified",
            WorldPreset::SingleBiomeSurface => "single_biome_surface",
        }
    }

    /// `noise_settings/<nom>.json` utilisé par l'Overworld de ce preset.
    ///
    /// `world_preset/flat.json` ne passe pas par `NoiseBasedChunkGenerator`
    /// (`generator.type: minecraft:flat`) : s'il est résolu malgré tout, il
    /// garde `overworld`. `single_biome_surface.json` référence explicitement
    /// `settings: minecraft:overworld`.
    pub fn overworld_noise_settings(self) -> &'static str {
        match self {
            WorldPreset::LargeBiomes => "large_biomes",
            WorldPreset::Amplified => "amplified",
            WorldPreset::Normal | WorldPreset::Flat | WorldPreset::SingleBiomeSurface => "overworld",
        }
    }

    /// Preset `MultiNoiseBiomeSourceParameterList` de l'Overworld.
    ///
    /// Les trois presets noise (`normal`, `large_biomes`, `amplified`)
    /// référencent tous `biome_source.preset: minecraft:overworld` dans leurs
    /// JSON (`WorldPresets.registerOverworlds` réutilise la même source pour
    /// `LARGE_BIOMES` et `AMPLIFIED`). L'effet « large biomes » vient du
    /// routeur de bruit (`temperature_large`/`vegetation_large` et
    /// `overworld_large_biomes/*`) qui alimente le `Climate.Sampler` de la
    /// source.
    pub fn overworld_biome_preset(self) -> &'static str {
        "overworld"
    }

    /// La source de biomes de l'Overworld est-elle remplacée par une
    /// `FixedBiomeSource` (`world_preset/single_biome_surface.json` :
    /// `biome_source: {type: minecraft:fixed, biome: minecraft:plains}`) ?
    pub fn uses_fixed_biome_source(self) -> bool {
        matches!(self, WorldPreset::SingleBiomeSurface)
    }
}

/// Une dimension du moteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dimension {
    Overworld,
    Nether,
    End,
}

impl Dimension {
    /// Nom du dossier de dimension sous `saves/<monde>/dimensions/` (utilisé
    /// aussi par [`Dimension::dir_name`]).
    pub fn dir_name(self) -> &'static str {
        match self {
            Dimension::Overworld => "overworld",
            Dimension::Nether => "nether",
            Dimension::End => "end",
        }
    }

    /// Clé de registre de la dimension (`minecraft:overworld`).
    pub fn key(self) -> &'static str {
        match self {
            Dimension::Overworld => "minecraft:overworld",
            Dimension::Nether => "minecraft:the_nether",
            Dimension::End => "minecraft:the_end",
        }
    }

    /// Nom du `noise_settings` (`noise_settings/<preset>.json`) du preset de
    /// monde `normal`.
    pub fn noise_settings(self) -> &'static str {
        self.noise_settings_for(WorldPreset::Normal)
    }

    /// Nom du `noise_settings` (`noise_settings/<preset>.json`) pour ce preset
    /// de monde : l'Overworld suit `WorldPreset::overworld_noise_settings`
    /// (`normal` → `overworld`, `large_biomes` → `large_biomes`, `amplified`
    /// → `amplified`, `single_biome_surface` → `overworld`) ; le Nether et
    /// l'End ne varient pas avec le preset (`nether`/`end`).
    pub fn noise_settings_for(self, preset: WorldPreset) -> &'static str {
        match self {
            Dimension::Overworld => preset.overworld_noise_settings(),
            Dimension::Nether => "nether",
            Dimension::End => "end",
        }
    }

    /// Nom du fichier de source de biomes
    /// (`multi_noise_biome_source_parameter_list/<preset>.json`).
    ///
    /// L'End ne passe pas par `MultiNoiseBiomeSource` en Vanilla
    /// (`dimension/the_end.json` → `biome_source: minecraft:the_end`, soit
    /// `TheEndBiomeSource`) mais le fichier `the_end.json` du datapack porte le
    /// même nom de preset.
    pub fn biome_preset(self) -> &'static str {
        self.biome_preset_for(WorldPreset::Normal)
    }

    /// Nom du preset de source de biomes pour ce preset de monde : l'Overworld
    /// garde `overworld` pour `normal`, `large_biomes` et `amplified`
    /// (`single_biome_surface` est remplacé par `FixedBiomeSource` dans
    /// `chunk_gen`), le Nether et l'End gardent `nether`/`the_end`.
    pub fn biome_preset_for(self, preset: WorldPreset) -> &'static str {
        match self {
            Dimension::Overworld => preset.overworld_biome_preset(),
            Dimension::Nether => "nether",
            Dimension::End => "the_end",
        }
    }

    /// Carvers configurés de la dimension (`configured_carver/*.json`).
    ///
    /// Overworld : les trois du `world_preset/normal.json` ; Nether :
    /// `nether_cave` uniquement (référencé par les 5 biomes du Nether) ; End :
    /// **aucun** (`carvers: {}` sur les 5 biomes de l'End).
    pub fn carvers(self) -> &'static [&'static str] {
        match self {
            Dimension::Overworld => &["cave", "cave_extra_underground", "canyon"],
            Dimension::Nether => &["nether_cave"],
            Dimension::End => &[],
        }
    }

    /// La dimension a-t-elle un ciel (`DimensionType.hasSkyLight`) ?
    ///
    /// Nether et End : **non** (`the_nether`/`the_end` : `has_skylight = false`).
    pub fn has_skylight(self) -> bool {
        match self {
            Dimension::Overworld => true,
            Dimension::Nether => false,
            Dimension::End => false,
        }
    }

    /// Échelle de téléportation des portails (`Entity.changeDimension` :
    /// Overworld → Nether = 1/8, Nether → Overworld = 8, End ↔ Overworld = 1).
    ///
    /// Renvoie le facteur appliqué aux coordonnées **de cette dimension** pour
    /// rejoindre l'autre : `Overworld.portal_scale() == 0.125`,
    /// `Nether.portal_scale() == 8.0`, `End.portal_scale() == 1.0`
    /// (`coordinate_scale` = 1.0 dans `the_end`), cf. `portal_travel`.
    pub fn portal_scale(self) -> f64 {
        match self {
            Dimension::Overworld => 0.125,
            Dimension::Nether => 8.0,
            Dimension::End => 1.0,
        }
    }

    /// Dimension d'arrivée d'un portail **d'obsidienne**
    /// (`NetherPortalBlock`).
    ///
    /// Overworld ↔ Nether. L'End renvoie l'Overworld (le **portail de sortie**
    /// `end_portal` du podium, cf. `world::block::portal::end_portal_travel`)
    /// ; pour un portail d'obsidienne construit dans l'End, Vanilla ne trouve
    /// pas de destination (`None` via [`Dimension::portal_destination_for`]).
    pub fn portal_destination(self) -> Dimension {
        match self {
            Dimension::Overworld => Dimension::Nether,
            Dimension::Nether => Dimension::Overworld,
            Dimension::End => Dimension::Overworld,
        }
    }

    /// Dimension d'arrivée selon le **bloc de portail traversé**.
    ///
    /// - `end_portal` (`EndPortalBlock`) : depuis l'End → Overworld (sortie du
    ///   podium) ; depuis toute autre dimension → End (cadre
    ///   `end_portal_frame` d'un stronghold ou monde Java importé) ;
    /// - portail d'obsidienne : Overworld ↔ Nether ; aucun effet dans l'End
    ///   (Vanilla `NetherPortalBlock.getPortalDestination` n'y mène nulle part).
    ///
    /// L'insertion des **yeux de l'Ender** dans un cadre de stronghold est
    /// portée (`world::block::portal::try_insert_end_eye`, interaction de
    /// l'app dans `app/gameplay.rs`, import/export Java dans `java_import.rs`
    /// et sauvegarde native) : les 12 cadres remplis activent le portail
    /// 3×3. Ce chemin accepte aussi les portails déjà actifs (monde Java,
    /// commande, sauvegarde éditée).
    pub fn portal_destination_for(self, traversed_end_portal: bool) -> Option<Dimension> {
        if traversed_end_portal {
            Some(match self {
                Dimension::End => Dimension::Overworld,
                Dimension::Overworld | Dimension::Nether => Dimension::End,
            })
        } else {
            match self {
                Dimension::End => None,
                Dimension::Overworld | Dimension::Nether => Some(self.portal_destination()),
            }
        }
    }

    /// Luminosité ambiante fixe de la dimension.
    ///
    /// Vanilla : `DimensionSpecialEffects.constantAmbientLight` (Nether 0.1,
    /// Overworld/End 1.0 — l'End éclaire à pleine luminosité via
    /// `EndEffects.forceBrightLightmap = true`, malgré `ambient_light = 0.0` du
    /// `DimensionType`).
    pub fn ambient_light(self) -> f32 {
        match self {
            Dimension::Overworld => 1.0,
            Dimension::Nether => 0.1,
            Dimension::End => 1.0,
        }
    }

    /// `minBuildHeight` Vanilla de la dimension (0 pour le Nether et l'End).
    pub fn min_y(self) -> i32 {
        match self {
            Dimension::Overworld => -64,
            Dimension::Nether => 0,
            Dimension::End => 0,
        }
    }

    /// Hauteur totale du `DimensionType` (End : 256, alors que le
    /// `noise_settings` n'en remplit que 128). Le Nether a aussi 256 blocs de
    /// build height Vanilla (`logical_height` 128, `noise_settings` 128).
    pub fn height(self) -> i32 {
        match self {
            Dimension::Overworld => 384,
            Dimension::Nether => 256,
            Dimension::End => 256,
        }
    }

    /// Conversion **y Vanilla → y local moteur** : les chunks indexent la
    /// verticale de `0` à `height - 1`, soit `y_local = y_vanilla - min_y`.
    ///
    /// Overworld : `min_y = -64` donc `y_local = y_vanilla + 64` ; Nether et
    /// End (`min_y = 0`) : `y_local == y_vanilla`. C'est la convention de
    /// `chunk_gen` (`ly = block_y - settings.min_y`) et de la physique.
    pub fn to_local_y(self, vanilla_y: i32) -> i32 {
        vanilla_y - self.min_y()
    }

    /// Conversion inverse **y local moteur → y Vanilla**
    /// (`y_vanilla = y_local + min_y`).
    pub fn to_vanilla_y(self, local_y: i32) -> i32 {
        local_y + self.min_y()
    }
}

/// Couleur du brouillard du Nether (`nether_wastes.fog_color`, `0x330808`).
///
/// **Câblage renderer** (fichier d'un autre agent) : quand
/// `world.dimension == Dimension::Nether`, utiliser cette couleur constante
/// pour le brouillard (pas de ciel, pas de cycle jour/nuit) et
/// `Dimension::Nether.ambient_light()` (0.1) comme luminosité ambiante ; le
/// ciel de l'Overworld reste piloté par `render/sky.rs`.
pub fn nether_fog_color() -> [f32; 3] {
    [
        0x33 as f32 / 255.0,
        0x08 as f32 / 255.0,
        0x08 as f32 / 255.0,
    ]
}

/// Couleur de fond (`clear color`) du Nether — même valeur que le brouillard.
pub fn nether_clear_color() -> [f32; 3] {
    nether_fog_color()
}

/// Couleur de brouillard de l'End.
///
/// Vanilla : `FogRenderer.setupColor` échantillonne le `fog_color` du biome
/// (`the_end`/`end_highlands`/… : `0xA080A0`) puis applique
/// `DimensionSpecialEffects.EndEffects.getBrightnessDependentFogColor` =
/// `color * 0.15` → `[0.0941, 0.0753, 0.0941]` (violet très sombre).
///
/// **Câblage renderer** (fichier d'un autre agent) : quand
/// `world.dimension == Dimension::End`, utiliser cette couleur constante (pas
/// de ciel dynamique, la voute de l'End est la texture fixe `end_sky`) et
/// `Dimension::End.ambient_light()` (1.0, `forceBrightLightmap`).
pub fn end_fog_color() -> [f32; 3] {
    const FOG: f32 = 0xA0 as f32 / 255.0;
    const GREEN: f32 = 0x80 as f32 / 255.0;
    [FOG * 0.15, GREEN * 0.15, FOG * 0.15]
}

/// Couleur de fond (`clear color`) de l'End — même valeur que le brouillard
/// (`RenderSystem.clearColor` reçoit le brouillard calculé).
pub fn end_clear_color() -> [f32; 3] {
    end_fog_color()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_parameters() {
        assert_eq!(Dimension::Overworld.dir_name(), "overworld");
        assert_eq!(Dimension::Nether.dir_name(), "nether");
        assert_eq!(Dimension::Overworld.noise_settings(), "overworld");
        assert_eq!(Dimension::Nether.noise_settings(), "nether");
        assert_eq!(Dimension::Nether.biome_preset(), "nether");
        assert_eq!(Dimension::Nether.carvers(), &["nether_cave"]);
        assert!(Dimension::Overworld.has_skylight());
        assert!(!Dimension::Nether.has_skylight());
        // ÷8 vers le Nether (0.125), ×8 vers l'Overworld.
        assert_eq!(Dimension::Overworld.portal_scale(), 0.125);
        assert_eq!(Dimension::Nether.portal_scale(), 8.0);
        assert_eq!(Dimension::Overworld.portal_destination(), Dimension::Nether);
        assert_eq!(Dimension::Nether.portal_destination(), Dimension::Overworld);
        assert_eq!(Dimension::Nether.ambient_light(), 0.1);
    }

    /// **Coordonnées Y Java → moteur (explicite)** : le moteur stocke la
    /// verticale en y **local** (`0 = minBuildHeight`). `to_local_y` ajoute
    /// `+64` à l'Overworld (`min_y = -64`) et laisse le Nether/l'End inchangés
    /// (`min_y = 0`). Le voyage entre dimensions doit donc convertir, jamais
    /// recopier l'ordonnée telle quelle.
    #[test]
    fn y_java_to_engine_offset() {
        // Overworld : y local = y Vanilla + 64.
        assert_eq!(Dimension::Overworld.min_y(), -64);
        assert_eq!(Dimension::Overworld.to_local_y(-64), 0, "bas du monde");
        assert_eq!(Dimension::Overworld.to_local_y(0), 64, "surface +64");
        assert_eq!(Dimension::Overworld.to_local_y(319), 383, "toit");
        assert_eq!(Dimension::Overworld.to_vanilla_y(131), 67);
        // Nether / End : min_y = 0, identité.
        assert_eq!(Dimension::Nether.to_local_y(64), 64);
        assert_eq!(Dimension::Nether.to_vanilla_y(64), 64);
        assert_eq!(Dimension::End.to_local_y(50), 50);
        assert_eq!(Dimension::End.to_vanilla_y(50), 50);
    }

    /// **Portail de sortie/retour de l'End** : le type de bloc traversé décide
    /// de la destination. `end_portal` → End depuis l'Overworld/le Nether,
    /// Overworld depuis l'End ; un portail d'obsidienne dans l'End ne mène
    /// nulle part.
    #[test]
    fn portal_destination_depends_on_portal_block() {
        // Portail d'obsidienne.
        assert_eq!(
            Dimension::Overworld.portal_destination_for(false),
            Some(Dimension::Nether)
        );
        assert_eq!(
            Dimension::Nether.portal_destination_for(false),
            Some(Dimension::Overworld)
        );
        assert_eq!(Dimension::End.portal_destination_for(false), None);

        // Bloc `end_portal`.
        assert_eq!(
            Dimension::Overworld.portal_destination_for(true),
            Some(Dimension::End)
        );
        assert_eq!(
            Dimension::Nether.portal_destination_for(true),
            Some(Dimension::End)
        );
        assert_eq!(
            Dimension::End.portal_destination_for(true),
            Some(Dimension::Overworld)
        );
    }

    /// **End** (P8) : paramètres de `dimension/the_end.json` +
    /// `noise_settings/end.json` (`min_y` 0, hauteur 128 du bruit, 256 du
    /// `DimensionType`), pas de skylight, pas de carver, échelle ×1, et le
    /// portail de sortie renvoie à l'Overworld.
    #[test]
    fn end_dimension_parameters() {
        assert_eq!(Dimension::End.dir_name(), "end");
        assert_eq!(Dimension::End.key(), "minecraft:the_end");
        assert_eq!(Dimension::End.noise_settings(), "end");
        assert_eq!(Dimension::End.biome_preset(), "the_end");
        assert_eq!(Dimension::End.carvers(), &[] as &[&str]);
        assert!(
            !Dimension::End.has_skylight(),
            "the_end : has_skylight = false"
        );
        assert_eq!(Dimension::End.portal_scale(), 1.0);
        assert_eq!(Dimension::End.portal_destination(), Dimension::Overworld);
        assert_eq!(Dimension::End.min_y(), 0);
        assert_eq!(Dimension::End.height(), 256);
        // `EndEffects.forceBrightLightmap = true` : pleine luminosité ambiante.
        assert_eq!(Dimension::End.ambient_light(), 1.0);
        // Distinct de l'Overworld et du Nether (clé de cache du générateur).
        assert_ne!(Dimension::End, Dimension::Overworld);
        assert_ne!(Dimension::End, Dimension::Nether);
    }

    /// Brouillard de l'End : `fog_color` des biomes (`0xA080A0`) × 0.15
    /// (`EndEffects.getBrightnessDependentFogColor`).
    #[test]
    fn end_fog_is_dark_purple() {
        let [r, g, b] = end_fog_color();
        assert!((r - 0.094_117_65).abs() < 1e-6, "rouge {r}");
        assert!((g - 0.075_294_12).abs() < 1e-6, "vert {g}");
        assert!((b - 0.094_117_65).abs() < 1e-6, "bleu {b}");
        assert!(r > g && b > g, "violet sombre (rouge = bleu > vert)");
        assert!(r < 0.2, "brouillard sombre");
        assert_eq!(end_clear_color(), end_fog_color());
    }

    /// Le brouillard du Nether est le rouge sombre du biome `nether_wastes`
    /// (`0x330808`), constant (aucun ciel dans le Nether).
    #[test]
    fn nether_fog_is_dark_red() {
        let [r, g, b] = nether_fog_color();
        assert!((r - 0.2).abs() < 1e-6);
        assert!((g - 0.031_372_55).abs() < 1e-6);
        assert!((b - 0.031_372_55).abs() < 1e-6);
        assert!(r > g && r > b, "brouillard rouge sombre");
        assert_eq!(nether_clear_color(), nether_fog_color());
    }
}
