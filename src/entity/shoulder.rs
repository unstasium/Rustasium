// entity/shoulder.rs — Perroquets sur l'épaule du joueur (Minecraft 1.20.1).
//
// Portage de :
//   · `ShoulderRidingEntity` (`ShoulderRidingEntity.java`) : compteur
//     `rideCooldownCounter` incrémenté par tick, `canSitOnShoulder()` vrai
//     au-delà de 100 ticks, `setEntityOnShoulder(ServerPlayer)` qui copie le
//     perroquet (`saveWithoutId`) dans la joue du joueur puis le retire ;
//   · `LandOnOwnersShoulderGoal` (`LandOnOwnersShoulderGoal.java`) :
//     propriétaire vivant, non spectateur, pas en vol, pas dans l'eau ni la
//     poudreuse, perroquet non assis et non attaché, AABB en intersection ;
//   · `Player.setEntityOnShoulder` / `removeEntitiesOnShoulder` /
//     `respawnEntityOnShoulder` (`Player.java:1730-1773`) : deux épaules
//     (gauche puis droite), grâce de 20 ticks avant réapparition, conditions
//     de chute > 0,5, eau, vol, sommeil, poudreuse, réapparition à
//     `(x, y + 0,7, z)` avec le propriétaire réassigné ;
//   · `Player.playShoulderEntityAmbientSound` (`Player.java:534-546`) :
//     tirage 1/200 par épaule et par tick, `Parrot.imitateNearbyMobs`
//     prioritaire puis `Parrot.getAmbient` ;
//   · `Parrot.imitateNearbyMobs` / `getAmbient` / `getPitch`
//     (`Parrot.java:218-234, 308-348`) : carte des imitations, tirage
//     `nextInt(400)` dans `aiStep`, volume 0,7, pitch
//     `(rand − rand) × 0,2 + 1` ;
//   · `Parrot.aiStep` (jukebox) : `partyParrot` vrai à moins de 3,46 blocs
//     d'un bloc `jukebox` en lecture (`JukeboxBlockEntity.isRecordPlaying`).
//
// Écarts documentés :
//   · le PRNG est le xorshift du moteur (`entity::rand01`/`rand_int`) et non
//     `RandomSource` Java ;
//   · `MOB_SOUND_MAP.keySet()` Java est un `HashMap` : l'ordre d'itération
//     n'est pas garanti par la spécification, on utilise ici l'ordre fixe de
//     [`IMITABLE_KINDS`] (l'ensemble des sons imitables est exact) ;
//   · un perroquet posé sur l'épaule est mémorisé par variante + `Silent` +
//     nom personnalisé ; le compound NBT Java brut (`raw`) est conservé quand
//     il vient d'un import, sinon `to_java_tag` écrit un compound minimal
//     valide (`id`, `Variant`, `Silent`, `Owner`, `CustomName`) ; l'entité
//     réapparue après démontage perd ses champs non modélisés (Pos/Motion/
//     Health recalculés).
//   · `Player.startAutoSpinAttack` appelle `removeEntitiesOnShoulder` : le
//     câblage riptide passe par [`super::mob`]/l'app (même règle de grâce).

use crate::entity::registry::MobKind;
use crate::render::entity::variants::ParrotVariant;
use mc_anvil::nbt::Tag;
use serde::{Deserialize, Serialize};

/// `Player.tick` : intervalle du tirage de son d'ambiance d'épaule.
pub const SHOULDER_AMBIENT_INTERVAL: i32 = 200;
/// `Player.removeEntitiesOnShoulder` : grâce avant réapparition (ticks).
pub const SHOULDER_DISMOUNT_GRACE_TICKS: u64 = 20;
/// `Player.respawnEntityOnShoulder` : hauteur de réapparition (`+0.7`).
pub const SHOULDER_RESPAWN_Y_OFFSET: f32 = 0.7;
/// `ShoulderRidingEntity.canSitOnShoulder` : `rideCooldownCounter > 100`.
pub const SHOULDER_RIDE_COOLDOWN: i32 = 100;
/// `Parrot.aiStep` : tirage `nextInt(400) == 0` pour imiter un mob proche.
pub const PARROT_IMITATE_INTERVAL: i32 = 400;
/// `Parrot.aiStep` : rayon de recherche des mobs à imiter (`inflate(20)`).
pub const PARROT_IMITATE_RADIUS: f64 = 20.0;
/// `Parrot.aiStep` : distance au centre du jukebox (`closerToCenterThan`).
pub const PARROT_PARTY_RADIUS: f64 = 3.46;
/// `Parrot.imitateNearbyMobs` : volume du son imité.
pub const PARROT_IMITATE_VOLUME: f32 = 0.7;
/// `ParrotOnShoulderLayer.render` : décalage X de l'épaule gauche (+0,4) et
/// droite (−0,4) en blocs.
pub const SHOULDER_PARROT_X: f32 = 0.4;
/// Décalage Y du perroquet sur l'épaule, debout / accroupi.
pub const SHOULDER_PARROT_Y: f32 = -1.5;
pub const SHOULDER_PARROT_Y_CROUCHING: f32 = -1.3;

/// Étendue des sondes `MOB_SOUND_MAP` Vanilla 1.20.1 (ordre fixe moteur).
pub const IMITABLE_KINDS: &[MobKind] = &[
    MobKind::Blaze,
    MobKind::CaveSpider,
    MobKind::Creeper,
    MobKind::Drowned,
    MobKind::ElderGuardian,
    MobKind::EnderDragon,
    MobKind::Endermite,
    MobKind::Evoker,
    MobKind::Ghast,
    MobKind::Guardian,
    MobKind::Hoglin,
    MobKind::Husk,
    MobKind::Illusioner,
    MobKind::MagmaCube,
    MobKind::Phantom,
    MobKind::Piglin,
    MobKind::PiglinBrute,
    MobKind::Pillager,
    MobKind::Ravager,
    MobKind::Shulker,
    MobKind::Silverfish,
    MobKind::Skeleton,
    MobKind::Slime,
    MobKind::Stray,
    MobKind::Vex,
    MobKind::Vindicator,
    MobKind::Warden,
    MobKind::Witch,
    MobKind::Wither,
    MobKind::WitherSkeleton,
    MobKind::Zoglin,
    MobKind::Zombie,
    MobKind::ZombieVillager,
];

/// `Parrot.MOB_SOUND_MAP.get(entityType)` (son imité par espèce, avec le
/// `CaveSpider` → `spider` et `Spider` → `spider`). `None` pour un perroquet
/// ou une espèce absente de la carte Java.
pub fn imitate_sound_for_kind(kind: MobKind) -> Option<&'static str> {
    let name = match kind {
        MobKind::Blaze => "entity.parrot.imitate.blaze",
        MobKind::CaveSpider | MobKind::Spider => "entity.parrot.imitate.spider",
        MobKind::Creeper => "entity.parrot.imitate.creeper",
        MobKind::Drowned => "entity.parrot.imitate.drowned",
        MobKind::ElderGuardian => "entity.parrot.imitate.elder_guardian",
        MobKind::EnderDragon => "entity.parrot.imitate.ender_dragon",
        MobKind::Endermite => "entity.parrot.imitate.endermite",
        MobKind::Evoker => "entity.parrot.imitate.evoker",
        MobKind::Ghast => "entity.parrot.imitate.ghast",
        MobKind::Guardian => "entity.parrot.imitate.guardian",
        MobKind::Hoglin => "entity.parrot.imitate.hoglin",
        MobKind::Husk => "entity.parrot.imitate.husk",
        MobKind::Illusioner => "entity.parrot.imitate.illusioner",
        MobKind::MagmaCube => "entity.parrot.imitate.magma_cube",
        MobKind::Phantom => "entity.parrot.imitate.phantom",
        MobKind::Piglin => "entity.parrot.imitate.piglin",
        MobKind::PiglinBrute => "entity.parrot.imitate.piglin_brute",
        MobKind::Pillager => "entity.parrot.imitate.pillager",
        MobKind::Ravager => "entity.parrot.imitate.ravager",
        MobKind::Shulker => "entity.parrot.imitate.shulker",
        MobKind::Silverfish => "entity.parrot.imitate.silverfish",
        MobKind::Skeleton => "entity.parrot.imitate.skeleton",
        MobKind::Slime => "entity.parrot.imitate.slime",
        MobKind::Stray => "entity.parrot.imitate.stray",
        MobKind::Vex => "entity.parrot.imitate.vex",
        MobKind::Vindicator => "entity.parrot.imitate.vindicator",
        MobKind::Warden => "entity.parrot.imitate.warden",
        MobKind::Witch => "entity.parrot.imitate.witch",
        MobKind::Wither => "entity.parrot.imitate.wither",
        MobKind::WitherSkeleton => "entity.parrot.imitate.wither_skeleton",
        MobKind::Zoglin => "entity.parrot.imitate.zoglin",
        MobKind::Zombie => "entity.parrot.imitate.zombie",
        MobKind::ZombieVillager => "entity.parrot.imitate.zombie_villager",
        _ => return None,
    };
    Some(name)
}

/// `Parrot.getPitch(random)` : `(rand − rand) × 0,2 + 1`.
pub fn parrot_pitch(rng: &mut u32) -> f32 {
    let r1 = crate::entity::rand01(rng);
    let r2 = crate::entity::rand01(rng);
    (r1 - r2) * 0.2 + 1.0
}

/// `Parrot.getAmbient(level, random)` : 1/1000 (hors Peaceful) de choisir une
/// imitation dans `MOB_SOUND_MAP`, sinon `entity.parrot.ambient`.
pub fn parrot_ambient_sound(peaceful: bool, rng: &mut u32) -> &'static str {
    if !peaceful && crate::entity::rand_int(rng, 1000) == 0 {
        let idx = crate::entity::rand_int(rng, IMITABLE_KINDS.len() as u32) as usize;
        if let Some(sound) = imitate_sound_for_kind(IMITABLE_KINDS[idx]) {
            return sound;
        }
    }
    "entity.parrot.ambient"
}

/// `Parrot.Variant.byId` : borné par `ByIdMap.OutOfBoundsStrategy.CLAMP`.
pub fn parrot_variant_by_id(id: i32) -> ParrotVariant {
    let idx = id.clamp(0, ParrotVariant::ALL.len() as i32 - 1) as usize;
    ParrotVariant::ALL[idx]
}

/// Variante `Parrot.Variant.getId()`.
pub fn parrot_variant_id(variant: ParrotVariant) -> i32 {
    ParrotVariant::ALL
        .iter()
        .position(|v| *v == variant)
        .unwrap_or(0) as i32
}

/// Nom de variante pour la sauvegarde native (`Parrot.Variant.getSerializedName`).
pub fn parrot_variant_name(variant: ParrotVariant) -> &'static str {
    variant.name()
}

/// Variante depuis son nom court (`red_blue`, `blue`, `green`,
/// `yellow_blue`, `gray`) ; `None` si inconnu.
pub fn parrot_variant_from_name(name: &str) -> Option<ParrotVariant> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    ParrotVariant::ALL.iter().copied().find(|v| v.name() == name)
}

/// Forme persistée d'un perroquet sur l'épaule (`player.json`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SavedShoulderParrot {
    /// Variante (`red_blue`, `blue`, `green`, `yellow_blue`, `gray`).
    pub variant: String,
    /// `Entity.isSilent()`.
    pub silent: bool,
    /// Nom personnalisé (texte brut) éventuel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
}

/// Perroquet perché sur une épaule du joueur (`ShoulderEntityLeft`/`Right`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShoulderParrot {
    pub variant: ParrotVariant,
    pub silent: bool,
    pub custom_name: Option<String>,
    /// Compound NBT Java d'origine (import) pour un export sans perte.
    pub raw: Option<Tag>,
}

impl ShoulderParrot {
    pub fn new(variant: ParrotVariant) -> Self {
        Self {
            variant,
            silent: false,
            custom_name: None,
            raw: None,
        }
    }

    /// Copie depuis un mob `Parrot` vivant (`ShoulderRidingEntity.
    /// setEntityOnShoulder` → `saveWithoutId`).
    pub fn from_mob(mob: &super::mob::Mob) -> Option<Self> {
        if mob.kind != MobKind::Parrot {
            return None;
        }
        Some(Self {
            variant: mob.variants.parrot.unwrap_or_default(),
            silent: mob.silent,
            custom_name: mob.custom_name.clone(),
            raw: None,
        })
    }

    /// `Parrot.saveWithoutId` minimal (perroquet neuf posé sur l'épaule).
    pub fn to_java_tag(&self, owner: Option<[i32; 4]>) -> Tag {
        let mut tag = match &self.raw {
            Some(raw) if raw.as_compound().is_some() => raw.clone(),
            _ => Tag::Compound(Vec::new()),
        };
        tag.set("id", Tag::String("minecraft:parrot".to_string()));
        tag.set("Variant", Tag::Int(parrot_variant_id(self.variant)));
        if self.silent {
            tag.set("Silent", Tag::Byte(1));
        } else {
            tag.remove("Silent");
        }
        if let Some(uuid) = owner {
            tag.set("Owner", Tag::IntArray(uuid.to_vec()));
        }
        if let Some(name) = &self.custom_name {
            let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
            tag.set(
                "CustomName",
                Tag::String(format!("{{\"text\":\"{escaped}\"}}")),
            );
        }
        tag
    }

    /// `EntityType.byString(tag.id).filter(PARROT)` puis lecture `Variant`,
    /// `Silent`, `CustomName`. `None` si le compound ne désigne pas un
    /// perroquet.
    pub fn from_java_tag(tag: &Tag) -> Option<Self> {
        if tag.as_compound().is_none() {
            return None;
        }
        let id = tag.get("id").and_then(Tag::as_str)?;
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        if id != "parrot" {
            return None;
        }
        let variant = tag
            .get("Variant")
            .and_then(Tag::as_i32)
            .map(parrot_variant_by_id)
            .unwrap_or_default();
        let silent = tag
            .get("Silent")
            .and_then(Tag::as_i8)
            .is_some_and(|v| v != 0)
            || tag
                .get("Silent")
                .and_then(Tag::as_i32)
                .is_some_and(|v| v != 0);
        let custom_name = tag.get("CustomName").and_then(Tag::as_str).map(|s| {
            let text = s.trim();
            let stripped = text
                .strip_prefix("{\"text\":\"")
                .and_then(|rest| rest.strip_suffix("\"}"));
            match stripped {
                Some(inner) => inner.replace("\\\"", "\"").replace("\\\\", "\\"),
                None => s.to_string(),
            }
        });
        Some(Self {
            variant,
            silent,
            custom_name,
            raw: Some(tag.clone()),
        })
    }

    pub fn to_saved(&self) -> SavedShoulderParrot {
        SavedShoulderParrot {
            variant: parrot_variant_name(self.variant).to_string(),
            silent: self.silent,
            custom_name: self.custom_name.clone(),
        }
    }

    pub fn from_saved(saved: &SavedShoulderParrot) -> Self {
        Self {
            variant: parrot_variant_from_name(&saved.variant).unwrap_or_default(),
            silent: saved.silent,
            custom_name: saved.custom_name.clone(),
            raw: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carte_imitations_vanilla() {
        assert_eq!(
            imitate_sound_for_kind(MobKind::CaveSpider),
            Some("entity.parrot.imitate.spider")
        );
        assert_eq!(
            imitate_sound_for_kind(MobKind::Spider),
            Some("entity.parrot.imitate.spider")
        );
        assert_eq!(
            imitate_sound_for_kind(MobKind::WitherSkeleton),
            Some("entity.parrot.imitate.wither_skeleton")
        );
        assert_eq!(imitate_sound_for_kind(MobKind::Parrot), None);
        assert_eq!(imitate_sound_for_kind(MobKind::Cow), None);
        for kind in IMITABLE_KINDS {
            assert!(imitate_sound_for_kind(*kind).is_some(), "{kind:?}");
        }
        assert_eq!(IMITABLE_KINDS.len(), 33);
    }

    #[test]
    fn nbt_perroquet_aller_retour() {
        let mut p = ShoulderParrot::new(ParrotVariant::Gray);
        p.silent = true;
        p.custom_name = Some("Poli".to_string());
        let tag = p.to_java_tag(Some([1, 2, 3, 4]));
        assert_eq!(tag.get("id").and_then(Tag::as_str), Some("minecraft:parrot"));
        assert_eq!(tag.get("Variant").and_then(Tag::as_i32), Some(4));
        assert_eq!(tag.get("Owner").and_then(Tag::as_i32), None);
        let back = ShoulderParrot::from_java_tag(&tag).expect("perroquet relu");
        assert_eq!(back.variant, ParrotVariant::Gray);
        assert!(back.silent);
        assert_eq!(back.custom_name.as_deref(), Some("Poli"));
        assert!(back.raw.is_some());

        let mut other = Tag::Compound(vec![("id".into(), Tag::String("minecraft:cow".into()))]);
        assert!(ShoulderParrot::from_java_tag(&other).is_none());
        other.set("id", Tag::String("parrot".into()));
        other.set("Variant", Tag::Int(99));
        assert_eq!(
            ShoulderParrot::from_java_tag(&other).unwrap().variant,
            ParrotVariant::Gray,
            "ByIdMap CLAMP"
        );
    }

    #[test]
    fn sauvegarde_native_perroquet() {
        let p = ShoulderParrot::new(ParrotVariant::Blue);
        let saved = p.to_saved();
        assert_eq!(saved.variant, "blue");
        assert_eq!(ShoulderParrot::from_saved(&saved).variant, ParrotVariant::Blue);
        assert_eq!(
            parrot_variant_from_name("minecraft:yellow_blue"),
            Some(ParrotVariant::YellowBlue)
        );
        assert_eq!(parrot_variant_from_name("rose"), None);
    }

    #[test]
    fn ambiance_et_pitch_perroquet() {
        let mut rng = 12345u32;
        let mut imitations = 0;
        for _ in 0..50_000 {
            if parrot_ambient_sound(false, &mut rng) != "entity.parrot.ambient" {
                imitations += 1;
            }
        }
        assert!(imitations > 0, "1/1000 hors Peaceful imite un mob");
        let mut rng2 = 99u32;
        for _ in 0..2000 {
            assert_eq!(parrot_ambient_sound(true, &mut rng2), "entity.parrot.ambient");
        }
        let mut rng3 = 7u32;
        for _ in 0..100 {
            let p = parrot_pitch(&mut rng3);
            assert!((0.8..=1.2).contains(&p), "pitch {p}");
        }
    }
}
