// world/projectile_hit.rs — Hooks `BlockBehaviour.onProjectileHit` Vanilla
// 1.20.1 (Minecraft Java `Level`/`Projectile.onHitBlock`).
//
// Le projectile expose déjà [`ProjectileBlockHit`] (position/face/point
// d'impact, feu, vitesse, espèce, Channeling) ; l'application appelle
// [`on_projectile_hit`] après le tick de chaque projectile, puis consomme
// l'[`ProjectileBlockOutcome`] (sons, blocs détruits, éclairs, cible).
//
// Blocs portés, dans l'ordre de `BlockBehaviour.BlockStateBase.onProjectileHit` :
//   - `BellBlock.onProjectileHit` → `onHit(..., player, true)` : test
//     `isProperHit` (face horizontale, `localY ≤ 0.8124`, axe selon
//     `ATTACHMENT`/`FACING`) puis `attemptToRing` (son `block.bell.use` via
//     `World::pending_bells`, block entity mis à jour) ;
//   - `AbstractCandleBlock.onProjectileHit` (bougies et gâteaux à bougie) :
//     projectile en feu + `lit=false` → `lit=true` (sans son, comme Vanilla) ;
//   - `BigDripleafBlock.onProjectileHit` → `tilt=full`, tick 100, son
//     `block.big_dripleaf.tilt_down` (cf. `world::block::big_dripleaf`) ;
//   - `PointedDripstoneBlock.onProjectileHit` : trident (`ThrownTrident`) avec
//     vitesse `> 0.6` et `mayInteract` → bloc détruit (`destroyBlock(pos, true)`) ;
//   - `LightningRodBlock.onProjectileHit` : orage + trident Channeling + ciel
//     visible → éclair au-dessus du paratonnerre, son `item.trident.thunder`
//     volume 5.0 pitch 1.0 (`SoundSource.WEATHER`) ;
//   - `AmethystBlock.onProjectileHit` (`amethyst_block`, `budding_amethyst`,
//     cristaux/buds) : sons `block.amethyst_block.hit` puis
//     `block.amethyst_block.chime`, volume 1.0, pitch `0.5 + rand × 1.2` ;
//   - `ChorusFlowerBlock.onProjectileHit` : projectile du tag
//     `#minecraft:impact_projectiles` + `mayInteract` → bloc détruit ;
//   - `TargetBlock.onProjectileHit` : `redstone::on_projectile_hit` (power
//     1..15, décroissance 20 ticks pour une AbstractArrow sinon 8), événement
//     `TargetBlockHit` pour l'advancement `target_hit`/`bullseye`.
//
// Écarts documentés :
//   - les statistiques `Stats.TARGET_HIT` / `Stats.BELL_RING` ne sont pas
//     incrémentées (le compteur `StatsCounter` complet n'est pas modélisé
//     côté moteur, cf. `statistics.rs`) ;
//   - `Block.pushEntitiesUp`/particules de `destroyBlock` sont laissés à
//     l'application (elle joue le son de casse et les particules pour les
//     blocs de `destroyed`) ;
//   - les projectiles du runtime de boss (`DragonFireball`/`WitherSkull`)
//     n'ont pas de `ProjectileBlockHit` et ne déclenchent donc pas ces hooks ;
//   - `Projectile.mayInteract` est calculé par l'appelant (joueur →
//     `GameMode`, mob → règle `mobGriefing`) ; sans propriétaire il vaut vrai.

use crate::entity::mob::projectile::{ProjectileBlockHit, ProjectileKind};
use crate::world::block::{block_of_state, property, state_with_over};
use crate::world::chunk::{Face, BLOCK_AIR};
use crate::world::tick::{chunk_key_of, Pos};
use crate::world::world::{ChunkKey, World};

/// Son déclenché par un impact de projectile sur un bloc (mappé vers
/// `audio::SoundEvent` par l'application).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectileHitSoundKind {
    AmethystBlockHit,
    AmethystBlockChime,
    BigDripleafTiltDown,
    TridentThunder,
}

/// Son à jouer par l'application (`pos` = centre du bloc/position Vanilla).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileHitSound {
    pub kind: ProjectileHitSoundKind,
    pub pos: [f32; 3],
    pub volume: f32,
    pub pitch: f32,
}

/// Bloc détruit par l'impact (`destroyBlock(pos, true)`), à transformer en
/// drops et effets par l'application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectileDestroyedBlock {
    pub pos: Pos,
    pub block: u16,
    pub state: u16,
}

/// Éclair à faire apparaître (`LightningRodBlock.onProjectileHit`) au-dessus du
/// bloc touché (centre du bloc au-dessus : `pos + (0.5, 1.0, 0.5)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileLightningStrike {
    pub pos: [f32; 3],
    /// `lightningbolt.setCause(ServerPlayer)` : le tireur est le joueur.
    pub cause_player: bool,
}

/// Impact sur un bloc cible (`TargetBlock.onProjectileHit`), pour
/// `CriteriaTriggers.TARGET_BLOCK_HIT` (`target_hit`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileTargetHit {
    pub pos: Pos,
    pub signal: i32,
    pub projectile_kind: &'static str,
    pub hit_point: [f32; 3],
    pub by_player: bool,
}

/// Effets d'un `onProjectileHit` à consommer par l'application après le tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectileBlockOutcome {
    pub dirty: Vec<ChunkKey>,
    pub sounds: Vec<ProjectileHitSound>,
    pub destroyed: Vec<ProjectileDestroyedBlock>,
    pub lightning_strikes: Vec<ProjectileLightningStrike>,
    pub target_hit: Option<ProjectileTargetHit>,
    pub bell_rings: Vec<Pos>,
}

fn face_axis(face: Face) -> &'static str {
    match face {
        Face::Up | Face::Down => "y",
        Face::East | Face::West => "x",
        Face::North | Face::South => "z",
    }
}

fn to_redstone_dir(face: Face) -> crate::redstone::Dir {
    use crate::redstone::Dir;
    match face {
        Face::Down => Dir::Down,
        Face::Up => Dir::Up,
        Face::North => Dir::North,
        Face::South => Dir::South,
        Face::West => Dir::West,
        Face::East => Dir::East,
    }
}

/// `BellBlock.isProperHit` : la face est horizontale, le point d'impact est
/// sous le haut de la cloche (`≤ 0.8124`) et l'attachement correspond à l'axe
/// touché.
pub fn bell_proper_hit(state: u16, face: Face, local_y: f32) -> bool {
    let dir_axis = face_axis(face);
    if dir_axis == "y" || local_y > 0.8124 {
        return false;
    }
    let facing = property(state, "facing").unwrap_or("north");
    let facing_axis = if matches!(facing, "east" | "west") { "x" } else { "z" };
    match property(state, "attachment").unwrap_or("floor") {
        "floor" => facing_axis == dir_axis,
        "single_wall" | "double_wall" => facing_axis != dir_axis,
        "ceiling" => true,
        _ => false,
    }
}

/// Vrai si le bloc est une bougie ou un gâteau à bougie (`#minecraft:candles` /
/// `#minecraft:candle_cakes`), reconnu par nom comme le reste du moteur.
pub fn is_candle_or_cake_name(name: &str) -> bool {
    name == "candle"
        || name == "candle_cake"
        || name.ends_with("_candle")
        || name.ends_with("_candle_cake")
}

/// Vrai si le bloc est une améthyste portant `AmethystBlock.onProjectileHit`
/// (`amethyst_block`, `budding_amethyst` et cristaux/bourgeons).
pub fn is_amethyst_hit_block(name: &str) -> bool {
    matches!(
        name,
        "amethyst_block"
            | "budding_amethyst"
            | "small_amethyst_bud"
            | "medium_amethyst_bud"
            | "large_amethyst_bud"
            | "amethyst_cluster"
    )
}

fn push_sound(
    outcome: &mut ProjectileBlockOutcome,
    kind: ProjectileHitSoundKind,
    pos: Pos,
    volume: f32,
    pitch: f32,
) {
    outcome.sounds.push(ProjectileHitSound {
        kind,
        pos: [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
        volume,
        pitch,
    });
}

/// Applique les hooks `BlockBehaviour.onProjectileHit` au bloc touché.
///
/// `may_interact` = `Projectile.mayInteract(level, blockPos)`,
/// `owner_player` = propriétaire `Player` (advancement `target_hit` et cause de
/// l'éclair), `thundering` = `Level.isThundering()` (orage actif),
/// `rng` = PRNG du monde pour les variations de pitch (`nextFloat`).
pub fn on_projectile_hit(
    world: &mut World,
    hit: &ProjectileBlockHit,
    may_interact: bool,
    owner_player: bool,
    thundering: bool,
    rng: &mut u32,
) -> ProjectileBlockOutcome {
    let mut outcome = ProjectileBlockOutcome::default();
    if !crate::world::block::is_installed() {
        return outcome;
    }
    let pos = hit.pos;
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);

    match name {
        "bell" => {
            let local_y = hit.hit_point[1] - pos.1 as f32;
            if bell_proper_hit(state, hit.face, local_y) {
                crate::world::block_entity::bell::ring_at(world, pos, hit.face);
                world.pending_bells.push(pos);
                outcome.bell_rings.push(pos);
            }
        }
        _ if is_candle_or_cake_name(name) => {
            // `AbstractCandleBlock.onProjectileHit` : feu + `canBeLit`.
            if hit.on_fire && property(state, "lit") == Some("false") {
                if let Some(next) = state_with_over(state, &[("lit", "true")]) {
                    if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
                        outcome.dirty.push(chunk_key_of(pos));
                    }
                }
            }
        }
        "big_dripleaf" => {
            if let Some(pitch) = crate::world::block::big_dripleaf::on_projectile_hit(
                world, pos, rng,
            ) {
                outcome.sounds.push(ProjectileHitSound {
                    kind: ProjectileHitSoundKind::BigDripleafTiltDown,
                    pos: [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                    volume: 1.0,
                    pitch,
                });
                outcome.dirty.push(chunk_key_of(pos));
            }
        }
        "pointed_dripstone" => {
            if may_interact
                && hit.kind == ProjectileKind::Trident
                && hit.speed > 0.6
            {
                if world.set_state_world_no_update(pos.0, pos.1, pos.2, BLOCK_AIR) {
                    outcome.dirty.push(chunk_key_of(pos));
                    outcome.destroyed.push(ProjectileDestroyedBlock {
                        pos,
                        block,
                        state,
                    });
                }
            }
        }
        "lightning_rod" => {
            if thundering
                && hit.kind == ProjectileKind::Trident
                && hit.channeling
                && crate::world::block::environment::sky_open(world, pos)
            {
                outcome.lightning_strikes.push(ProjectileLightningStrike {
                    pos: [
                        pos.0 as f32 + 0.5,
                        pos.1 as f32 + 1.0,
                        pos.2 as f32 + 0.5,
                    ],
                    cause_player: owner_player,
                });
                outcome.sounds.push(ProjectileHitSound {
                    kind: ProjectileHitSoundKind::TridentThunder,
                    pos: [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                    volume: 5.0,
                    pitch: 1.0,
                });
            }
        }
        _ if is_amethyst_hit_block(name) => {
            let pitch_hit = 0.5 + crate::entity::rand01(rng) * 1.2;
            push_sound(
                &mut outcome,
                ProjectileHitSoundKind::AmethystBlockHit,
                pos,
                1.0,
                pitch_hit,
            );
            let pitch_chime = 0.5 + crate::entity::rand01(rng) * 1.2;
            push_sound(
                &mut outcome,
                ProjectileHitSoundKind::AmethystBlockChime,
                pos,
                1.0,
                pitch_chime,
            );
        }
        "chorus_flower" => {
            if may_interact && hit.kind.is_impact_projectile() {
                if world.set_state_world_no_update(pos.0, pos.1, pos.2, BLOCK_AIR) {
                    outcome.dirty.push(chunk_key_of(pos));
                    outcome.destroyed.push(ProjectileDestroyedBlock {
                        pos,
                        block,
                        state,
                    });
                }
            }
        }
        "target" => {
            let local = (
                hit.hit_point[0] - pos.0 as f32,
                hit.hit_point[1] - pos.1 as f32,
                hit.hit_point[2] - pos.2 as f32,
            );
            let mut ticks = std::mem::take(&mut world.redstone_ticks);
            let (signal, dirty) = {
                let mut adapter =
                    crate::redstone::integration::WorldRedstone::new(world);
                let signal = crate::redstone::on_projectile_hit(
                    &mut adapter,
                    &mut ticks,
                    pos,
                    crate::redstone::TargetHit::new(to_redstone_dir(hit.face), local),
                    hit.kind.is_arrow(),
                );
                let dirty = std::mem::take(&mut adapter.dirty);
                (signal, dirty)
            };
            world.redstone_ticks = ticks;
            outcome.dirty.extend(dirty);
            if signal > 0 {
                outcome.target_hit = Some(ProjectileTargetHit {
                    pos,
                    signal: signal as i32,
                    projectile_kind: hit.kind.vanilla_name(),
                    hit_point: hit.hit_point,
                    by_player: owner_player,
                });
            }
        }
        _ => {}
    }
    outcome.dirty.sort_unstable();
    outcome.dirty.dedup();
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn install_redstone() {
        let _ = crate::redstone::install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let _ = crate::redstone::install_state_accessors(
            crate::world::block::property,
            crate::world::block::state_with_over,
            crate::world::block::default_state,
        );
    }

    fn world() -> World {
        let mut w = World::with_seed(11);
        w.chunks.insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        w
    }

    fn place(w: &mut World, pos: Pos, name: &str, props: &[(&str, &str)]) -> u16 {
        let state = state_with(id(name), props).unwrap_or_else(|| default_state(id(name)));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state);
        state
    }

    fn hit(
        pos: Pos,
        face: Face,
        point: [f32; 3],
        kind: ProjectileKind,
    ) -> ProjectileBlockHit {
        ProjectileBlockHit {
            pos,
            normal: face.normal(),
            face,
            hit_point: point,
            on_fire: false,
            speed: 1.0,
            kind,
            channeling: false,
        }
    }

    #[test]
    fn cloche_proper_hit_et_son() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "bell", &[("attachment", "floor"), ("facing", "north"), ("powered", "false")]);
        // Face nord/sud (axe Z) pour une cloche floor facing north, sous 0.8124.
        let ok = hit(pos, Face::South, [8.5, 300.5, 9.0], ProjectileKind::Arrow);
        let out = on_projectile_hit(&mut w, &ok, true, false, false, &mut 1);
        assert_eq!(out.bell_rings, vec![pos]);
        assert_eq!(w.take_bell_events(), vec![pos]);

        // Face est (axe X) ne correspond pas à facing north.
        let bad = hit(pos, Face::East, [8.0, 300.5, 8.5], ProjectileKind::Arrow);
        let out = on_projectile_hit(&mut w, &bad, true, false, false, &mut 1);
        assert!(out.bell_rings.is_empty());
        // Impact au-dessus de 0.8124 refusé.
        let top = hit(pos, Face::South, [8.5, 300.9, 9.0], ProjectileKind::Arrow);
        let out = on_projectile_hit(&mut w, &top, true, false, false, &mut 1);
        assert!(out.bell_rings.is_empty());
        // Plafond : toute face horizontale sous 0.8124 sonne.
        place(&mut w, pos, "bell", &[("attachment", "ceiling"), ("facing", "north"), ("powered", "false")]);
        let ceil = hit(pos, Face::East, [8.0, 300.2, 8.5], ProjectileKind::Arrow);
        let out = on_projectile_hit(&mut w, &ceil, true, false, false, &mut 1);
        assert_eq!(out.bell_rings, vec![pos]);
    }

    #[test]
    fn bougies_allumees_par_projectile_en_feu_uniquement() {
        data();
        for name in ["candle", "white_candle", "red_candle_cake"] {
            let mut w = world();
            let pos = (8, 300, 8);
            place(&mut w, pos, name, &[("lit", "false")]);
            let mut h = hit(pos, Face::Up, [8.5, 300.5, 8.5], ProjectileKind::Arrow);
            h.on_fire = false;
            let out = on_projectile_hit(&mut w, &h, true, false, false, &mut 1);
            assert!(out.dirty.is_empty(), "{name} non allumée sans feu");
            h.on_fire = true;
            let out = on_projectile_hit(&mut w, &h, true, false, false, &mut 1);
            assert!(!out.dirty.is_empty(), "{name} allumée");
            let state = w.get_state_world(8, 300, 8);
            assert_eq!(property(state, "lit"), Some("true"));
        }
    }

    #[test]
    fn amethyste_deux_sons_avec_pitch_dans_la_plage() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        for name in ["amethyst_block", "budding_amethyst", "amethyst_cluster"] {
            place(&mut w, pos, name, &[]);
            let mut rng = 42u32;
            let out = on_projectile_hit(
                &mut w,
                &hit(pos, Face::Up, [8.5, 300.5, 8.5], ProjectileKind::Arrow),
                true,
                false,
                false,
                &mut rng,
            );
            assert_eq!(out.sounds.len(), 2);
            assert_eq!(out.sounds[0].kind, ProjectileHitSoundKind::AmethystBlockHit);
            assert_eq!(out.sounds[1].kind, ProjectileHitSoundKind::AmethystBlockChime);
            for s in &out.sounds {
                assert_eq!(s.volume, 1.0);
                assert!((0.5..=1.7).contains(&s.pitch));
            }
            assert_eq!(out.sounds[0].pitch, 0.5 + crate::entity::rand01(&mut 42) * 1.2);
        }
    }

    #[test]
    fn dripstone_detruit_par_trident_rapide_may_interact() {
        data();
        let pos = (8, 300, 8);
        let mut w = world();
        place(&mut w, pos, "pointed_dripstone", &[("vertical_direction", "down"), ("thickness", "tip"), ("waterlogged", "false")]);
        let mut h = hit(pos, Face::Up, [8.5, 301.0, 8.5], ProjectileKind::Trident);
        h.speed = 0.8;
        let out = on_projectile_hit(&mut w, &h, true, false, false, &mut 1);
        assert_eq!(out.destroyed.len(), 1);
        assert_eq!(w.get_block_world(8, 300, 8), BLOCK_AIR);

        place(&mut w, pos, "pointed_dripstone", &[("vertical_direction", "down"), ("thickness", "tip"), ("waterlogged", "false")]);
        let out = on_projectile_hit(&mut w, &h, false, false, false, &mut 1);
        assert!(out.destroyed.is_empty(), "mayInteract faux");
        let out = on_projectile_hit(&mut w, &h, true, false, false, &mut 1);
        assert_eq!(out.destroyed.len(), 1, "reserve"); // h speed 0.8, may_interact true → détruit
        place(&mut w, pos, "pointed_dripstone", &[("vertical_direction", "down"), ("thickness", "tip"), ("waterlogged", "false")]);
        h.speed = 0.5;
        let out = on_projectile_hit(&mut w, &h, true, false, false, &mut 1);
        assert!(out.destroyed.is_empty(), "trop lent");
    }

    #[test]
    fn fleur_de_chorus_detruite_par_projectile_impact() {
        data();
        let pos = (8, 300, 8);
        let mut w = world();
        place(&mut w, pos, "chorus_flower", &[("age", "5")]);
        let snowball = hit(pos, Face::North, [8.5, 300.5, 8.0], ProjectileKind::Snowball);
        let out = on_projectile_hit(&mut w, &snowball, true, false, false, &mut 1);
        assert_eq!(out.destroyed.len(), 1);

        place(&mut w, pos, "chorus_flower", &[("age", "5")]);
        let potion = hit(pos, Face::North, [8.5, 300.5, 8.0], ProjectileKind::Potion);
        let out = on_projectile_hit(&mut w, &potion, true, false, false, &mut 1);
        assert!(out.destroyed.is_empty(), "potion hors impact_projectiles");

        place(&mut w, pos, "chorus_flower", &[("age", "5")]);
        let out = on_projectile_hit(&mut w, &snowball, false, false, false, &mut 1);
        assert!(out.destroyed.is_empty(), "mayInteract faux");
    }

    #[test]
    fn cible_emet_puissance_et_evenement() {
        data();
        install_redstone();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "target", &[("power", "0")]);
        let h = hit(pos, Face::North, [8.5, 300.5, 8.0], ProjectileKind::Arrow);
        let out = on_projectile_hit(&mut w, &h, true, true, false, &mut 1);
        let ev = out.target_hit.expect("target_hit");
        assert_eq!(ev.signal, 15);
        assert_eq!(ev.projectile_kind, "arrow");
        assert!(ev.by_player);
        assert_eq!(property(w.get_state_world(8, 300, 8), "power"), Some("15"));
        // Puissance hors centre : 0.75 → d3=0.25 → ceil(15 * 0.5)=8.
        let mut w2 = world();
        place(&mut w2, pos, "target", &[("power", "0")]);
        let edge = hit(pos, Face::North, [8.75, 300.5, 8.0], ProjectileKind::Arrow);
        let out = on_projectile_hit(&mut w2, &edge, true, false, false, &mut 1);
        let ev = out.target_hit.expect("target_hit bord");
        assert_eq!(ev.signal, 8);
        assert!(!ev.by_player);
        assert_eq!(ev.projectile_kind, "arrow");
    }

    #[test]
    fn paratonnerre_channeling_orage_et_ciel_ouvert() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "lightning_rod", &[("facing", "up"), ("powered", "false"), ("waterlogged", "false")]);
        // Coordinate y=300 : chunk heights max 384, colonne vide au-dessus.
        let mut h = hit(pos, Face::Up, [8.5, 300.5, 8.5], ProjectileKind::Trident);
        h.channeling = true;
        let out = on_projectile_hit(&mut w, &h, true, true, false, &mut 1);
        assert!(out.lightning_strikes.is_empty(), "pas d'orage");
        let out = on_projectile_hit(&mut w, &h, true, true, true, &mut 1);
        assert_eq!(out.lightning_strikes.len(), 1);
        assert_eq!(out.lightning_strikes[0].pos, [8.5, 301.0, 8.5]);
        assert!(out.lightning_strikes[0].cause_player);
        let thunder = out
            .sounds
            .iter()
            .find(|s| s.kind == ProjectileHitSoundKind::TridentThunder)
            .expect("son trident thunder");
        assert_eq!(thunder.volume, 5.0);
        assert_eq!(thunder.pitch, 1.0);

        h.channeling = false;
        let out = on_projectile_hit(&mut w, &h, true, true, true, &mut 1);
        assert!(out.lightning_strikes.is_empty(), "sans Channeling");
        h.channeling = true;
        h.kind = ProjectileKind::Arrow;
        let out = on_projectile_hit(&mut w, &h, true, true, true, &mut 1);
        assert!(out.lightning_strikes.is_empty(), "seul un trident");
    }

    #[test]
    fn grande_dripleaf_impact_depuis_le_module() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "big_dripleaf", &[("facing", "north"), ("tilt", "none"), ("waterlogged", "false")]);
        let out = on_projectile_hit(
            &mut w,
            &hit(pos, Face::Up, [8.5, 300.9, 8.5], ProjectileKind::Arrow),
            true,
            false,
            false,
            &mut 9,
        );
        assert_eq!(property(w.get_state_world(8, 300, 8), "tilt"), Some("full"));
        assert_eq!(out.sounds.len(), 1);
        assert_eq!(out.sounds[0].kind, ProjectileHitSoundKind::BigDripleafTiltDown);
        assert!(!w.ticks.is_empty());
    }
}
