// world/block/state.rs - Définitions d'états de blocs (issues de blocks.json).
//
// Un **état** = un bloc + un jeu de propriétés (`facing`, `half`, `axis`,
// `level`, `power`…). Dans les données Prismarine, les IDs d'états sont
// globaux et contigus (0..=24 134 en 1.20.1) et tiennent donc dans un `u16`,
// exactement comme les IDs de blocs.
//
// Encodage Prismarine (identique à prismarine-block) :
//   - l'ID d'état d'une combinaison est `minStateId + Σ index_i * poids_i` ;
//   - les propriétés sont listées dans l'ordre de `blocks.json` et la
//     **dernière** a le poids faible (`poids_i = Π num_values des suivantes`) ;
//   - `bool` : `true` = index 0, `false` = index 1 ;
//   - `int`  : index = **position** dans `values` quand la liste est fournie
//     (les valeurs peuvent être 1-based : `layers` 1..8, `candles` 1..4,
//     `distance` 1..7…), sinon valeur brute (`level` 0..15) ;
//   - `enum` : index dans `values`.
//
// C'est ce même encodage qui sert à décoder `defaultState` en valeurs
// textuelles, ce qui garantit que `state_with` et `property` sont cohérents
// avec les IDs fournis par les données.

/// Type d'une propriété d'état dans `blocks.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyKind {
    /// `enum` : valeurs textuelles explicites (`values`).
    Enum,
    /// `bool` : encodage Prismarine `true` = 0, `false` = 1.
    Bool,
    /// `int` : valeur numérique brute (0..num_values-1).
    Int,
    /// Type inconnu : traité comme un index brut (jamais de panic).
    Other,
}

impl PropertyKind {
    /// Convertit le champ `type` de `blocks.json`.
    pub fn from_data_type(data_type: &str) -> Self {
        match data_type {
            "enum" => PropertyKind::Enum,
            "bool" => PropertyKind::Bool,
            "int" => PropertyKind::Int,
            _ => PropertyKind::Other,
        }
    }
}

/// Définition d'une propriété d'état d'un bloc.
#[derive(Debug, Clone)]
pub struct StatePropertyDef {
    pub name: String,
    pub kind: PropertyKind,
    /// Nombre de valeurs possibles (≥ 1).
    pub num_values: u16,
    /// Valeurs textuelles (`enum`/`Other` uniquement ; vide sinon).
    pub values: Vec<String>,
}

impl StatePropertyDef {
    /// Index interne Prismarine d'une valeur textuelle, si elle est valide.
    ///
    /// `int` avec `values` fournie : la valeur est cherchée dans la liste
    /// (`layers=8` → index 7), car les données 1.20.1 encodent ces propriétés
    /// par position et non par valeur brute (`defaultState` de `snow` = 5772 =
    /// `layers=1`). Sans liste, repli sur la valeur brute (`level` 0..15).
    pub fn index_of(&self, value: &str) -> Option<usize> {
        let n = self.num_values.max(1) as usize;
        match self.kind {
            PropertyKind::Bool => match value {
                "true" => Some(0),
                "false" => Some(1),
                _ => None,
            },
            PropertyKind::Int => {
                if self.values.is_empty() {
                    return value.parse::<usize>().ok().filter(|i| *i < n);
                }
                self.values
                    .iter()
                    .position(|v| v == value)
                    .filter(|i| *i < n)
            }
            _ => self
                .values
                .iter()
                .position(|v| v == value)
                .filter(|i| *i < n),
        }
    }

    /// Valeur textuelle d'un index interne (bornée, jamais de panic).
    pub fn value_of(&self, index: usize) -> String {
        let index = index.min(self.num_values.max(1) as usize - 1);
        match self.kind {
            PropertyKind::Bool => {
                if index == 0 {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            // `int` avec liste de valeurs : la valeur est la position dans la
            // liste (`snow` index 7 → `layers=8`) ; sans liste : la valeur brute.
            PropertyKind::Int if !self.values.is_empty() => {
                self.values.get(index).cloned().unwrap_or_default()
            }
            PropertyKind::Int => index.to_string(),
            _ => self.values.get(index).cloned().unwrap_or_default(),
        }
    }
}

/// Tous les états d'un bloc + l'encodage Prismarine état ↔ propriétés.
#[derive(Debug, Clone)]
pub struct BlockStatesDef {
    pub block_id: u16,
    pub name: String,
    pub min_state: u16,
    pub max_state: u16,
    pub default_state: u16,
    pub properties: Vec<StatePropertyDef>,
    /// Indices internes des propriétés à l'état par défaut (base de `state_with`).
    pub default_indices: Vec<usize>,
}

impl BlockStatesDef {
    /// Construit la définition d'un bloc et pré-calcule les indices de son
    /// état par défaut. Données aberrantes bornées (jamais de panic).
    pub fn new(
        block_id: u16,
        name: String,
        min_state: u16,
        max_state: u16,
        default_state: u16,
        properties: Vec<StatePropertyDef>,
    ) -> Self {
        let max_state = max_state.max(min_state);
        let default_state = default_state.clamp(min_state, max_state);
        let mut default_indices = vec![0usize; properties.len()];
        let mut data = default_state.saturating_sub(min_state) as u32;
        for i in (0..properties.len()).rev() {
            let n = properties[i].num_values.max(1) as u32;
            default_indices[i] = (data % n) as usize;
            data /= n;
        }
        Self {
            block_id,
            name,
            min_state,
            max_state,
            default_state,
            properties,
            default_indices,
        }
    }

    /// Nombre d'états du bloc (≥ 1).
    pub fn num_states(&self) -> u32 {
        (self.max_state - self.min_state) as u32 + 1
    }

    /// Décode les propriétés (nom, valeur) d'un état, dans l'ordre de
    /// `blocks.json`. Un état hors de la plage du bloc est borné.
    pub fn decode(&self, state: u16) -> Vec<(String, String)> {
        let state = state.clamp(self.min_state, self.max_state);
        let mut data = (state - self.min_state) as u32;
        let mut out = vec![(String::new(), String::new()); self.properties.len()];
        for i in (0..self.properties.len()).rev() {
            let prop = &self.properties[i];
            let n = prop.num_values.max(1) as u32;
            out[i] = (prop.name.clone(), prop.value_of((data % n) as usize));
            data /= n;
        }
        out
    }

    /// Reconstruit un ID d'état depuis les indices internes de chaque
    /// propriété (valeurs manquantes = index 0, indices bornés).
    pub fn encode(&self, indices: &[usize]) -> u16 {
        let mut offset: u32 = 0;
        let mut mult: u32 = 1;
        for i in (0..self.properties.len()).rev() {
            let n = self.properties[i].num_values.max(1) as usize;
            let idx = indices.get(i).copied().unwrap_or(0).min(n - 1);
            offset += idx as u32 * mult;
            mult *= n as u32;
        }
        self.min_state + (offset % self.num_states()) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop(name: &str, kind: PropertyKind, num_values: u16, values: &[&str]) -> StatePropertyDef {
        StatePropertyDef {
            name: name.to_string(),
            kind,
            num_values,
            values: values.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// L'encodage Prismarine reproduit `defaultState` d'un escalier réel :
    /// facing=north, half=bottom, shape=straight, waterlogged=false → 2885.
    #[test]
    fn prismarine_encoding_matches_oak_stairs_default() {
        let def = BlockStatesDef::new(
            176,
            "oak_stairs".to_string(),
            2874,
            2953,
            2885,
            vec![
                prop(
                    "facing",
                    PropertyKind::Enum,
                    4,
                    &["north", "south", "west", "east"],
                ),
                prop("half", PropertyKind::Enum, 2, &["top", "bottom"]),
                prop(
                    "shape",
                    PropertyKind::Enum,
                    5,
                    &[
                        "straight",
                        "inner_left",
                        "inner_right",
                        "outer_left",
                        "outer_right",
                    ],
                ),
                prop("waterlogged", PropertyKind::Bool, 2, &[]),
            ],
        );
        assert_eq!(def.default_indices, vec![0, 1, 0, 1]);
        assert_eq!(def.encode(&def.default_indices), 2885);
        assert_eq!(
            def.decode(2885),
            vec![
                ("facing".to_string(), "north".to_string()),
                ("half".to_string(), "bottom".to_string()),
                ("shape".to_string(), "straight".to_string()),
                ("waterlogged".to_string(), "false".to_string()),
            ]
        );
    }

    /// Aller-retour encode/decode sur tous les états d'un bloc sans propriétés.
    #[test]
    fn stateless_block_is_its_min_state() {
        let def = BlockStatesDef::new(1, "stone".to_string(), 1, 1, 1, Vec::new());
        assert_eq!(def.num_states(), 1);
        assert_eq!(def.decode(1), Vec::new());
        assert_eq!(def.encode(&[]), 1);
    }

    /// `int` et `bool` suivent l'encodage Prismarine.
    #[test]
    fn int_and_bool_indexing() {
        let level = prop("level", PropertyKind::Int, 16, &[]);
        assert_eq!(level.index_of("5"), Some(5));
        assert_eq!(level.index_of("16"), None);
        assert_eq!(level.value_of(12), "12");
        let wl = prop("waterlogged", PropertyKind::Bool, 2, &[]);
        assert_eq!(wl.index_of("true"), Some(0));
        assert_eq!(wl.index_of("false"), Some(1));
        assert_eq!(wl.value_of(0), "true");
        assert_eq!(wl.value_of(1), "false");
        assert_eq!(wl.index_of("yes"), None);
    }

    /// `int` **avec liste de valeurs** : l'index est la position dans la liste,
    /// pas la valeur brute (`snow` : `layers` 1..8 → index 0..7 ; c'est ce qui
    /// rend `defaultState` = 5772 = `layers=1` cohérent).
    #[test]
    fn int_values_are_indexed_by_position() {
        let layers = prop(
            "layers",
            PropertyKind::Int,
            8,
            &["1", "2", "3", "4", "5", "6", "7", "8"],
        );
        assert_eq!(layers.index_of("1"), Some(0));
        assert_eq!(layers.index_of("8"), Some(7));
        assert_eq!(layers.index_of("0"), None, "layers=0 n'existe pas");
        assert_eq!(layers.index_of("9"), None);
        assert_eq!(layers.value_of(0), "1");
        assert_eq!(layers.value_of(7), "8");
        // Borné : jamais de panic.
        assert_eq!(layers.value_of(99), "8");

        // 0-based (level 0..15) : les deux encodages coïncident.
        let owned: Vec<String> = (0..16u32).map(|i| i.to_string()).collect();
        let values: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
        let level = prop("level", PropertyKind::Int, 16, &values);
        assert_eq!(level.index_of("5"), Some(5));
        assert_eq!(level.value_of(12), "12");

        // L'état par défaut de `snow` (5772 = `layers=1`) se décode ainsi.
        let def = BlockStatesDef::new(247, "snow".to_string(), 5772, 5779, 5772, vec![layers]);
        assert_eq!(def.default_indices, vec![0]);
        assert_eq!(
            def.decode(5772),
            vec![("layers".to_string(), "1".to_string())]
        );
        assert_eq!(
            def.decode(5779),
            vec![("layers".to_string(), "8".to_string())]
        );
        assert_eq!(def.encode(&[7]), 5779);
    }
}
