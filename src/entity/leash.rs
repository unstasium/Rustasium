// entity/leash.rs — Laisse (`LeadItem` / `Mob` leash), Minecraft Java 1.20.1.
//
// Portage de l'état **monde** (aucun GPU ici) :
//   - `Mob.setLeashedTo` / `dropLeash` / `isLeashed` / `getLeashHolder`
//     (`Mob.java:1215-1276`, `Mob.java:400-415`, `Mob.java:471-472`) ;
//   - `PathfinderMob.tickLeash` (`PathfinderMob.java:33-68`) : portée de
//     restriction 5, **rupture à `distance > 10`**, **tirage à `distance > 6`**
//     avec `copySign(d² × 0.4, d)` par axe ;
//   - `LeadItem.bindPlayerMobs` (`LeadItem.java:36-61`) : attache au poteau
//     les mobs tenus par le joueur dans l'AABB ±7 ;
//   - `LeashFenceKnotEntity` : position du nœud `bloc + (0.5, 0.375, 0.5)`,
//     point de corde `+0.2` (`LeashFenceKnotEntity.java:40-45,140-142`).
//
// Le nœud n'a pas d'entité dédiée dans le moteur : il est **dérivé** des
// mobs dont le support est [`LeashHolder::Knot`] (même bloc = même nœud,
// comme `LeashFenceKnotEntity.getOrCreateKnot`). Un nœud sans mob attaché
// n'existe donc pas (écart documenté dans le rapport de lot).
//
// NBT (`Mob.addAdditionalSaveData`, `Mob.java:402-416`) : compound `Leash`
// avec `UUID` (IntArray, support vivant) **ou** `X`/`Y`/`Z` (support
// décoratif). Les Y NBT sont en coordonnées **monde** (`moteur − 64`), comme
// tout `world::java_entity`. `LeashHolder::Player { uuid: None }` (mob attaché
// au joueur natif) n'est pas persisté : le moteur ne connaît pas l'UUID du
// joueur local (écart documenté). Un UUID importé est conservé tel quel.
//
// Support **entité mobile** (`LeashHolder::Mob`) : un mob peut être attaché à
// un autre mob (`WanderingTrader` → `TraderLlama`, `setLeashedTo(trader)`),
// référencé par son `uid` moteur stable et, si connue, son UUID Java (écrit
// dans `Leash.UUID` à l'export ; lu puis résolu vers l'`uid` du mob importé
// par `App::resolve_mob_leash_holders`). Le nœud et le joueur restent les
// deux autres supports Vanilla.

use cgmath::Vector3;
use mc_anvil::nbt::Tag;

/// Décalage Y monde → moteur (`world::java_entity`).
const WORLD_Y_OFFSET: i32 = 64;

/// Support de la laisse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeashHolder {
    /// Joueur (UUID Java si importé ; `None` pour une attache native).
    Player { uuid: Option<[i32; 4]> },
    /// Entité mobile (`uid` moteur du mob support, UUID Java éventuel pour
    /// l'export/import Anvil ; `WanderingTrader` pour les lamas marchands).
    Mob { uid: u64, uuid: Option<[i32; 4]> },
    /// Nœud sur une clôture, **coordonnées moteur** du bloc (`Y` 0..383).
    Knot { x: i32, y: i32, z: i32 },
}

impl LeashHolder {
    /// Position Vanilla du support (centre de l'entité / du nœud).
    ///
    /// Pour un joueur, `player` est la position des pieds du tick ; `None`
    /// (joueur absent) donne `None`.
    pub fn anchor(&self, player: Option<Vector3<f32>>) -> Option<Vector3<f32>> {
        match self {
            LeashHolder::Player { .. } => player,
            // La position du mob support est résolue par l'appelant (vue
            // d'entités du tick) : `anchor` sans vue ne peut pas la fournir.
            LeashHolder::Mob { .. } => None,
            LeashHolder::Knot { x, y, z } => Some(Vector3::new(
                *x as f32 + 0.5,
                *y as f32 + KNOT_OFFSET_Y,
                *z as f32 + 0.5,
            )),
        }
    }

    /// Point d'attache de la corde (`getRopeHoldPosition`) : centre du nœud
    /// `+0.2` (`LeashFenceKnotEntity.java:140-142`) ; pour le joueur, la
    /// position des pieds (le rendu applique `Player.getRopeHoldPosition`).
    pub fn rope_hold(&self, player: Option<Vector3<f32>>) -> Option<Vector3<f32>> {
        match self {
            LeashHolder::Player { .. } => player,
            LeashHolder::Mob { .. } => None,
            LeashHolder::Knot { .. } => self.anchor(player).map(|p| p + Vector3::new(0.0, 0.2, 0.0)),
        }
    }
}

/// `LeashFenceKnotEntity.OFFSET_Y` (`LeashFenceKnotEntity.java:29`).
pub const KNOT_OFFSET_Y: f32 = 0.375;
/// `PathfinderMob.tickLeash` : rupture au-delà de 10 blocs.
pub const LEASH_BREAK_DISTANCE: f32 = 10.0;
/// `PathfinderMob.tickLeash` : tirage au-delà de 6 blocs.
pub const LEASH_PULL_DISTANCE: f32 = 6.0;
/// Accélération du tirage (`0.4 × d²`, signe de `d`).
pub const LEASH_PULL_ACCEL: f32 = 0.4;
/// Rayon de `LeadItem.bindPlayerMobs` / `LeashFenceKnotEntity.interact` (±7).
pub const LEASH_BIND_RADIUS: f32 = 7.0;
/// `PathfinderMob.tickLeash` : restriction de navigation autour du support.
pub const LEASH_RESTRICT_RADIUS: i32 = 5;

/// Résultat du tick de distance de la laisse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LeashTick {
    /// `distance > 10` : `dropLeash(true, true)` (laisse lâchée au sol).
    Break,
    /// `distance > 6` : accélération Vanilla appliquée à la vélocité.
    Pull(Vector3<f32>),
    /// Rien à faire (`distance <= 6`).
    Stay,
}

/// `PathfinderMob.tickLeash` (distance 3D, formule exacte de tirage).
///
/// `delta` est `support − mob` (comme `entity.getX() - this.getX()`).
pub fn tick_distance(distance: f32, delta: Vector3<f32>) -> LeashTick {
    if distance > LEASH_BREAK_DISTANCE {
        LeashTick::Break
    } else if distance > LEASH_PULL_DISTANCE {
        let f = distance;
        let d0 = delta.x / f;
        let d1 = delta.y / f;
        let d2 = delta.z / f;
        // `Math.copySign(d * d * 0.4, d)` : signe de `d`, magnitude `d² × 0.4`.
        let axis = |d: f32| d.signum() * (d * d * LEASH_PULL_ACCEL);
        LeashTick::Pull(Vector3::new(axis(d0), axis(d1), axis(d2)))
    } else {
        LeashTick::Stay
    }
}

/// Lit un compound `Leash` (NBT d'entité Java).
pub fn read_nbt(tag: &Tag) -> Option<LeashHolder> {
    let compound = tag.as_compound()?;
    let get = |key: &str| compound.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    if let Some(Tag::IntArray(uuid)) = get("UUID") {
        if let Ok(uuid) = <[i32; 4]>::try_from(uuid.as_slice()) {
            return Some(LeashHolder::Player { uuid: Some(uuid) });
        }
    }
    let x = get("X")?.as_i32()?;
    let y = get("Y")?.as_i32()?;
    let z = get("Z")?.as_i32()?;
    Some(LeashHolder::Knot {
        x,
        y: y + WORLD_Y_OFFSET,
        z,
    })
}

/// Écrit le compound `Leash` Vanilla, ou retire la clé si la laisse n'est pas
/// persistable.
///
/// `Player { uuid: None }` (joueur local natif) et `Mob { uuid: None }`
/// (mob natif sans UUID Java) ne peuvent pas être sauvegardés sans inventer
/// d'UUID : la clé est retirée, comme pour une laisse absente (la persistance
/// native conserve `uid`/`uuid` séparément dans `SavedLeash`).
pub fn write_nbt(nbt: &mut Tag, holder: Option<&LeashHolder>) {
    match holder {
        Some(LeashHolder::Player { uuid: Some(uuid) })
        | Some(LeashHolder::Mob { uuid: Some(uuid), .. }) => {
            nbt.set(
                "Leash",
                Tag::Compound(vec![("UUID".to_string(), Tag::IntArray(uuid.to_vec()))]),
            );
        }
        Some(LeashHolder::Knot { x, y, z }) => {
            nbt.set(
                "Leash",
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(x.to_owned())),
                    ("Y".to_string(), Tag::Int(y - WORLD_Y_OFFSET)),
                    ("Z".to_string(), Tag::Int(z.to_owned())),
                ]),
            );
        }
        _ => {
            nbt.remove("Leash");
        }
    }
}

/// Vrai si `kind` ne peut pas être attaché (`Mob.canBeLeashed` :
/// `!isLeashed() && !(this instanceof Enemy)`). Le registre du moteur porte
/// `MobCategory::Monster` pour les `Enemy` 1.20.1.
pub fn can_be_leashed(category: crate::entity::registry::MobCategory, leashed: bool) -> bool {
    !leashed && category != crate::entity::registry::MobCategory::Monster
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::InnerSpace;

    #[test]
    fn tick_distance_breaks_above_ten() {
        let delta = Vector3::new(1.0, 0.0, 0.0);
        // 10 n'est pas « > 10 » : c'est encore le tirage (> 6).
        assert!(matches!(tick_distance(10.0, delta), LeashTick::Pull(_)));
        assert_eq!(tick_distance(10.01, delta), LeashTick::Break);
    }

    #[test]
    fn tick_distance_pulls_above_six_with_copy_sign() {
        // Distance 8, mobile à l'origine, support en (6, 4, -2) : |delta| ≈ 7.48.
        let delta = Vector3::new(6.0, 4.0, -2.0);
        let f = delta.magnitude() as f64;
        let d0 = delta.x as f64 / f;
        let d1 = delta.y as f64 / f;
        let d2 = delta.z as f64 / f;
        let expected = Vector3::new(
            (d0.signum() * d0 * d0 * 0.4) as f32,
            (d1.signum() * d1 * d1 * 0.4) as f32,
            (d2.signum() * d2 * d2 * 0.4) as f32,
        );
        match tick_distance(f as f32, delta) {
            LeashTick::Pull(v) => {
                assert!((v - expected).magnitude() < 1e-5, "{v:?} != {expected:?}");
                assert!(v.x > 0.0 && v.y > 0.0 && v.z < 0.0);
            }
            other => panic!("attendu Pull, obtenu {other:?}"),
        }
        assert_eq!(tick_distance(6.0, delta), LeashTick::Stay);
    }

    #[test]
    fn nbt_uuid_roundtrip() {
        let uuid = [0x1234_5678, 0x0ABC_DEF0, 0x1122_3344, 0x5566_7788u32 as i32];
        let mut nbt = Tag::Compound(vec![]);
        write_nbt(&mut nbt, Some(&LeashHolder::Player { uuid: Some(uuid) }));
        assert_eq!(nbt.get("Leash").and_then(read_nbt), Some(LeashHolder::Player { uuid: Some(uuid) }));
        write_nbt(&mut nbt, None);
        assert!(nbt.get("Leash").is_none());
    }

    #[test]
    fn mob_holder_nbt_and_anchor() {
        let uuid = [1, 2, 3, 4];
        let holder = LeashHolder::Mob { uid: 17, uuid: Some(uuid) };
        let mut nbt = Tag::Compound(vec![]);
        write_nbt(&mut nbt, Some(&holder));
        assert_eq!(
            nbt.get("Leash").and_then(read_nbt),
            Some(LeashHolder::Player { uuid: Some(uuid) }),
            "Leash.UUID seul ne distingue pas joueur/mob (résolu par l'app)"
        );
        assert!(holder.anchor(Some(Vector3::new(1.0, 2.0, 3.0))).is_none());
        assert!(holder.rope_hold(None).is_none());
        let native = LeashHolder::Mob { uid: 17, uuid: None };
        write_nbt(&mut nbt, Some(&native));
        assert!(nbt.get("Leash").is_none());
    }

    #[test]
    fn nbt_knot_roundtrip_uses_java_y() {
        let holder = LeashHolder::Knot {
            x: 12,
            y: 130,
            z: -4,
        };
        let mut nbt = Tag::Compound(vec![]);
        write_nbt(&mut nbt, Some(&holder));
        let leash = nbt.get("Leash").expect("Leash");
        assert_eq!(leash.get("Y").and_then(Tag::as_i32), Some(66));
        assert_eq!(read_nbt(leash), Some(holder));
    }

    #[test]
    fn knot_anchor_and_rope_hold_match_vanilla() {
        let holder = LeashHolder::Knot { x: 2, y: 70, z: 3 };
        let anchor = holder.anchor(None).unwrap();
        assert_eq!(anchor, Vector3::new(2.5, 70.375, 3.5));
        let rope = holder.rope_hold(None).unwrap();
        assert_eq!(rope, Vector3::new(2.5, 70.575, 3.5));
    }

    #[test]
    fn enemy_cannot_be_leashed() {
        use crate::entity::registry::MobCategory;
        assert!(!can_be_leashed(MobCategory::Monster, false));
        assert!(can_be_leashed(MobCategory::Creature, false));
        assert!(!can_be_leashed(MobCategory::Creature, true));
    }
}
