// gamerules.rs - Table des règles de jeu Vanilla 1.20.1 (portée de `GameRules.java`).
//
// Catégories et règles dans l'ordre de l'enum `GameRules.Category`, chacune triée par
// id — exactement comme `EditGameRulesScreen.RuleList`.
//
// Écarts documentés : `disableElytraMovementCheck` ne sert qu'au contrôle
// anti-triche réseau (`ServerGamePacketListenerImpl.handleMovePlayer`) et
// `spectatorsGenerateChunks` n'est consultée nulle part dans le code serveur
// Java 1.20.1 (règle dormante) : sans couche réseau, ces deux règles restent
// persistées sans effet moteur. `forgiveDeadPlayers`, `globalSoundEvents` et
// `maxCommandChainLength` sont câblées côté app/world.

/// Type d'une règle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool(bool),
    Int(i64),
}

/// Une règle de jeu.
pub struct Rule {
    pub id: &'static str,
    pub kind: Kind,
}

const fn b(id: &'static str, def: bool) -> Rule {
    Rule {
        id,
        kind: Kind::Bool(def),
    }
}
const fn i(id: &'static str, def: i64) -> Rule {
    Rule {
        id,
        kind: Kind::Int(def),
    }
}

/// (clé de catégorie `gamerule.category.*`, règles triées par id).
pub const CATEGORIES: &[(&str, &[Rule])] = &[
    (
        "gamerule.category.player",
        &[
            b("disableElytraMovementCheck", false),
            b("doImmediateRespawn", false),
            b("doLimitedCrafting", false),
            b("drowningDamage", true),
            b("fallDamage", true),
            b("fireDamage", true),
            b("freezeDamage", true),
            b("keepInventory", false),
            b("naturalRegeneration", true),
            i("playersSleepingPercentage", 100),
            i("spawnRadius", 10),
            b("spectatorsGenerateChunks", true),
        ],
    ),
    (
        "gamerule.category.mobs",
        &[
            b("disableRaids", false),
            b("forgiveDeadPlayers", true),
            i("maxEntityCramming", 24),
            b("mobGriefing", true),
            b("universalAnger", false),
        ],
    ),
    (
        "gamerule.category.spawning",
        &[
            b("doInsomnia", true),
            // **Écart documenté** : Vanilla a `doMobSpawning = true` ; ici le
            // défaut est **false** à la demande du projet (mobs désactivés par
            // défaut). `/gamerule doMobSpawning true` réactive le cycle de spawn
            // (cf. `app/mobs.rs`).
            b("doMobSpawning", false),
            b("doPatrolSpawning", true),
            b("doTraderSpawning", true),
            b("doWardenSpawning", true),
        ],
    ),
    (
        "gamerule.category.drops",
        &[
            b("blockExplosionDropDecay", true),
            b("doEntityDrops", true),
            b("doMobLoot", true),
            b("doTileDrops", true),
            b("mobExplosionDropDecay", true),
            b("tntExplosionDropDecay", false),
        ],
    ),
    (
        "gamerule.category.updates",
        &[
            b("doDaylightCycle", true),
            b("doFireTick", true),
            b("doVinesSpread", true),
            b("doWeatherCycle", true),
            b("lavaSourceConversion", false),
            i("randomTickSpeed", 3),
            i("snowAccumulationHeight", 1),
            b("waterSourceConversion", true),
        ],
    ),
    (
        "gamerule.category.chat",
        &[
            b("announceAdvancements", true),
            b("commandBlockOutput", true),
            b("logAdminCommands", true),
            b("sendCommandFeedback", true),
            b("showDeathMessages", true),
        ],
    ),
    (
        "gamerule.category.misc",
        &[
            i("commandModificationBlockLimit", 32768),
            b("globalSoundEvents", true),
            i("maxCommandChainLength", 65536),
            b("reducedDebugInfo", false),
        ],
    ),
];

/// Valeurs courantes des règles (bool stockés en 0/1).
#[derive(Clone)]
pub struct GameRules {
    pub values: std::collections::HashMap<String, i64>,
}

impl Default for GameRules {
    fn default() -> Self {
        let mut values = std::collections::HashMap::new();
        for (_, rules) in CATEGORIES {
            for r in *rules {
                values.insert(
                    r.id.to_string(),
                    match r.kind {
                        Kind::Bool(v) => v as i64,
                        Kind::Int(v) => v,
                    },
                );
            }
        }
        Self { values }
    }
}

impl GameRules {
    pub fn get(&self, id: &str) -> i64 {
        *self.values.get(id).unwrap_or(&0)
    }
    pub fn set(&mut self, id: &str, v: i64) {
        self.values.insert(id.to_string(), v);
    }
    pub fn toggle(&mut self, id: &str) {
        let v = self.get(id);
        self.set(id, if v != 0 { 0 } else { 1 });
    }

    /// Copie des valeurs (snapshot de l'écran `EditGameRulesScreen` : le Java
    /// édite `getGameRules().copy()` et ne renvoie la copie que sur « Done »).
    pub fn snapshot(&self) -> Self {
        self.clone()
    }

    /// Valeurs à sérialiser dans `level.json` (`GameRules` de `level.dat`).
    pub fn to_map(&self) -> std::collections::HashMap<String, i64> {
        self.values.clone()
    }

    /// Relit les valeurs d'un `level.json` : les règles absentes gardent leur
    /// défaut Vanilla, les règles inconnues sont conservées telles quelles
    /// (`GameRules.load` tolère les règles non reconnues en les gardant).
    pub fn from_map(map: &std::collections::HashMap<String, i64>) -> Self {
        let mut rules = Self::default();
        for (id, v) in map {
            rules.values.insert(id.clone(), *v);
        }
        rules
    }

    /// `doMobSpawning` (défaut **false** ici, cf. table) : le cycle de spawn
    /// des mobs est piloté par cette règle dans `app/mobs.rs`.
    pub fn do_mob_spawning(&self) -> bool {
        self.get("doMobSpawning") != 0
    }
}

// ───────────────────────────── Modes de jeu ──────────────────────────────────
//
// `GameType` Vanilla 1.20.1 (0 survie, 1 créatif, 2 aventure, 3 spectateur) et
// ses gardes de comportement. Les helpers sont l'unique source de vérité des
// différences entre modes (le moteur ne teste plus `game_mode == 1`) :
//
//   · **Survie** : référence (minage à la dureté, drops, consommation, dégâts).
//   · **Créatif** : casse instantanée sans drops, pose gratuite, portée 5.0,
//     vol (double-tap saut), aucun dégât.
//   · **Aventure** : casse et pose interdites, interactions conservées
//     (`can_interact`), contour du bloc visé affiché.
//   · **Spectateur** : aucune collision (noclip), vol permanent, aucune
//     interaction, pas de ramassage, aucune mort, mobs qui ignorent le joueur.

/// Mode de jeu (`GameType` 1.20.1) : `index()` est la valeur stockée dans
/// `level.json`, `name()` le nom d'argument Vanilla de `/gamemode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameMode {
    /// `GameType.byId` : index hors bornes → survie (repli du portage, le Java
    /// renverrait `null`).
    pub fn from_index(i: u8) -> Self {
        match i {
            1 => GameMode::Creative,
            2 => GameMode::Adventure,
            3 => GameMode::Spectator,
            _ => GameMode::Survival,
        }
    }

    /// `GameType.getId()` : 0 survie, 1 créatif, 2 aventure, 3 spectateur.
    pub fn index(self) -> u8 {
        match self {
            GameMode::Survival => 0,
            GameMode::Creative => 1,
            GameMode::Adventure => 2,
            GameMode::Spectator => 3,
        }
    }

    /// Nom d'argument Vanilla (`survival`, `creative`, `adventure`,
    /// `spectator`) — sert aussi de clé de traduction (`gameMode.<name>`).
    pub fn name(self) -> &'static str {
        match self {
            GameMode::Survival => "survival",
            GameMode::Creative => "creative",
            GameMode::Adventure => "adventure",
            GameMode::Spectator => "spectator",
        }
    }

    /// Libellé localisé du mode : clé `gameMode.<name>` de `en_us.json`
    /// (« Creative Mode »), repli `gamemode.<name>`, puis littéral anglais.
    pub fn display(self) -> String {
        for key in [
            format!("gameMode.{}", self.name()),
            format!("gamemode.{}", self.name()),
        ] {
            let s = crate::minecraft_data::lang(&key);
            if !s.is_empty() {
                return s.to_string();
            }
        }
        match self {
            GameMode::Survival => "Survival Mode".to_string(),
            GameMode::Creative => "Creative Mode".to_string(),
            GameMode::Adventure => "Adventure Mode".to_string(),
            GameMode::Spectator => "Spectator Mode".to_string(),
        }
    }

    /// `GameType.byName` : noms complets **et alias historiques Vanilla** de
    /// `/gamemode` (`s`, `c`, `a`, `sp`), insensible à la casse.
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "survival" | "s" => Some(GameMode::Survival),
            "creative" | "c" => Some(GameMode::Creative),
            "adventure" | "a" => Some(GameMode::Adventure),
            "spectator" | "sp" => Some(GameMode::Spectator),
            _ => None,
        }
    }

    /// Les 4 noms d'arguments Vanilla, triés (suggestions du Tab — Vanilla ne
    /// propose que les noms complets, les alias restent acceptés au parse).
    pub fn all() -> [&'static str; 4] {
        ["survival", "creative", "adventure", "spectator"]
    }

    /// Alias historiques de `/gamemode` (`GameType.byName` ≤ 1.12).
    pub fn aliases() -> [(&'static str, GameMode); 4] {
        [
            ("s", GameMode::Survival),
            ("c", GameMode::Creative),
            ("a", GameMode::Adventure),
            ("sp", GameMode::Spectator),
        ]
    }

    /// Casser un bloc (`MultiPlayerGameMode.startDestroyBlock`) : survie et
    /// créatif ; interdit en aventure et spectateur.
    pub fn can_break(self) -> bool {
        matches!(self, GameMode::Survival | GameMode::Creative)
    }

    /// Poser un bloc (`BlockItem.canPlace`) : survie et créatif ; interdit en
    /// aventure (les interactions restent) et spectateur.
    pub fn can_place(self) -> bool {
        matches!(self, GameMode::Survival | GameMode::Creative)
    }

    /// Interagir (porte, levier, coffre, fourneau, briquet…) : tout sauf le
    /// spectateur (Vanilla `BlockState.use` refusé, « you can look but don't
    /// touch »).
    pub fn can_interact(self) -> bool {
        !matches!(self, GameMode::Spectator)
    }

    /// Le spectateur traverse les blocs (`Player.isSpectator` → pas de
    /// résolution de collision, plaques non déclenchées, pas de poussée des
    /// mobs).
    pub fn has_collision(self) -> bool {
        !matches!(self, GameMode::Spectator)
    }

    /// Vol autorisé (`Abilities.mayfly`) : créatif et spectateur.
    pub fn can_fly(self) -> bool {
        matches!(self, GameMode::Creative | GameMode::Spectator)
    }

    /// Comportements du créatif : casse instantanée **sans drops** et pose
    /// **sans consommation**. (Le vol et l'invulnérabilité ont leurs helpers.)
    pub fn is_creative_like(self) -> bool {
        matches!(self, GameMode::Creative)
    }

    /// Le joueur ne peut pas perdre son inventaire (invulnérable : créatif et
    /// spectateur — `Player.isInvulnerableTo`). Le **changement de mode** ne
    /// droppe jamais l'inventaire, quel que soit le mode.
    pub fn keeps_inventory(self) -> bool {
        self.is_invulnerable()
    }

    /// Ramassage des items au sol (`Player.take` / `ItemEntity.playerTouch`) :
    /// le spectateur ne ramasse rien.
    pub fn can_pick_up_items(self) -> bool {
        !matches!(self, GameMode::Spectator)
    }

    /// Invulnérabilité (`Abilities.invulnerable`) : créatif et spectateur ne
    /// prennent aucun dégât (mobs, `/kill`).
    pub fn is_invulnerable(self) -> bool {
        matches!(self, GameMode::Creative | GameMode::Spectator)
    }

    /// Les mobs peuvent-ils cibler le joueur (`EntitySelector.ATTACK_ALLOWED`) ?
    /// Le spectateur est ignoré par l'IA (`app/mobs.rs` passe alors `None`).
    /// Le créatif reste ciblé mais ses dégâts sont filtrés par
    /// `GameMode::is_invulnerable`.
    pub fn targetable(self) -> bool {
        !matches!(self, GameMode::Spectator)
    }

    /// Portée d'interaction des blocs (`Player.getBlockInteractionRange`) :
    /// 5,0 en créatif, 4,5 sinon.
    pub fn block_reach(self) -> f32 {
        if self.is_creative_like() {
            5.0
        } else {
            4.5
        }
    }
}

/// **Compatibilité** (fichiers hors périmètre, ex. `app/containers.rs`) : le
/// mode se compare encore à l'index NBT (`app.game_mode == 1`). Préférer les
/// helpers ci-dessus (`is_creative_like`, `can_break`…).
impl PartialEq<u8> for GameMode {
    fn eq(&self, other: &u8) -> bool {
        self.index() == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_table_and_defaults() {
        let total: usize = CATEGORIES.iter().map(|(_, r)| r.len()).sum();
        assert_eq!(total, 45);
        let g = GameRules::default();
        assert_eq!(g.get("keepInventory"), 0);
        assert_eq!(g.get("naturalRegeneration"), 1);
        assert_eq!(g.get("playersSleepingPercentage"), 100);
        assert_eq!(g.get("randomTickSpeed"), 3);
        // **Écart documenté** : `doMobSpawning` est false par défaut ici
        // (Vanilla : true) — les mobs sont désactivés par défaut.
        assert_eq!(g.get("doMobSpawning"), 0);
        assert!(!g.do_mob_spawning());
        // `from_map` partiel conserve le défaut false.
        let partial = std::collections::HashMap::from([("keepInventory".to_string(), 1)]);
        assert!(!GameRules::from_map(&partial).do_mob_spawning());
        // La règle se réactive (et se persiste) explicitement.
        let mut g = GameRules::default();
        g.set("doMobSpawning", 1);
        assert!(g.do_mob_spawning());
        assert_eq!(g.to_map().get("doMobSpawning"), Some(&1));
    }

    /// Les 4 modes : indices (`level.json`), noms, alias Vanilla, helpers de
    /// comportement.
    #[test]
    fn game_mode_indices_noms_et_helpers() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");

        // Indices / noms (aller-retour).
        for (i, mode) in [
            (0u8, GameMode::Survival),
            (1, GameMode::Creative),
            (2, GameMode::Adventure),
            (3, GameMode::Spectator),
        ] {
            assert_eq!(mode.index(), i);
            assert_eq!(GameMode::from_index(i), mode);
            assert!(!mode.name().is_empty());
        }
        // Index inconnu → survie (repli documenté).
        assert_eq!(GameMode::from_index(9), GameMode::Survival);

        // Noms et libellés localisés (`gameMode.<name>` de `en_us.json`).
        assert_eq!(GameMode::Creative.display(), "Creative Mode");
        assert_eq!(GameMode::Spectator.display(), "Spectator Mode");
        assert_eq!(
            GameMode::all(),
            ["survival", "creative", "adventure", "spectator"]
        );

        // Alias Vanilla de `/gamemode`.
        for (alias, mode) in GameMode::aliases() {
            assert_eq!(GameMode::parse(alias), Some(mode), "alias {alias}");
        }
        for mode in [
            GameMode::Survival,
            GameMode::Creative,
            GameMode::Adventure,
            GameMode::Spectator,
        ] {
            assert_eq!(GameMode::parse(mode.name()), Some(mode));
            assert_eq!(GameMode::parse(&mode.name().to_uppercase()), Some(mode));
        }
        assert_eq!(GameMode::parse("nope"), None);

        // Comportements par mode.
        let (s, c, a, sp) = (
            GameMode::Survival,
            GameMode::Creative,
            GameMode::Adventure,
            GameMode::Spectator,
        );
        assert!(s.can_break() && s.can_place() && s.can_interact());
        assert!(!s.can_fly() && s.has_collision() && !s.is_creative_like() && !s.is_invulnerable());
        assert!(c.can_break() && c.can_place() && c.can_interact());
        assert!(c.can_fly() && c.is_creative_like() && c.is_invulnerable() && c.keeps_inventory());
        assert!(!a.can_break() && !a.can_place() && a.can_interact());
        assert!(!a.can_fly() && a.has_collision() && !a.is_invulnerable());
        assert!(!sp.can_break() && !sp.can_place() && !sp.can_interact());
        assert!(sp.can_fly() && !sp.has_collision() && sp.is_invulnerable());
        assert!(!sp.can_pick_up_items() && !sp.targetable());
        assert!(s.can_pick_up_items() && c.can_pick_up_items() && a.can_pick_up_items());
        assert!(c.targetable() && s.targetable() && a.targetable());

        // Portée : 5,0 en créatif, 4,5 sinon (spectateur compris : il ne peut
        // de toute façon pas interagir).
        assert_eq!(c.block_reach(), 5.0);
        assert_eq!(s.block_reach(), 4.5);
        assert_eq!(a.block_reach(), 4.5);
        assert_eq!(sp.block_reach(), 4.5);

        // Comparaison de compatibilité avec l'index NBT.
        assert!(GameMode::Creative == 1);
        assert!(GameMode::Spectator == 3);
        assert!(GameMode::Survival == 0);
        assert!(GameMode::Adventure == 2);
        assert!(GameMode::Creative != 0);
    }

    /// Snapshot / restauration (« Cancel » d'`EditGameRulesScreen`).
    #[test]
    fn snapshot_restores_edits() {
        let mut g = GameRules::default();
        g.set("keepInventory", 1);
        g.set("randomTickSpeed", 0);
        let snap = g.snapshot();

        // L'utilisateur modifie les règles dans l'écran…
        g.toggle("keepInventory");
        g.set("randomTickSpeed", 99);
        g.set("doDaylightCycle", 0);
        assert_eq!(g.get("keepInventory"), 0);
        assert_eq!(g.get("randomTickSpeed"), 99);

        // … puis annule : l'état d'entrée est restauré exactement.
        let restored = snap;
        assert_eq!(restored.get("keepInventory"), 1);
        assert_eq!(restored.get("randomTickSpeed"), 0);
        assert_eq!(restored.get("doDaylightCycle"), 1);
        assert_eq!(restored.get("playersSleepingPercentage"), 100);
    }

    /// Aller-retour `level.json` : seules les valeurs présentes sont écrasées,
    /// les autres gardent leur défaut Vanilla.
    #[test]
    fn map_roundtrip_and_defaults() {
        let mut g = GameRules::default();
        g.set("keepInventory", 1);
        g.set("randomTickSpeed", 0);
        let map = g.to_map();
        assert_eq!(map.len(), 45);

        let back = GameRules::from_map(&map);
        assert_eq!(back.get("keepInventory"), 1);
        assert_eq!(back.get("randomTickSpeed"), 0);
        assert_eq!(back.get("naturalRegeneration"), 1);

        // Map partielle (ancien monde) : le reste = défauts.
        let partial = std::collections::HashMap::from([("doDaylightCycle".to_string(), 0)]);
        let p = GameRules::from_map(&partial);
        assert_eq!(p.get("doDaylightCycle"), 0);
        assert_eq!(p.get("keepInventory"), 0);
        assert_eq!(p.get("randomTickSpeed"), 3);
        // Une règle inconnue est conservée (compatibilité ascendante).
        let unknown = std::collections::HashMap::from([("futureRule".to_string(), 7)]);
        assert_eq!(GameRules::from_map(&unknown).get("futureRule"), 7);
    }
}
