// world/block/infested.rs — Blocs infestés (`InfestedBlock.java`, 1.20.1).
//
// Vanilla enregistre sept hôtes (`Blocks.java`) dont le bloc infesté partage
// les propriétés compatibles (`InfestedBlock.infestedStateByHost` /
// `hostStateByInfested`) :
//   stone → infested_stone ; cobblestone → infested_cobblestone ;
//   stone_bricks → infested_stone_bricks ;
//   mossy_stone_bricks → infested_mossy_stone_bricks ;
//   cracked_stone_bricks → infested_cracked_stone_bricks ;
//   chiseled_stone_bricks → infested_chiseled_stone_bricks ;
//   deepslate → infested_deepslate (propriété `axis` conservée).
//
// Utilisé par l'IA du silverfish (`Silverfish.SilverfishMergeWithStoneGoal` et
// `SilverfishWakeUpFriendsGoal`) et par les tests de pose/fusion. La rupture
// d'un bloc infesté par un joueur (`InfestedBlock.spawnAfterBreak`) reste
// gérée dans `app::gameplay` (spawn du silverfish hors Silk Touch).

use crate::world::block::{block_of_state, default_state};
use crate::world::block::registry::{state_properties, state_with};

/// Couples `(hôte, infesté)` dans l'ordre de `Blocks.java`.
pub const HOST_TO_INFESTED: [(&str, &str); 7] = [
    ("stone", "infested_stone"),
    ("cobblestone", "infested_cobblestone"),
    ("stone_bricks", "infested_stone_bricks"),
    ("mossy_stone_bricks", "infested_mossy_stone_bricks"),
    ("cracked_stone_bricks", "infested_cracked_stone_bricks"),
    ("chiseled_stone_bricks", "infested_chiseled_stone_bricks"),
    ("deepslate", "infested_deepslate"),
];

/// `InfestedBlock.isCompatibleHostBlock` : vrai si l'État appartient à un
/// bloc hôte d'un bloc infesté (comparaison sur le **bloc**, comme Java).
pub fn is_compatible_host_block(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    HOST_TO_INFESTED.iter().any(|(host, _)| *host == name)
}

/// Vrai si l'état est un bloc infesté connu (les sept `infested_*`).
pub fn is_infested_state(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    HOST_TO_INFESTED.iter().any(|(_, infested)| *infested == name)
}

/// Recopie les propriétés de `source` que `target_block` possède aussi
/// (`InfestedBlock.getNewStateWithProperties`). Les propriétés absentes du
/// bloc cible sont ignorées comme Java ; si une valeur est refusée, l'état
/// par défaut du bloc cible est conservé.
fn transfer_properties(source: u16, target_block: u16) -> u16 {
    let default_target = default_state(target_block);
    let props: Vec<(String, String)> = state_properties(source).to_vec();
    if props.is_empty() {
        return default_target;
    }
    let mut accepted: Vec<(&str, &str)> = Vec::new();
    for (name, value) in &props {
        if state_with(target_block, &[(name.as_str(), value.as_str())]).is_some() {
            accepted.push((name.as_str(), value.as_str()));
        }
    }
    if accepted.is_empty() {
        default_target
    } else {
        state_with(target_block, &accepted).unwrap_or(default_target)
    }
}

/// `InfestedBlock.infestedStateByHost(état)` : état infesté correspondant à
/// l'état hôte, propriétés compatibles recopiées (`axis` de `deepslate`).
pub fn infested_state_by_host(state: u16) -> Option<u16> {
    let host = crate::minecraft_data::block_name(block_of_state(state));
    let infested_name = HOST_TO_INFESTED
        .iter()
        .find(|(h, _)| *h == host)
        .map(|(_, infested)| *infested)?;
    let infested_block = crate::minecraft_data::id_by_name(infested_name)?;
    Some(transfer_properties(state, infested_block))
}

/// `InfestedBlock.hostStateByInfested(état)` : état hôte correspondant à
/// l'état infesté, propriétés compatibles recopiées.
pub fn host_state_by_infested(state: u16) -> Option<u16> {
    let infested = crate::minecraft_data::block_name(block_of_state(state));
    let host_name = HOST_TO_INFESTED
        .iter()
        .find(|(_, i)| *i == infested)
        .map(|(host, _)| *host)?;
    let host_block = crate::minecraft_data::id_by_name(host_name)?;
    Some(transfer_properties(state, host_block))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
    }

    #[test]
    fn correspondance_hote_infeste_et_proprietes() {
        data();
        for (host, infested) in HOST_TO_INFESTED {
            let host_block = crate::minecraft_data::id_by_name(host).expect(host);
            let infested_block = crate::minecraft_data::id_by_name(infested).expect(infested);
            let host_state = default_state(host_block);
            assert!(is_compatible_host_block(host_state), "{host}");
            assert!(!is_infested_state(host_state), "{host}");
            let infested_state = infested_state_by_host(host_state).expect("infesté");
            assert_eq!(block_of_state(infested_state), infested_block);
            assert!(is_infested_state(infested_state), "{infested}");
            assert!(!is_compatible_host_block(infested_state), "{infested}");
            let back = host_state_by_infested(infested_state).expect("hôte");
            assert_eq!(block_of_state(back), host_block);
        }
        // `deepslate[axis=x]` → `infested_deepslate[axis=x]` → retour exact.
        let deepslate = crate::minecraft_data::id_by_name("deepslate").unwrap();
        let axis_x = state_with(deepslate, &[("axis", "x")]).expect("deepslate[axis=x]");
        let infested = infested_state_by_host(axis_x).expect("infesté");
        let infested_block = crate::minecraft_data::id_by_name("infested_deepslate").unwrap();
        assert_eq!(block_of_state(infested), infested_block);
        assert_eq!(
            crate::world::block::registry::property(infested, "axis"),
            Some("x")
        );
        assert_eq!(host_state_by_infested(infested), Some(axis_x));
        // Bloc non hôte : refusé.
        assert!(!is_compatible_host_block(default_state(crate::world::chunk::BLOCK_DIRT)));
        assert_eq!(infested_state_by_host(default_state(crate::world::chunk::BLOCK_DIRT)), None);
    }
}
