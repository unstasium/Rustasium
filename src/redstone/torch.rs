// redstone/torch.rs - Torches de redstone (`RedstoneTorchBlock` /
// `RedstoneWallTorchBlock` 1.20.1).
//
// Torche au sol :
//   - émission faible 15 vers toutes les directions **sauf vers le bas**
//     (`getWeakRedstonePower` : `direction != UP`, dir = récepteur → émetteur),
//     forte uniquement vers le haut (`getDirectSignal` : `direction == DOWN`) ;
//   - inversée par le bloc **sous elle** (`hasNeighborSignal` :
//     `hasSignal(pos.below, DOWN)`).
//
// Torche murale (hérite de la torche au sol) :
//   - émission faible 15 vers tout **sauf `facing`** (le bloc d'accroche),
//     donc y compris vers le bas ; forte vers le haut comme la torche au sol ;
//   - inversée par le **bloc d'accroche** (`pos + facing.opposite()`,
//     `hasNeighborSignal`).
//
// Commun :
//   - **Clignotement 2 ticks** : `neighborUpdate` planifie 2 ticks quand
//     `lit != shouldUnpower` (et rien n'est déjà planifié) ;
//   - **Anti-spam** : 8 extinctions de la même torche en 60 ticks ⇒ brûlée
//     (`isBurnedOut`), re-planifiée à 160 ticks ; tant qu'elle est brûlée elle
//     ne se rallume pas. L'historique vit dans [`RedstoneTicks`].
//
// Support : `TorchBlock.canSurvive` exige `canSupportCenter(below, UP)` ;
// `WallTorchBlock.canSurvive` exige que le bloc d'accroche
// (`pos + facing.opposite()`) ait une face rigide `facing`. La perte de support
// est traitée par le noyau (`check_can_survive` : butin + retrait + voisinage).
use super::power::emitted_power;
use super::props::{prop_bool, prop_dir, with_bool};
use super::registry::{self, Kind};
use super::{set_state_notify, Dir, Pending, Pos, RedstoneTicks, RedstoneWorld};

/// `hasNeighborSignal` : le support (bloc sous une torche au sol, bloc
/// d'accroche d'une torche murale) émet-il vers la torche ?
pub(crate) fn should_unpower(world: &impl RedstoneWorld, pos: Pos, state: u16) -> bool {
    match registry::kind(world.block_id(state)) {
        Kind::WallTorch => {
            let Some(facing) = prop_dir(state, "facing") else {
                return false;
            };
            let support = super::dir::offset(pos, facing.opposite());
            emitted_power(world, support, facing.opposite(), true) > 0
        }
        _ => emitted_power(world, super::dir::offset(pos, Dir::Down), Dir::Down, true) > 0,
    }
}

/// `neighborUpdate` : planifie le clignotement si l'état est incohérent.
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pos: Pos,
    state: u16,
) {
    let lit = prop_bool(state, "lit").unwrap_or(true);
    let should = should_unpower(world, pos, state);
    if lit == should && !ticks.is_scheduled(pos) {
        super::schedule(world, ticks, pos, 2);
    }
}

/// `scheduledTick` : éteint/allume (avec anti-spam), puis replanifie si brûlée.
pub(crate) fn scheduled_tick(
    world: &mut impl RedstoneWorld,
    ticks: &mut RedstoneTicks,
    pending: &mut Pending,
    pos: Pos,
) {
    ticks.purge_burnout();
    let state = world.get_state(pos);
    if !matches!(
        registry::kind(world.block_id(state)),
        Kind::Torch | Kind::WallTorch
    ) {
        return;
    }
    let lit = prop_bool(state, "lit").unwrap_or(true);
    let should = should_unpower(world, pos, state);
    if lit {
        if should {
            if let Some(next) = with_bool(state, "lit", false) {
                set_state_notify(world, pending, pos, next);
                if ticks.torch_burned_out(pos, true) {
                    super::schedule(world, ticks, pos, 160);
                }
            }
        }
    } else if !should && !ticks.torch_burned_out(pos, false) {
        if let Some(next) = with_bool(state, "lit", true) {
            set_state_notify(world, pending, pos, next);
        }
    }
}
