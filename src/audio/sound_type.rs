// audio/sound_type.rs - Table `SoundType` Vanilla (1.20.1) et mapping bloc → type
//
// Vanilla associe à chaque bloc un `SoundType` (nom + volume/pitch + cinq
// `SoundEvent` : casse, pas, pose, coup, chute). Les fichiers `.ogg` correspondants sont ceux
// de `assets/minecraft/sounds/` (`dig/…` pour la casse **et** la pose, `step/…`
// pour les pas) — les listes de ce module sont recopiées du `sounds.json`
// Vanilla 1.20.1, y compris le nombre de variantes (4 à 14 selon le type).
//
// Le mapping bloc → type se fait **par motifs de nom** : `blocks.json` de
// Prismarine n'expose pas de champ `sound` et le moteur ne dispose que du nom
// de bloc (`minecraft_data::block_name`), pas de la table Mojang. Les cas
// particuliers Vanilla sont listés explicitement ; les motifs généraux suivent
// le matériau du nom (approximation documentée, signalée par « ≈ »), et le
// repli par défaut est `STONE` — le type par défaut de
// `BlockBehaviour.Properties` en Vanilla.
use crate::audio::synth::Material;

/// Un `SoundType` Vanilla : trois listes de fichiers (`sans extension`) et les
/// paramètres de lecture (`volume`/`pitch` du type, cf. `SoundType.java`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundType {
    /// Nom Vanilla du type (`"stone"`, `"grass"`, `"lily_pad"`…).
    pub name: &'static str,
    /// Groupe `sounds.json` du type (`block.stone`, `block.grass`…).
    pub group: &'static str,
    /// Volume Vanilla du type (`SoundType.volume`).
    pub volume: f32,
    /// Pitch Vanilla du type (`SoundType.pitch`, ex. 1.5 pour le métal).
    pub pitch: f32,
    /// Fichiers de casse (`block.<type>.break`, sans extension).
    pub break_files: &'static [&'static str],
    /// Fichiers de pas (`block.<type>.step`).
    pub step_files: &'static [&'static str],
    /// Fichiers de pose (`block.<type>.place`).
    pub place_files: &'static [&'static str],
    /// Timbre de la synthèse de secours (aucun `.ogg` présent).
    pub synth: Material,
}

/// Action jouée sur un bloc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockAction {
    /// Casse.
    Break,
    /// Coup pendant le minage.
    Hit,
    /// Pas.
    Step,
    /// Pose.
    Place,
    /// Chute sur un bloc (`LivingEntity.playBlockFallSound` : volume ×0,5,
    /// pitch ×0,75, `SoundEvents.<TYPE>_FALL`).
    Fall,
}

impl SoundType {
    /// Type muet (air, fluides : sons gérés par les événements d'eau/lave).
    pub fn is_silent(&self) -> bool {
        self.synth == Material::None
    }

    /// Fichiers d'une action : `hit` (coup pendant le minage) réutilise les
    /// pas, comme Vanilla (`SoundEvents.<TYPE>_HIT` = fichiers `step/…`).
    pub fn files(&self, action: BlockAction) -> &'static [&'static str] {
        match action {
            BlockAction::Break => self.break_files,
            BlockAction::Step | BlockAction::Hit => self.step_files,
            BlockAction::Place => self.place_files,
            BlockAction::Fall => self.fall_files(),
        }
    }

    /// Groupe `sounds.json` du son de chute (`SoundType.getFallSound()`).
    /// La plupart des types réutilisent leur groupe `block.<type>` ; les
    /// exceptions Vanilla de `SoundType.java` sont explicites.
    pub fn fall_group(&self) -> &'static str {
        match self.name {
            "empty" => "block.empty",
            "lily_pad" => "block.big_dripleaf",
            "sweet_berry_bush" | "crop" => "block.grass",
            "nether_wart" => "block.stone",
            "small_amethyst_bud" => "block.amethyst_cluster",
            _ => self.group,
        }
    }

    /// Fichiers `block.<type>.fall` (`sounds.json` 1.20.1). Égaux aux fichiers
    /// de pas pour la majorité des types ; les trois exceptions de la liste de
    /// variantes (fongus muet, lianes pleureuses en `roots/break*`, ambre sans
    /// `step13`) sont reprises telles quelles.
    pub fn fall_files(&self) -> &'static [&'static str] {
        const WEEPING_VINES_FALL: &[&str] = &[
            "block/roots/break1",
            "block/roots/break2",
            "block/roots/break3",
            "block/roots/break4",
            "block/roots/break5",
            "block/roots/break6",
        ];
        const AMETHYST_FALL: &[&str] = &[
            "block/amethyst/step1",
            "block/amethyst/step2",
            "block/amethyst/step3",
            "block/amethyst/step4",
            "block/amethyst/step5",
            "block/amethyst/step6",
            "block/amethyst/step7",
            "block/amethyst/step8",
            "block/amethyst/step9",
            "block/amethyst/step10",
            "block/amethyst/step11",
            "block/amethyst/step12",
            "block/amethyst/step14",
        ];
        match self.name {
            "empty" | "fungus" => &[],
            "weeping_vines" => WEEPING_VINES_FALL,
            "amethyst_block" | "amethyst_cluster" | "small_amethyst_bud" => AMETHYST_FALL,
            _ => self.step_files,
        }
    }
}

/// Table dense `id de bloc → SoundType` (construite une seule fois après
/// chargement des données Prismarine) : évite de rejouer le matching de
/// chaînes de [`for_name`] à chaque son de bloc (pas, casse, pose, coup).
static SOUND_TYPE_TABLE: std::sync::OnceLock<Box<[SoundType]>> = std::sync::OnceLock::new();

/// Type de son Vanilla d'un **bloc** (`id` du registre `blocks.json`).
///
/// Repli : si les données Prismarine ne sont pas chargées (`block_name` →
/// `"unknown"`) ou si le nom est inconnu, `STONE` est renvoyé.
pub fn for_block(id: u16) -> SoundType {
    if let Some(table) = SOUND_TYPE_TABLE.get() {
        return table
            .get(id as usize)
            .copied()
            .unwrap_or_else(|| for_name(crate::minecraft_data::block_name(id)));
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 || crate::minecraft_data::block_name(0) == "unknown" {
        return for_name(crate::minecraft_data::block_name(id));
    }
    let table = SOUND_TYPE_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| for_name(crate::minecraft_data::block_name(b as u16)))
            .collect()
    });
    table
        .get(id as usize)
        .copied()
        .unwrap_or_else(|| for_name(crate::minecraft_data::block_name(id)))
}

/// Type de son Vanilla d'un **nom de bloc** (`"oak_planks"`, `"dirt"`…).
pub fn for_name(name: &str) -> SoundType {
    if name.is_empty() || name == "unknown" {
        return STONE;
    }
    let n = name;

    // ── 1. Cas particuliers (le son ne suit pas le matériau du nom) ──────────
    match n {
        // Air / fluides / blocs techniques : aucun son (`EMPTY`).
        "air" | "void_air" | "cave_air" | "water" | "lava" | "bubble_column" | "moving_piston"
        | "piston_head" | "light" | "barrier" | "structure_void" => return EMPTY,
        // Le cactus sonne « laine » en Vanilla (`CactusBlock` : `SoundType.WOOL`).
        "cactus" => return WOOL,
        "snow" | "snow_block" => return SNOW,
        "powder_snow" => return POWDER_SNOW,
        "suspicious_sand" => return SUSPICIOUS_SAND,
        "suspicious_gravel" => return SUSPICIOUS_GRAVEL,
        "glass" | "glass_pane" | "tinted_glass" | "beacon" | "glowstone" | "sea_lantern"
        | "redstone_lamp" | "frosted_ice" => return GLASS,
        "anvil" | "chipped_anvil" | "damaged_anvil" => return ANVIL,
        "slime_block" => return SLIME_BLOCK,
        "honey_block" => return HONEY_BLOCK,
        "lily_pad" => return LILY_PAD,
        "ladder" => return LADDER,
        "chain" => return CHAIN,
        "lantern" | "soul_lantern" => return LANTERN,
        "bamboo" => return BAMBOO,
        "scaffolding" => return SCAFFOLDING,
        "vine" => return VINE,
        "nether_wart" => return NETHER_WART,
        "soul_sand" => return SOUL_SAND,
        "soul_soil" => return SOUL_SOIL,
        "netherrack" => return NETHERRACK,
        "bone_block" => return BONE_BLOCK,
        "netherite_block" => return NETHERITE_BLOCK,
        "ancient_debris" => return ANCIENT_DEBRIS,
        "lodestone" => return LODESTONE,
        "basalt" | "smooth_basalt" | "polished_basalt" => return BASALT,
        "nether_bricks" => return NETHER_BRICKS,
        "obsidian" | "crying_obsidian" => return STONE,
        "big_dripleaf" | "small_dripleaf" => return PLANTS,
        "spore_blossom" => return SPORE_BLOSSOM,
        "hanging_roots" => return HANGING_ROOTS,
        "mud" => return MUD,
        "packed_mud" => return PACKED_MUD,
        "mud_bricks" => return MUD_BRICKS,
        "muddy_mangrove_roots" => return MUD,
        "mangrove_roots" => return ROOTS,
        "moss_block" | "moss_carpet" => return MOSS,
        "pink_petals" => return PINK_PETALS,
        "glow_lichen" => return MOSS,
        "deepslate" | "cobbled_deepslate" | "polished_deepslate" | "deepslate_bricks"
        | "deepslate_tiles" | "chiseled_deepslate" | "infested_deepslate" => return DEEPSLATE,
        "tuff" => return TUFF,
        "calcite" => return CALCITE,
        "dripstone_block" => return DRIPSTONE_BLOCK,
        "pointed_dripstone" => return POINTED_DRIPSTONE,
        "amethyst_block" | "budding_amethyst" => return AMETHYST_BLOCK,
        "amethyst_cluster" => return AMETHYST_CLUSTER,
        "small_amethyst_bud" | "medium_amethyst_bud" | "large_amethyst_bud" => return AMETHYST_BUD,
        "cobweb" => return VINE,
        "sweet_berry_bush" => return SWEET_BERRY_BUSH,
        // TNT : Vanilla `SoundType.GRASS` ; coffre de l'End : `STONE`.
        "tnt" => return GRASS,
        "ender_chest" => return STONE,
        // Bibliothèque sculptée / pot décoré : sons dédiés 1.20.1.
        "chiseled_bookshelf" => return CHISELED_BOOKSHELF,
        "decorated_pot" => return DECORATED_POT,
        // Chorus : Vanilla `SoundType.WOOD`.
        "chorus_flower" | "chorus_plant" => return WOOD,
        _ => {}
    }

    // ── 2. Cultures (`SoundType.CROP`) — avant les tiges et les plantes ─────
    if n.contains("wheat")
        || n.contains("carrots")
        || n.contains("potatoes")
        || n.contains("beetroots")
        || n.contains("torchflower_crop")
        || n.contains("pitcher_crop")
        || n.contains("melon_stem")
        || n.contains("pumpkin_stem")
        || n.contains("attached_melon")
        || n.contains("attached_pumpkin")
        || n.contains("cocoa")
        || n == "melon"
        || n == "pumpkin"
    {
        return CROP;
    }

    // ── 3. Sous-familles du Nether / des profondeurs ─────────────────────────
    if n.contains("nylium") {
        return NYLIUM;
    }
    if n.contains("shroomlight") {
        return SHROOMLIGHT;
    }
    if n.contains("_amethyst_bud") {
        return AMETHYST_BUD;
    }
    if n.contains("sculk_shrieker") {
        return SCULK_SHRIEKER;
    }
    if n.contains("sculk_vein") {
        return SCULK_VEIN;
    }
    if n.contains("sculk_sensor") || n.contains("sculk_catalyst") {
        return SCULK_CATALYST;
    }
    if n.contains("sculk") {
        return SCULK;
    }
    if n.contains("nether_ore")
        || n.contains("nether_gold_ore")
        || n.contains("nether_quartz_ore")
        || n.contains("gilded_blackstone")
    {
        return NETHER_ORE;
    }
    if n.contains("crimson_roots") || n.contains("warped_roots") {
        return ROOTS;
    }
    if n.contains("weeping_vines") || n.contains("twisting_vines") {
        return WEEPING_VINES;
    }
    if n.contains("cave_vines") {
        return CAVE_VINES;
    }
    if n.contains("nether_sprouts") {
        return NETHER_SPROUTS;
    }
    if n.contains("fungus") {
        return FUNGUS;
    }
    if n.contains("wart_block") {
        return WART_BLOCK;
    }
    if n.contains("_stem") || n.contains("_hyphae") {
        // Tiges/hyphae du Nether (Vanilla `SoundType.STEM`).
        return STEM;
    }
    if n.contains("roots") {
        return ROOTS;
    }

    // ── 4. Plantes / herbe / feuilles ────────────────────────────────────────
    if n.contains("kelp")
        || n.contains("seagrass")
        || n.contains("sea_pickle")
        || n.contains("sponge")
    {
        return PLANTS; // ≈ plantes aquatiques (Vanilla : `SoundType.GRASS`)
    }
    if n.contains("coral") {
        return CORAL_BLOCK; // blocs et plantes de corail (Vanilla `CORAL_BLOCK`)
    }
    if n == "grass_block"
        || n == "grass"
        || n == "fern"
        || n.contains("tall_grass")
        || n.contains("large_fern")
        || n.contains("dead_bush")
        || n.contains("sugar_cane")
    {
        return GRASS;
    }
    if n.ends_with("_leaves")
        || n.contains("sapling")
        || n.contains("mushroom")
        || n.contains("flower")
        || n.contains("dandelion")
        || n.contains("poppy")
        || n.contains("orchid")
        || n.contains("allium")
        || n.contains("bluet")
        || n.contains("tulip")
        || n.contains("daisy")
        || n.contains("cornflower")
        || n.contains("lilac")
        || n.contains("rose_bush")
        || n.contains("peony")
        || n.contains("sunflower")
        || n.contains("petal")
        || n.contains("lichen")
        || n.contains("lily")
        || n.contains("vine")
        || n.contains("bush")
        || n.contains("berry")
        || n.contains("hay")
        || n.contains("dried_kelp")
    {
        // ≈ feuilles/fleurs/fruits (Vanilla : `GRASS`, `VINE`, `AZALEA`…).
        return PLANTS;
    }

    // ── 5. Laine et tapis (Vanilla `SoundType.WOOL`).
    if n.contains("wool") || n.contains("carpet") {
        return WOOL;
    }

    // ── 6. Torches et blocs utilitaires en bois (Vanilla `SoundType.WOOD`) ──
    if n.contains("torch") && !n.contains("torchflower") {
        return WOOD;
    }
    if n.ends_with("_bed") {
        return WOOD; // lits (Vanilla : `SoundType.WOOD`)
    }
    if n.ends_with("_hanging_sign") {
        if n.starts_with("bamboo_") {
            return BAMBOO_WOOD_HANGING_SIGN;
        }
        if n.starts_with("crimson_") || n.starts_with("warped_") {
            return NETHER_WOOD_HANGING_SIGN;
        }
        if n.starts_with("cherry_") {
            return CHERRY_WOOD_HANGING_SIGN;
        }
        return HANGING_SIGN;
    }
    if n.contains("sign") {
        return WOOD; // panneaux droits/muraux (`SignBlock` : `SoundType.WOOD`)
    }
    if n.contains("crafting_table")
        || n.contains("cartography_table")
        || n.contains("fletching_table")
        || n.contains("smithing_table")
        || n.contains("loom")
        || n.contains("chest")
        || n.contains("barrel")
        || n.contains("bookshelf")
        || n.contains("lectern")
        || n.contains("composter")
        || n.contains("note_block")
        || n.contains("jukebox")
        || n.contains("campfire")
        || n.contains("beehive")
        || n.contains("bee_nest")
    {
        return WOOD;
    }

    // ── 7. Bois (planches, bûches, escaliers, dalles, clôtures, portes…) ────
    if is_wood_name(n) {
        return WOOD;
    }

    // ── 8. Minerais : `STONE` en Vanilla, sauf le cuivre (`COPPER`) — cette
    //     règle passe **avant** le métal (`gold_ore` est un minerai, pas un
    //     bloc de métal).
    if n.ends_with("_ore") {
        if n.contains("copper") {
            return COPPER;
        }
        return STONE;
    }

    // ── 9. Métal (fer, or, cuivre, chaînes, rails, chaudrons…) ──────────────
    if n.contains("iron")
        || n.contains("gold")
        || n.contains("copper")
        || n.contains("chain")
        || n.contains("anvil")
        || n.contains("rail")
        || n.contains("cauldron")
        || n.contains("hopper")
        || n.contains("bell")
        || n.contains("lodestone")
        || n.contains("netherite")
        || n.contains("lightning_rod")
    {
        if n.contains("copper") {
            return COPPER;
        }
        return METAL;
    }

    // ── 10. Sable / gravier / terre ─────────────────────────────────────────
    if n.contains("sand") && !n.contains("sandstone") {
        return SAND;
    }
    if n.contains("gravel")
        || n.contains("dirt")
        || n.contains("farmland")
        || n.contains("podzol")
        || n.contains("mycelium")
        || n.contains("clay")
    {
        return GRAVEL; // ≈ terre/argile (Vanilla : `GRAVEL` pour la terre)
    }

    // ── 11. Repli Vanilla : pierre (briques, moellons, quartz…) ─────────────
    STONE
}

/// Essence de bois Vanilla (`oak_planks`, `spruce_stairs`, `crimson_stem`…).
fn is_wood_name(name: &str) -> bool {
    const WOODS: &[&str] = &[
        "oak", "spruce", "birch", "jungle", "acacia", "mangrove", "cherry", "bamboo", "crimson",
        "warped", "pale_oak",
    ];
    if name.contains("nether_brick") || name.contains("leaves") || name.contains("sapling") {
        return false; // feuilles/pousses : pas du bois de construction
    }
    WOODS.iter().any(|w| name.contains(w))
}
/// Aucun son (air, fluides — gérés par les événements d'eau/lave).
/// `block.empty.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const EMPTY: SoundType = SoundType {
    name: "empty",
    group: "block.empty",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[],
    step_files: &[],
    place_files: &[],
    synth: Material::None,
};
/// `block.wood.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const WOOD: SoundType = SoundType {
    name: "wood",
    group: "block.wood",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/wood1", "dig/wood2", "dig/wood3", "dig/wood4"],
    step_files: &[
        "step/wood1",
        "step/wood2",
        "step/wood3",
        "step/wood4",
        "step/wood5",
        "step/wood6",
    ],
    place_files: &["dig/wood1", "dig/wood2", "dig/wood3", "dig/wood4"],
    synth: Material::Wood,
};
/// `block.hanging_sign.*` (Vanilla `SoundType.HANGING_SIGN`, bois courants).
pub const HANGING_SIGN: SoundType = SoundType {
    name: "hanging_sign",
    group: "block.hanging_sign",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/hanging_sign/break1",
        "block/hanging_sign/break2",
        "block/hanging_sign/break3",
        "block/hanging_sign/break4",
    ],
    step_files: &[
        "block/hanging_sign/step1",
        "block/hanging_sign/step2",
        "block/hanging_sign/step3",
        "block/hanging_sign/step4",
    ],
    place_files: &[
        "block/hanging_sign/break1",
        "block/hanging_sign/break2",
        "block/hanging_sign/break3",
        "block/hanging_sign/break4",
    ],
    synth: Material::Wood,
};
/// `block.nether_wood_hanging_sign.*` (`SoundType.NETHER_WOOD_HANGING_SIGN`).
pub const NETHER_WOOD_HANGING_SIGN: SoundType = SoundType {
    name: "nether_wood_hanging_sign",
    group: "block.nether_wood_hanging_sign",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/nether_wood_hanging_sign/break1",
        "block/nether_wood_hanging_sign/break2",
        "block/nether_wood_hanging_sign/break3",
        "block/nether_wood_hanging_sign/break4",
    ],
    step_files: &[
        "block/nether_wood_hanging_sign/step1",
        "block/nether_wood_hanging_sign/step2",
        "block/nether_wood_hanging_sign/step3",
        "block/nether_wood_hanging_sign/step4",
    ],
    place_files: &[
        "block/nether_wood_hanging_sign/break1",
        "block/nether_wood_hanging_sign/break2",
        "block/nether_wood_hanging_sign/break3",
        "block/nether_wood_hanging_sign/break4",
    ],
    synth: Material::Wood,
};
/// `block.bamboo_wood_hanging_sign.*` (`SoundType.BAMBOO_WOOD_HANGING_SIGN`).
pub const BAMBOO_WOOD_HANGING_SIGN: SoundType = SoundType {
    name: "bamboo_wood_hanging_sign",
    group: "block.bamboo_wood_hanging_sign",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/bamboo_wood_hanging_sign/break1",
        "block/bamboo_wood_hanging_sign/break2",
        "block/bamboo_wood_hanging_sign/break3",
        "block/bamboo_wood_hanging_sign/break4",
    ],
    step_files: &[
        "block/bamboo_wood_hanging_sign/step1",
        "block/bamboo_wood_hanging_sign/step2",
        "block/bamboo_wood_hanging_sign/step3",
        "block/bamboo_wood_hanging_sign/step4",
    ],
    place_files: &[
        "block/bamboo_wood_hanging_sign/break1",
        "block/bamboo_wood_hanging_sign/break2",
        "block/bamboo_wood_hanging_sign/break3",
        "block/bamboo_wood_hanging_sign/break4",
    ],
    synth: Material::Wood,
};
/// `block.cherry_wood_hanging_sign.*` (`SoundType.CHERRY_WOOD_HANGING_SIGN`).
pub const CHERRY_WOOD_HANGING_SIGN: SoundType = SoundType {
    name: "cherry_wood_hanging_sign",
    group: "block.cherry_wood_hanging_sign",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/cherry_wood_hanging_sign/break1",
        "block/cherry_wood_hanging_sign/break2",
        "block/cherry_wood_hanging_sign/break3",
        "block/cherry_wood_hanging_sign/break4",
    ],
    step_files: &[
        "block/cherry_wood_hanging_sign/step1",
        "block/cherry_wood_hanging_sign/step2",
        "block/cherry_wood_hanging_sign/step3",
        "block/cherry_wood_hanging_sign/step4",
    ],
    place_files: &[
        "block/cherry_wood_hanging_sign/break1",
        "block/cherry_wood_hanging_sign/break2",
        "block/cherry_wood_hanging_sign/break3",
        "block/cherry_wood_hanging_sign/break4",
    ],
    synth: Material::Wood,
};
/// `block.gravel.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const GRAVEL: SoundType = SoundType {
    name: "gravel",
    group: "block.gravel",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/gravel1", "dig/gravel2", "dig/gravel3", "dig/gravel4"],
    step_files: &[
        "step/gravel1",
        "step/gravel2",
        "step/gravel3",
        "step/gravel4",
    ],
    place_files: &["dig/gravel1", "dig/gravel2", "dig/gravel3", "dig/gravel4"],
    synth: Material::Gravel,
};
/// `block.grass.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const GRASS: SoundType = SoundType {
    name: "grass",
    group: "block.grass",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/grass1", "dig/grass2", "dig/grass3", "dig/grass4"],
    step_files: &[
        "step/grass1",
        "step/grass2",
        "step/grass3",
        "step/grass4",
        "step/grass5",
        "step/grass6",
    ],
    place_files: &["dig/grass1", "dig/grass2", "dig/grass3", "dig/grass4"],
    synth: Material::Plant,
};
/// Alias de `GRASS` : Vanilla n'a pas de type dédié aux plantes (herbe/fleurs/feuilles) — mêmes fichiers.
/// `block.grass.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const PLANTS: SoundType = SoundType {
    name: "plants",
    group: "block.grass",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/grass1", "dig/grass2", "dig/grass3", "dig/grass4"],
    step_files: &[
        "step/grass1",
        "step/grass2",
        "step/grass3",
        "step/grass4",
        "step/grass5",
        "step/grass6",
    ],
    place_files: &["dig/grass1", "dig/grass2", "dig/grass3", "dig/grass4"],
    synth: Material::Plant,
};
/// `SoundType.LILY_PAD` : casse/pas/coup = `block.big_dripleaf.*`,
/// pose = `block.lily_pad.place` (mapping MCP `SoundType.java`).
pub const LILY_PAD: SoundType = SoundType {
    name: "lily_pad",
    group: "block.lily_pad",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/big_dripleaf/break1",
        "block/big_dripleaf/break2",
        "block/big_dripleaf/break3",
        "block/big_dripleaf/break4",
        "block/big_dripleaf/break5",
        "block/big_dripleaf/break6",
    ],
    step_files: &[
        "block/big_dripleaf/step1",
        "block/big_dripleaf/step2",
        "block/big_dripleaf/step3",
        "block/big_dripleaf/step4",
        "block/big_dripleaf/step5",
        "block/big_dripleaf/step6",
    ],
    place_files: &[
        "block/waterlily/place1",
        "block/waterlily/place2",
        "block/waterlily/place3",
        "block/waterlily/place4",
    ],
    synth: Material::Plant,
};
/// `block.stone.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const STONE: SoundType = SoundType {
    name: "stone",
    group: "block.stone",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    step_files: &[
        "step/stone1",
        "step/stone2",
        "step/stone3",
        "step/stone4",
        "step/stone5",
        "step/stone6",
    ],
    place_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    synth: Material::Stone,
};
/// `Metal` : pitch 1.5 (Vanilla).
/// `block.metal.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const METAL: SoundType = SoundType {
    name: "metal",
    group: "block.metal",
    volume: 1.0,
    pitch: 1.5,
    break_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    step_files: &[
        "step/stone1",
        "step/stone2",
        "step/stone3",
        "step/stone4",
        "step/stone5",
        "step/stone6",
    ],
    place_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    synth: Material::Metal,
};
/// `block.glass.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const GLASS: SoundType = SoundType {
    name: "glass",
    group: "block.glass",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["random/glass1", "random/glass2", "random/glass3"],
    step_files: &[
        "step/stone1",
        "step/stone2",
        "step/stone3",
        "step/stone4",
        "step/stone5",
        "step/stone6",
    ],
    place_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    synth: Material::Glass,
};
/// `block.wool.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const WOOL: SoundType = SoundType {
    name: "wool",
    group: "block.wool",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/cloth1", "dig/cloth2", "dig/cloth3", "dig/cloth4"],
    step_files: &["step/cloth1", "step/cloth2", "step/cloth3", "step/cloth4"],
    place_files: &["dig/cloth1", "dig/cloth2", "dig/cloth3", "dig/cloth4"],
    synth: Material::Cloth,
};
/// `block.sand.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SAND: SoundType = SoundType {
    name: "sand",
    group: "block.sand",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/sand1", "dig/sand2", "dig/sand3", "dig/sand4"],
    step_files: &[
        "step/sand1",
        "step/sand2",
        "step/sand3",
        "step/sand4",
        "step/sand5",
    ],
    place_files: &["dig/sand1", "dig/sand2", "dig/sand3", "dig/sand4"],
    synth: Material::Sand,
};
/// `block.suspicious_sand.*` — casse/pose dédiées, pas = `step/…` (1.20.1).
pub const SUSPICIOUS_SAND: SoundType = SoundType {
    name: "suspicious_sand",
    group: "block.suspicious_sand",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/suspicious_sand/break1",
        "block/suspicious_sand/break2",
        "block/suspicious_sand/break3",
        "block/suspicious_sand/break4",
        "block/suspicious_sand/break5",
        "block/suspicious_sand/break6",
    ],
    step_files: &[
        "block/suspicious_sand/step1",
        "block/suspicious_sand/step2",
        "block/suspicious_sand/step3",
        "block/suspicious_sand/step4",
        "block/suspicious_sand/step5",
    ],
    place_files: &[
        "block/suspicious_sand/place1",
        "block/suspicious_sand/place2",
        "block/suspicious_sand/place3",
        "block/suspicious_sand/place4",
        "block/suspicious_sand/place5",
    ],
    synth: Material::Sand,
};
/// `block.suspicious_gravel.*` — casse/pose dédiées, pas = `step/…` (1.20.1).
pub const SUSPICIOUS_GRAVEL: SoundType = SoundType {
    name: "suspicious_gravel",
    group: "block.suspicious_gravel",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/suspicious_gravel/break1",
        "block/suspicious_gravel/break2",
        "block/suspicious_gravel/break3",
        "block/suspicious_gravel/break4",
        "block/suspicious_gravel/break5",
        "block/suspicious_gravel/break6",
    ],
    step_files: &[
        "block/suspicious_gravel/step1",
        "block/suspicious_gravel/step2",
        "block/suspicious_gravel/step3",
        "block/suspicious_gravel/step4",
    ],
    place_files: &[
        "block/suspicious_gravel/place1",
        "block/suspicious_gravel/place2",
        "block/suspicious_gravel/place3",
        "block/suspicious_gravel/place4",
    ],
    synth: Material::Sand,
};
/// `block.snow.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SNOW: SoundType = SoundType {
    name: "snow",
    group: "block.snow",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/snow1", "dig/snow2", "dig/snow3", "dig/snow4"],
    step_files: &["step/snow1", "step/snow2", "step/snow3", "step/snow4"],
    place_files: &["dig/snow1", "dig/snow2", "dig/snow3", "dig/snow4"],
    synth: Material::Snow,
};
/// `block.powder_snow.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const POWDER_SNOW: SoundType = SoundType {
    name: "powder_snow",
    group: "block.powder_snow",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/powder_snow/break1",
        "block/powder_snow/break2",
        "block/powder_snow/break3",
        "block/powder_snow/break4",
        "block/powder_snow/break5",
        "block/powder_snow/break6",
        "block/powder_snow/break7",
    ],
    step_files: &[
        "block/powder_snow/step1",
        "block/powder_snow/step2",
        "block/powder_snow/step3",
        "block/powder_snow/step4",
        "block/powder_snow/step5",
        "block/powder_snow/step6",
        "block/powder_snow/step7",
        "block/powder_snow/step8",
        "block/powder_snow/step9",
        "block/powder_snow/step10",
    ],
    place_files: &[
        "block/powder_snow/break1",
        "block/powder_snow/break2",
        "block/powder_snow/break3",
        "block/powder_snow/break4",
        "block/powder_snow/break5",
        "block/powder_snow/break6",
        "block/powder_snow/break7",
    ],
    synth: Material::Snow,
};
/// `block.ladder.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const LADDER: SoundType = SoundType {
    name: "ladder",
    group: "block.ladder",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/wood1", "dig/wood2", "dig/wood3", "dig/wood4"],
    step_files: &[
        "step/ladder1",
        "step/ladder2",
        "step/ladder3",
        "step/ladder4",
        "step/ladder5",
    ],
    place_files: &["dig/wood1", "dig/wood2", "dig/wood3", "dig/wood4"],
    synth: Material::Wood,
};
/// `Anvil` : volume 0.3 (Vanilla).
/// `block.anvil.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const ANVIL: SoundType = SoundType {
    name: "anvil",
    group: "block.anvil",
    volume: 0.3,
    pitch: 1.0,
    break_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    step_files: &[
        "step/stone1",
        "step/stone2",
        "step/stone3",
        "step/stone4",
        "step/stone5",
        "step/stone6",
    ],
    place_files: &["random/anvil_land"],
    synth: Material::Metal,
};
/// `block.slime_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SLIME_BLOCK: SoundType = SoundType {
    name: "slime_block",
    group: "block.slime_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "mob/slime/big1",
        "mob/slime/big2",
        "mob/slime/big3",
        "mob/slime/big4",
    ],
    step_files: &[
        "mob/slime/small1",
        "mob/slime/small2",
        "mob/slime/small3",
        "mob/slime/small4",
        "mob/slime/small5",
    ],
    place_files: &[
        "mob/slime/big1",
        "mob/slime/big2",
        "mob/slime/big3",
        "mob/slime/big4",
    ],
    synth: Material::Slime,
};
/// `block.honey_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const HONEY_BLOCK: SoundType = SoundType {
    name: "honey_block",
    group: "block.honey_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/honeyblock/break1",
        "block/honeyblock/break2",
        "block/honeyblock/break3",
        "block/honeyblock/break4",
        "block/honeyblock/break5",
    ],
    step_files: &[
        "block/honeyblock/step1",
        "block/honeyblock/step2",
        "block/honeyblock/step3",
        "block/honeyblock/step4",
        "block/honeyblock/step5",
    ],
    place_files: &[
        "block/honeyblock/break1",
        "block/honeyblock/break2",
        "block/honeyblock/break3",
        "block/honeyblock/break4",
        "block/honeyblock/break5",
    ],
    synth: Material::Slime,
};
/// `block.wet_grass.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const WET_GRASS: SoundType = SoundType {
    name: "wet_grass",
    group: "block.wet_grass",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "dig/wet_grass1",
        "dig/wet_grass2",
        "dig/wet_grass3",
        "dig/wet_grass4",
    ],
    step_files: &[
        "step/wet_grass1",
        "step/wet_grass2",
        "step/wet_grass3",
        "step/wet_grass4",
        "step/wet_grass5",
        "step/wet_grass6",
    ],
    place_files: &[
        "dig/wet_grass1",
        "dig/wet_grass2",
        "dig/wet_grass3",
        "dig/wet_grass4",
    ],
    synth: Material::Plant,
};
/// `block.coral_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const CORAL_BLOCK: SoundType = SoundType {
    name: "coral_block",
    group: "block.coral_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/coral1", "dig/coral2", "dig/coral3", "dig/coral4"],
    step_files: &[
        "step/coral1",
        "step/coral2",
        "step/coral3",
        "step/coral4",
        "step/coral5",
        "step/coral6",
    ],
    place_files: &["dig/coral1", "dig/coral2", "dig/coral3", "dig/coral4"],
    synth: Material::Stone,
};
/// `block.bamboo.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const BAMBOO: SoundType = SoundType {
    name: "bamboo",
    group: "block.bamboo",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/bamboo/place1",
        "block/bamboo/place2",
        "block/bamboo/place3",
        "block/bamboo/place4",
        "block/bamboo/place5",
        "block/bamboo/place6",
    ],
    step_files: &[
        "block/bamboo/step1",
        "block/bamboo/step2",
        "block/bamboo/step3",
        "block/bamboo/step4",
        "block/bamboo/step5",
        "block/bamboo/step6",
    ],
    place_files: &[
        "block/bamboo/place1",
        "block/bamboo/place2",
        "block/bamboo/place3",
        "block/bamboo/place4",
        "block/bamboo/place5",
        "block/bamboo/place6",
    ],
    synth: Material::Wood,
};
/// `block.scaffolding.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SCAFFOLDING: SoundType = SoundType {
    name: "scaffolding",
    group: "block.scaffolding",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/scaffold/place1",
        "block/scaffold/place2",
        "block/scaffold/place3",
        "block/scaffold/place4",
    ],
    step_files: &[
        "step/scaffold1",
        "step/scaffold2",
        "step/scaffold3",
        "step/scaffold4",
        "step/scaffold5",
        "step/scaffold6",
        "step/scaffold7",
    ],
    place_files: &[
        "block/scaffold/place1",
        "block/scaffold/place2",
        "block/scaffold/place3",
        "block/scaffold/place4",
    ],
    synth: Material::Wood,
};
/// `SoundType.SWEET_BERRY_BUSH` : casse/pose = `block.sweet_berry_bush.*`,
/// pas/coup = `block.grass.*` (mapping MCP `SoundType.java`).
pub const SWEET_BERRY_BUSH: SoundType = SoundType {
    name: "sweet_berry_bush",
    group: "block.sweet_berry_bush",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/sweet_berry_bush/break1",
        "block/sweet_berry_bush/break2",
        "block/sweet_berry_bush/break3",
        "block/sweet_berry_bush/break4",
    ],
    step_files: &[
        "step/grass1",
        "step/grass2",
        "step/grass3",
        "step/grass4",
        "step/grass5",
        "step/grass6",
    ],
    place_files: &[
        "block/sweet_berry_bush/place1",
        "block/sweet_berry_bush/place2",
        "block/sweet_berry_bush/place3",
        "block/sweet_berry_bush/place4",
        "block/sweet_berry_bush/place5",
        "block/sweet_berry_bush/place6",
    ],
    synth: Material::Plant,
};
/// `SoundType.CROP` : casse = `block.crop.break`, pas/coup = `block.grass.*`,
/// pose = `item.crop.plant` (mapping MCP `SoundType.java`).
pub const CROP: SoundType = SoundType {
    name: "crop",
    group: "block.crop",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/bamboo/sapling_place1",
        "block/bamboo/sapling_place2",
        "block/bamboo/sapling_place3",
        "block/bamboo/sapling_place4",
        "block/bamboo/sapling_place5",
        "block/bamboo/sapling_place6",
    ],
    step_files: &[
        "step/grass1",
        "step/grass2",
        "step/grass3",
        "step/grass4",
        "step/grass5",
        "step/grass6",
    ],
    place_files: &[
        "item/plant/crop1",
        "item/plant/crop2",
        "item/plant/crop3",
        "item/plant/crop4",
        "item/plant/crop5",
        "item/plant/crop6",
    ],
    synth: Material::Plant,
};
/// `block.vine.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const VINE: SoundType = SoundType {
    name: "vine",
    group: "block.vine",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/vine/break1",
        "block/vine/break2",
        "block/vine/break3",
        "block/vine/break4",
    ],
    step_files: &[
        "block/vine/climb1",
        "block/vine/climb2",
        "block/vine/climb3",
        "block/vine/climb4",
        "block/vine/climb5",
    ],
    place_files: &[
        "block/vine/break1",
        "block/vine/break2",
        "block/vine/break3",
        "block/vine/break4",
    ],
    synth: Material::Plant,
};
/// `block.cave_vines.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const CAVE_VINES: SoundType = SoundType {
    name: "cave_vines",
    group: "block.cave_vines",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/cave_vines/break1",
        "block/cave_vines/break2",
        "block/cave_vines/break3",
        "block/cave_vines/break4",
        "block/cave_vines/break5",
    ],
    step_files: &[
        "block/vine/climb1",
        "block/vine/climb2",
        "block/vine/climb3",
        "block/vine/climb4",
        "block/vine/climb5",
    ],
    place_files: &[
        "block/cave_vines/break1",
        "block/cave_vines/break2",
        "block/cave_vines/break3",
        "block/cave_vines/break4",
        "block/cave_vines/break5",
    ],
    synth: Material::Plant,
};
/// `SoundType.NETHER_WART` : casse = `block.nether_wart.break`, pas/coup =
/// `block.stone.*`, pose = `item.nether_wart.plant` (MCP `SoundType.java`).
pub const NETHER_WART: SoundType = SoundType {
    name: "nether_wart",
    group: "block.nether_wart",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "item/plant/netherwart1",
        "item/plant/netherwart2",
        "item/plant/netherwart3",
        "item/plant/netherwart4",
        "item/plant/netherwart5",
        "item/plant/netherwart6",
    ],
    step_files: &[
        "step/stone1",
        "step/stone2",
        "step/stone3",
        "step/stone4",
        "step/stone5",
        "step/stone6",
    ],
    place_files: &[
        "item/plant/netherwart1",
        "item/plant/netherwart2",
        "item/plant/netherwart3",
        "item/plant/netherwart4",
        "item/plant/netherwart5",
        "item/plant/netherwart6",
    ],
    synth: Material::Wood,
};
/// `block.lantern.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const LANTERN: SoundType = SoundType {
    name: "lantern",
    group: "block.lantern",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/lantern/break1",
        "block/lantern/break2",
        "block/lantern/break3",
        "block/lantern/break4",
        "block/lantern/break5",
        "block/lantern/break6",
    ],
    step_files: &[
        "block/lantern/break1",
        "block/lantern/break2",
        "block/lantern/break3",
        "block/lantern/break4",
        "block/lantern/break5",
        "block/lantern/break6",
    ],
    place_files: &[
        "block/lantern/place1",
        "block/lantern/place2",
        "block/lantern/place3",
        "block/lantern/place4",
        "block/lantern/place5",
        "block/lantern/place6",
    ],
    synth: Material::Metal,
};
/// `block.stem.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const STEM: SoundType = SoundType {
    name: "stem",
    group: "block.stem",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/stem/break1",
        "block/stem/break2",
        "block/stem/break3",
        "block/stem/break4",
        "block/stem/break5",
        "block/stem/break6",
    ],
    step_files: &[
        "block/stem/step1",
        "block/stem/step2",
        "block/stem/step3",
        "block/stem/step4",
        "block/stem/step5",
        "block/stem/step6",
    ],
    place_files: &[
        "block/stem/break1",
        "block/stem/break2",
        "block/stem/break3",
        "block/stem/break4",
        "block/stem/break5",
        "block/stem/break6",
    ],
    synth: Material::Wood,
};
/// `block.nylium.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const NYLIUM: SoundType = SoundType {
    name: "nylium",
    group: "block.nylium",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/nylium/break1",
        "block/nylium/break2",
        "block/nylium/break3",
        "block/nylium/break4",
        "block/nylium/break5",
        "block/nylium/break6",
    ],
    step_files: &[
        "block/nylium/step1",
        "block/nylium/step2",
        "block/nylium/step3",
        "block/nylium/step4",
        "block/nylium/step5",
        "block/nylium/step6",
    ],
    place_files: &[
        "block/nylium/break1",
        "block/nylium/break2",
        "block/nylium/break3",
        "block/nylium/break4",
        "block/nylium/break5",
        "block/nylium/break6",
    ],
    synth: Material::Plant,
};
/// `block.fungus.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const FUNGUS: SoundType = SoundType {
    name: "fungus",
    group: "block.fungus",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/fungus/break1",
        "block/fungus/break2",
        "block/fungus/break3",
        "block/fungus/break4",
        "block/fungus/break5",
        "block/fungus/break6",
    ],
    step_files: &[
        "item/plant/netherwart1",
        "item/plant/netherwart1",
        "item/plant/netherwart2",
        "item/plant/netherwart2",
        "item/plant/netherwart3",
        "item/plant/netherwart3",
        "item/plant/netherwart4",
        "item/plant/netherwart4",
        "item/plant/netherwart5",
        "item/plant/netherwart5",
        "item/plant/netherwart6",
        "item/plant/netherwart6",
    ],
    place_files: &[
        "block/fungus/break1",
        "block/fungus/break2",
        "block/fungus/break3",
        "block/fungus/break4",
        "block/fungus/break5",
        "block/fungus/break6",
    ],
    synth: Material::Wood,
};
/// `block.roots.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const ROOTS: SoundType = SoundType {
    name: "roots",
    group: "block.roots",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/roots/break1",
        "block/roots/break2",
        "block/roots/break3",
        "block/roots/break4",
        "block/roots/break5",
        "block/roots/break6",
    ],
    step_files: &[
        "block/roots/step1",
        "block/roots/step2",
        "block/roots/step3",
        "block/roots/step4",
        "block/roots/step5",
    ],
    place_files: &[
        "block/roots/break1",
        "block/roots/break2",
        "block/roots/break3",
        "block/roots/break4",
        "block/roots/break5",
        "block/roots/break6",
    ],
    synth: Material::Plant,
};
/// `block.shroomlight.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SHROOMLIGHT: SoundType = SoundType {
    name: "shroomlight",
    group: "block.shroomlight",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/shroomlight/break1",
        "block/shroomlight/break2",
        "block/shroomlight/break3",
        "block/shroomlight/break4",
        "block/shroomlight/break5",
    ],
    step_files: &[
        "block/shroomlight/step1",
        "block/shroomlight/step2",
        "block/shroomlight/step3",
        "block/shroomlight/step4",
        "block/shroomlight/step5",
        "block/shroomlight/step6",
    ],
    place_files: &[
        "block/shroomlight/break1",
        "block/shroomlight/break2",
        "block/shroomlight/break3",
        "block/shroomlight/break4",
        "block/shroomlight/break5",
    ],
    synth: Material::Plant,
};
/// `block.weeping_vines.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const WEEPING_VINES: SoundType = SoundType {
    name: "weeping_vines",
    group: "block.weeping_vines",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/roots/break1",
        "block/roots/break2",
        "block/roots/break3",
        "block/roots/break4",
        "block/roots/break5",
        "block/roots/break6",
    ],
    step_files: &[
        "block/roots/step1",
        "block/roots/step2",
        "block/roots/step3",
        "block/roots/step4",
        "block/roots/step5",
    ],
    place_files: &[
        "block/roots/break1",
        "block/roots/break2",
        "block/roots/break3",
        "block/roots/break4",
        "block/roots/break5",
        "block/roots/break6",
    ],
    synth: Material::Plant,
};
/// `block.soul_sand.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SOUL_SAND: SoundType = SoundType {
    name: "soul_sand",
    group: "block.soul_sand",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/soul_sand/break1",
        "block/soul_sand/break2",
        "block/soul_sand/break3",
        "block/soul_sand/break4",
        "block/soul_sand/break5",
        "block/soul_sand/break6",
        "block/soul_sand/break7",
        "block/soul_sand/break8",
        "block/soul_sand/break9",
    ],
    step_files: &[
        "block/soul_sand/step1",
        "block/soul_sand/step2",
        "block/soul_sand/step3",
        "block/soul_sand/step4",
        "block/soul_sand/step5",
    ],
    place_files: &[
        "block/soul_sand/break1",
        "block/soul_sand/break2",
        "block/soul_sand/break3",
        "block/soul_sand/break4",
        "block/soul_sand/break5",
        "block/soul_sand/break6",
        "block/soul_sand/break7",
        "block/soul_sand/break8",
        "block/soul_sand/break9",
    ],
    synth: Material::Sand,
};
/// `block.soul_soil.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SOUL_SOIL: SoundType = SoundType {
    name: "soul_soil",
    group: "block.soul_soil",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/soul_soil/break1",
        "block/soul_soil/break2",
        "block/soul_soil/break3",
        "block/soul_soil/break4",
        "block/soul_soil/break5",
        "block/soul_soil/break6",
    ],
    step_files: &[
        "block/soul_soil/step1",
        "block/soul_soil/step2",
        "block/soul_soil/step3",
        "block/soul_soil/step4",
        "block/soul_soil/step5",
    ],
    place_files: &[
        "block/soul_soil/break1",
        "block/soul_soil/break2",
        "block/soul_soil/break3",
        "block/soul_soil/break4",
        "block/soul_soil/break5",
        "block/soul_soil/break6",
    ],
    synth: Material::Gravel,
};
/// `block.basalt.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const BASALT: SoundType = SoundType {
    name: "basalt",
    group: "block.basalt",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/basalt/break1",
        "block/basalt/break2",
        "block/basalt/break3",
        "block/basalt/break4",
        "block/basalt/break5",
    ],
    step_files: &[
        "block/basalt/step1",
        "block/basalt/step2",
        "block/basalt/step3",
        "block/basalt/step4",
        "block/basalt/step5",
        "block/basalt/step6",
    ],
    place_files: &[
        "block/basalt/break1",
        "block/basalt/break2",
        "block/basalt/break3",
        "block/basalt/break4",
        "block/basalt/break5",
    ],
    synth: Material::Stone,
};
/// `block.wart_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const WART_BLOCK: SoundType = SoundType {
    name: "wart_block",
    group: "block.wart_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/netherwart/break1",
        "block/netherwart/break2",
        "block/netherwart/break3",
        "block/netherwart/break4",
        "block/netherwart/break5",
        "block/netherwart/break6",
    ],
    step_files: &[
        "block/netherwart/step1",
        "block/netherwart/step2",
        "block/netherwart/step3",
        "block/netherwart/step4",
        "block/netherwart/step5",
    ],
    place_files: &[
        "block/netherwart/break1",
        "block/netherwart/break2",
        "block/netherwart/break3",
        "block/netherwart/break4",
        "block/netherwart/break5",
        "block/netherwart/break6",
    ],
    synth: Material::Plant,
};
/// `block.netherrack.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const NETHERRACK: SoundType = SoundType {
    name: "netherrack",
    group: "block.netherrack",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/netherrack/break1",
        "block/netherrack/break2",
        "block/netherrack/break3",
        "block/netherrack/break4",
        "block/netherrack/break5",
        "block/netherrack/break6",
    ],
    step_files: &[
        "block/netherrack/step1",
        "block/netherrack/step2",
        "block/netherrack/step3",
        "block/netherrack/step4",
        "block/netherrack/step5",
        "block/netherrack/step6",
    ],
    place_files: &[
        "block/netherrack/break1",
        "block/netherrack/break2",
        "block/netherrack/break3",
        "block/netherrack/break4",
        "block/netherrack/break5",
        "block/netherrack/break6",
    ],
    synth: Material::Stone,
};
/// `block.nether_bricks.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const NETHER_BRICKS: SoundType = SoundType {
    name: "nether_bricks",
    group: "block.nether_bricks",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/nether_bricks/break1",
        "block/nether_bricks/break2",
        "block/nether_bricks/break3",
        "block/nether_bricks/break4",
        "block/nether_bricks/break5",
        "block/nether_bricks/break6",
    ],
    step_files: &[
        "block/nether_bricks/step1",
        "block/nether_bricks/step2",
        "block/nether_bricks/step3",
        "block/nether_bricks/step4",
        "block/nether_bricks/step5",
        "block/nether_bricks/step6",
    ],
    place_files: &[
        "block/nether_bricks/break1",
        "block/nether_bricks/break2",
        "block/nether_bricks/break3",
        "block/nether_bricks/break4",
        "block/nether_bricks/break5",
        "block/nether_bricks/break6",
    ],
    synth: Material::Stone,
};
/// `block.nether_sprouts.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const NETHER_SPROUTS: SoundType = SoundType {
    name: "nether_sprouts",
    group: "block.nether_sprouts",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/nether_sprouts/break1",
        "block/nether_sprouts/break2",
        "block/nether_sprouts/break3",
        "block/nether_sprouts/break4",
    ],
    step_files: &[
        "block/nether_sprouts/step1",
        "block/nether_sprouts/step2",
        "block/nether_sprouts/step3",
        "block/nether_sprouts/step4",
        "block/nether_sprouts/step5",
    ],
    place_files: &[
        "block/nether_sprouts/break1",
        "block/nether_sprouts/break2",
        "block/nether_sprouts/break3",
        "block/nether_sprouts/break4",
    ],
    synth: Material::Plant,
};
/// `block.nether_ore.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const NETHER_ORE: SoundType = SoundType {
    name: "nether_ore",
    group: "block.nether_ore",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/nether_ore/break1",
        "block/nether_ore/break2",
        "block/nether_ore/break3",
        "block/nether_ore/break4",
    ],
    step_files: &[
        "block/nether_ore/step1",
        "block/nether_ore/step2",
        "block/nether_ore/step3",
        "block/nether_ore/step4",
        "block/nether_ore/step5",
    ],
    place_files: &[
        "block/nether_ore/break1",
        "block/nether_ore/break2",
        "block/nether_ore/break3",
        "block/nether_ore/break4",
    ],
    synth: Material::Stone,
};
/// `block.bone_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const BONE_BLOCK: SoundType = SoundType {
    name: "bone_block",
    group: "block.bone_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/bone_block/break1",
        "block/bone_block/break2",
        "block/bone_block/break3",
        "block/bone_block/break4",
        "block/bone_block/break5",
    ],
    step_files: &[
        "block/bone_block/step1",
        "block/bone_block/step2",
        "block/bone_block/step3",
        "block/bone_block/step4",
        "block/bone_block/step5",
    ],
    place_files: &[
        "block/bone_block/break1",
        "block/bone_block/break2",
        "block/bone_block/break3",
        "block/bone_block/break4",
        "block/bone_block/break5",
    ],
    synth: Material::Stone,
};
/// `block.netherite_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const NETHERITE_BLOCK: SoundType = SoundType {
    name: "netherite_block",
    group: "block.netherite_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/netherite/break1",
        "block/netherite/break1",
        "block/netherite/break2",
        "block/netherite/break2",
        "block/netherite/break3",
        "block/netherite/break3",
        "block/netherite/break4",
        "block/netherite/break4",
    ],
    step_files: &[
        "block/netherite/step1",
        "block/netherite/step2",
        "block/netherite/step3",
        "block/netherite/step4",
        "block/netherite/step5",
        "block/netherite/step6",
    ],
    place_files: &[
        "block/netherite/break1",
        "block/netherite/break1",
        "block/netherite/break2",
        "block/netherite/break2",
        "block/netherite/break3",
        "block/netherite/break3",
        "block/netherite/break4",
        "block/netherite/break4",
    ],
    synth: Material::Metal,
};
/// `block.ancient_debris.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const ANCIENT_DEBRIS: SoundType = SoundType {
    name: "ancient_debris",
    group: "block.ancient_debris",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/ancient_debris/break1",
        "block/ancient_debris/break2",
        "block/ancient_debris/break3",
        "block/ancient_debris/break4",
        "block/ancient_debris/break5",
    ],
    step_files: &[
        "block/basalt/step1",
        "block/basalt/step2",
        "block/basalt/step3",
        "block/basalt/step4",
        "block/basalt/step5",
        "block/basalt/step6",
    ],
    place_files: &[
        "block/ancient_debris/break1",
        "block/ancient_debris/break2",
        "block/ancient_debris/break3",
        "block/ancient_debris/break4",
        "block/ancient_debris/break5",
    ],
    synth: Material::Stone,
};
/// `block.lodestone.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const LODESTONE: SoundType = SoundType {
    name: "lodestone",
    group: "block.lodestone",
    volume: 1.0,
    pitch: 1.0,
    break_files: &["dig/stone1", "dig/stone2", "dig/stone3", "dig/stone4"],
    step_files: &[
        "step/stone1",
        "step/stone2",
        "step/stone3",
        "step/stone4",
        "step/stone5",
        "step/stone6",
    ],
    place_files: &[
        "block/lodestone/place1",
        "block/lodestone/place2",
        "block/lodestone/place3",
        "block/lodestone/place4",
    ],
    synth: Material::Metal,
};
/// `block.chain.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const CHAIN: SoundType = SoundType {
    name: "chain",
    group: "block.chain",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/chain/break1",
        "block/chain/break2",
        "block/chain/break3",
        "block/chain/break4",
    ],
    step_files: &[
        "block/chain/step1",
        "block/chain/step2",
        "block/chain/step3",
        "block/chain/step4",
        "block/chain/step5",
        "block/chain/step6",
    ],
    place_files: &[
        "block/chain/break1",
        "block/chain/break2",
        "block/chain/break3",
        "block/chain/break4",
    ],
    synth: Material::Metal,
};
/// `block.candle.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const CANDLE: SoundType = SoundType {
    name: "candle",
    group: "block.candle",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/candle/break1",
        "block/candle/break2",
        "block/candle/break3",
        "block/candle/break4",
        "block/candle/break5",
    ],
    step_files: &[
        "block/candle/step1",
        "block/candle/step2",
        "block/candle/step3",
        "block/candle/step4",
        "block/candle/step5",
    ],
    place_files: &[
        "block/candle/break1",
        "block/candle/break2",
        "block/candle/break3",
        "block/candle/break4",
        "block/candle/break5",
    ],
    synth: Material::Cloth,
};
/// `block.amethyst_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const AMETHYST_BLOCK: SoundType = SoundType {
    name: "amethyst_block",
    group: "block.amethyst_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/amethyst/break1",
        "block/amethyst/break2",
        "block/amethyst/break3",
        "block/amethyst/break4",
    ],
    step_files: &[
        "block/amethyst/step1",
        "block/amethyst/step2",
        "block/amethyst/step3",
        "block/amethyst/step4",
        "block/amethyst/step5",
        "block/amethyst/step6",
        "block/amethyst/step7",
        "block/amethyst/step8",
        "block/amethyst/step9",
        "block/amethyst/step10",
        "block/amethyst/step11",
        "block/amethyst/step12",
        "block/amethyst/step13",
        "block/amethyst/step14",
    ],
    place_files: &[
        "block/amethyst/place1",
        "block/amethyst/place2",
        "block/amethyst/place3",
        "block/amethyst/place4",
    ],
    synth: Material::Glass,
};
/// `block.amethyst_cluster.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const AMETHYST_CLUSTER: SoundType = SoundType {
    name: "amethyst_cluster",
    group: "block.amethyst_cluster",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/amethyst_cluster/break1",
        "block/amethyst_cluster/break2",
        "block/amethyst_cluster/break3",
        "block/amethyst_cluster/break4",
    ],
    step_files: &[
        "block/amethyst/step1",
        "block/amethyst/step2",
        "block/amethyst/step3",
        "block/amethyst/step4",
        "block/amethyst/step5",
        "block/amethyst/step6",
        "block/amethyst/step7",
        "block/amethyst/step8",
        "block/amethyst/step9",
        "block/amethyst/step10",
        "block/amethyst/step11",
        "block/amethyst/step12",
        "block/amethyst/step13",
        "block/amethyst/step14",
    ],
    place_files: &[
        "block/amethyst_cluster/place1",
        "block/amethyst_cluster/place2",
        "block/amethyst_cluster/place3",
        "block/amethyst_cluster/place4",
    ],
    synth: Material::Glass,
};
/// `block.small_amethyst_bud.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const AMETHYST_BUD: SoundType = SoundType {
    name: "small_amethyst_bud",
    group: "block.small_amethyst_bud",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/amethyst_cluster/break1",
        "block/amethyst_cluster/break2",
        "block/amethyst_cluster/break3",
        "block/amethyst_cluster/break4",
    ],
    step_files: &[
        "block/amethyst/step1",
        "block/amethyst/step2",
        "block/amethyst/step3",
        "block/amethyst/step4",
        "block/amethyst/step5",
        "block/amethyst/step6",
        "block/amethyst/step7",
        "block/amethyst/step8",
        "block/amethyst/step9",
        "block/amethyst/step10",
        "block/amethyst/step11",
        "block/amethyst/step12",
        "block/amethyst/step13",
        "block/amethyst/step14",
    ],
    place_files: &[
        "block/amethyst_cluster/place1",
        "block/amethyst_cluster/place2",
        "block/amethyst_cluster/place3",
        "block/amethyst_cluster/place4",
    ],
    synth: Material::Glass,
};
/// `block.tuff.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const TUFF: SoundType = SoundType {
    name: "tuff",
    group: "block.tuff",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/tuff/break1",
        "block/tuff/break2",
        "block/tuff/break3",
        "block/tuff/break4",
    ],
    step_files: &[
        "block/tuff/step1",
        "block/tuff/step2",
        "block/tuff/step3",
        "block/tuff/step4",
        "block/tuff/step5",
        "block/tuff/step6",
    ],
    place_files: &[
        "block/tuff/break1",
        "block/tuff/break2",
        "block/tuff/break3",
        "block/tuff/break4",
    ],
    synth: Material::Stone,
};
/// `block.calcite.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const CALCITE: SoundType = SoundType {
    name: "calcite",
    group: "block.calcite",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/calcite/break1",
        "block/calcite/break2",
        "block/calcite/break3",
        "block/calcite/break4",
    ],
    step_files: &[
        "block/calcite/step1",
        "block/calcite/step2",
        "block/calcite/step3",
        "block/calcite/step4",
        "block/calcite/step5",
        "block/calcite/step6",
    ],
    place_files: &[
        "block/calcite/place1",
        "block/calcite/place2",
        "block/calcite/place3",
        "block/calcite/place4",
    ],
    synth: Material::Stone,
};
/// `block.dripstone_block.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const DRIPSTONE_BLOCK: SoundType = SoundType {
    name: "dripstone_block",
    group: "block.dripstone_block",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/dripstone/break1",
        "block/dripstone/break2",
        "block/dripstone/break3",
        "block/dripstone/break4",
        "block/dripstone/break5",
    ],
    step_files: &[
        "block/dripstone/step1",
        "block/dripstone/step2",
        "block/dripstone/step3",
        "block/dripstone/step4",
        "block/dripstone/step5",
        "block/dripstone/step6",
    ],
    place_files: &[
        "block/dripstone/break1",
        "block/dripstone/break2",
        "block/dripstone/break3",
        "block/dripstone/break4",
        "block/dripstone/break5",
    ],
    synth: Material::Stone,
};
/// `block.pointed_dripstone.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const POINTED_DRIPSTONE: SoundType = SoundType {
    name: "pointed_dripstone",
    group: "block.pointed_dripstone",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/dripstone/break1",
        "block/dripstone/break2",
        "block/dripstone/break3",
        "block/dripstone/break4",
        "block/dripstone/break5",
    ],
    step_files: &[
        "block/dripstone/step1",
        "block/dripstone/step2",
        "block/dripstone/step3",
        "block/dripstone/step4",
        "block/dripstone/step5",
        "block/dripstone/step6",
    ],
    place_files: &[
        "block/dripstone/break1",
        "block/dripstone/break2",
        "block/dripstone/break3",
        "block/dripstone/break4",
        "block/dripstone/break5",
    ],
    synth: Material::Stone,
};
/// `block.copper.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const COPPER: SoundType = SoundType {
    name: "copper",
    group: "block.copper",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/copper/break1",
        "block/copper/break2",
        "block/copper/break3",
        "block/copper/break4",
    ],
    step_files: &[
        "block/copper/step1",
        "block/copper/step2",
        "block/copper/step3",
        "block/copper/step4",
        "block/copper/step5",
        "block/copper/step6",
    ],
    place_files: &[
        "block/copper/break1",
        "block/copper/break2",
        "block/copper/break3",
        "block/copper/break4",
    ],
    synth: Material::Metal,
};
/// `block.spore_blossom.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SPORE_BLOSSOM: SoundType = SoundType {
    name: "spore_blossom",
    group: "block.spore_blossom",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/spore_blossom/break1",
        "block/spore_blossom/break2",
        "block/spore_blossom/break3",
        "block/spore_blossom/break4",
        "block/spore_blossom/break5",
    ],
    step_files: &[
        "block/spore_blossom/step1",
        "block/spore_blossom/step2",
        "block/spore_blossom/step3",
        "block/spore_blossom/step4",
        "block/spore_blossom/step5",
        "block/spore_blossom/step6",
    ],
    place_files: &[
        "block/spore_blossom/break1",
        "block/spore_blossom/break2",
        "block/spore_blossom/break3",
        "block/spore_blossom/break4",
        "block/spore_blossom/break5",
    ],
    synth: Material::Plant,
};
/// `block.azalea.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const AZALEA: SoundType = SoundType {
    name: "azalea",
    group: "block.azalea",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/azalea/break1",
        "block/azalea/break2",
        "block/azalea/break3",
        "block/azalea/break4",
        "block/azalea/break5",
        "block/azalea/break6",
    ],
    step_files: &[
        "block/azalea/step1",
        "block/azalea/step2",
        "block/azalea/step3",
        "block/azalea/step4",
        "block/azalea/step5",
        "block/azalea/step6",
    ],
    place_files: &[
        "block/azalea/break1",
        "block/azalea/break2",
        "block/azalea/break3",
        "block/azalea/break4",
        "block/azalea/break5",
        "block/azalea/break6",
    ],
    synth: Material::Plant,
};
/// `block.azalea_leaves.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const AZALEA_LEAVES: SoundType = SoundType {
    name: "azalea_leaves",
    group: "block.azalea_leaves",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/azalea_leaves/break1",
        "block/azalea_leaves/break1",
        "block/azalea_leaves/break2",
        "block/azalea_leaves/break2",
        "block/azalea_leaves/break3",
        "block/azalea_leaves/break3",
        "block/azalea_leaves/break4",
        "block/azalea_leaves/break4",
        "block/azalea_leaves/break5",
        "block/azalea_leaves/break5",
        "block/azalea_leaves/break6",
        "block/azalea_leaves/break6",
        "block/azalea_leaves/break7",
        "block/azalea_leaves/break7",
    ],
    step_files: &[
        "block/azalea_leaves/step1",
        "block/azalea_leaves/step2",
        "block/azalea_leaves/step3",
        "block/azalea_leaves/step4",
        "block/azalea_leaves/step5",
    ],
    place_files: &[
        "block/azalea_leaves/break1",
        "block/azalea_leaves/break1",
        "block/azalea_leaves/break2",
        "block/azalea_leaves/break2",
        "block/azalea_leaves/break3",
        "block/azalea_leaves/break3",
        "block/azalea_leaves/break4",
        "block/azalea_leaves/break4",
        "block/azalea_leaves/break5",
        "block/azalea_leaves/break5",
        "block/azalea_leaves/break6",
        "block/azalea_leaves/break6",
        "block/azalea_leaves/break7",
        "block/azalea_leaves/break7",
    ],
    synth: Material::Plant,
};
/// `block.moss.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const MOSS: SoundType = SoundType {
    name: "moss",
    group: "block.moss",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/moss/break1",
        "block/moss/break2",
        "block/moss/break3",
        "block/moss/break4",
        "block/moss/break5",
    ],
    step_files: &[
        "block/moss/step1",
        "block/moss/step2",
        "block/moss/step3",
        "block/moss/step4",
        "block/moss/step5",
        "block/moss/step6",
    ],
    place_files: &[
        "block/moss/break1",
        "block/moss/break2",
        "block/moss/break3",
        "block/moss/break4",
        "block/moss/break5",
    ],
    synth: Material::Plant,
};
/// `block.pink_petals.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const PINK_PETALS: SoundType = SoundType {
    name: "pink_petals",
    group: "block.pink_petals",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/cherry_leaves/break1",
        "block/cherry_leaves/break2",
        "block/cherry_leaves/break3",
        "block/cherry_leaves/break4",
        "block/cherry_leaves/break5",
    ],
    step_files: &[
        "block/cherry_leaves/step1",
        "block/cherry_leaves/step2",
        "block/cherry_leaves/step3",
        "block/cherry_leaves/step4",
        "block/cherry_leaves/step5",
    ],
    place_files: &[
        "block/cherry_leaves/break1",
        "block/cherry_leaves/break2",
        "block/cherry_leaves/break3",
        "block/cherry_leaves/break4",
        "block/cherry_leaves/break5",
    ],
    synth: Material::Plant,
};
/// `block.mud.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const MUD: SoundType = SoundType {
    name: "mud",
    group: "block.mud",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/mud/break1",
        "block/mud/break2",
        "block/mud/break3",
        "block/mud/break4",
        "block/mud/break5",
        "block/mud/break6",
    ],
    step_files: &[
        "block/mud/step1",
        "block/mud/step2",
        "block/mud/step3",
        "block/mud/step4",
        "block/mud/step5",
        "block/mud/step6",
    ],
    place_files: &[
        "block/mud/break1",
        "block/mud/break2",
        "block/mud/break3",
        "block/mud/break4",
        "block/mud/break5",
        "block/mud/break6",
    ],
    synth: Material::Gravel,
};
/// `block.mud_bricks.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
/// `block.chiseled_bookshelf.*` (Vanilla `SoundType.CHISELED_BOOKSHELF`).
pub const CHISELED_BOOKSHELF: SoundType = SoundType {
    name: "chiseled_bookshelf",
    group: "block.chiseled_bookshelf",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/chiseled_bookshelf/break1",
        "block/chiseled_bookshelf/break2",
        "block/chiseled_bookshelf/break3",
        "block/chiseled_bookshelf/break4",
        "block/chiseled_bookshelf/break5",
        "block/chiseled_bookshelf/break6",
    ],
    step_files: &[
        "block/chiseled_bookshelf/step1",
        "block/chiseled_bookshelf/step2",
        "block/chiseled_bookshelf/step3",
        "block/chiseled_bookshelf/step4",
        "block/chiseled_bookshelf/step5",
    ],
    place_files: &[
        "block/chiseled_bookshelf/break1",
        "block/chiseled_bookshelf/break2",
        "block/chiseled_bookshelf/break3",
        "block/chiseled_bookshelf/break4",
        "block/chiseled_bookshelf/break5",
        "block/chiseled_bookshelf/break6",
    ],
    synth: Material::Wood,
};
/// `block.decorated_pot.*` (Vanilla `SoundType.DECORATED_POT`).
pub const DECORATED_POT: SoundType = SoundType {
    name: "decorated_pot",
    group: "block.decorated_pot",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/decorated_pot/break1",
        "block/decorated_pot/break2",
        "block/decorated_pot/break3",
        "block/decorated_pot/break4",
    ],
    step_files: &[
        "block/decorated_pot/step1",
        "block/decorated_pot/step2",
        "block/decorated_pot/step3",
        "block/decorated_pot/step4",
        "block/decorated_pot/step5",
    ],
    place_files: &[
        "block/decorated_pot/break1",
        "block/decorated_pot/break2",
        "block/decorated_pot/break3",
        "block/decorated_pot/break4",
    ],
    synth: Material::Stone,
};
/// `SoundType.DECORATED_POT_CRACKED` : casse `shatter`, pas/pose/hit/fall du
/// pot normal (`SoundType` Vanilla).
pub const DECORATED_POT_CRACKED: SoundType = SoundType {
    name: "decorated_pot_cracked",
    group: "block.decorated_pot",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/decorated_pot/shatter1",
        "block/decorated_pot/shatter2",
        "block/decorated_pot/shatter3",
        "block/decorated_pot/shatter4",
        "block/decorated_pot/shatter5",
        "block/decorated_pot/shatter6",
    ],
    step_files: DECORATED_POT.step_files,
    place_files: DECORATED_POT.place_files,
    synth: Material::Stone,
};
pub const MUD_BRICKS: SoundType = SoundType {
    name: "mud_bricks",
    group: "block.mud_bricks",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/mud_bricks/break1",
        "block/mud_bricks/break2",
        "block/mud_bricks/break3",
        "block/mud_bricks/break4",
        "block/mud_bricks/break5",
        "block/mud_bricks/break6",
    ],
    step_files: &[
        "block/mud_bricks/step1",
        "block/mud_bricks/step2",
        "block/mud_bricks/step3",
        "block/mud_bricks/step4",
        "block/mud_bricks/step5",
        "block/mud_bricks/step6",
    ],
    place_files: &[
        "block/mud_bricks/break1",
        "block/mud_bricks/break2",
        "block/mud_bricks/break3",
        "block/mud_bricks/break4",
        "block/mud_bricks/break5",
        "block/mud_bricks/break6",
    ],
    synth: Material::Gravel,
};
/// `block.packed_mud.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const PACKED_MUD: SoundType = SoundType {
    name: "packed_mud",
    group: "block.packed_mud",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/packed_mud/break1",
        "block/packed_mud/break2",
        "block/packed_mud/break3",
        "block/packed_mud/break4",
        "block/packed_mud/break5",
        "block/packed_mud/break6",
    ],
    step_files: &[
        "block/packed_mud/step1",
        "block/packed_mud/step2",
        "block/packed_mud/step3",
        "block/packed_mud/step4",
        "block/packed_mud/step5",
        "block/packed_mud/step6",
    ],
    place_files: &[
        "block/packed_mud/break1",
        "block/packed_mud/break2",
        "block/packed_mud/break3",
        "block/packed_mud/break4",
        "block/packed_mud/break5",
        "block/packed_mud/break6",
    ],
    synth: Material::Gravel,
};
/// `block.hanging_roots.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const HANGING_ROOTS: SoundType = SoundType {
    name: "hanging_roots",
    group: "block.hanging_roots",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/hanging_roots/break1",
        "block/hanging_roots/break2",
        "block/hanging_roots/break3",
        "block/hanging_roots/break4",
    ],
    step_files: &[
        "block/hanging_roots/step1",
        "block/hanging_roots/step2",
        "block/hanging_roots/step3",
        "block/hanging_roots/step4",
        "block/hanging_roots/step5",
        "block/hanging_roots/step6",
    ],
    place_files: &[
        "block/hanging_roots/break1",
        "block/hanging_roots/break2",
        "block/hanging_roots/break3",
        "block/hanging_roots/break4",
    ],
    synth: Material::Plant,
};
/// `block.rooted_dirt.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const ROOTED_DIRT: SoundType = SoundType {
    name: "rooted_dirt",
    group: "block.rooted_dirt",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/rooted_dirt/break1",
        "block/rooted_dirt/break2",
        "block/rooted_dirt/break3",
        "block/rooted_dirt/break4",
    ],
    step_files: &[
        "block/rooted_dirt/step1",
        "block/rooted_dirt/step2",
        "block/rooted_dirt/step3",
        "block/rooted_dirt/step4",
        "block/rooted_dirt/step5",
        "block/rooted_dirt/step6",
    ],
    place_files: &[
        "block/rooted_dirt/break1",
        "block/rooted_dirt/break2",
        "block/rooted_dirt/break3",
        "block/rooted_dirt/break4",
    ],
    synth: Material::Gravel,
};
/// `block.deepslate.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const DEEPSLATE: SoundType = SoundType {
    name: "deepslate",
    group: "block.deepslate",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/deepslate/break1",
        "block/deepslate/break2",
        "block/deepslate/break3",
        "block/deepslate/break4",
    ],
    step_files: &[
        "block/deepslate/step1",
        "block/deepslate/step2",
        "block/deepslate/step3",
        "block/deepslate/step4",
        "block/deepslate/step5",
        "block/deepslate/step6",
    ],
    place_files: &[
        "block/deepslate/place1",
        "block/deepslate/place2",
        "block/deepslate/place3",
        "block/deepslate/place4",
        "block/deepslate/place5",
        "block/deepslate/place6",
    ],
    synth: Material::Stone,
};
/// `block.cherry_leaves.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const CHERRY_LEAVES: SoundType = SoundType {
    name: "cherry_leaves",
    group: "block.cherry_leaves",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/cherry_leaves/break1",
        "block/cherry_leaves/break2",
        "block/cherry_leaves/break3",
        "block/cherry_leaves/break4",
        "block/cherry_leaves/break5",
    ],
    step_files: &[
        "block/cherry_leaves/step1",
        "block/cherry_leaves/step2",
        "block/cherry_leaves/step3",
        "block/cherry_leaves/step4",
        "block/cherry_leaves/step5",
    ],
    place_files: &[
        "block/cherry_leaves/break1",
        "block/cherry_leaves/break2",
        "block/cherry_leaves/break3",
        "block/cherry_leaves/break4",
        "block/cherry_leaves/break5",
    ],
    synth: Material::Plant,
};
/// `block.sculk.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SCULK: SoundType = SoundType {
    name: "sculk",
    group: "block.sculk",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/sculk/break1",
        "block/sculk/break2",
        "block/sculk/break3",
        "block/sculk/break4",
        "block/sculk/break5",
        "block/sculk/break6",
        "block/sculk/break7",
        "block/sculk/break8",
        "block/sculk/break9",
        "block/sculk/break10",
        "block/sculk/break11",
        "block/sculk/break12",
        "block/sculk/break13",
        "block/sculk/break14",
    ],
    step_files: &[
        "block/sculk/step1",
        "block/sculk/step2",
        "block/sculk/step3",
        "block/sculk/step4",
        "block/sculk/step5",
        "block/sculk/step6",
    ],
    place_files: &[
        "block/sculk/place1",
        "block/sculk/place2",
        "block/sculk/place3",
        "block/sculk/place4",
        "block/sculk/place5",
    ],
    synth: Material::Cloth,
};
/// `block.sculk_catalyst.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SCULK_CATALYST: SoundType = SoundType {
    name: "sculk_catalyst",
    group: "block.sculk_catalyst",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/sculk_catalyst/break1",
        "block/sculk_catalyst/break2",
        "block/sculk_catalyst/break3",
        "block/sculk_catalyst/break4",
        "block/sculk_catalyst/break5",
        "block/sculk_catalyst/break6",
        "block/sculk_catalyst/break7",
        "block/sculk_catalyst/break8",
        "block/sculk_catalyst/break9",
        "block/sculk_catalyst/break10",
    ],
    step_files: &[
        "block/sculk_catalyst/step1",
        "block/sculk_catalyst/step2",
        "block/sculk_catalyst/step3",
        "block/sculk_catalyst/step4",
        "block/sculk_catalyst/step5",
        "block/sculk_catalyst/step6",
    ],
    place_files: &[
        "block/sculk_catalyst/place1",
        "block/sculk_catalyst/place2",
        "block/sculk_catalyst/place3",
        "block/sculk_catalyst/place4",
        "block/sculk_catalyst/place5",
    ],
    synth: Material::Cloth,
};
/// `block.sculk_vein.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SCULK_VEIN: SoundType = SoundType {
    name: "sculk_vein",
    group: "block.sculk_vein",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/sculk_vein/break1",
        "block/sculk_vein/break2",
        "block/sculk_vein/break3",
        "block/sculk_vein/break4",
        "block/sculk_vein/break5",
    ],
    step_files: &[
        "block/sculk/step1",
        "block/sculk/step2",
        "block/sculk/step3",
        "block/sculk/step4",
        "block/sculk/step5",
        "block/sculk/step6",
    ],
    place_files: &[
        "block/sculk_vein/break1",
        "block/sculk_vein/break2",
        "block/sculk_vein/break3",
        "block/sculk_vein/break4",
        "block/sculk_vein/break5",
    ],
    synth: Material::Cloth,
};
/// `block.sculk_shrieker.*` — casse = pose = `dig/…` (Vanilla `sounds.json`), pas = `step/…`.
pub const SCULK_SHRIEKER: SoundType = SoundType {
    name: "sculk_shrieker",
    group: "block.sculk_shrieker",
    volume: 1.0,
    pitch: 1.0,
    break_files: &[
        "block/sculk_shrieker/break1",
        "block/sculk_shrieker/break2",
        "block/sculk_shrieker/break3",
        "block/sculk_shrieker/break4",
        "block/sculk_shrieker/break5",
        "block/sculk_shrieker/break6",
    ],
    step_files: &[
        "block/sculk/step1",
        "block/sculk/step2",
        "block/sculk/step3",
        "block/sculk/step4",
        "block/sculk/step5",
        "block/sculk/step6",
    ],
    place_files: &[
        "block/sculk_shrieker/place1",
        "block/sculk_shrieker/place2",
        "block/sculk_shrieker/place3",
        "block/sculk_shrieker/place4",
        "block/sculk_shrieker/place5",
    ],
    synth: Material::Cloth,
};

/// Tous les types de la table (tests d'invariants, documentation, outillage).
pub const ALL: &[SoundType] = &[
    EMPTY,
    WOOD,
    HANGING_SIGN,
    NETHER_WOOD_HANGING_SIGN,
    BAMBOO_WOOD_HANGING_SIGN,
    CHERRY_WOOD_HANGING_SIGN,
    GRAVEL,
    GRASS,
    PLANTS,
    LILY_PAD,
    STONE,
    METAL,
    GLASS,
    WOOL,
    SAND,
    SNOW,
    POWDER_SNOW,
    SUSPICIOUS_SAND,
    SUSPICIOUS_GRAVEL,
    LADDER,
    ANVIL,
    SLIME_BLOCK,
    HONEY_BLOCK,
    WET_GRASS,
    CORAL_BLOCK,
    BAMBOO,
    SCAFFOLDING,
    SWEET_BERRY_BUSH,
    CROP,
    VINE,
    CAVE_VINES,
    NETHER_WART,
    LANTERN,
    STEM,
    NYLIUM,
    FUNGUS,
    ROOTS,
    SHROOMLIGHT,
    WEEPING_VINES,
    SOUL_SAND,
    SOUL_SOIL,
    BASALT,
    WART_BLOCK,
    NETHERRACK,
    NETHER_BRICKS,
    NETHER_SPROUTS,
    NETHER_ORE,
    BONE_BLOCK,
    NETHERITE_BLOCK,
    ANCIENT_DEBRIS,
    LODESTONE,
    CHAIN,
    CANDLE,
    AMETHYST_BLOCK,
    AMETHYST_CLUSTER,
    AMETHYST_BUD,
    TUFF,
    CALCITE,
    DRIPSTONE_BLOCK,
    POINTED_DRIPSTONE,
    COPPER,
    SPORE_BLOSSOM,
    AZALEA,
    AZALEA_LEAVES,
    MOSS,
    PINK_PETALS,
    MUD,
    MUD_BRICKS,
    PACKED_MUD,
    HANGING_ROOTS,
    ROOTED_DIRT,
    DEEPSLATE,
    CHERRY_LEAVES,
    SCULK,
    SCULK_CATALYST,
    SCULK_VEIN,
    SCULK_SHRIEKER,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::*;

    /// Les données Prismarine doivent être chargées pour tester `for_block`.
    fn init() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Échantillon large du mapping bloc → `SoundType` (Vanilla 1.20.1) :
    /// pierre, bois, gravier/terre, herbe, sable, neige, verre, laine, métal,
    /// plantes, eau, et quelques cas particuliers (cactus, enclume, slime).
    #[test]
    fn mapping_par_nom() {
        let cas: &[(&str, SoundType)] = &[
            ("stone", STONE),
            ("cobblestone", STONE),
            ("stone_bricks", STONE),
            ("diamond_ore", STONE),
            ("sandstone", STONE),
            ("oak_planks", WOOD),
            ("oak_log", WOOD),
            ("spruce_stairs", WOOD),
            ("dark_oak_slab", WOOD),
            ("oak_fence", WOOD),
            ("oak_door", WOOD),
            ("crafting_table", WOOD),
            ("torch", WOOD),
            ("gravel", GRAVEL),
            ("dirt", GRAVEL),
            ("farmland", GRAVEL),
            ("grass_block", GRASS),
            ("grass", GRASS),
            ("tall_grass", GRASS),
            ("sand", SAND),
            ("red_sand", SAND),
            ("snow", SNOW),
            ("snow_block", SNOW),
            ("powder_snow", POWDER_SNOW),
            ("glass", GLASS),
            ("glass_pane", GLASS),
            ("glowstone", GLASS),
            ("white_wool", WOOL),
            ("red_carpet", WOOL),
            ("iron_block", METAL),
            ("iron_trapdoor", METAL),
            ("gold_block", METAL),
            ("copper_ore", COPPER),
            ("oak_leaves", PLANTS),
            ("poppy", PLANTS),
            ("dandelion", PLANTS),
            ("sugar_cane", GRASS),
            ("wheat", CROP),
            ("carrots", CROP),
            ("lily_pad", LILY_PAD),
            ("water", EMPTY),
            ("lava", EMPTY),
            ("cactus", WOOL),
            ("anvil", ANVIL),
            ("slime_block", SLIME_BLOCK),
            ("ladder", LADDER),
            ("chain", CHAIN),
            ("lantern", LANTERN),
            ("deepslate", DEEPSLATE),
            ("tuff", TUFF),
            ("sculk", SCULK),
            ("netherrack", NETHERRACK),
            ("crimson_stem", STEM),
            ("warped_planks", WOOD),
        ];
        for (name, expected) in cas {
            assert_eq!(
                for_name(name).name,
                expected.name,
                "« {} » devrait être de type {} : obtenu {}",
                name,
                expected.name,
                for_name(name).name
            );
        }
    }

    /// Noms inconnus / données absentes : repli sur `STONE` (défaut Vanilla).
    #[test]
    fn repli_pierre() {
        assert_eq!(for_name("").name, "stone");
        assert_eq!(for_name("unknown").name, "stone");
        assert_eq!(for_name("block_qui_n_existe_pas").name, "stone");
    }

    /// Mapping des blocs **constants du moteur** (`world::chunk::BLOCK_*`),
    /// par id réel (`blocks.json`).
    #[test]
    fn mapping_des_constantes_du_moteur() {
        init();
        let cas: &[(u16, &str)] = &[
            (BLOCK_STONE, "stone"),
            (BLOCK_COBBLESTONE, "stone"),
            (BLOCK_OAK_PLANKS, "wood"),
            (BLOCK_OAK_LOG, "wood"),
            (BLOCK_OAK_STAIRS, "wood"),
            (BLOCK_DIRT, "gravel"),
            (BLOCK_GRASS_BLOCK, "grass"),
            (BLOCK_GRASS_PLANT, "grass"),
            (BLOCK_DANDELION, "plants"),
            (BLOCK_POPPY, "plants"),
            (BLOCK_SAND, "sand"),
            (BLOCK_SNOW, "snow"),
            (BLOCK_SNOW_BLOCK, "snow"),
            (BLOCK_GLASS, "glass"),
            (BLOCK_GLASS_PANE, "glass"),
            (BLOCK_CACTUS, "wool"),
            (BLOCK_LADDER, "ladder"),
            (BLOCK_CHAIN, "chain"),
            (BLOCK_LANTERN, "lantern"),
            (BLOCK_TORCH, "wood"),
            (BLOCK_WALL_TORCH, "wood"),
            (BLOCK_OAK_LEAVES, "plants"),
            (BLOCK_WHEAT, "crop"),
            (BLOCK_WATER, "empty"),
            (BLOCK_LAVA, "empty"),
            (BLOCK_OBSIDIAN, "stone"),
            (BLOCK_DIAMOND_ORE, "stone"),
            (BLOCK_COAL_ORE, "stone"),
            (BLOCK_FURNACE, "stone"),
            (BLOCK_CRAFTING_TABLE, "wood"),
            (BLOCK_OAK_DOOR, "wood"),
            (BLOCK_OAK_FENCE, "wood"),
            (BLOCK_OAK_SLAB, "wood"),
            (BLOCK_OAK_TRAPDOOR, "wood"),
            (BLOCK_SUGAR_CANE, "grass"),
            (BLOCK_NETHER_BRICK_FENCE, "stone"),
            (BLOCK_COBBLESTONE_WALL, "stone"),
            (BLOCK_OAK_PRESSURE_PLATE, "wood"),
            (BLOCK_STONE_BUTTON, "stone"),
        ];
        for (id, expected) in cas {
            let ty = for_block(*id);
            assert_eq!(
                ty.name,
                *expected,
                "bloc id {} (« {} ») : type {} attendu, obtenu {}",
                id,
                crate::minecraft_data::block_name(*id),
                expected,
                ty.name
            );
        }
    }

    /// Invariants de la table : nom non vide, volume/pitch dans (0, 3], et
    /// listes de fichiers « préfixe + variantes consécutives 1..n » (comme
    /// `sounds.json`).
    #[test]
    fn invariants_de_la_table() {
        for ty in ALL {
            assert!(!ty.name.is_empty(), "type sans nom");
            assert!(
                ty.group.starts_with("block."),
                "{} : groupe « {} »",
                ty.name,
                ty.group
            );
            assert!(
                ty.volume > 0.0 && ty.volume <= 1.0,
                "{} : volume {}",
                ty.name,
                ty.volume
            );
            assert!(
                ty.pitch > 0.0 && ty.pitch <= 2.0,
                "{} : pitch {}",
                ty.name,
                ty.pitch
            );
            for files in [ty.break_files, ty.step_files, ty.place_files] {
                let Some(first) = files.first() else { continue };
                if files.len() == 1 {
                    // Fichier unique sans numéro (`random/anvil_land`, `liquid/lava`…).
                    continue;
                }
                // Listes « préfixe + numéro », indices croissants et bornés par
                // la longueur (Vanilla répète un fichier pour le pondérer :
                // `item/plant/netherwart1, …1, …2, …2`).
                let prefix: String = first.chars().take_while(|c| !c.is_ascii_digit()).collect();
                let mut previous = 0usize;
                for f in files.iter() {
                    let index: usize = f[prefix.len()..]
                        .parse()
                        .unwrap_or_else(|_| panic!("{} : variante sans numéro « {} »", ty.name, f));
                    assert!(
                        f.starts_with(&prefix),
                        "{} : préfixe inattendu « {} » (attendu « {} »)",
                        ty.name,
                        f,
                        prefix
                    );
                    assert!(
                        (1..=files.len()).contains(&index) && index >= previous,
                        "{} : variante « {} » hors séquence (précédent {})",
                        ty.name,
                        f,
                        previous
                    );
                    previous = index;
                }
            }
        }
    }

    /// Les fichiers sont bien ceux de `sounds.json` (échantillon) : la casse et
    /// la pose partagent `dig/…`, les pas utilisent `step/…`, et les types
    /// « spéciaux » (verre, enclume, slime) leurs fichiers dédiés.
    #[test]
    fn fichiers_vanilla() {
        assert_eq!(STONE.break_files[0], "dig/stone1");
        assert_eq!(STONE.place_files[0], "dig/stone1");
        assert_eq!(STONE.step_files[0], "step/stone1");
        assert_eq!(
            STONE.step_files.len(),
            6,
            "la pierre a 6 pas dans sounds.json"
        );
        assert_eq!(WOOD.break_files.len(), 4);
        assert_eq!(WOOD.step_files[0], "step/wood1");
        assert_eq!(GRASS.step_files.len(), 6);
        assert_eq!(GRAVEL.break_files[0], "dig/gravel1");
        assert_eq!(SAND.step_files.len(), 5);
        assert_eq!(SNOW.break_files[0], "dig/snow1");
        assert_eq!(
            WOOL.break_files[0], "dig/cloth1",
            "la laine utilise `dig/cloth`"
        );
        assert_eq!(GLASS.break_files[0], "random/glass1");
        assert_eq!(METAL.pitch, 1.5, "pitch métal Vanilla");
        assert_eq!(ANVIL.volume, 0.3, "volume enclume Vanilla");
        assert_eq!(ANVIL.place_files, &["random/anvil_land"]);
        assert_eq!(LILY_PAD.place_files[0], "block/waterlily/place1");
        assert!(EMPTY.is_silent());
        assert!(!STONE.is_silent());
    }

    /// Le « hit » (coup pendant le minage) réutilise les pas.
    #[test]
    fn hit_reutilise_les_pas() {
        assert_eq!(STONE.files(BlockAction::Hit), STONE.step_files);
        assert_eq!(STONE.files(BlockAction::Step), STONE.step_files);
        assert_eq!(STONE.files(BlockAction::Break), STONE.break_files);
        assert_eq!(STONE.files(BlockAction::Place), STONE.place_files);
    }
}

#[cfg(test)]
mod couverture {
    use super::*;

    /// Le mapping par motifs couvre réellement tout le registre : aucun
    /// matériau courant ne retombe en masse sur le repli `STONE`, et les
    /// grandes familles sont bien reconnues (une par une).
    #[test]
    fn familles_du_registre_complet() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let total = crate::minecraft_data::block_count();
        assert!(total > 900, "registre trop petit : {}", total);
        let mut counts: std::collections::HashMap<&'static str, usize> =
            std::collections::HashMap::new();
        for id in 0..total as u16 {
            let ty = for_block(id);
            *counts.entry(ty.name).or_default() += 1;
        }
        let count = |name: &str| *counts.get(name).unwrap_or(&0);
        // Le repli « pierre » (minerais, briques, quartz…) reste minoritaire :
        // les motifs attrapent le reste.
        assert!(
            count("stone") * 2 < total,
            "trop de blocs en repli pierre : {} / {}",
            count("stone"),
            total
        );
        for (name, min) in [
            ("wood", 150),
            ("plants", 50),
            ("wool", 20),
            ("metal", 10),
            ("crop", 10),
            ("gravel", 8),
            ("glass", 5),
            ("empty", 5),
            ("copper", 20),
            ("coral_block", 20),
            // `suspicious_sand`/`gravel` ont leur propre `SoundType` Vanilla
            // dédié (`block.suspicious_*`) depuis ce lot.
            ("sand", 2),
            ("suspicious_sand", 1),
            ("suspicious_gravel", 1),
            ("snow", 2),
            ("stone", 100),
        ] {
            assert!(
                count(name) >= min,
                "famille « {} » sous-représentée : {} (minimum {})",
                name,
                count(name),
                min
            );
        }
        // Blocs réels du registre (au-delà des constantes du moteur).
        for (name, expected) in [
            ("white_wool", "wool"),
            ("red_carpet", "wool"),
            ("tnt", "grass"),
            ("ender_chest", "stone"),
            ("red_bed", "wood"),
            ("oak_sign", "wood"),
            ("crafting_table", "wood"),
            ("torch", "wood"),
            ("iron_block", "metal"),
            ("iron_bars", "metal"),
            ("gold_ore", "stone"),
            ("copper_ore", "copper"),
            ("diamond_ore", "stone"),
            ("crafting_table", "wood"),
            ("lily_pad", "lily_pad"),
            ("slime_block", "slime_block"),
            ("anvil", "anvil"),
            ("chorus_flower", "wood"),
            ("sugar_cane", "grass"),
            ("kelp", "plants"),
            ("moss_block", "moss"),
            ("sculk", "sculk"),
            ("deepslate", "deepslate"),
            ("netherrack", "netherrack"),
            ("obsidian", "stone"),
        ] {
            let id = crate::minecraft_data::id_by_name(name)
                .unwrap_or_else(|| panic!("bloc « {} » absent du registre", name));
            assert_eq!(
                for_block(id).name,
                expected,
                "bloc « {} » (id {}) : type « {} » attendu",
                name,
                id,
                expected
            );
        }
    }
    /// Son de chute (`SoundType.getFallSound`, `playBlockFallSound` : volume
    /// ×0,5, pitch ×0,75) : groupes `block.<type>.fall`, fichiers de pas,
    /// exceptions Vanilla (lily_pad/crop/baies/nether_wart/ambre/fongus).
    #[test]
    fn son_de_chute_des_types_de_bloc() {
        let stone = crate::audio::SoundEvent::of_type(STONE, BlockAction::Fall).spec();
        assert_eq!(stone.name.to_string(), "block.stone.fall");
        assert_eq!(
            stone.files,
            &[
                "step/stone1",
                "step/stone2",
                "step/stone3",
                "step/stone4",
                "step/stone5",
                "step/stone6"
            ]
        );
        assert_eq!(stone.volume, 0.5);
        assert_eq!(stone.pitch, 0.75);
        assert_eq!(stone.category, crate::audio::SoundCategory::Blocks);
        // Métal : pitch 1.5 → chute 1.125.
        let metal = crate::audio::SoundEvent::of_type(METAL, BlockAction::Fall).spec();
        assert_eq!(metal.pitch, 1.125);
        // Exceptions de groupe (SoundType.java 1.20.1).
        for (ty, group) in [
            (LILY_PAD, "block.big_dripleaf"),
            (CROP, "block.grass"),
            (SWEET_BERRY_BUSH, "block.grass"),
            (NETHER_WART, "block.stone"),
            (AMETHYST_BUD, "block.amethyst_cluster"),
            (FUNGUS, "block.fungus"),
        ] {
            assert_eq!(ty.fall_group(), group, "{}", ty.name);
            let spec = crate::audio::SoundEvent::of_type(ty, BlockAction::Fall).spec();
            assert_eq!(spec.name.to_string(), format!("{group}.fall"));
        }
        // Fongus : `block.fungus.fall` est vide dans sounds.json.
        assert!(FUNGUS.fall_files().is_empty());
        // Lianes pleureuses : `block/roots/break*` (6 fichiers).
        assert_eq!(WEEPING_VINES.fall_files().len(), 6);
        assert_eq!(WEEPING_VINES.fall_files()[0], "block/roots/break1");
        // Ambre : variante `step13` absente du son de chute.
        let amethyst = AMETHYST_CLUSTER.fall_files();
        assert!(amethyst.contains(&"block/amethyst/step12"));
        assert!(!amethyst.contains(&"block/amethyst/step13"));
        assert!(amethyst.contains(&"block/amethyst/step14"));
    }

    /// Mesure reproductible de la table dense `id → SoundType` :
    /// `cargo test --bin minecraft_rs --profile test bench_sound_type_for_block -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_sound_type_for_block() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let names = [
            "stone", "dirt", "grass_block", "oak_planks", "glass", "deepslate", "sand",
            "oak_leaves", "white_wool", "iron_block", "copper_ore", "torch", "oak_log",
            "gravel", "water", "tnt",
        ];
        let ids: Vec<u16> = names
            .iter()
            .map(|n| crate::minecraft_data::id_by_name(n).unwrap())
            .collect();
        // Équivalence stricte : table paresseuse == matching par nom.
        for &id in &ids {
            assert_eq!(
                for_block(id),
                for_name(crate::minecraft_data::block_name(id)),
                "id {id}"
            );
        }
        // Préchauffe la table.
        let _ = std::hint::black_box(for_block(ids[0]));
        let rounds = 200_000usize;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t0 = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..rounds {
                let id = ids[i % ids.len()];
                acc += for_name(crate::minecraft_data::block_name(id)).name.len();
            }
            std::hint::black_box(acc);
            best_old = best_old.min(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..rounds {
                let id = ids[i % ids.len()];
                acc += for_block(id).name.len();
            }
            std::hint::black_box(acc);
            best_new = best_new.min(t1.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "[bench_sound_type_for_block] {rounds} lookups : matching de chaînes {:.3} ms ({:.1} ns/appel) → table dense {:.3} ms ({:.1} ns/appel), gain ×{:.1}",
            best_old,
            best_old * 1.0e6 / rounds as f64,
            best_new,
            best_new * 1.0e6 / rounds as f64,
            best_old / best_new.max(1.0e-9)
        );
    }
}
