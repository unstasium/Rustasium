// redstone/piston.rs - Piston (`PistonBaseBlock`/`PistonStructureResolver`/
// `PistonMovingBlockEntity` 1.20.1).
//
// Règles portées :
//   - **Activation** (`shouldExtend`) : le piston s'étend si un voisin autre
//     que sa face émet de la puissance, s'il reçoit lui-même un signal fort
//     (`isEmittingRedstonePower(pos, DOWN)` — le piston est un cube plein qui
//     conduit), ou si le bloc **au-dessus** de lui est alimenté ;
//   - **Structure déplacée** (`PistonStructureResolver.resolve`) : propagation
//     en ligne (`addBlockLine`) puis branchement latéral (`addBranchingBlocks`)
//     des blocs collants ; jusqu'à **12 blocs** déplacés ; obsidienne, bedrock
//     & co, blocs à entité et pistons étendus (`PistonBaseBlock.isPushable`)
//     refusent la structure ; les blocs `PistonBehavior.DESTROY` (fluides,
//     feu, plantes) sont détruits (plusieurs possibles) et arrêtent la ligne ;
//     les blocs `PistonBehavior.PUSH_ONLY` (terracotta vernie) ne sont
//     poussés que dans l'axe exact ;
//   - **Collage** (`canStickToEachOther`) : slime↔slime, honey↔honey et
//     bloc collant↔bloc quelconque collent ; **slime↔honey ne se collent
//     pas** ; une chaîne collante s'étend dans les deux sens de la poussée et
//     entraîne ses voisins latéraux (récursif) ;
//   - **Conflit** : si un bloc entraîné par le collage heurte un bloc non
//     déplaçable, ou si la structure dépasse 12 blocs, `resolve()` échoue et
//     le piston reste **bloqué** (aucun bloc ne bouge) ; deux lignes qui se
//     rejoignent sont fusionnées (`reorderListAtCollision`) ;
//   - **Déclenchement différé** (`checkIfExtend`) : un changement de signal
//     planifie un tick à **2 ticks** avec la priorité Vanilla
//     (`Normal` pour une extension, `VeryHigh` pour une rétraction) ; l'état
//     `extended` ne bascule qu'à ce tick ;
//   - **Extension** (`moveBlocks`) : les blocs poussés sont remplacés par des
//     `moving_piston[facing, type]` (origine et destination), la tête
//     `piston_head` est également un `moving_piston` ; le piston passe
//     `extended = true` immédiatement ;
//   - **Rétraction** : la tête devient un `moving_piston` qui se résoudra en
//     air ; un piston **collant** **tire la structure collée** (même
//     `PistonStructureResolver` avec `extending = false` : départ deux cases
//     devant le piston, sens opposé) — la chaîne entière revient, pas
//     seulement le bloc du devant ; le tirage exige que le bloc au-delà de la
//     tête soit présent et poussable vers le piston
//     (`isPushable(..., facing.opposite(), allowDestroyable = false, facing)`) ;
//   - **Résolution** (`PistonMovingBlockEntity.finish`) : après **2 ticks**,
//     chaque `moving_piston` pose son état final (`piston_head`, bloc déplacé,
//     bloc tiré, ou air) ; une tête orpheline (piston base disparu, rétracté
//     ou tourné) est nettoyée en air.
//
// Le module n'a pas de `BlockEntity` : l'état final et les métadonnées du
// mouvement (sens, extension/rétraction, tête) vivent dans
// [`super::RedstoneTicks::set_moving`], exactement comme le
// `PistonMovingBlockEntity` Vanilla. Conséquences de base :
//   - `moving_piston` n'est **pas solide** et ne conduit pas
//     (`registry::default_is_solid`/`default_is_pushable`) : collision nulle
//     pendant l'animation, comme un `MovingPistonBlock` sans forme ;
//   - sans modèle propre, `moving_piston` n'est pas rendu par le mesher
//     pendant les 2 ticks : `render::piston` récupère les mouvements
//     ([`super::RedstoneTicks::moving_snapshot`]) et le renderer de block
//     entity dessine le bloc déplacé interpolé + la tête
//     (`PistonHeadRenderer`) ; le bloc final apparaît à sa destination à la
//     résolution ;
//   - un `moving_piston` sans enregistrement transitoire (rechargement,
//     incohérence) est nettoyé en air à son tick : pas de bloc fantôme.
//
// Écarts documentés :
//   - le paramètre de l'événement de bloc Vanilla (`triggerEvent` : 1 =
//     contraction normale, 2 = contraction pendant un mouvement en vol) n'est
//     pas modélisé : ici l'activation dure 2 ticks et le mouvement 2 ticks, la
//     rétraction ne peut donc pas surprendre un mouvement en vol ; Vanilla
//     finalise alors ce mouvement et **ne tire rien** (le bloc poussé reste en
//     place — impulsion courte) ;
//   - `moving_piston[type]` porte le type du piston sur **tous** les blocs
//     déplacés (Vanilla ne renseigne `type` que sur la tête) : c'est le
//     contrat du renderer, qui en déduit la tête rétractée collante
//     (`app::frame`) ;
//   - les blocs détruits (`PistonBehavior.DESTROY`) passent par
//     `RedstoneWorld::piston_drop_block` (branché sur
//     `World::pending_piston_drops` → `App` `spawn_drops_state`) ; les blocs à
//     block entity détruits ne sont pas gérés (aucun n'est `DESTROY`) ;
//   - la hauteur de construction est vérifiée (`min_build_y`/`max_build_y` :
//     refus hors bornes et aux extrémités bas/haut) ; la **bordure du monde**
//     n'est pas vérifiée (`RedstoneWorld` ne l'expose pas) ;
//   - une tête de piston orpheline (base cassée/retirée) est nettoyée par
//     `PistonHeadBlock.canSurvive` (`piston_head_neighbor_update`) ; casser la
//     tête elle-même détruit la base étendue côté app
//     (`PistonHeadBlock.onRemove`, butin hors créatif) ;
//   - la tête rétractée se dissout en `moving_piston` pendant 2 ticks (Vanilla
//     la retire immédiatement et anime la tête depuis la base) : contrat de
//     rendu de `render::piston` ;
//   - un bloc poussable resté sur la case de tête au moment de la rétraction
//     fait échouer toute la traction (Vanilla : la ligne tirée rencontre le
//     `pistonPos` et `resolve()` renvoie `false`).
use super::dir::offset;
use super::power::emitted_power;
use super::props::{default_state, prop_bool, prop_dir, with_bool, with_props};
use super::registry::{self, Kind};
use super::ticks::{MovingPiston, TickPriority};
use super::{schedule_priority, set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// Délai Vanilla d'un tick de piston (`checkIfExtend` : `scheduleTick(..., 2)`).
pub(crate) const PISTON_ACTIVATION_TICKS: u8 = 2;

/// Durée du bloc temporaire `moving_piston` (`PistonMovingBlockEntity`
/// s'achève après 2 ticks).
pub(crate) const PISTON_MOVE_TICKS: u8 = 2;

/// `PistonStructureResolver.MAX_PUSH_DEPTH` : au plus 12 blocs déplacés.
const MAX_PUSH_DEPTH: usize = 12;

/// `neighborUpdate`/`onBlockAdded` : planifie l'extension ou la rétraction.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    state: u16,
) {
    let Some(facing) = prop_dir(state, "facing") else {
        return;
    };
    let extended = prop_bool(state, "extended").unwrap_or(false);
    let want = should_extend(world, pos, facing);
    if want == extended || ticks.is_scheduled(pos) {
        return;
    }
    // Vanilla `PistonBaseBlock.checkIfExtend` : la rétraction est prioritaire
    // (`VERY_HIGH`), l'extension est `NORMAL`.
    let priority = if extended {
        TickPriority::VeryHigh
    } else {
        TickPriority::Normal
    };
    schedule_priority(world, ticks, pos, PISTON_ACTIVATION_TICKS, priority);
}

/// `PistonBaseBlock.tick` : bascule effective après le délai d'activation.
pub(crate) fn scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if !matches!(
        registry::kind(world.block_id(state)),
        Kind::Piston | Kind::StickyPiston
    ) {
        return;
    }
    let Some(facing) = prop_dir(state, "facing") else {
        return;
    };
    let extended = prop_bool(state, "extended").unwrap_or(false);
    let want = should_extend(world, pos, facing);
    if want && !extended {
        extend(world, ticks, pending, pos, state, facing);
    } else if !want && extended {
        retract(world, ticks, pending, pos, state, facing);
    }
}

/// `PistonBaseBlock.shouldExtend`.
pub(crate) fn should_extend(world: &impl RedstoneWorld, pos: Pos, facing: Dir) -> bool {
    for dir in Dir::ALL {
        if dir == facing {
            continue;
        }
        if emitted_power(world, offset(pos, dir), dir, true) > 0 {
            return true;
        }
    }
    if emitted_power(world, pos, Dir::Down, true) > 0 {
        return true;
    }
    let above = offset(pos, Dir::Up);
    for dir in Dir::ALL {
        if dir == Dir::Down {
            continue;
        }
        if emitted_power(world, offset(above, dir), dir, true) > 0 {
            return true;
        }
    }
    false
}

// ── PistonStructureResolver ──────────────────────────────────────────────────

/// `PistonStructureResolver` (1.20.1) : calcule les blocs déplacés par un
/// piston — extension **et** traction à la rétraction (même algorithme,
/// `extending = false` : le départ est deux cases devant le piston et le sens
/// de propagation est inversé).
struct StructureResolver<'w, W: RedstoneWorld> {
    world: &'w W,
    /// `pistonPos`.
    piston_pos: Pos,
    /// `pistonDirection` (face du piston).
    piston_dir: Dir,
    /// `extending`.
    extending: bool,
    /// `pushDirection` : `facing` en extension, `facing.opposite()` en
    /// rétraction.
    push_dir: Dir,
    /// `startPos`.
    start: Pos,
    /// `toPush` : blocs déplacés (ordre Vanilla, doublons possibles).
    to_push: Vec<Pos>,
    /// `toDestroy` : blocs `PistonBehavior.DESTROY` à détruire.
    to_destroy: Vec<Pos>,
}

impl<'w, W: RedstoneWorld> StructureResolver<'w, W> {
    /// `new PistonStructureResolver(level, pistonPos, pistonDirection,
    /// extending)`.
    fn new(world: &'w W, piston_pos: Pos, piston_dir: Dir, extending: bool) -> Self {
        let (push_dir, start) = if extending {
            (piston_dir, offset(piston_pos, piston_dir))
        } else {
            (piston_dir.opposite(), walk(piston_pos, piston_dir, 2))
        };
        Self {
            world,
            piston_pos,
            piston_dir,
            extending,
            push_dir,
            start,
            to_push: Vec::new(),
            to_destroy: Vec::new(),
        }
    }

    /// `resolve()`.
    fn resolve(&mut self) -> bool {
        self.to_push.clear();
        self.to_destroy.clear();
        let state = self.world.get_state(self.start);
        if !self.pushable(self.start, state, self.push_dir, false, self.piston_dir) {
            if self.extending && registry::is_destroyable(self.world.block_id(state)) {
                self.to_destroy.push(self.start);
                return true;
            }
            return false;
        }
        if !self.add_block_line(self.start, self.push_dir) {
            return false;
        }
        // `for (i = 0; i < toPush.size(); ++i)` : les blocs ajoutés par les
        // branchements sont eux-mêmes scannés.
        let mut i = 0;
        while i < self.to_push.len() {
            let pos = self.to_push[i];
            let block = self.world.block_id(self.world.get_state(pos));
            if is_sticky(block) && !self.add_branching_blocks(pos) {
                return false;
            }
            i += 1;
        }
        true
    }

    /// `PistonStructureResolver.addBlockLine`.
    fn add_block_line(&mut self, pos: Pos, dir: Dir) -> bool {
        let mut state = self.world.get_state(pos);
        if registry::is_air(self.world.block_id(state)) {
            return true;
        }
        if !self.pushable(pos, state, self.push_dir, false, dir) {
            return true;
        }
        if pos == self.piston_pos {
            return true;
        }
        if self.to_push.contains(&pos) {
            return true;
        }
        let mut i = 1;
        if i + self.to_push.len() > MAX_PUSH_DEPTH {
            return false;
        }
        // Chaîne collante vers l'arrière (opposé de la poussée) : elle
        // s'arrête au premier bloc qui ne colle pas, n'est pas poussable, ou
        // est le piston lui-même (jamais ajouté).
        while is_sticky(self.world.block_id(state)) {
            let back = walk(pos, self.push_dir.opposite(), i);
            let prev = state;
            state = self.world.get_state(back);
            if registry::is_air(self.world.block_id(state))
                || !can_stick_to_each_other(
                    self.world.block_id(prev),
                    self.world.block_id(state),
                )
                || !self.pushable(back, state, self.push_dir, false, self.push_dir.opposite())
                || back == self.piston_pos
            {
                break;
            }
            i += 1;
            if i + self.to_push.len() > MAX_PUSH_DEPTH {
                return false;
            }
        }
        // Ajoute la chaîne (le plus loin en premier), puis prolonge vers
        // l'avant jusqu'à l'air / un bloc `DESTROY` / une limite.
        let mut l = 0;
        for i1 in (0..i).rev() {
            self.to_push.push(walk(pos, self.push_dir.opposite(), i1));
            l += 1;
        }
        let mut j1 = 1;
        loop {
            let front = walk(pos, self.push_dir, j1);
            if let Some(j) = self.to_push.iter().position(|p| *p == front) {
                // Conflit de lignes : fusion (`reorderListAtCollision`) puis
                // re-scan des branchements de la zone fusionnée — un échec
                // ici bloque toute la structure.
                self.reorder_list_at_collision(l, j);
                for k in 0..=j + l {
                    let p = self.to_push[k];
                    if is_sticky(self.world.block_id(self.world.get_state(p)))
                        && !self.add_branching_blocks(p)
                    {
                        return false;
                    }
                }
                return true;
            }
            state = self.world.get_state(front);
            let block = self.world.block_id(state);
            if registry::is_air(block) {
                return true;
            }
            if !self.pushable(front, state, self.push_dir, true, self.push_dir)
                || front == self.piston_pos
            {
                return false;
            }
            if registry::is_destroyable(block) {
                self.to_destroy.push(front);
                return true;
            }
            if self.to_push.len() >= MAX_PUSH_DEPTH {
                return false;
            }
            self.to_push.push(front);
            l += 1;
            j1 += 1;
        }
    }

    /// `PistonStructureResolver.reorderListAtCollision` : les `l` derniers
    /// blocs (la ligne en cours d'ajout) sont replacés **avant** le bloc déjà
    /// listé avec lequel ils entrent en collision.
    fn reorder_list_at_collision(&mut self, l: usize, j: usize) {
        let size = self.to_push.len();
        // Inatteignable par construction : la ligne courante occupe toujours
        // les `l` dernières cases et ne peut pas entrer en collision avec
        // elle-même (les deux marches sont disjointes).
        if l > size || j > size - l {
            return;
        }
        let mut merged = Vec::with_capacity(size);
        merged.extend_from_slice(&self.to_push[..j]);
        merged.extend_from_slice(&self.to_push[size - l..]);
        merged.extend_from_slice(&self.to_push[j..size - l]);
        self.to_push = merged;
    }

    /// `PistonStructureResolver.addBranchingBlocks` : voisins latéraux (hors
    /// axe de poussée) qui collent au bloc.
    fn add_branching_blocks(&mut self, pos: Pos) -> bool {
        let block = self.world.block_id(self.world.get_state(pos));
        for dir in Dir::ALL {
            if axis_of(dir) == axis_of(self.push_dir) {
                continue;
            }
            let side = offset(pos, dir);
            let side_block = self.world.block_id(self.world.get_state(side));
            if can_stick_to_each_other(side_block, block) && !self.add_block_line(side, dir) {
                return false;
            }
        }
        true
    }

    /// `PistonBaseBlock.isPushable` (voir [`pushable`]).
    fn pushable(
        &self,
        pos: Pos,
        state: u16,
        push_dir: Dir,
        allow_destroyable: bool,
        dir: Dir,
    ) -> bool {
        pushable(self.world, pos, state, push_dir, allow_destroyable, dir)
    }
}

/// `pos + dir * n` (`BlockPos.relative(direction, n)`).
fn walk(pos: Pos, dir: Dir, n: usize) -> Pos {
    let (dx, dy, dz) = dir.offset();
    let n = n as i32;
    (pos.0 + dx * n, pos.1 + dy * n, pos.2 + dz * n)
}

/// Axe d'une direction (`Direction.getAxis` : 0 = X, 1 = Y, 2 = Z).
fn axis_of(dir: Dir) -> u8 {
    let (dx, dy, _) = dir.offset();
    if dx != 0 {
        0
    } else if dy != 0 {
        1
    } else {
        2
    }
}

/// `PistonStructureResolver.isSticky` (1.20.1 : `Blocks.SLIME_BLOCK` ou
/// `Blocks.HONEY_BLOCK`).
fn is_sticky(block: u16) -> bool {
    matches!(registry::name_of(block), "slime_block" | "honey_block")
}

/// `PistonStructureResolver.canStickToEachOther` : slime↔slime et honey↔honey
/// collent (et un bloc collant colle à n'importe quel bloc) ; **slime↔honey ne
/// se collent pas**.
fn can_stick_to_each_other(a: u16, b: u16) -> bool {
    let (name_a, name_b) = (registry::name_of(a), registry::name_of(b));
    if name_a == "honey_block" && name_b == "slime_block" {
        return false;
    }
    if name_a == "slime_block" && name_b == "honey_block" {
        return false;
    }
    is_sticky(a) || is_sticky(b)
}

/// `PistonBaseBlock.isPushable` (partiel).
///
/// La poussabilité « de base » est déléguée à [`RedstoneWorld::is_pushable`]
/// (obsidienne & co, dureté -1, blocs à entité, pistons étendus,
/// `PistonBehavior.BLOCK`) ; ce wrapper ajoute les deux réactions que le trait
/// ne voit pas : `DESTROY` (renvoie `allow_destroyable`, **avant** le refus des
/// blocs à entité comme en Vanilla) et `PUSH_ONLY` (terracotta vernie : elle
/// n'est poussée que dans l'axe exact de `dir`).
fn pushable(
    world: &impl RedstoneWorld,
    pos: Pos,
    state: u16,
    push_dir: Dir,
    allow_destroyable: bool,
    dir: Dir,
) -> bool {
    // `PistonBaseBlock.isPushable` : bornes de construction et refus aux
    // extrémités (pousser vers le bas depuis `minBuildHeight`, vers le haut
    // depuis `maxBuildHeight - 1`).
    if pos.1 < world.min_build_y() || pos.1 > world.max_build_y() {
        return false;
    }
    if push_dir == Dir::Down && pos.1 == world.min_build_y() {
        return false;
    }
    if push_dir == Dir::Up && pos.1 == world.max_build_y() {
        return false;
    }
    let block = world.block_id(state);
    if registry::is_air(block) {
        return true;
    }
    if registry::is_destroyable(block) {
        // `case DESTROY: return allowDestroyable`.
        return allow_destroyable;
    }
    if !world.is_pushable(state) {
        return false;
    }
    if is_push_only(block) {
        // `case PUSH_ONLY: return pushDirection == direction`.
        return push_dir == dir;
    }
    true
}

/// `PistonBehavior.PUSH_ONLY` (1.20.1 : les terracottas vernies).
fn is_push_only(block: u16) -> bool {
    registry::name_of(block).ends_with("_glazed_terracotta")
}

// ── Mouvements ───────────────────────────────────────────────────────────────

/// Extension : calcule la structure (`extending = true`) puis la déplace.
fn extend(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    facing: Dir,
) -> bool {
    let sticky = registry::kind(world.block_id(state)) == Kind::StickyPiston;
    let (to_push, to_destroy) = {
        let mut resolver = StructureResolver::new(world, pos, facing, true);
        if !resolver.resolve() {
            return false;
        }
        (resolver.to_push, resolver.to_destroy)
    };
    move_structure(
        world,
        ticks,
        pending,
        pos,
        facing,
        true,
        sticky,
        &to_push,
        &to_destroy,
    );
    if let Some(next) = with_bool(state, "extended", true) {
        set_state_notify(world, pending, pos, next);
    }
    // `PistonBaseBlock.triggerEvent` : `PISTON_EXTEND` après `moveBlocks`
    // réussi.
    world.piston_sound(pos, true);
    true
}

/// Rétraction : tête temporaire, et **traction de la structure collée**
/// (`PistonBaseBlock.triggerEvent` + `moveBlocks(..., extending = false)`).
fn retract(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
    facing: Dir,
) {
    let sticky = registry::kind(world.block_id(state)) == Kind::StickyPiston;
    let front = offset(pos, facing);
    let beyond = offset(front, facing);
    let air = default_state(0);

    // Vanilla `triggerEvent` (contraction, collant) : la traction n'a lieu
    // que si le bloc au-delà de la tête est tirable **vers le piston**
    // (`isPushable(..., facing.getOpposite(), false, facing)`). Les blocs
    // `DESTROY`/`PUSH_ONLY`/non déplaçables ne le sont pas.
    if sticky && pull_conditions(world, beyond, facing) {
        // `moveBlocks(..., false)` retire la tête AVANT le calcul : elle
        // occupe sinon la première case de la ligne tirée.
        if registry::kind(world.block_id(world.get_state(front))) == Kind::PistonHead {
            set_state_notify(world, pending, front, air);
        }
        let resolved = {
            let mut resolver = StructureResolver::new(world, pos, facing, false);
            if resolver.resolve() {
                Some((resolver.to_push, resolver.to_destroy))
            } else {
                // Conflit (limite 12, bloc non déplaçable…) : rien n'est tiré,
                // la tête est déjà retirée — structure « bloquée ».
                None
            }
        };
        if let Some((to_push, to_destroy)) = resolved {
            move_structure(
                world,
                ticks,
                pending,
                pos,
                facing,
                false,
                sticky,
                &to_push,
                &to_destroy,
            );
        }
    } else if world.get_state(front) != air {
        // Pas de tirage : la tête se dissout en `moving_piston` (ou disparaît
        // sans registre de mouvement).
        if let Some(moving) = moving_state(facing, sticky) {
            set_state_notify(world, pending, front, moving);
            ticks.set_moving(
                front,
                MovingPiston {
                    final_state: air,
                    piston: pos,
                    head: true,
                    extending: false,
                    facing,
                    started: ticks.now(),
                },
            );
            schedule_priority(world, ticks, front, PISTON_MOVE_TICKS, TickPriority::Normal);
        } else {
            set_state_notify(world, pending, front, air);
        }
    }
    if let Some(next) = with_bool(state, "extended", false) {
        set_state_notify(world, pending, pos, next);
    }
    // `PistonBaseBlock.triggerEvent` (contraction) : `PISTON_CONTRACT` émis
    // dans tous les cas de la branche (avec ou sans traction).
    world.piston_sound(pos, false);
}

/// `PistonBaseBlock.triggerEvent` (contraction, collant) : le bloc au-delà de
/// la tête est tirable s'il est présent et poussable vers le piston sans
/// destruction.
///
/// Vanilla teste en plus `getPistonPushReaction() == NORMAL || is(piston)` :
/// redondant avec `isPushable(..., allowDestroyable = false, ...)` qui refuse
/// déjà les réactions `BLOCK`/`DESTROY`/`PUSH_ONLY`.
fn pull_conditions(world: &impl RedstoneWorld, beyond: Pos, facing: Dir) -> bool {
    let state = world.get_state(beyond);
    let block = world.block_id(state);
    !registry::is_air(block) && pushable(world, beyond, state, facing.opposite(), false, facing)
}

/// `PistonBaseBlock.moveBlocks` : déplace la structure calculée (`toPush`) et
/// détruit les blocs `DESTROY` (`toDestroy`) ; en extension, pose la tête.
#[allow(clippy::too_many_arguments)]
fn move_structure(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
    facing: Dir,
    extending: bool,
    sticky: bool,
    to_push: &[Pos],
    to_destroy: &[Pos],
) {
    let move_dir = if extending {
        facing
    } else {
        facing.opposite()
    };
    let air = default_state(0);
    // Vanilla détruit les blocs `DESTROY` en ordre inverse : `dropResources`
    // (butin de la table de butin) puis mise en air.
    for destroyed in to_destroy.iter().rev() {
        let destroyed_state = world.get_state(*destroyed);
        world.piston_drop_block(*destroyed, destroyed_state);
        set_state_notify(world, pending, *destroyed, air);
    }
    // Instantané des états **avant** toute écriture : les destinations
    // recouvrent les origines suivantes.
    let moved: Vec<(Pos, Pos, u16)> = to_push
        .iter()
        .map(|from| (*from, offset(*from, move_dir), world.get_state(*from)))
        .collect();
    // Origines libérées (Vanilla ne vide que les cases qui ne reçoivent rien ;
    // l'écriture des destinations couvre les autres).
    for (from, _, _) in &moved {
        set_state_notify(world, pending, *from, air);
    }
    match moving_state(facing, sticky) {
        Some(moving) => {
            for (_, to, final_state) in &moved {
                set_state_notify(world, pending, *to, moving);
                ticks.set_moving(
                    *to,
                    MovingPiston {
                        final_state: *final_state,
                        piston: pos,
                        head: false,
                        extending,
                        facing,
                        started: ticks.now(),
                    },
                );
                schedule_priority(world, ticks, *to, PISTON_MOVE_TICKS, TickPriority::Normal);
            }
            if extending {
                // Tête de piston : même bloc temporaire, résolu en
                // `piston_head`.
                let front = offset(pos, facing);
                set_state_notify(world, pending, front, moving);
                ticks.set_moving(
                    front,
                    MovingPiston {
                        final_state: head_state(facing, sticky),
                        piston: pos,
                        head: true,
                        extending: true,
                        facing,
                        started: ticks.now(),
                    },
                );
                schedule_priority(world, ticks, front, PISTON_MOVE_TICKS, TickPriority::Normal);
            }
        }
        None => {
            // Registre sans `moving_piston` : déplacement instantané, utile
            // aux intégrations partielles.
            for (_, to, final_state) in moved.iter().rev() {
                set_state_notify(world, pending, *to, *final_state);
            }
            if extending {
                set_state_notify(
                    world,
                    pending,
                    offset(pos, facing),
                    head_state(facing, sticky),
                );
            }
        }
    }
}

/// `PistonHeadBlock.isFittingBase` / `canSurvive` : la tête est valide si la
/// base derrière (ou un `moving_piston` en cours) est un piston du même type,
/// étendu, orienté dans le même sens.
fn piston_head_fits_base(world: &impl RedstoneWorld, pos: Pos, state: u16) -> bool {
    let Some(facing) = prop_dir(state, "facing") else {
        return false;
    };
    let back = offset(pos, facing.opposite());
    let base = world.get_state(back);
    let base_block = world.block_id(base);
    match registry::kind(base_block) {
        Kind::Piston | Kind::StickyPiston => {
            let piston_type = super::props::prop(state, "type").unwrap_or("normal");
            let expected = if piston_type == "sticky" {
                "sticky_piston"
            } else {
                "piston"
            };
            registry::name_of(base_block) == expected
                && prop_bool(base, "extended").unwrap_or(false)
                && prop_dir(base, "facing") == Some(facing)
        }
        Kind::MovingPiston => prop_dir(base, "facing") == Some(facing),
        _ => false,
    }
}

/// `PistonHeadBlock.updateShape`/`neighborChanged` : une tête dont la base a
/// disparu (cassée, rétractée, tournée) se retire (`canSurvive` faux → air).
pub(crate) fn piston_head_neighbor_update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    if registry::kind(world.block_id(state)) != Kind::PistonHead {
        return;
    }
    if !piston_head_fits_base(world, pos, state) {
        set_state_notify(world, pending, pos, default_state(0));
    }
}

/// `PistonMovingBlockEntity.finish` : résout un `moving_piston` après 2 ticks.
///
/// Un `moving_piston` **sans enregistrement** (rechargement, état incohérent)
/// est nettoyé en air : aucun bloc fantôme permanent.
pub(crate) fn moving_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::MovingPiston {
        // La position a été remplacée entre-temps : oublie le mouvement.
        ticks.take_moving(pos);
        return;
    }
    let Some(moving) = ticks.take_moving(pos) else {
        set_state_notify(world, pending, pos, default_state(0));
        return;
    };
    let final_state = if moving.head {
        // Une tête ne survit que si son piston base est toujours étendu dans
        // le même sens (Vanilla `PistonMovingBlockEntity.isSourcePistonBaseStillExtended`).
        let base = world.get_state(moving.piston);
        let alive = matches!(
            registry::kind(world.block_id(base)),
            Kind::Piston | Kind::StickyPiston
        ) && prop_bool(base, "extended").unwrap_or(false)
            && prop_dir(base, "facing") == Some(moving.facing);
        if alive {
            moving.final_state
        } else {
            default_state(0)
        }
    } else {
        moving.final_state
    };
    set_state_notify(world, pending, pos, final_state);
}

/// État de la tête de piston (`piston_head[facing, type, short=false]`).
fn head_state(facing: Dir, sticky: bool) -> u16 {
    let base = default_state(registry::piston_head());
    let piston_type = if sticky { "sticky" } else { "normal" };
    with_props(
        base,
        &[
            ("facing", facing.name()),
            ("type", piston_type),
            ("short", "false"),
        ],
    )
    .unwrap_or(base)
}

/// État `moving_piston[facing, type]` (`None` si le bloc manque au registre).
fn moving_state(facing: Dir, sticky: bool) -> Option<u16> {
    let block = registry::moving_piston();
    if block == u16::MAX || block == 0 {
        return None;
    }
    let base = default_state(block);
    let piston_type = if sticky { "sticky" } else { "normal" };
    with_props(base, &[("facing", facing.name()), ("type", piston_type)]).or(Some(base))
}
