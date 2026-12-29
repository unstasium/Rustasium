// world/bossbar.rs — Barres de boss personnalisées (`CustomBossEvents` /
// `CustomBossEvent`, 1.20.1).
//
// Portage fidèle du modèle serveur Vanilla :
//   - `server/bossevents/CustomBossEvents.java` : registre par identifiant
//     (`ResourceLocation`), création/retrait/énumération ;
//   - `server/bossevents/CustomBossEvent.java` : `name` (composant texte),
//     `color` (`BossBarColor.WHITE` par défaut), `overlay`
//     (`BossBarOverlay.PROGRESS` par défaut), `value` (0) / `max` (100),
//     `visible` (true), joueurs destinataires, et calcul de progression
//     `Mth.clamp((float)value / (float)max, 0.0F, 1.0F)` ;
//   - `server/level/ServerBossEvent.java` : un bar n'est diffusé qu'aux joueurs
//     de son ensemble et seulement s'il est visible.
//
// Écart documenté : le moteur n'a qu'un joueur local (pas de réseau) ; les
// destinataires sont identifiés par leur pseudo (`players`), et un bar est
// affiché au joueur local s'il est `visible` et que `players` le contient
// (équivalent de l'envoi `ClientboundBossEventPacket.createAddPacket`).
//
// Persistance et NBT Java :
//   · `CustomBossEvents.save`/`load` (compound `Data.CustomBossEvents` de
//     `level.dat`, clés `Name`/`Visible`/`Value`/`Max`/`Color`/`Overlay`/
//     `DarkenScreen`/`PlayBossMusic`/`CreateWorldFog`/`Players` en UUID) sont
//     portés par [`CustomBossBars::write_anvil_tag`] et
//     [`CustomBossBars::from_anvil_tag`] ; les barres sont persistées en JSON
//     natif (`level.json`, champ `custom_bossbars`) ;
//   · écart : le modèle stocke les destinataires par pseudo ; à l'import Java
//     un UUID qui n'est pas celui du joueur local est ignoré (pas de liste de
//     joueurs distants), et à l'export Java seuls le joueur local (si son UUID
//     Java est connu) et les UUID déjà présents sont écrits.

use std::collections::{BTreeMap, BTreeSet};

use crate::entity::boss::{BossBarColor, BossBarOverlay, BossBarState};

/// Barre de boss personnalisée (`CustomBossEvent`).
#[derive(Debug, Clone, PartialEq)]
pub struct CustomBossBar {
    /// Identifiant `namespace:chemin` (`CustomBossEvent.getTextId`).
    pub id: String,
    /// Nom affiché, texte brut d'un composant (`BossEvent.getName`).
    pub name: String,
    /// Couleur (`BossEvent.BossBarColor`).
    pub color: BossBarColor,
    /// Style / découpes (`BossEvent.BossBarOverlay`).
    pub overlay: BossBarOverlay,
    /// Valeur entière (`CustomBossEvent.getValue`).
    pub value: i32,
    /// Maximum (`CustomBossEvent.getMax`, défaut 100).
    pub max: i32,
    /// Progression bornée `[0, 1]` (`ServerBossEvent.getProgress`).
    pub progress: f32,
    /// Visibilité (`ServerBossEvent.isVisible`).
    pub visible: bool,
    /// `BossEvent.shouldDarkenScreen` (`DarkenScreen` NBT, défaut `false`).
    pub darken_screen: bool,
    /// `BossEvent.shouldPlayBossMusic` (`PlayBossMusic`, défaut `false`).
    pub play_boss_music: bool,
    /// `BossEvent.shouldCreateWorldFog` (`CreateWorldFog`, défaut `false`).
    pub create_world_fog: bool,
    /// Joueurs destinataires (`CustomBossEvent.players`, ensemble de pseudos).
    pub players: BTreeSet<String>,
}

impl CustomBossBar {
    /// `new CustomBossEvent(id, name)` : blanc, `PROGRESS`, valeur 0,
    /// maximum 100, visible, aucun joueur, progression 0.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            color: BossBarColor::White,
            overlay: BossBarOverlay::Progress,
            value: 0,
            max: 100,
            progress: 0.0,
            visible: true,
            darken_screen: false,
            play_boss_music: false,
            create_world_fog: false,
            players: BTreeSet::new(),
        }
    }

    /// `BossEvent.setDarkenScreen`.
    pub fn set_darken_screen(&mut self, darken: bool) {
        self.darken_screen = darken;
    }

    /// `BossEvent.setPlayBossMusic`.
    pub fn set_play_boss_music(&mut self, play: bool) {
        self.play_boss_music = play;
    }

    /// `BossEvent.setCreateWorldFog`.
    pub fn set_create_world_fog(&mut self, fog: bool) {
        self.create_world_fog = fog;
    }

    /// Nom d'affichage des messages de commande
    /// (`CustomBossEvent.getDisplayName` : `ComponentUtils.wrapInSquareBrackets`,
    /// la couleur étant portée par le style du composant).
    pub fn display_name(&self) -> String {
        format!("[{}]", self.name)
    }

    /// `CustomBossEvent.setProgress(Mth.clamp(value / max, 0.0F, 1.0F))` :
    /// la progression est toujours bornée à `[0, 1]`.
    pub fn set_progress(&mut self, progress: f32) {
        self.progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Recalcule la progression depuis `value` / `max` (`CustomBossEvent`).
    fn refresh_progress(&mut self) {
        let progress = if self.max > 0 {
            self.value as f32 / self.max as f32
        } else if self.value > 0 {
            // `value / 0.0F` → +Infinity, borné à 1.0.
            1.0
        } else {
            0.0
        };
        self.set_progress(progress);
    }

    /// `CustomBossEvent.setValue` : la valeur brute est conservée telle quelle
    /// (elle peut dépasser `max`), seule la progression est bornée.
    pub fn set_value(&mut self, value: i32) {
        self.value = value;
        self.refresh_progress();
    }

    /// `CustomBossEvent.setMax` : maximum modifié puis progression recalculée.
    pub fn set_max(&mut self, max: i32) {
        self.max = max;
        self.refresh_progress();
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn set_color(&mut self, color: BossBarColor) {
        self.color = color;
    }

    pub fn set_overlay(&mut self, overlay: BossBarOverlay) {
        self.overlay = overlay;
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// `CustomBossEvent.addPlayer(ServerPlayer)` : vrai si le joueur a été
    /// ajouté (absent auparavant).
    pub fn add_player(&mut self, player: &str) -> bool {
        self.players.insert(player.to_string())
    }

    /// `CustomBossEvent.removePlayer(ServerPlayer)` : vrai si le joueur était
    /// présent.
    pub fn remove_player(&mut self, player: &str) -> bool {
        self.players.remove(player)
    }

    /// `CustomBossEvent.setPlayers(Collection<ServerPlayer>)` : remplace
    /// l'ensemble des destinataires ; renvoie vrai si un joueur a été ajouté ou
    /// retiré (faux = aucun changement, `commands.bossbar.set.players.unchanged`).
    pub fn set_players(&mut self, players: &[String]) -> bool {
        let next: BTreeSet<String> = players.iter().cloned().collect();
        if next == self.players {
            return false;
        }
        self.players = next;
        true
    }

    /// Liste triée des destinataires (pseudos « en ligne » du moteur).
    pub fn player_names(&self) -> Vec<String> {
        self.players.iter().cloned().collect()
    }

    /// Le bar est-il diffusé au joueur donné ? (`visible` + ensemble `players`).
    pub fn is_shown_to(&self, player: &str) -> bool {
        self.visible && self.players.contains(player)
    }

    /// État HUD (`ServerBossEvent` : propriétés de style/visibilité).
    pub fn state(&self) -> BossBarState {
        BossBarState {
            name: self.name.clone(),
            progress: self.progress,
            color: self.color,
            overlay: self.overlay,
            darken_screen: self.darken_screen,
            play_boss_music: self.play_boss_music,
            create_world_fog: self.create_world_fog,
            visible: self.visible,
        }
    }
}

/// Alias Java historique (`CustomBossEvent`).
pub type CustomBossEvent = CustomBossBar;

/// Registre des barres personnalisées (`CustomBossEvents`).
///
/// Indexé par identifiant canonique (`namespace:chemin`). `BTreeMap` donne un
/// ordre stable (création/énumération déterministes dans les messages et le HUD)
/// là où Vanilla utilise une `HashMap`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomBossBars {
    events: BTreeMap<String, CustomBossBar>,
}

impl CustomBossBars {
    pub fn new() -> Self {
        Self::default()
    }

    /// `CustomBossEvents.get(ResourceLocation)`.
    pub fn get(&self, id: &str) -> Option<&CustomBossBar> {
        self.events.get(id)
    }

    /// Variante mutable de [`Self::get`].
    pub fn get_mut(&mut self, id: &str) -> Option<&mut CustomBossBar> {
        self.events.get_mut(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.events.contains_key(id)
    }

    /// `CustomBossEvents.create` : faux si l'identifiant existe déjà
    /// (`commands.bossbar.create.failed`).
    pub fn create(&mut self, id: &str, name: impl Into<String>) -> bool {
        if self.events.contains_key(id) {
            return false;
        }
        self.events
            .insert(id.to_string(), CustomBossBar::new(id, name));
        true
    }

    /// `CustomBossEvents.remove` : renvoie la barre retirée.
    pub fn remove(&mut self, id: &str) -> Option<CustomBossBar> {
        self.events.remove(id)
    }

    /// `CustomBossEvents.getIds` (identifiants triés).
    pub fn ids(&self) -> Vec<String> {
        self.events.keys().cloned().collect()
    }

    /// `CustomBossEvents.getEvents` (ordre trié par identifiant).
    pub fn iter(&self) -> impl Iterator<Item = &CustomBossBar> {
        self.events.values()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Barres effectivement diffusées au joueur local, dans l'ordre du HUD :
    /// `visible` et présentes dans `players`.
    pub fn states_for_player(&self, player: &str) -> Vec<BossBarState> {
        self.events
            .values()
            .filter(|bar| bar.is_shown_to(player))
            .map(CustomBossBar::state)
            .collect()
    }

    /// Réinsère une barre restaurée (`CustomBossEvent.load`) à son identifiant.
    pub fn insert_restored(&mut self, bar: CustomBossBar) {
        self.events.insert(bar.id.clone(), bar);
    }

    /// `CustomBossEvents.save` : compound NBT `Data.CustomBossEvents`, clés =
    /// identifiants, valeurs = `CustomBossEvent.save`. `uuid_of` convertit un
    /// pseudo destinataire en UUID Java (`None` = non exportable, ignoré).
    pub fn write_anvil_tag<F>(&self, uuid_of: F) -> mc_anvil::nbt::Tag
    where
        F: Fn(&str) -> Option<[i32; 4]>,
    {
        use mc_anvil::nbt::Tag;
        let mut entries = Vec::with_capacity(self.events.len());
        for bar in self.events.values() {
            let players = bar
                .players
                .iter()
                .filter_map(|name| uuid_of(name))
                .map(|uuid| Tag::IntArray(uuid.to_vec()))
                .collect();
            entries.push((
                bar.id.clone(),
                Tag::Compound(vec![
                    (
                        "Name".to_string(),
                        Tag::String(crate::minecraft_data::component_json_text(&bar.name)),
                    ),
                    ("Visible".to_string(), Tag::Byte(bar.visible as i8)),
                    ("Value".to_string(), Tag::Int(bar.value)),
                    ("Max".to_string(), Tag::Int(bar.max)),
                    (
                        "Color".to_string(),
                        Tag::String(bar.color.name().to_string()),
                    ),
                    (
                        "Overlay".to_string(),
                        Tag::String(bar.overlay.name().to_string()),
                    ),
                    (
                        "DarkenScreen".to_string(),
                        Tag::Byte(bar.darken_screen as i8),
                    ),
                    (
                        "PlayBossMusic".to_string(),
                        Tag::Byte(bar.play_boss_music as i8),
                    ),
                    (
                        "CreateWorldFog".to_string(),
                        Tag::Byte(bar.create_world_fog as i8),
                    ),
                    (
                        "Players".to_string(),
                        Tag::List {
                            elem_type: 11,
                            items: players,
                        },
                    ),
                ]),
            ));
        }
        Tag::Compound(entries)
    }

    /// `CustomBossEvents.load` : relit le compound `Data.CustomBossEvents`.
    /// Les UUID listés dans `Players` sont conservés sous leur forme texte
    /// canonique (l'application remappe éventuellement celui du joueur local).
    pub fn from_anvil_tag(tag: &mc_anvil::nbt::Tag) -> Self {
        use mc_anvil::nbt::Tag;
        let mut bars = CustomBossBars::new();
        let Some(entries) = tag.as_compound() else {
            return bars;
        };
        let bool_of = |compound: &Tag, key: &str| -> bool {
            matches!(compound.get(key), Some(Tag::Byte(v)) if *v != 0)
        };
        let int_of = |compound: &Tag, key: &str, default: i32| -> i32 {
            match compound.get(key) {
                Some(Tag::Byte(v)) => i32::from(*v),
                Some(Tag::Short(v)) => i32::from(*v),
                Some(Tag::Int(v)) => *v,
                _ => default,
            }
        };
        for (id, value) in entries {
            if value.as_compound().is_none() {
                continue;
            }
            let name = value
                .get("Name")
                .and_then(|t| t.as_str())
                .map(crate::minecraft_data::component_plain_text)
                .unwrap_or_default();
            let mut bar = CustomBossBar::new(id.clone(), name);
            bar.visible = bool_of(value, "Visible");
            bar.max = int_of(value, "Max", 100);
            bar.set_value(int_of(value, "Value", 0));
            bar.color = BossBarColor::by_name(
                value.get("Color").and_then(|t| t.as_str()).unwrap_or("white"),
            );
            bar.overlay = BossBarOverlay::by_name(
                value.get("Overlay").and_then(|t| t.as_str()).unwrap_or("progress"),
            );
            bar.darken_screen = bool_of(value, "DarkenScreen");
            bar.play_boss_music = bool_of(value, "PlayBossMusic");
            bar.create_world_fog = bool_of(value, "CreateWorldFog");
            if let Some(players) = value.get("Players").and_then(|t| t.as_list()) {
                for p in players {
                    if let Tag::IntArray(uuid) = p {
                        if uuid.len() == 4 {
                            bar.players.insert(uuid_to_string([
                                uuid[0], uuid[1], uuid[2], uuid[3],
                            ]));
                        }
                    }
                }
            }
            bars.events.insert(id.clone(), bar);
        }
        bars
    }
}

/// Formate un UUID Java (`IntArray` de 4 entiers) en texte canonique
/// `8-4-4-4-12` minuscule.
pub fn uuid_to_string(uuid: [i32; 4]) -> String {
    let hi = ((uuid[0] as u32 as u64) << 32) | (uuid[1] as u32 as u64);
    let lo = ((uuid[2] as u32 as u64) << 32) | (uuid[3] as u32 as u64);
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (hi >> 32) as u32,
        ((hi >> 16) & 0xFFFF) as u16,
        (hi & 0xFFFF) as u16,
        ((lo >> 48) & 0xFFFF) as u16,
        lo & 0xFFFF_FFFF_FFFF
    )
}

/// Parse un UUID canonique `8-4-4-4-12` vers ses quatre entiers Java.
pub fn parse_uuid_string(text: &str) -> Option<[i32; 4]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let part = |range: std::ops::Range<usize>| -> Option<u32> {
        u32::from_str_radix(&hex[range], 16).ok()
    };
    Some([
        part(0..8)? as i32,
        part(8..16)? as i32,
        part(16..24)? as i32,
        part(24..32)? as i32,
    ])
}

/// Alias Java historique (`CustomBossEvents`).
pub type CustomBossEvents = CustomBossBars;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_valeurs_par_defaut_vanilla() {
        let mut bars = CustomBossBars::new();
        assert!(bars.is_empty());
        assert!(bars.create("demo:bar", "Monstre"));
        assert!(!bars.create("demo:bar", "Autre"), "id déjà utilisé");

        let bar = bars.get("demo:bar").expect("barre créée");
        assert_eq!(bar.id, "demo:bar");
        assert_eq!(bar.name, "Monstre");
        assert_eq!(bar.display_name(), "[Monstre]");
        assert_eq!(bar.color, BossBarColor::White);
        assert_eq!(bar.overlay, BossBarOverlay::Progress);
        assert_eq!(bar.value, 0);
        assert_eq!(bar.max, 100);
        assert_eq!(bar.progress, 0.0);
        assert!(bar.visible);
        assert!(bar.players.is_empty());
        assert!(bars.contains("demo:bar"));
        assert_eq!(bars.ids(), vec!["demo:bar".to_string()]);
        assert_eq!(bars.len(), 1);
    }

    #[test]
    fn valeur_et_max_bornent_la_progression() {
        let mut bar = CustomBossBar::new("demo:bar", "Bar");
        bar.set_value(50);
        assert_eq!(bar.value, 50);
        assert_eq!(bar.progress, 0.5);
        bar.set_max(200);
        assert_eq!(bar.max, 200);
        assert_eq!(bar.progress, 0.25);
        // La valeur brute n'est pas bornée par Vanilla ; la progression l'est.
        bar.set_value(500);
        assert_eq!(bar.value, 500);
        assert_eq!(bar.progress, 1.0);
        bar.set_value(-10);
        assert_eq!(bar.value, -10);
        assert_eq!(bar.progress, 0.0);
        bar.set_progress(f32::NAN);
        assert_eq!(bar.progress, 0.0);
        bar.set_progress(2.0);
        assert_eq!(bar.progress, 1.0);
        // `setMax(0)` ne panique pas.
        bar.set_value(10);
        bar.set_max(0);
        assert_eq!(bar.max, 0);
        assert_eq!(bar.progress, 1.0);
        bar.set_value(0);
        assert_eq!(bar.progress, 0.0);
    }

    #[test]
    fn joueurs_et_diffusion_au_joueur_local() {
        let mut bars = CustomBossBars::new();
        bars.create("demo:bar", "Bar");

        {
            let bar = bars.get_mut("demo:bar").unwrap();
            assert!(!bar.is_shown_to("Player"), "aucun destinataire au départ");
            assert!(bar.add_player("Player"));
            assert!(!bar.add_player("Player"), "déjà présent");
            assert!(bar.is_shown_to("Player"));
            assert!(!bar.is_shown_to("Alex"));
            assert_eq!(bar.player_names(), vec!["Player".to_string()]);

            // `setPlayers` renvoie faux sans changement, vrai sinon.
            assert!(!bar.set_players(&["Player".to_string()]));
            assert!(bar.set_players(&[]));
            assert!(!bar.is_shown_to("Player"));
            assert!(bar.set_players(&["Player".to_string(), "Alex".to_string()]));
            assert_eq!(
                bar.player_names(),
                vec!["Alex".to_string(), "Player".to_string()]
            );
        }

        // visible=false masque le bar même pour un destinataire présent.
        bars.get_mut("demo:bar").unwrap().set_visible(false);
        assert!(!bars.get("demo:bar").unwrap().is_shown_to("Player"));
        assert!(bars.states_for_player("Player").is_empty());

        bars.get_mut("demo:bar").unwrap().set_visible(true);
        let states = bars.states_for_player("Player");
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].name, "Bar");
        assert_eq!(states[0].color, BossBarColor::White);
        assert_eq!(states[0].overlay, BossBarOverlay::Progress);
        assert_eq!(states[0].progress, 0.0);
        assert!(states[0].visible);
        assert!(bars.states_for_player("Inconnu").is_empty());

        {
            let bar = bars.get_mut("demo:bar").unwrap();
            assert!(bar.remove_player("Alex"));
            assert!(!bar.remove_player("Alex"));
            bar.set_name("Renommé");
            bar.set_color(BossBarColor::Red);
            bar.set_overlay(BossBarOverlay::Notched10);
            bar.set_value(30);
        }
        let state = bars.states_for_player("Player").remove(0);
        assert_eq!(state.name, "Renommé");
        assert_eq!(state.color, BossBarColor::Red);
        assert_eq!(state.overlay, BossBarOverlay::Notched10);
        assert_eq!(state.progress, 0.3);
        assert!(!state.darken_screen);
        assert!(!state.play_boss_music);
        assert!(!state.create_world_fog);

        assert!(bars.remove("demo:bar").is_some());
        assert!(bars.remove("demo:bar").is_none());
        assert!(bars.is_empty());
    }

    #[test]
    fn persistance_nbt_custom_boss_events_et_uuid() {
        let mut bars = CustomBossBars::new();
        bars.create("demo:bar", "Monstre");
        {
            let bar = bars.get_mut("demo:bar").unwrap();
            bar.set_value(42);
            bar.set_max(100);
            bar.set_color(BossBarColor::Red);
            bar.set_overlay(BossBarOverlay::Notched10);
            bar.set_visible(false);
            bar.set_darken_screen(true);
            bar.set_play_boss_music(true);
            bar.set_create_world_fog(true);
            bar.add_player("Steve");
        }
        let uuid = [0x1122_3344u32 as i32, 0x5566_7788u32 as i32, -0x6655_4433, -0x2211_00FF];
        let tag = bars.write_anvil_tag(|name| (name == "Steve").then_some(uuid));
        let compound = tag.as_compound().expect("compound");
        assert_eq!(compound.len(), 1);
        let entry = tag.get("demo:bar").expect("entrée demo:bar");
        assert_eq!(entry.get("Max"), Some(&mc_anvil::nbt::Tag::Int(100)));
        assert_eq!(entry.get("Value"), Some(&mc_anvil::nbt::Tag::Int(42)));
        assert_eq!(entry.get("Visible"), Some(&mc_anvil::nbt::Tag::Byte(0)));
        assert_eq!(entry.get("DarkenScreen"), Some(&mc_anvil::nbt::Tag::Byte(1)));
        assert_eq!(entry.get("PlayBossMusic"), Some(&mc_anvil::nbt::Tag::Byte(1)));
        assert_eq!(entry.get("CreateWorldFog"), Some(&mc_anvil::nbt::Tag::Byte(1)));
        let players = entry.get("Players").and_then(|t| t.as_list()).unwrap();
        assert_eq!(players.len(), 1);
        assert_eq!(players[0], mc_anvil::nbt::Tag::IntArray(uuid.to_vec()));
        let uuid_text = uuid_to_string(uuid);
        assert_eq!(parse_uuid_string(&uuid_text), Some(uuid));
        assert_eq!(uuid_text, "11223344-5566-7788-99aa-bbcdddeeff01");

        let back = CustomBossBars::from_anvil_tag(&tag);
        let bar = back.get("demo:bar").expect("barre relue");
        assert_eq!(bar.name, "Monstre");
        assert_eq!(bar.value, 42);
        assert_eq!(bar.max, 100);
        assert!(!bar.visible);
        assert_eq!(bar.color, BossBarColor::Red);
        assert_eq!(bar.overlay, BossBarOverlay::Notched10);
        assert!(bar.darken_screen);
        assert!(bar.play_boss_music);
        assert!(bar.create_world_fog);
        assert!(bar.players.contains(&uuid_text));
        assert!(back.states_for_player("Steve").is_empty(), "visible=false");
    }

}
