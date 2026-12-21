// world/block_entity/jukebox.rs — Jukebox (`JukeboxBlock`, `JukeboxBlockEntity`,
// `RecordItem`, Minecraft 1.20.1).
//
// Portage de :
//   · `JukeboxBlockEntity` : un emplacement de disque (`ContainerSingleItem`),
//     `IsPlaying`, `RecordStartTick`, `TickCount` et `ticksSinceLastEvent` ;
//     `tick` : fin du morceau à `RecordStartTick + longueur + 20`, événement
//     `GameEvent.JUKEBOX_PLAY` toutes les 20 ticks + particule `NOTE` ;
//   · `RecordItem` : table des 16 disques 1.20.1 (longueur en secondes,
//     sortie comparateur `getAnalogOutput`, clé audio `music_disc.*`) ;
//   · `JukeboxBlock` : `has_record` (état de bloc), `getSignal` 15 tant que le
//     disque **joue**, sortie analogique du disque pour le comparateur ;
//   · `RecordItem.useOn` / `JukeboxBlock.use` : insertion d'un disque dans un
//     juke-box vide, éjection (`popOutRecord`) sinon ;
//   · persistance native (`slots` + `metas`), Anvil (`RecordItem` avec `tag`,
//     `IsPlaying`, `RecordStartTick`, `TickCount`) et import/export Java.
//
//   · `JukeboxBlock.setPlacedBy` + `BlockItem.updateCustomBlockEntityTag` :
//     `BlockEntityTag.RecordItem` d'un item de juke-box est lu/écrit par
//     `ItemMeta` (`block_entity_record`) puis chargé dans le
//     `JukeboxBlockEntity` à la pose (disque + `has_record=true`, sans
//     lecture) ;
//   · le son est joué par l'événement différé `JukeboxEffect::Start` (câblé
//     dans `App::apply_jukebox_effects`) ; l'arrêt coupe le sink dédié de
//     `AudioEngine` (`stop_jukebox`).

use mc_anvil::nbt::Tag;

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;

/// `JukeboxBlockEntity.SONG_END_PADDING`.
pub const SONG_END_PADDING: i64 = 20;
/// Intervalle de `GameEvent.JUKEBOX_PLAY` / particules (`shouldSend...`).
pub const PLAY_EVENT_INTERVAL: i32 = 20;

/// Un disque de musique 1.20.1 (`RecordItem`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MusicDisc {
    /// Nom d'item court (`music_disc_13`, `music_disc_cat`…).
    pub name: &'static str,
    /// Clé de son (`music_disc.<x>` / fichier `records/<x>`).
    pub sound_key: &'static str,
    /// Durée en secondes (`RecordItem.getLengthInTicks() / 20`).
    pub length_seconds: i64,
    /// Sortie analogique du comparateur (`RecordItem.getAnalogOutput`).
    pub analog_output: u8,
}

/// Les 16 disques de Minecraft Java 1.20.1 (`Items.MUSIC_DISC_*`).
pub const MUSIC_DISCS: &[MusicDisc] = &[
    MusicDisc { name: "music_disc_13", sound_key: "13", length_seconds: 178, analog_output: 1 },
    MusicDisc { name: "music_disc_cat", sound_key: "cat", length_seconds: 185, analog_output: 2 },
    MusicDisc { name: "music_disc_blocks", sound_key: "blocks", length_seconds: 345, analog_output: 3 },
    MusicDisc { name: "music_disc_chirp", sound_key: "chirp", length_seconds: 185, analog_output: 4 },
    MusicDisc { name: "music_disc_far", sound_key: "far", length_seconds: 174, analog_output: 5 },
    MusicDisc { name: "music_disc_mall", sound_key: "mall", length_seconds: 197, analog_output: 6 },
    MusicDisc { name: "music_disc_mellohi", sound_key: "mellohi", length_seconds: 96, analog_output: 7 },
    MusicDisc { name: "music_disc_stal", sound_key: "stal", length_seconds: 150, analog_output: 8 },
    MusicDisc { name: "music_disc_strad", sound_key: "strad", length_seconds: 188, analog_output: 9 },
    MusicDisc { name: "music_disc_ward", sound_key: "ward", length_seconds: 251, analog_output: 10 },
    MusicDisc { name: "music_disc_11", sound_key: "11", length_seconds: 71, analog_output: 11 },
    MusicDisc { name: "music_disc_wait", sound_key: "wait", length_seconds: 238, analog_output: 12 },
    MusicDisc { name: "music_disc_pigstep", sound_key: "pigstep", length_seconds: 149, analog_output: 13 },
    MusicDisc { name: "music_disc_otherside", sound_key: "otherside", length_seconds: 195, analog_output: 14 },
    MusicDisc { name: "music_disc_relic", sound_key: "relic", length_seconds: 218, analog_output: 14 },
    MusicDisc { name: "music_disc_5", sound_key: "5", length_seconds: 178, analog_output: 15 },
];

/// Informations d'un disque à partir de son nom d'item court.
pub fn disc_info_name(name: &str) -> Option<&'static MusicDisc> {
    MUSIC_DISCS.iter().find(|d| d.name == name)
}

/// Informations d'un disque à partir de son id d'item moteur.
pub fn disc_info_item(item_id: u16) -> Option<&'static MusicDisc> {
    let name = crate::minecraft_data::item_name_by_id(item_id as u32)?;
    disc_info_name(name)
}

/// Vrai si `stack` est une pile de disque de musique (item, pas bloc).
pub fn disc_info_stack(stack: ItemStack) -> Option<&'static MusicDisc> {
    if stack.is_empty() || !stack.item {
        return None;
    }
    disc_info_item(stack.id)
}

/// `JukeboxBlock` : bloc `jukebox`.
pub fn is_jukebox_block(block_id: u16) -> bool {
    crate::minecraft_data::block_name(block_id) == "jukebox"
}

/// `BlockEntityTag.RecordItem` d'un item de juke-box (`ItemMeta`) →
/// `(pile, métadonnées du disque)`. `None` si l'item ne porte pas de
/// `RecordItem` exploitable (`id` inconnu ou `Count` nul).
pub fn record_from_item_meta(meta: &ItemMeta) -> Option<(ItemStack, Option<ItemMeta>)> {
    let record = meta.block_entity_record.as_ref()?;
    if record.count == 0 {
        return None;
    }
    let short = record.id.strip_prefix("minecraft:").unwrap_or(&record.id);
    if short.is_empty() {
        return None;
    }
    let mut stack = if let Some(block) = crate::minecraft_data::id_by_name(short) {
        ItemStack::new(block, record.count)
    } else {
        let item = u16::try_from(crate::minecraft_data::item_id_by_name(short)?).ok()?;
        ItemStack::new_item(item, record.count)
    };
    stack.damage = record.damage.clamp(0, u16::MAX as i32) as u16;
    Some((stack, record.meta.as_deref().cloned()))
}

/// Effets différés du tick d'un juke-box (drainés par l'app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JukeboxEffect {
    /// Début de lecture (`levelEvent 1010`) : le son `music_disc.*` démarre.
    Start { item_id: u16 },
    /// Arrêt (`stopPlaying` : `GameEvent.JUKEBOX_STOP_PLAY`, `levelEvent 1011`).
    Stop,
    /// Tick de lecture : `GameEvent.JUKEBOX_PLAY` + particule `NOTE`.
    Play,
}

/// État `JukeboxBlockEntity` : un disque, les compteurs de lecture et les
/// effets en attente pour l'app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JukeboxState {
    /// Disque inséré (`ItemStack::EMPTY` si vide).
    pub item: ItemStack,
    /// `ItemStack.tag` du disque (nom personnalisé, lore…).
    pub meta: Option<ItemMeta>,
    /// `IsPlaying`.
    pub is_playing: bool,
    /// `RecordStartTick`.
    pub record_started_tick: i64,
    /// `TickCount`.
    pub tick_count: i64,
    /// `ticksSinceLastEvent` (non persisté, comme Vanilla).
    pub ticks_since_last_event: i32,
    /// Événements produits par le tick / les mutations (non persistés).
    pub pending_effects: Vec<JukeboxEffect>,
}

impl JukeboxState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `isRecordPlaying()` : disque présent et lecture active.
    pub fn is_record_playing(&self) -> bool {
        !self.item.is_empty() && self.is_playing
    }

    /// `getFirstItem`.
    pub fn first_item(&self) -> ItemStack {
        self.item
    }

    /// Longueur totale du disque en ticks (`getLengthInTicks`), ou `None` si
    /// la pile n'est pas un disque connu.
    pub fn record_length_ticks(&self) -> Option<i64> {
        disc_info_stack(self.item).map(|d| d.length_seconds * 20)
    }

    /// `RecordItem.getAnalogOutput` si un disque est présent, sinon 0.
    pub fn analog_output(&self) -> u8 {
        disc_info_stack(self.item)
            .map(|d| d.analog_output)
            .unwrap_or(0)
    }

    /// `setItem` : accepte uniquement un disque de musique, vide le slot, puis
    /// `startPlaying()`. Retourne `false` si refusé.
    pub fn set_record(&mut self, stack: ItemStack, meta: Option<ItemMeta>) -> bool {
        if disc_info_stack(stack).is_none() || !self.item.is_empty() {
            return false;
        }
        self.item = ItemStack { count: 1, ..stack };
        self.meta = meta;
        self.record_started_tick = self.tick_count;
        self.is_playing = true;
        self.pending_effects
            .push(JukeboxEffect::Start { item_id: stack.id });
        true
    }

    /// `startPlaying` (sans condition de slot).
    pub fn start_playing(&mut self) {
        self.record_started_tick = self.tick_count;
        self.is_playing = true;
        self.pending_effects
            .push(JukeboxEffect::Start { item_id: self.item.id });
    }

    /// `stopPlaying` : ne retire pas le disque (`has_record` reste vrai).
    pub fn stop_playing(&mut self) {
        self.is_playing = false;
        self.pending_effects.push(JukeboxEffect::Stop);
    }

    /// `removeItem` : vide le disque, arrête la lecture et le retourne.
    pub fn take_record(&mut self) -> Option<(ItemStack, Option<ItemMeta>)> {
        if self.item.is_empty() {
            return None;
        }
        let item = self.item;
        let meta = self.meta.take();
        self.item = ItemStack::EMPTY;
        self.stop_playing();
        Some((item, meta))
    }

    /// `JukeboxBlockEntity.tick` : compteurs, fin de morceau
    /// (`RecordStartTick + longueur + 20`) et événement de lecture toutes les
    /// 20 ticks.
    pub fn tick(&mut self) {
        self.ticks_since_last_event += 1;
        if self.is_record_playing() && disc_info_stack(self.item).is_some() {
            let length = self
                .record_length_ticks()
                .unwrap_or(0);
            if self.tick_count >= self.record_started_tick + length + SONG_END_PADDING {
                self.stop_playing();
            } else if self.ticks_since_last_event >= PLAY_EVENT_INTERVAL {
                self.ticks_since_last_event = 0;
                self.pending_effects.push(JukeboxEffect::Play);
            }
        }
        self.tick_count += 1;
    }

    /// Prend les effets en attente (le vecteur est vidé).
    pub fn take_pending_effects(&mut self) -> Vec<JukeboxEffect> {
        std::mem::take(&mut self.pending_effects)
    }

    /// `saveAdditional` natif : item hors `slots`, compteurs dans `data`.
    pub fn save_data(&self, data: &mut std::collections::HashMap<String, i64>) {
        data.insert("is_playing".to_string(), self.is_playing as i64);
        data.insert("record_started_tick".to_string(), self.record_started_tick);
        data.insert("tick_count".to_string(), self.tick_count);
    }

    /// `load` natif.
    pub fn load_data(&mut self, data: &std::collections::HashMap<String, i64>) {
        self.is_playing = data.get("is_playing").copied().unwrap_or(0) != 0;
        self.record_started_tick = data.get("record_started_tick").copied().unwrap_or(0);
        self.tick_count = data.get("tick_count").copied().unwrap_or(0);
        self.ticks_since_last_event = 0;
    }

    /// Relit un compound `JukeboxBlockEntity` (Anvil / template) : disque
    /// (`RecordItem`) + compteurs.
    pub fn from_anvil(tag: &Tag) -> (Self, Option<ItemMeta>) {
        let mut state = Self::new();
        let mut meta = None;
        if let Some(record) = tag.get("RecordItem") {
            if let Some((stack, m)) = super::brushable::item_stack_from_anvil(record) {
                if disc_info_stack(stack).is_some() {
                    state.item = ItemStack { count: 1, ..stack };
                    state.meta = m.clone();
                    meta = m;
                }
            }
        }
        state.is_playing = tag
            .get("IsPlaying")
            .and_then(|t| {
                t.as_i8()
                    .map(|v| v != 0)
                    .or_else(|| t.as_i32().map(|v| v != 0))
            })
            .unwrap_or(false);
        state.record_started_tick = tag
            .get("RecordStartTick")
            .and_then(|t| {
                t.as_i64()
                    .or_else(|| t.as_i32().map(i64::from))
                    .or_else(|| t.as_i16().map(i64::from))
                    .or_else(|| t.as_i8().map(i64::from))
            })
            .unwrap_or(0);
        state.tick_count = tag
            .get("TickCount")
            .and_then(|t| {
                t.as_i64()
                    .or_else(|| t.as_i32().map(i64::from))
                    .or_else(|| t.as_i16().map(i64::from))
                    .or_else(|| t.as_i8().map(i64::from))
            })
            .unwrap_or(0);
        (state, meta)
    }

    /// `saveAdditional` Anvil : `RecordItem` (`ItemStack.save` sans `Slot`),
    /// `IsPlaying`, `RecordStartTick`, `TickCount` ; repart du compound
    /// d'origine pour conserver les champs inconnus.
    pub fn to_anvil(
        original: Option<&Tag>,
        state: &Self,
        meta: Option<&ItemMeta>,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> Tag {
        let same_id = original
            .and_then(|t| t.get("id"))
            .and_then(Tag::as_str)
            == Some("minecraft:jukebox");
        let mut tag = if same_id {
            original.cloned().unwrap_or_else(|| Tag::Compound(Vec::new()))
        } else {
            Tag::Compound(Vec::new())
        };
        tag.set("id", Tag::String("minecraft:jukebox".to_string()));
        tag.set("x", Tag::Int(x));
        tag.set("y", Tag::Int(world_y));
        tag.set("z", Tag::Int(z));
        tee_off_known(&mut tag);
        if !state.item.is_empty() {
            if let Some(disc) = disc_info_stack(state.item) {
                let mut record = Tag::Compound(Vec::new());
                record.set(
                    "id",
                    Tag::String(format!("minecraft:{}", disc.name)),
                );
                record.set("Count", Tag::Byte(state.item.count.min(127) as i8));
                if let Some(meta) = meta {
                    let mut tag_meta = Tag::Compound(Vec::new());
                    meta.write_to_nbt(&mut tag_meta);
                    if matches!(&tag_meta, Tag::Compound(v) if !v.is_empty()) {
                        record.set("tag", tag_meta);
                    }
                }
                tag.set("RecordItem", record);
            }
        }
        tag.set("IsPlaying", Tag::Byte(state.is_playing as i8));
        tag.set("RecordStartTick", Tag::Long(state.record_started_tick));
        tag.set("TickCount", Tag::Long(state.tick_count));
        tag
    }
}

/// Retire les champs connus avant de les réécrire (les champs inconnus du
/// compound d'origine restent).
fn tee_off_known(tag: &mut Tag) {
    tag.remove("RecordItem");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn disc(name: &str) -> ItemStack {
        data();
        let id = crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .unwrap_or_else(|| panic!("disque {name}"));
        ItemStack::new_item(id, 1)
    }

    #[test]
    fn item_meta_record_item_et_pose() {
        use crate::minecraft_data::BlockEntityItem;

        data();
        let mut record_meta = ItemMeta::new();
        record_meta.custom_name = Some("Mon disque".to_string());
        let mut meta = ItemMeta::new();
        meta.block_entity_record = Some(BlockEntityItem {
            slot: 0,
            id: "minecraft:music_disc_cat".to_string(),
            count: 1,
            damage: 0,
            meta: Some(Box::new(record_meta.clone())),
            raw_tag: Some(crate::minecraft_data::tag_to_hex(&Tag::Compound(vec![(
                "CustomRaw".to_string(),
                Tag::Int(5),
            )]))),
        });
        let nbt = meta.to_nbt();
        let bet = nbt
            .get("BlockEntityTag")
            .and_then(Tag::as_compound)
            .expect("BlockEntityTag");
        assert_eq!(
            bet.iter().find(|(k, _)| k == "id").and_then(|(_, v)| v.as_str()),
            Some("minecraft:jukebox")
        );
        let record = bet
            .iter()
            .find(|(k, _)| k == "RecordItem")
            .map(|(_, v)| v)
            .expect("RecordItem");
        assert_eq!(record.get("id").and_then(Tag::as_str), Some("minecraft:music_disc_cat"));
        assert_eq!(record.get("Count").and_then(Tag::as_i8), Some(1));
        assert!(record.get("Slot").is_none(), "ItemStack.save sans Slot");
        let nested = record.get("tag").expect("tag du disque");
        assert_eq!(
            nested.get("CustomRaw").and_then(Tag::as_i32),
            Some(5),
            "champ inconnu du tag préservé"
        );

        let back = ItemMeta::from_nbt(&nbt);
        let rec = back.block_entity_record.as_ref().expect("RecordItem relu");
        assert_eq!(rec.id, "minecraft:music_disc_cat");
        assert_eq!(rec.count, 1);
        assert_eq!(
            rec.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Mon disque")
        );
        let (stack, stack_meta) = record_from_item_meta(&back).expect("pile disque");
        assert_eq!(stack.id, crate::minecraft_data::item_id_by_name("music_disc_cat").unwrap() as u16);
        assert_eq!(stack.count, 1);
        assert_eq!(
            stack_meta.and_then(|m| m.custom_name),
            Some("Mon disque".to_string())
        );

        // Effacer `RecordItem` retire `BlockEntityTag` (id `minecraft:jukebox`
        // compris) s'il ne reste rien d'autre.
        let cleared = ItemMeta::new().to_nbt_preserving(&nbt);
        assert!(cleared.get("BlockEntityTag").is_none());
    }

    #[test]
    fn table_des_disques_vanilla_1_20_1() {
        data();
        assert_eq!(MUSIC_DISCS.len(), 16);
        for disc in MUSIC_DISCS {
            let id = crate::minecraft_data::item_id_by_name(disc.name)
                .and_then(|id| u16::try_from(id).ok())
                .unwrap_or_else(|| panic!("item {}", disc.name));
            let stack = ItemStack::new_item(id, 1);
            assert_eq!(disc_info_stack(stack), Some(disc));
            assert!((1..=15).contains(&disc.analog_output));
            assert!(disc.length_seconds > 60);
            assert_eq!(
                crate::audio::jukebox_disc_key(disc.name),
                Some(disc.sound_key)
            );
        }
        // Méta d'un disque : `music_disc_13` = sortie 1, durée 178 s.
        let info = disc_info_name("music_disc_13").unwrap();
        assert_eq!(info.analog_output, 1);
        assert_eq!(info.length_seconds, 178);
    }

    #[test]
    fn insertion_tick_fin_et_ejection() {
        let mut state = JukeboxState::new();
        // Refus d'un item non-disque et d'un second disque.
        assert!(!state.set_record(ItemStack::new_item(1, 1), None));
        assert!(state.set_record(disc("music_disc_11"), None));
        assert!(!state.set_record(disc("music_disc_cat"), None));
        assert!(state.is_record_playing());
        assert_eq!(state.analog_output(), 11);
        assert_eq!(state.record_length_ticks(), Some(71 * 20));
        assert_eq!(
            state.take_pending_effects(),
            vec![JukeboxEffect::Start {
                item_id: disc("music_disc_11").id
            }]
        );

        // 20 premiers ticks : un événement Play au 20ᵉ, puis tous les 20.
        for _ in 0..19 {
            state.tick();
            assert!(state.take_pending_effects().is_empty());
        }
        state.tick();
        assert_eq!(state.take_pending_effects(), vec![JukeboxEffect::Play]);
        assert!(state.is_record_playing());

        // Fin du morceau : `RecordStartTick + longueur + 20`.
        state.tick_count = state.record_started_tick + 71 * 20 + 19;
        state.tick();
        assert!(state.is_record_playing(), "padding de 20 ticks");
        state.tick();
        assert!(!state.is_record_playing());
        assert_eq!(state.take_pending_effects(), vec![JukeboxEffect::Stop]);
        // Le disque reste dans le juke-box (`has_record` vrai).
        assert_eq!(state.item.id, disc("music_disc_11").id);

        // `removeItem` : vide et retire le disque.
        let (taken, meta) = state.take_record().expect("disque retiré");
        assert_eq!(taken.id, disc("music_disc_11").id);
        assert!(meta.is_none());
        assert!(state.item.is_empty());
        assert!(!state.is_record_playing());
        assert_eq!(state.analog_output(), 0);
        assert_eq!(state.take_pending_effects(), vec![JukeboxEffect::Stop]);
        assert!(state.take_record().is_none());
    }

    #[test]
    fn anvil_round_trip_et_metadonnees_disque() {
        let mut state = JukeboxState::new();
        let mut meta = ItemMeta::new();
        meta.custom_name = Some("Mon disque".to_string());
        assert!(state.set_record(disc("music_disc_pigstep"), Some(meta.clone())));
        state.tick_count = 123;
        state.record_started_tick = 100;
        state.is_playing = false; // morceau terminé : IsPlaying=false
        state.take_pending_effects();
        let original = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:jukebox".into())),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let out = JukeboxState::to_anvil(
            Some(&original),
            &state,
            state.meta.as_ref(),
            5,
            6,
            7,
        );
        assert_eq!(
            out.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        let record = out.get("RecordItem").expect("RecordItem");
        assert_eq!(
            record.get("id").and_then(Tag::as_str),
            Some("minecraft:music_disc_pigstep")
        );
        let (parsed, parsed_meta) = JukeboxState::from_anvil(&out);
        assert_eq!(parsed.item.id, state.item.id);
        assert_eq!(parsed.item.count, 1);
        assert!(!parsed.is_playing);
        assert_eq!(parsed.record_started_tick, 100);
        assert_eq!(parsed.tick_count, 123);
        assert_eq!(
            parsed_meta.and_then(|m| m.custom_name.clone()),
            Some("Mon disque".to_string())
        );
        assert_eq!(state.meta.and_then(|m| m.custom_name.clone()), Some("Mon disque".to_string()));
    }
}
