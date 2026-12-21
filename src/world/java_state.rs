// world/java_state.rs - Pont entre les états Anvil et les états internes.
//
// Une palette de section Anvil décrit chaque bloc par un nom (`Name`, toujours
// préfixé `minecraft:`) et un dictionnaire de propriétés textuelles
// (`Properties` : `facing=east`, `half=top`, `layers=1`…). Le moteur stocke des
// **IDs d'états** Prismarine (`u16`, voir `world::block::registry`), d'où cette
// conversion.
//
// La fonction est appelée une fois par entrée de palette de section (pas par
// voxel) : elle reste pure et sans état, les seules allocations sont les `Vec`
// de références nécessaires aux API du registre.
use crate::minecraft_data;
use crate::world::block::{default_state, state_with};

/// État de l'air, utilisé comme repli pour un bloc inconnu.
///
/// `id_by_name("air")` échoue si les données Prismarine ne sont pas chargées ;
/// on retombe alors sur l'état `0` (air dans toutes les versions supportées).
fn air_state() -> u16 {
    minecraft_data::id_by_name("air")
        .map(default_state)
        .unwrap_or(0)
}

/// Convertit un état Anvil (`minecraft:oak_stairs` + {facing, half, ...}) en
/// ID d'état interne Prismarine. Ne panique jamais.
///
/// Replis, dans l'ordre :
///   1. bloc inconnu → état de l'air (`air`, ou `0` sans données) ;
///   2. propriété inconnue (nom ou valeur) → propriétés filtrées sur les noms
///      réellement exposés par le bloc, puis nouvel essai ;
///   3. échec persistant → état par défaut du bloc.
pub fn state_from_anvil(name: &str, properties: &[(String, String)]) -> u16 {
    // Anvil préfixe toujours par `minecraft:` ; les noms Prismarine non.
    let name = name.strip_prefix("minecraft:").unwrap_or(name);

    let Some(block_id) = minecraft_data::id_by_name(name) else {
        return air_state();
    };

    let refs: Vec<(&str, &str)> = properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();

    if let Some(state) = state_with(block_id, &refs) {
        return state;
    }

    // Une propriété du chunk diffère des données (version/mod, valeur
    // inconnue) : ne conserver que les propriétés **individuellement valides**
    // pour ce bloc. Une valeur invalide ne doit pas faire perdre les autres
    // propriétés (ex. `oak_stairs[facing=east,half=INVALID]` garde `facing`).
    let filtered: Vec<(&str, &str)> = refs
        .iter()
        .copied()
        .filter(|(key, value)| state_with(block_id, &[(key, value)]).is_some())
        .collect();

    state_with(block_id, &filtered).unwrap_or_else(|| default_state(block_id))
}

/// Convertit un état interne Prismarine en couple Anvil
/// `("minecraft:nom", propriétés)`. `None` si le registre n'est pas chargé ou
/// si l'état ne correspond à aucun bloc connu.
///
/// C'est l'inverse de [`state_from_anvil`], utilisé par l'export M3.
pub fn state_to_anvil(state: u16) -> Option<(String, Vec<(String, String)>)> {
    if !crate::world::block::is_installed() {
        return None;
    }
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name.is_empty() || name == "?" {
        return None;
    }
    let properties = crate::world::block::state_properties(state)
        .iter()
        .cloned()
        .collect();
    Some((format!("minecraft:{name}"), properties))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::{id_by_name, init};
    use crate::world::block::{block_of_state, property, state_name};

    fn data() {
        // `init` est idempotent : installe aussi le registre d'états.
        assert!(init(), "données Prismarine requises");
    }

    fn props(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn stone_sans_propriete() {
        data();
        let stone = id_by_name("stone").expect("stone");
        assert_eq!(
            state_from_anvil("minecraft:stone", &[]),
            default_state(stone)
        );
    }

    #[test]
    fn grass_block_snowy() {
        data();
        let grass = id_by_name("grass_block").expect("grass_block");
        let snowy_false = state_from_anvil("minecraft:grass_block", &props(&[("snowy", "false")]));
        let snowy_true = state_from_anvil("minecraft:grass_block", &props(&[("snowy", "true")]));
        assert_eq!(
            snowy_false,
            default_state(grass),
            "snowy=false est le défaut"
        );
        assert_ne!(snowy_false, snowy_true, "snowy change l'état");
        assert_eq!(property(snowy_false, "snowy"), Some("false"));
        assert_eq!(property(snowy_true, "snowy"), Some("true"));
    }

    #[test]
    fn snow_layers_est_1_based() {
        data();
        let snow = id_by_name("snow").expect("snow");
        let layers_1 = state_from_anvil("minecraft:snow", &props(&[("layers", "1")]));
        assert_eq!(layers_1, default_state(snow), "layers=1 est le défaut");
        assert_eq!(property(layers_1, "layers"), Some("1"));
        let layers_8 = state_from_anvil("minecraft:snow", &props(&[("layers", "8")]));
        assert_ne!(layers_1, layers_8);
        assert_eq!(property(layers_8, "layers"), Some("8"));
    }

    #[test]
    fn oak_stairs_complet() {
        data();
        let stairs = id_by_name("oak_stairs").expect("oak_stairs");
        let state = state_from_anvil(
            "minecraft:oak_stairs",
            &props(&[
                ("facing", "east"),
                ("half", "top"),
                ("shape", "straight"),
                ("waterlogged", "false"),
            ]),
        );
        assert_eq!(block_of_state(state), stairs, "état valide du bloc");
        assert_eq!(property(state, "facing"), Some("east"));
        assert_eq!(property(state, "half"), Some("top"));
        assert!(
            state_name(state).contains("facing=east"),
            "{}",
            state_name(state)
        );
    }

    #[test]
    fn nether_portal_axis_z() {
        data();
        let portal = id_by_name("nether_portal").expect("nether_portal");
        let state = state_from_anvil("minecraft:nether_portal", &props(&[("axis", "z")]));
        assert_eq!(block_of_state(state), portal);
        assert_eq!(property(state, "axis"), Some("z"));
    }

    #[test]
    fn bloc_inconnu_retombe_sur_l_air() {
        data();
        let air = id_by_name("air").map(default_state).unwrap_or(0);
        assert_eq!(state_from_anvil("minecraft:modded_block", &[]), air);
        assert_eq!(
            state_from_anvil("minecraft:modded_block", &props(&[("facing", "east")])),
            air
        );
    }

    #[test]
    fn propriete_inconnue_retombe_sur_le_defaut() {
        data();
        let stone = id_by_name("stone").expect("stone");
        assert_eq!(
            state_from_anvil("minecraft:stone", &props(&[("couleur", "bleu")])),
            default_state(stone)
        );
    }

    /// Une valeur invalide ne doit faire perdre **que** cette propriété.
    #[test]
    fn export_state_to_anvil_est_inverse() {
        data();
        for (name, props) in [
            ("minecraft:stone", vec![]),
            ("minecraft:grass_block", vec![("snowy", "true")]),
            (
                "minecraft:oak_stairs",
                vec![
                    ("facing", "east"),
                    ("half", "top"),
                    ("shape", "straight"),
                    ("waterlogged", "false"),
                ],
            ),
            ("minecraft:nether_portal", vec![("axis", "z")]),
            ("minecraft:air", vec![]),
        ] {
            let owned: Vec<(String, String)> = props
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            let state = state_from_anvil(name, &owned);
            let (out_name, out_props) = state_to_anvil(state).expect("état exportable");
            assert_eq!(out_name, name);
            let mut expected = owned;
            let mut actual = out_props;
            expected.sort();
            actual.sort();
            assert_eq!(actual, expected, "{name}");
        }
    }

    #[test]
    fn valeur_invalide_ne_perd_pas_les_autres_proprietes() {
        data();
        let state = state_from_anvil(
            "minecraft:oak_stairs",
            &props(&[
                ("facing", "east"),
                ("half", "INVALID"),
                ("shape", "straight"),
                ("waterlogged", "false"),
            ]),
        );
        assert_eq!(property(state, "facing"), Some("east"));
        assert_eq!(property(state, "half"), Some("bottom"), "défaut conservé");
        assert_eq!(property(state, "shape"), Some("straight"));
        assert_eq!(property(state, "waterlogged"), Some("false"));
    }
}
