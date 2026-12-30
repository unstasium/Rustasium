// entity/damage_source.rs — Source de dégâts et message de mort du joueur
// (portage fidèle de `DamageSource.getLocalizedDeathMessage` /
// `DamageTypes` / `CombatTracker.getDeathMessage`, Minecraft Java 1.20.1).
//
// Ce module est **pur** : il ne touche ni au monde ni à l'UI. Il décrit la
// dernière source de dégâts subie par le joueur local (`DamageCause` +
// auteur / arme renommée / crédit de mise à mort / distance de chute) et
// construit le message de mort exactement comme Vanilla :
//
//   · `DamageTypes.java` : chaque type de dégâts a un `msgId` (`inFire`,
//     `cactus`, `fall`, `mob`, `player`, `explosion`, `explosion.player`…)
//     qui forme la clé `death.attack.<msgId>` ;
//   · `DamageSource.getLocalizedDeathMessage` :
//       - sans entité auteur ni directe : `death.attack.<msgId>`
//         (`%1$s` = victime) ou `death.attack.<msgId>.player`
//         (`%1$s`, `%2$s` = crédit de mise à mort) si un crédit existe ;
//       - avec entité : `death.attack.<msgId>.item` (`%1$s`, `%2$s`, `%3$s`)
//         **uniquement si l'arme tenue a un nom personnalisé**
//         (`ItemStack.hasCustomHoverName()` — un objet non renommé n'ajoute
//         pas de suffixe `.item`, comportement Vanilla surprenant mais exact),
//         sinon `death.attack.<msgId>` (`%1$s`, `%2$s`).
//   · `CombatTracker.getDeathMessage` : pour le type `fall`
//     (`DeathMessageType.FALL_VARIANTS`), une chute significative
//     (`fallDistance > 5.0`) utilise `death.fell.accident.<fallLocation>`
//     (`generic`, `ladder`, `vines`, `weeping_vines`, `twisting_vines`,
//     `scaffolding`, `other_climbable`, `water`) au lieu de `death.attack.fall`.
//   · `DeathMessageType.INTENTIONAL_GAME_DESIGN` (`bad_respawn_point`) :
//     `death.attack.badRespawnPoint.message` avec `[Intentional Game Design]`.
//
// Écarts documentés :
//   · le `CombatTracker` complet (liste d'entrées, `getMostSignificantFall`,
//     messages `death.fell.assist`/`death.fell.finish` mêlant chute et
//     attaque) n'est pas porté : on conserve la **dernière** source de dégâts
//     (comme la dernière `CombatEntry`) et sa distance de chute ;
//   · la localisation de chute (`FallLocation.getCurrentFallLocation`) n'est
//     pas suivie par la physique du joueur : `fall_location` vaut
//     `Some("generic")` par défaut pour une chute significative (le joueur
//     tombe d'une hauteur sans support identifiable) ;
//   · les composants stylés (`Component.withStyle`, hover event
//     `death.attack.message_too_long`) ne sont pas modélisés : le message est
//     du texte brut dans le chat.
//
// Persistance : transitoire comme Vanilla (`CombatTracker` n'est pas sauvé),
// porté par `PlayerHealth::last_damage_source`.

/// Type de dégâts Vanilla (`DamageTypes`), limité aux `msgId` utiles au
/// joueur local.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DamageCause {
    #[default]
    Generic,
    InFire,
    OnFire,
    Lava,
    HotFloor,
    InWall,
    Cramming,
    Drown,
    Starve,
    Cactus,
    Fall,
    FlyIntoWall,
    OutOfWorld,
    Magic,
    Wither,
    DragonBreath,
    DryOut,
    SweetBerryBush,
    Freeze,
    Stalagmite,
    FallingBlock,
    Anvil,
    FallingStalactite,
    Sting,
    Mob,
    Player,
    Arrow,
    Trident,
    Fireworks,
    Fireball,
    WitherSkull,
    Thrown,
    IndirectMagic,
    Thorns,
    Explosion,
    PlayerExplosion,
    SonicBoom,
    BadRespawnPoint,
    OutsideBorder,
    LightningBolt,
    GenericKill,
}

impl DamageCause {
    /// `DamageType` enregistré par `DamageTypes.bootstrap` → `msgId`.
    pub const fn msg_id(self) -> &'static str {
        match self {
            DamageCause::Generic => "generic",
            DamageCause::InFire => "inFire",
            DamageCause::OnFire => "onFire",
            DamageCause::Lava => "lava",
            DamageCause::HotFloor => "hotFloor",
            DamageCause::InWall => "inWall",
            DamageCause::Cramming => "cramming",
            DamageCause::Drown => "drown",
            DamageCause::Starve => "starve",
            DamageCause::Cactus => "cactus",
            DamageCause::Fall => "fall",
            DamageCause::FlyIntoWall => "flyIntoWall",
            DamageCause::OutOfWorld => "outOfWorld",
            DamageCause::Magic => "magic",
            DamageCause::Wither => "wither",
            DamageCause::DragonBreath => "dragonBreath",
            DamageCause::DryOut => "dryout",
            DamageCause::SweetBerryBush => "sweetBerryBush",
            DamageCause::Freeze => "freeze",
            DamageCause::Stalagmite => "stalagmite",
            DamageCause::FallingBlock => "fallingBlock",
            DamageCause::Anvil => "anvil",
            DamageCause::FallingStalactite => "fallingStalactite",
            DamageCause::Sting => "sting",
            DamageCause::Mob => "mob",
            DamageCause::Player => "player",
            DamageCause::Arrow => "arrow",
            DamageCause::Trident => "trident",
            DamageCause::Fireworks => "fireworks",
            DamageCause::Fireball => "fireball",
            DamageCause::WitherSkull => "witherSkull",
            DamageCause::Thrown => "thrown",
            DamageCause::IndirectMagic => "indirectMagic",
            DamageCause::Thorns => "thorns",
            DamageCause::Explosion => "explosion",
            // Enregistré avec le `msgId` `"explosion.player"` dans
            // `DamageTypes.bootstrap` (clé `death.attack.explosion.player`).
            DamageCause::PlayerExplosion => "explosion.player",
            DamageCause::SonicBoom => "sonic_boom",
            DamageCause::BadRespawnPoint => "badRespawnPoint",
            DamageCause::OutsideBorder => "outsideBorder",
            DamageCause::LightningBolt => "lightningBolt",
            DamageCause::GenericKill => "genericKill",
        }
    }

    /// Correspondance depuis l'identifiant Vanilla court
    /// (`minecraft:in_fire` → `inFire`) utilisé par `/damage` et le NBT.
    pub fn from_vanilla_id(id: &str) -> Option<Self> {
        let short = id.strip_prefix("minecraft:").unwrap_or(id);
        Some(match short {
            "generic" => DamageCause::Generic,
            "in_fire" => DamageCause::InFire,
            "on_fire" | "unattributed_fireball" => DamageCause::OnFire,
            "lava" => DamageCause::Lava,
            "hot_floor" => DamageCause::HotFloor,
            "in_wall" => DamageCause::InWall,
            "cramming" => DamageCause::Cramming,
            "drown" => DamageCause::Drown,
            "starve" => DamageCause::Starve,
            "cactus" => DamageCause::Cactus,
            "fall" => DamageCause::Fall,
            "fly_into_wall" => DamageCause::FlyIntoWall,
            "out_of_world" => DamageCause::OutOfWorld,
            "magic" => DamageCause::Magic,
            "wither" => DamageCause::Wither,
            "dragon_breath" => DamageCause::DragonBreath,
            "dry_out" => DamageCause::DryOut,
            "sweet_berry_bush" => DamageCause::SweetBerryBush,
            "freeze" => DamageCause::Freeze,
            "stalagmite" => DamageCause::Stalagmite,
            "falling_block" => DamageCause::FallingBlock,
            "falling_anvil" => DamageCause::Anvil,
            "falling_stalactite" => DamageCause::FallingStalactite,
            "sting" => DamageCause::Sting,
            "mob_attack" | "mob_attack_no_aggro" | "mob_projectile" => DamageCause::Mob,
            "player_attack" => DamageCause::Player,
            "arrow" => DamageCause::Arrow,
            "trident" => DamageCause::Trident,
            "fireworks" => DamageCause::Fireworks,
            "fireball" => DamageCause::Fireball,
            "wither_skull" => DamageCause::WitherSkull,
            "thrown" => DamageCause::Thrown,
            "indirect_magic" => DamageCause::IndirectMagic,
            "thorns" => DamageCause::Thorns,
            "explosion" => DamageCause::Explosion,
            "player_explosion" => DamageCause::PlayerExplosion,
            "sonic_boom" => DamageCause::SonicBoom,
            "bad_respawn_point" => DamageCause::BadRespawnPoint,
            "outside_border" => DamageCause::OutsideBorder,
            "lightning_bolt" => DamageCause::LightningBolt,
            "generic_kill" => DamageCause::GenericKill,
            _ => return None,
        })
    }
}

/// Capacité maximale (octets UTF-8) d'un nom dans [`DamageSource`] : garde
/// `PlayerHealth` `Copy` (aucune allocation ni `Drop`). Un nom plus long est
/// tronqué à une frontière de caractère (écart documenté, les noms de joueur
/// Vanilla font au plus 16 caractères).
pub const MAX_DAMAGE_NAME_BYTES: usize = 64;

/// Chaîne courte inline `Copy` pour les noms affichés d'un [`DamageSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedName {
    len: u8,
    bytes: [u8; MAX_DAMAGE_NAME_BYTES],
}

impl FixedName {
    pub fn new(s: &str) -> Self {
        let mut bytes = [0u8; MAX_DAMAGE_NAME_BYTES];
        let mut len = 0usize;
        for ch in s.chars() {
            let n = ch.len_utf8();
            if len + n > MAX_DAMAGE_NAME_BYTES {
                break;
            }
            let mut buf = [0u8; 4];
            let encoded = ch.encode_utf8(&mut buf);
            bytes[len..len + n].copy_from_slice(encoded.as_bytes());
            len += n;
        }
        Self {
            len: len as u8,
            bytes,
        }
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

impl From<&str> for FixedName {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for FixedName {
    fn from(s: String) -> Self {
        Self::new(&s)
    }
}

/// Source de la dernière touche subie (équivalent du dernier `CombatEntry`
/// de `CombatTracker` + `DamageSource`). `Copy` (noms inline [`FixedName`])
/// pour rester un champ de `PlayerHealth` `Copy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DamageSource {
    /// Type de dégâts (`DamageSources`).
    pub cause: DamageCause,
    /// Nom affiché de l'entité auteur/directe (`getEntity()` ou
    /// `getDirectEntity()`), `None` si aucun.
    pub attacker: Option<FixedName>,
    /// Nom personnalisé de l'arme en main de l'auteur
    /// (`ItemStack.hasCustomHoverName()`), `None` sinon.
    pub custom_weapon: Option<FixedName>,
    /// Crédit de mise à mort (`getKillCredit()`) quand aucune entité n'est
    /// directement responsable (ex. joueur qui a poussé la victime dans le
    /// vide / fait tomber de haut).
    pub kill_credit: Option<FixedName>,
    /// `CombatEntry.fallDistance` : distance de chute accumulée avant le coup
    /// (sert aux variantes `death.fell.accident.*` quand > 5,0).
    pub fall_distance: f32,
    /// `DamageSource.fallLocation` (`FallLocation.id`).
    pub fall_location: Option<&'static str>,
}

impl Default for DamageSource {
    fn default() -> Self {
        Self {
            cause: DamageCause::Generic,
            attacker: None,
            custom_weapon: None,
            kill_credit: None,
            fall_distance: 0.0,
            fall_location: None,
        }
    }
}

impl DamageSource {
    pub fn new(cause: DamageCause) -> Self {
        Self {
            cause,
            ..Self::default()
        }
    }

    pub fn with_attacker(mut self, name: impl Into<FixedName>) -> Self {
        self.attacker = Some(name.into());
        self
    }

    pub fn with_custom_weapon(mut self, name: Option<String>) -> Self {
        self.custom_weapon = name.map(|n| FixedName::new(&n));
        self
    }

    pub fn with_kill_credit(mut self, name: impl Into<FixedName>) -> Self {
        self.kill_credit = Some(name.into());
        self
    }

    pub fn with_fall_distance(mut self, distance: f32) -> Self {
        self.fall_distance = distance;
        self
    }

    pub fn with_fall_location(mut self, location: &'static str) -> Self {
        self.fall_location = Some(location);
        self
    }

    /// `DamageSource.getLocalizedDeathMessage(LivingEntity)` — construit le
    /// message selon la clé, l'auteur et la présence d'une arme renommée.
    pub fn localized_death_message(&self, victim: &str) -> String {
        let base = format!("death.attack.{}", self.cause.msg_id());

        // `DeathMessageType.INTENTIONAL_GAME_DESIGN` (`bad_respawn_point`).
        if self.cause == DamageCause::BadRespawnPoint {
            let link_key = format!("{base}.link");
            let link = crate::minecraft_data::lang(&link_key);
            let link = if link.is_empty() {
                "Intentional Game Design"
            } else {
                link
            };
            return self.message_or_fallback(
                &format!("{base}.message"),
                &[victim, &format!("[{link}]")],
                victim,
            );
        }

        // `DeathMessageType.FALL_VARIANTS` : chute significative (> 5 blocs).
        if self.cause == DamageCause::Fall && self.fall_distance > 5.0 {
            let location = self.fall_location.unwrap_or("generic");
            let key = format!("death.fell.accident.{location}");
            return self.message_or_fallback(&key, &[victim], victim);
        }

        if self.attacker.is_none() {
            if let Some(credit) = self.kill_credit {
                let key = format!("{base}.player");
                return self.message_or_fallback(&key, &[victim, credit.as_str()], victim);
            }
            return self.message_or_fallback(&base, &[victim], victim);
        }

        let attacker = self.attacker.as_ref().map(|n| n.as_str()).unwrap_or("");
        if let Some(weapon) = self.custom_weapon {
            let key = format!("{base}.item");
            return self.message_or_fallback(
                &key,
                &[victim, attacker, weapon.as_str()],
                victim,
            );
        }
        self.message_or_fallback(&base, &[victim, attacker], victim)
    }

    fn message_or_fallback(&self, key: &str, args: &[&str], victim: &str) -> String {
        let template = crate::minecraft_data::lang(key);
        if template.is_empty() {
            return fallback_death_message(self, victim);
        }
        format_translation(template, args)
    }
}

/// Remplace `%1$s`, `%2$s`, `%3$s`, `%s` (séquentiel) et `%%` dans un gabarit
/// de traduction Vanilla.
pub fn format_translation(template: &str, args: &[&str]) -> String {
    let bytes = template.as_bytes();
    let mut out = String::with_capacity(template.len() + 16);
    let mut i = 0;
    let mut sequential = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'%' {
                out.push('%');
                i += 2;
                continue;
            }
            if bytes[i + 1] == b's' {
                if let Some(arg) = args.get(sequential) {
                    out.push_str(arg);
                }
                sequential += 1;
                i += 2;
                continue;
            }
            // `%N$s` (indexé 1-based).
            let mut j = i + 1;
            let mut index = 0usize;
            let mut digits = 0;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                index = index
                    .saturating_mul(10)
                    .saturating_add((bytes[j] - b'0') as usize);
                digits += 1;
                j += 1;
            }
            if digits > 0
                && j + 1 < bytes.len()
                && bytes[j] == b'$'
                && bytes[j + 1] == b's'
            {
                if index >= 1 {
                    if let Some(arg) = args.get(index - 1) {
                        out.push_str(arg);
                    }
                }
                i = j + 2;
                continue;
            }
        }
        // Copie le caractère UTF-8 complet.
        let ch = template[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Repli si les ressources de langue ne sont pas chargées (même esprit que
/// l'ancien message `%1$s died`).
fn fallback_death_message(source: &DamageSource, victim: &str) -> String {
    match (
        source.attacker.as_ref().map(|n| n.as_str()),
        source.custom_weapon.as_ref().map(|n| n.as_str()),
    ) {
        (Some(attacker), Some(weapon)) => {
            format!("{victim} was slain by {attacker} using {weapon}")
        }
        (Some(attacker), None) => format!("{victim} was slain by {attacker}"),
        _ => format!("{victim} died"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn msg_ids_vanilla_exacts() {
        data();
        assert_eq!(DamageCause::InFire.msg_id(), "inFire");
        assert_eq!(DamageCause::Lava.msg_id(), "lava");
        assert_eq!(DamageCause::Fall.msg_id(), "fall");
        assert_eq!(DamageCause::DryOut.msg_id(), "dryout");
        assert_eq!(DamageCause::PlayerExplosion.msg_id(), "explosion.player");
        assert_eq!(DamageCause::LightningBolt.msg_id(), "lightningBolt");
        assert_eq!(DamageCause::GenericKill.msg_id(), "genericKill");
        // Correspondances depuis les identifiants Vanilla.
        assert_eq!(DamageCause::from_vanilla_id("minecraft:in_fire"), Some(DamageCause::InFire));
        assert_eq!(DamageCause::from_vanilla_id("mob_attack"), Some(DamageCause::Mob));
        assert_eq!(DamageCause::from_vanilla_id("player_explosion"), Some(DamageCause::PlayerExplosion));
        assert_eq!(DamageCause::from_vanilla_id("nope"), None);
    }

    #[test]
    fn formatage_placeholders_indexes_et_sequentiels() {
        data();
        assert_eq!(
            format_translation("%1$s was shot by %2$s", &["Steve", "Skeleton"]),
            "Steve was shot by Skeleton"
        );
        assert_eq!(
            format_translation("%1$s was slain by %2$s using %3$s", &["A", "B", "Sword"]),
            "A was slain by B using Sword"
        );
        assert_eq!(format_translation("%s et %s %%", &["x", "y"]), "x et y %");
        assert_eq!(format_translation("100%% %2$s", &["a", "b"]), "100% b");
    }

    #[test]
    fn messages_sans_attaque_suivent_damage_source() {
        data();
        let generic = DamageSource::new(DamageCause::Generic);
        assert_eq!(generic.localized_death_message("Player"), "Player died");

        let drown = DamageSource::new(DamageCause::Drown);
        assert_eq!(drown.localized_death_message("Player"), "Player drowned");

        // Crédit de mise à mort sans entité directe → suffixe `.player`.
        let fall = DamageSource::new(DamageCause::Fall).with_kill_credit("Zombie");
        assert_eq!(
            fall.localized_death_message("Player"),
            "Player hit the ground too hard whilst trying to escape Zombie"
        );

        // Chute significative (> 5) → variante `death.fell.accident.*`.
        let fall_big = DamageSource::new(DamageCause::Fall)
            .with_fall_distance(12.5)
            .with_fall_location("generic");
        assert_eq!(
            fall_big.localized_death_message("Player"),
            "Player fell from a high place"
        );
        let fall_ladder = DamageSource::new(DamageCause::Fall)
            .with_fall_distance(6.0)
            .with_fall_location("ladder");
        assert_eq!(
            fall_ladder.localized_death_message("Player"),
            "Player fell off a ladder"
        );
        // Chute ≤ 5 garde `death.attack.fall`.
        let fall_small = DamageSource::new(DamageCause::Fall).with_fall_distance(5.0);
        assert_eq!(
            fall_small.localized_death_message("Player"),
            "Player hit the ground too hard"
        );
    }

    #[test]
    fn messages_avec_auteur_et_arme_renommee() {
        data();
        let mob = DamageSource::new(DamageCause::Mob).with_attacker("Zombie");
        assert_eq!(mob.localized_death_message("Player"), "Player was slain by Zombie");

        // Une arme NON renommée n'ajoute pas `.item` (comportement Vanilla).
        let plain = DamageSource::new(DamageCause::Player)
            .with_attacker("Alex")
            .with_custom_weapon(None);
        assert_eq!(plain.localized_death_message("Player"), "Player was slain by Alex");

        // Une arme renommée ajoute ` using <nom>`.
        let renamed = DamageSource::new(DamageCause::Arrow)
            .with_attacker("Alex")
            .with_custom_weapon(Some("Longbow".to_string()));
        assert_eq!(
            renamed.localized_death_message("Player"),
            "Player was shot by Alex using Longbow"
        );

        let tnt = DamageSource::new(DamageCause::PlayerExplosion).with_attacker("Zombie");
        assert_eq!(
            tnt.localized_death_message("Player"),
            "Player was blown up by Zombie"
        );
        // Explosion sans propriétaire identifiable : `death.attack.explosion`
        // (une seule place `%1$s`, le texte ignore l'entité directe).
        let unowned = DamageSource::new(DamageCause::Explosion).with_attacker("TNT");
        assert_eq!(unowned.localized_death_message("Player"), "Player blew up");

        let respawn = DamageSource::new(DamageCause::BadRespawnPoint).with_attacker("Alex");
        assert_eq!(
            respawn.localized_death_message("Player"),
            "Player was killed by [Intentional Game Design]"
        );
    }

    #[test]
    fn from_vanilla_id_couvre_les_types_du_damage_command() {
        data();
        for id in [
            "in_fire",
            "lightning_bolt",
            "on_fire",
            "lava",
            "hot_floor",
            "in_wall",
            "cramming",
            "drown",
            "starve",
            "cactus",
            "fall",
            "fly_into_wall",
            "out_of_world",
            "generic",
            "magic",
            "wither",
            "dragon_breath",
            "dry_out",
            "sweet_berry_bush",
            "freeze",
            "stalagmite",
            "falling_block",
            "falling_anvil",
            "falling_stalactite",
            "sting",
            "mob_attack",
            "mob_attack_no_aggro",
            "player_attack",
            "arrow",
            "trident",
            "mob_projectile",
            "fireworks",
            "fireball",
            "unattributed_fireball",
            "wither_skull",
            "thrown",
            "indirect_magic",
            "thorns",
            "explosion",
            "player_explosion",
            "sonic_boom",
            "bad_respawn_point",
            "outside_border",
            "generic_kill",
        ] {
            assert!(
                DamageCause::from_vanilla_id(id).is_some(),
                "type /damage non résolu : {id}"
            );
        }
    }
}
