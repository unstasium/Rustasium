// world/instrument.rs — Instruments et cornes de chèvre (Minecraft 1.20.1).
//
// Port fidèle de :
//   · `net.minecraft.world.item.Instrument` : record
//     `(soundEvent, useDuration, range)` ;
//   · `net.minecraft.world.item.Instruments` : les 8 instruments du registre
//     `BuiltInRegistries.INSTRUMENT` (durée 140 ticks, portée 256 blocs,
//     `SoundEvents.GOAT_HORN_SOUND_VARIANTS[i]` = `item.goat_horn.sound.<i>`) ;
//   · `net.minecraft.tags.InstrumentTags` : tags `regular_goat_horns`
//     (ponder, sing, seek, feel), `screaming_goat_horns` (admire, call, yearn,
//     dream) et `goat_horns` (union, ordre du registre) ;
//   · `Goat.createHorn` : tirage `RandomSource.create((long)
//     UUID.hashCode())` (LegacyRandomSource) dans le tag régulier ou hurlant ;
//   · `InstrumentItem` : résolution `getInstrument` (tag `instrument` d'abord,
//     sinon premier élément du tag de l'item — `GOAT_HORNS` pour la corne) et
//     `play` (`range / 16.0F`, pitch 1, `SoundSource.RECORDS`, game event
//     `INSTRUMENT_PLAY`).
//
// Écarts documentés :
//   · un mob sans `java_uuid` (création hors App, tests) tire avec le hachage
//     0 (équivalent UUID nul) ; tout mob placé dans le monde via l'App porte
//     son UUID Java ;
//   · les tags `regular_goat_horns`/`screaming_goat_horns` ne sont pas lus
//     depuis un data pack (le moteur n'a pas de registre d'instruments
//     rechargé) : les ensembles 1.20.1 sont figés ci-dessous.

use crate::minecraft_data::ItemMeta;
use crate::world::gen::rng::LegacyRandomSource;

/// `Instruments.GOAT_HORN_RANGE_BLOCKS`.
pub const GOAT_HORN_RANGE_BLOCKS: f32 = 256.0;
/// `Instruments.GOAT_HORN_DURATION`.
pub const GOAT_HORN_DURATION: i32 = 140;
/// `SoundEvents.GOAT_HORN_VARIANT_COUNT`.
pub const GOAT_HORN_VARIANT_COUNT: u8 = 8;

/// Un instrument du registre (`Instrument.java`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instrument {
    /// Nom court du registre (`ponder_goat_horn`).
    pub id: &'static str,
    /// Indice dans `SoundEvents.GOAT_HORN_SOUND_VARIANTS` (0..7).
    pub sound_variant: u8,
    /// Nom d'événement `sounds.json` (`item.goat_horn.sound.0`…).
    pub sound: &'static str,
    /// `useDuration` (`getUseDuration` de la corne).
    pub use_duration: i32,
    /// `range` (portée en blocs ; volume de jeu = `range / 16.0`).
    pub range: f32,
}

const fn horn(id: &'static str, variant: u8, sound: &'static str) -> Instrument {
    Instrument {
        id,
        sound_variant: variant,
        sound,
        use_duration: GOAT_HORN_DURATION,
        range: GOAT_HORN_RANGE_BLOCKS,
    }
}

/// Les 8 instruments dans l'ordre de `Instruments.bootstrap` (index =
/// variante de son).
pub const INSTRUMENTS: [Instrument; 8] = [
    horn("ponder_goat_horn", 0, "item.goat_horn.sound.0"),
    horn("sing_goat_horn", 1, "item.goat_horn.sound.1"),
    horn("seek_goat_horn", 2, "item.goat_horn.sound.2"),
    horn("feel_goat_horn", 3, "item.goat_horn.sound.3"),
    horn("admire_goat_horn", 4, "item.goat_horn.sound.4"),
    horn("call_goat_horn", 5, "item.goat_horn.sound.5"),
    horn("yearn_goat_horn", 6, "item.goat_horn.sound.6"),
    horn("dream_goat_horn", 7, "item.goat_horn.sound.7"),
];

/// `InstrumentTags.REGULAR_GOAT_HORNS` (ordre du registre).
pub const REGULAR_GOAT_HORNS: [&str; 4] = [
    "ponder_goat_horn",
    "sing_goat_horn",
    "seek_goat_horn",
    "feel_goat_horn",
];

/// `InstrumentTags.SCREAMING_GOAT_HORNS` (ordre du registre).
pub const SCREAMING_GOAT_HORNS: [&str; 4] = [
    "admire_goat_horn",
    "call_goat_horn",
    "yearn_goat_horn",
    "dream_goat_horn",
];

/// `InstrumentTags.GOAT_HORNS` (union, ordre du registre : c'est le tag porté
/// par `Items.GOAT_HORN`).
pub const GOAT_HORNS: [&str; 8] = [
    "ponder_goat_horn",
    "sing_goat_horn",
    "seek_goat_horn",
    "feel_goat_horn",
    "admire_goat_horn",
    "call_goat_horn",
    "yearn_goat_horn",
    "dream_goat_horn",
];

fn short_id(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Instrument par identifiant (`minecraft:` toléré), `None` si inconnu.
pub fn by_id(id: &str) -> Option<&'static Instrument> {
    let id = short_id(id);
    INSTRUMENTS.iter().find(|instrument| instrument.id == id)
}

/// `InstrumentItem.getInstrument` pour une corne de chèvre (`Items.GOAT_HORN`
/// porte `InstrumentTags.GOAT_HORNS`) : tag `instrument` valide s'il est
/// présent, sinon premier instrument du tag (`ponder_goat_horn`).
pub fn resolve_horn(meta: Option<&ItemMeta>) -> &'static Instrument {
    if let Some(instrument) = meta
        .and_then(|meta| meta.instrument.as_deref())
        .and_then(by_id)
    {
        return instrument;
    }
    &INSTRUMENTS[0]
}

/// `InstrumentItem.play` : volume = `range / 16.0F` (16,0 pour 256 blocs).
pub fn play_volume(instrument: &Instrument) -> f32 {
    instrument.range / 16.0
}

/// `UUID.hashCode()` : `(int)(hilo >> 32) ^ (int)hilo` avec
/// `hilo = mostSigBits ^ leastSigBits`, soit le XOR des quatre `int` du
/// tableau NBT `UUID` (`[msb>>32, msb, lsb>>32, lsb]`).
pub fn uuid_hash(uuid: [i32; 4]) -> i32 {
    uuid[0] ^ uuid[1] ^ uuid[2] ^ uuid[3]
}

/// `Goat.createHorn` : instrument tiré dans
/// `REGULAR_GOAT_HORNS`/`SCREAMING_GOAT_HORNS` avec
/// `RandomSource.create((long) UUID.hashCode())`.
pub fn goat_horn_for_uuid(uuid: Option<[i32; 4]>, screaming: bool) -> &'static Instrument {
    let ids: &[&str] = if screaming {
        &SCREAMING_GOAT_HORNS
    } else {
        &REGULAR_GOAT_HORNS
    };
    let hash = uuid.map(uuid_hash).unwrap_or(0);
    let mut rng = LegacyRandomSource::new(hash as i64);
    let index = rng.next_int_bounded(ids.len() as i32) as usize;
    by_id(ids[index]).unwrap_or(&INSTRUMENTS[0])
}

/// Métadonnées d'une corne portant `instrument` (`InstrumentItem.create` :
/// `instrument: "minecraft:<id>"`).
pub fn horn_meta(instrument: &Instrument) -> ItemMeta {
    ItemMeta {
        instrument: Some(format!("minecraft:{}", instrument.id)),
        ..ItemMeta::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registre_des_huit_instruments_fidele_a_instruments_java() {
        assert_eq!(INSTRUMENTS.len(), 8);
        assert_eq!(GOAT_HORN_VARIANT_COUNT as usize, INSTRUMENTS.len());
        for (index, instrument) in INSTRUMENTS.iter().enumerate() {
            assert_eq!(instrument.sound_variant as usize, index);
            assert_eq!(instrument.sound, format!("item.goat_horn.sound.{index}"));
            assert_eq!(instrument.use_duration, 140);
            assert_eq!(instrument.range, 256.0);
            assert_eq!(by_id(instrument.id), Some(instrument));
            assert_eq!(
                by_id(&format!("minecraft:{}", instrument.id)),
                Some(instrument)
            );
        }
        assert_eq!(by_id("inconnu"), None);
    }

    #[test]
    fn tags_goat_horns_regular_et_screaming() {
        for id in REGULAR_GOAT_HORNS {
            assert!(GOAT_HORNS.contains(&id));
            let instrument = by_id(id).unwrap();
            assert!(instrument.sound_variant < 4);
        }
        for id in SCREAMING_GOAT_HORNS {
            assert!(GOAT_HORNS.contains(&id));
            let instrument = by_id(id).unwrap();
            assert!(instrument.sound_variant >= 4);
        }
        assert_eq!(REGULAR_GOAT_HORNS.len() + SCREAMING_GOAT_HORNS.len(), GOAT_HORNS.len());
    }

    #[test]
    fn resolution_tag_absent_valide_ou_inconnu() {
        let sans_tag = resolve_horn(None);
        assert_eq!(sans_tag.id, "ponder_goat_horn");
        let meta_vide = ItemMeta::default();
        assert_eq!(resolve_horn(Some(&meta_vide)).id, "ponder_goat_horn");

        let call = ItemMeta {
            instrument: Some("minecraft:call_goat_horn".to_string()),
            ..ItemMeta::default()
        };
        assert_eq!(resolve_horn(Some(&call)).id, "call_goat_horn");
        let sans_ns = ItemMeta {
            instrument: Some("dream_goat_horn".to_string()),
            ..ItemMeta::default()
        };
        assert_eq!(resolve_horn(Some(&sans_ns)).id, "dream_goat_horn");
        let inconnu = ItemMeta {
            instrument: Some("minecraft:inexistant".to_string()),
            ..ItemMeta::default()
        };
        assert_eq!(resolve_horn(Some(&inconnu)).id, "ponder_goat_horn");
    }

    #[test]
    fn volume_de_jeu_est_range_sur_16() {
        assert_eq!(play_volume(&INSTRUMENTS[0]), 16.0);
    }

    #[test]
    fn tirage_de_la_chevre_suit_legacy_random_source_du_hash_uuid() {
        // `new java.util.Random(0).nextInt(4)` = 2, 3, 0, 2, 2.
        let mut rng = LegacyRandomSource::new(0);
        let expected: Vec<i32> = (0..5).map(|_| rng.next_int_bounded(4)).collect();
        assert_eq!(expected, vec![2, 3, 0, 2, 2]);
        let choisie = goat_horn_for_uuid(Some([0, 0, 0, 0]), false);
        assert_eq!(choisie.id, REGULAR_GOAT_HORNS[2]);
        let hurlante = goat_horn_for_uuid(Some([0, 0, 0, 0]), true);
        assert_eq!(hurlante.id, SCREAMING_GOAT_HORNS[2]);
        // HMAC-free : le hash est le XOR des quatre ints.
        assert_eq!(uuid_hash([0x1234_5678, 1, 0x1234_5678, 0]), 1);
        // Sans UUID, repli documenté sur le hash 0.
        assert_eq!(
            goat_horn_for_uuid(None, false).id,
            goat_horn_for_uuid(Some([0; 4]), false).id
        );
        // Une chèvre hurlante ne tire jamais dans les cornes régulières.
        for bits in 1..40u32 {
            let uuid = [bits as i32 * 17, 3, -(bits as i32), 99];
            let regular = goat_horn_for_uuid(Some(uuid), false);
            let screaming = goat_horn_for_uuid(Some(uuid), true);
            assert!(REGULAR_GOAT_HORNS.contains(&regular.id));
            assert!(SCREAMING_GOAT_HORNS.contains(&screaming.id));
        }
    }

    #[test]
    fn horn_meta_ecrit_le_namespace_minecraft() {
        let meta = horn_meta(by_id("seek_goat_horn").unwrap());
        assert_eq!(meta.instrument.as_deref(), Some("minecraft:seek_goat_horn"));
        assert_eq!(resolve_horn(Some(&meta)).id, "seek_goat_horn");
    }
}
