// container/cartography.rs - Logique pure de la table de cartographie.
//
// Portage fidèle de `CartographyTableMenu` (Minecraft Java 1.20.1) :
//   · carte (0), addition (1 : papier, carte vierge ou vitre) et résultat (2) ;
//   · papier + carte non verrouillée de zoom < 4 → carte zoomée
//     (`map_scale_direction = 1`) ;
//   · vitre + carte non verrouillée → carte verrouillée (`map_to_lock`) ;
//   · carte vierge → copie (2 exemplaires) ;
//   · toute autre combinaison → aucun résultat ;
//   · consommation d'une carte et d'une addition à la prise.
//
// L'état local [`MapData`] est adossé au vrai [`crate::world::map::MapRegistry`] :
// l'id de carte vient de `ItemMeta.map_id` (`tag.map`), le zoom/verrou crée
// une nouvelle carte comme `MapItem.scaleMap` / `MapItem.lockMap`, et la copie
// conserve l'id (Vanilla `MapCloningRecipe`).

use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;

/// Indices Vanilla (`CartographyTableMenu.MAP_SLOT` / `ADDITIONAL_SLOT` /
/// `RESULT_SLOT`).
pub const MAP_SLOT: usize = 0;
pub const ADDITIONAL_SLOT: usize = 1;
pub const RESULT_SLOT: usize = 2;

/// Échelle maximale d'une carte (`MapItemSavedData.scale < 4` pour zoomer).
pub const MAX_SCALE: u8 = 4;

/// Données de carte suivies par la table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapData {
    /// `MapItem.getMapId` (0 si inconnu).
    pub id: i32,
    /// `MapItemSavedData.scale` (0..=4).
    pub scale: u8,
    /// `MapItemSavedData.locked`.
    pub locked: bool,
}

impl MapData {
    pub fn new(id: i32) -> Self {
        Self {
            id,
            scale: 0,
            locked: false,
        }
    }

    pub fn with_scale(id: i32, scale: u8, locked: bool) -> Self {
        Self {
            id,
            scale: scale.min(MAX_SCALE),
            locked,
        }
    }

    /// Zoom d'un cran (`map_scale_direction = 1`).
    pub fn zoomed(self) -> Self {
        Self {
            scale: (self.scale + 1).min(MAX_SCALE),
            ..self
        }
    }

    /// Verrouillage (`map_to_lock`).
    pub fn locked_map(self) -> Self {
        Self {
            locked: true,
            ..self
        }
    }
}

/// État de la table de cartographie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartographyState {
    pub map: ItemStack,
    pub additional: ItemStack,
    pub result: ItemStack,
    /// Données de la carte d'entrée.
    pub map_data: Option<MapData>,
    /// Données de la carte résultat.
    pub result_data: Option<MapData>,
    /// Dernière opération calculée (`setupResultSlot`).
    pub operation: MapOperation,
    /// NBT de la carte d'entrée (`tag.map` conservé).
    pub map_meta: Option<ItemMeta>,
    /// NBT de la carte résultat (id de la carte zoomée/verrouillée).
    pub result_meta: Option<ItemMeta>,
    /// NBT de l'addition (papier/vitrine, conservé pour l'export).
    pub additional_meta: Option<ItemMeta>,
}

/// Opération appliquée par la table (`CartographyTableMenu.setupResultSlot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapOperation {
    None,
    Zoom,
    Lock,
    Copy,
}

impl Default for CartographyState {
    fn default() -> Self {
        Self::new()
    }
}

impl CartographyState {
    pub fn new() -> Self {
        Self {
            map: ItemStack::EMPTY,
            additional: ItemStack::EMPTY,
            result: ItemStack::EMPTY,
            map_data: None,
            result_data: None,
            operation: MapOperation::None,
            map_meta: None,
            result_meta: None,
            additional_meta: None,
        }
    }

    /// Écrit un slot d'entrée (`0` carte, `1` addition) puis recalcule.
    pub fn set_slot(&mut self, slot: usize, stack: ItemStack) {
        self.set_slot_with_meta(slot, stack, None);
    }

    /// Comme [`CartographyState::set_slot`] avec le NBT de la pile
    /// (`ItemMeta.map_id` pour une carte remplie).
    pub fn set_slot_with_meta(
        &mut self,
        slot: usize,
        stack: ItemStack,
        meta: Option<&ItemMeta>,
    ) {
        match slot {
            MAP_SLOT => {
                // Conserve les données si la même carte est replacée.
                if stack.is_empty() || !stack.same_kind(self.map) {
                    self.map_data = None;
                    self.map_meta = None;
                }
                self.map = stack;
                if is_filled_map(stack) {
                    self.load_map_meta(meta.cloned());
                }
            }
            ADDITIONAL_SLOT => {
                self.additional = stack;
                self.additional_meta = meta.cloned();
            }
            _ => return,
        }
        self.refresh();
    }

    /// Applique le NBT d'une carte (`MapItem.getMapId`) et lit le vrai
    /// [`crate::world::map::MapItemSavedData`] du registre.
    pub fn set_map_meta(&mut self, meta: Option<ItemMeta>) {
        if is_filled_map(self.map) {
            self.load_map_meta(meta);
        } else {
            self.map_meta = meta;
        }
        self.refresh();
    }

    fn load_map_meta(&mut self, meta: Option<ItemMeta>) {
        let id = meta.as_ref().and_then(|m| m.map_id).unwrap_or(0);
        let data = crate::world::map::with_registry(|r| {
            if r.get(id).is_none() {
                // Carte inconnue : id 0 par défaut, comme une carte sans NBT.
                r.insert(id, crate::world::map::MapItemSavedData::default());
            }
            r.get(id).map(|d| MapData {
                id,
                scale: d.scale,
                locked: d.locked,
            })
        });
        self.map_data = data;
        self.map_meta = meta;
    }

    /// NBT de la carte résultat (id réel après zoom/verrou).
    pub fn result_meta(&self) -> Option<ItemMeta> {
        self.result_data
            .map(|d| ItemMeta::with_map_id(d.id))
    }

    /// `CartographyTableMenu.slotsChanged` : ne touche au résultat que si les
    /// deux entrées sont présentes, sinon le vide.
    pub fn refresh(&mut self) {
        if self.map.is_empty() || self.additional.is_empty() {
            self.result = ItemStack::EMPTY;
            self.result_data = None;
            self.result_meta = None;
            self.operation = MapOperation::None;
            return;
        }
        let Some(data) = self.map_data else {
            self.result = ItemStack::EMPTY;
            self.result_data = None;
            self.result_meta = None;
            self.operation = MapOperation::None;
            return;
        };
        let additional = item_name(self.additional);
        if additional == Some("paper") && !data.locked && data.scale < MAX_SCALE {
            let mut result = self.map;
            result.count = 1;
            self.result = result;
            // L'id réel n'est créé qu'à la prise (`MapItem.onCraftedBy`).
            self.result_data = Some(data.zoomed());
            self.result_meta = None;
            self.operation = MapOperation::Zoom;
        } else if additional == Some("glass_pane") && !data.locked {
            let mut result = self.map;
            result.count = 1;
            self.result = result;
            self.result_data = Some(data.locked_map());
            self.result_meta = None;
            self.operation = MapOperation::Lock;
        } else if additional == Some("map") {
            let mut result = self.map;
            result.count = 2;
            self.result = result;
            self.result_data = Some(data);
            self.result_meta = Some(ItemMeta::with_map_id(data.id));
            self.operation = MapOperation::Copy;
        } else {
            self.result = ItemStack::EMPTY;
            self.result_data = None;
            self.result_meta = None;
            self.operation = MapOperation::None;
        }
    }

    /// `CartographyTableMenu` `onTake` : consomme une carte et une addition et
    /// applique l'opération au vrai registre (`MapItem.scaleMap` /
    /// `MapItem.lockMap` / `MapCloningRecipe`).
    pub fn take(&mut self) -> Option<(ItemStack, Option<MapData>)> {
        if self.result.is_empty() || self.map.is_empty() || self.additional.is_empty() {
            return None;
        }
        let operation = self.operation;
        let data = self.result_data;
        let out_data = match (operation, data) {
            (MapOperation::Zoom, Some(d)) => crate::world::map::zoom_map(d.id)
                .map(|id| crate::world::map::map_data(id).map(|m| MapData {
                    id,
                    scale: m.scale,
                    locked: m.locked,
                }))
                .flatten()
                .or(Some(d.zoomed())),
            (MapOperation::Lock, Some(d)) => crate::world::map::lock_map(d.id)
                .and_then(|id| {
                    crate::world::map::map_data(id).map(|m| MapData {
                        id,
                        scale: m.scale,
                        locked: m.locked,
                    })
                })
                .or(Some(d.locked_map())),
            (_, data) => data,
        };
        let out = (self.result, out_data);
        self.result_meta = out_data.map(|d| ItemMeta::with_map_id(d.id));
        decrement(&mut self.map);
        decrement(&mut self.additional);
        self.result = ItemStack::EMPTY;
        self.result_data = None;
        self.operation = MapOperation::None;
        if self.map.is_empty() {
            self.map_data = None;
            self.map_meta = None;
        }
        self.refresh();
        Some(out)
    }
}

fn decrement(stack: &mut ItemStack) {
    if stack.count > 1 {
        stack.count -= 1;
    } else {
        *stack = ItemStack::EMPTY;
    }
}

/// Vrai si l'item est une carte remplie (`Items.FILLED_MAP`).
pub fn is_filled_map(stack: ItemStack) -> bool {
    item_name(stack) == Some("filled_map")
}

/// Nom registry d'une addition (`paper`, `map`, `glass_pane`).
pub fn additional_name(stack: ItemStack) -> Option<&'static str> {
    item_name(stack).filter(|n| matches!(*n, "paper" | "map" | "glass_pane"))
}

/// Vrai si l'item est une addition acceptée (`CartographyTableMenu`).
pub fn is_additional(stack: ItemStack) -> bool {
    matches!(item_name(stack), Some("paper" | "map" | "glass_pane"))
}

fn item_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        Some(crate::minecraft_data::block_name(stack.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn item(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item `{name}` absent"));
        ItemStack::new_item(id, count)
    }

    fn state_with(map: &str, extra: &str) -> CartographyState {
        let mut state = CartographyState::new();
        state.set_slot(MAP_SLOT, item(map, 1));
        state.set_slot(ADDITIONAL_SLOT, item(extra, 1));
        state
    }

    #[test]
    fn papier_zoome_la_carte() {
        data();
        let mut state = state_with("filled_map", "paper");
        assert_eq!(state.operation, MapOperation::Zoom);
        assert_eq!(state.result, item("filled_map", 1));
        assert_eq!(state.result_data.map(|d| d.scale), Some(1));

        let (stack, data) = state.take().expect("résultat");
        assert_eq!(stack, item("filled_map", 1));
        assert_eq!(data.map(|d| d.scale), Some(1));
        assert!(state.map.is_empty() && state.additional.is_empty());
    }

    #[test]
    fn vitre_verrouille_la_carte() {
        data();
        let state = state_with("filled_map", "glass_pane");
        assert_eq!(state.operation, MapOperation::Lock);
        assert_eq!(state.result_data.map(|d| d.locked), Some(true));
    }

    #[test]
    fn carte_vierge_copie() {
        data();
        let state = state_with("filled_map", "map");
        assert_eq!(state.operation, MapOperation::Copy);
        assert_eq!(state.result, item("filled_map", 2));
    }

    #[test]
    fn carte_verrouillee_refuse_papier_et_vitre() {
        data();
        let mut state = CartographyState::new();
        state.set_slot(MAP_SLOT, item("filled_map", 1));
        state.map_data = Some(MapData::with_scale(7, 1, true));
        state.set_slot(ADDITIONAL_SLOT, item("paper", 1));
        assert_eq!(state.operation, MapOperation::None);
        assert!(state.result.is_empty());

        state.set_slot(ADDITIONAL_SLOT, item("glass_pane", 1));
        assert_eq!(state.operation, MapOperation::None);
        assert!(state.result.is_empty());

        // La copie reste possible sur une carte verrouillée.
        state.set_slot(ADDITIONAL_SLOT, item("map", 1));
        assert_eq!(state.operation, MapOperation::Copy);
        assert_eq!(state.result.count, 2);
    }

    #[test]
    fn echelle_maximale_refuse_le_zoom() {
        data();
        let mut state = CartographyState::new();
        state.set_slot(MAP_SLOT, item("filled_map", 1));
        state.map_data = Some(MapData::with_scale(3, MAX_SCALE, false));
        state.set_slot(ADDITIONAL_SLOT, item("paper", 1));
        assert_eq!(state.operation, MapOperation::None);
        assert!(state.result.is_empty());
    }

    /// Zoom/verrou passent par le vrai `MapRegistry` : nouvel id, échelle lue
    /// sur `MapItemSavedData`, couleurs conservées au verrouillage.
    #[test]
    fn zoom_et_verrou_sur_le_vrai_registre() {
        data();
        let id = crate::world::map::create_map(
            0.0,
            0.0,
            0,
            crate::world::dimension_key::DimensionKey::OVERWORLD,
        );
        crate::world::map::with_registry(|r| {
            let map = r.get_mut(id).unwrap();
            map.set_color(
                2,
                3,
                crate::world::map::packed_id(11, crate::world::map::Brightness::Normal),
            );
        });
        let mut state = CartographyState::new();
        state.set_slot_with_meta(
            MAP_SLOT,
            item("filled_map", 1),
            Some(&ItemMeta::with_map_id(id)),
        );
        assert_eq!(state.map_data.map(|d| d.id), Some(id));
        state.set_slot(ADDITIONAL_SLOT, item("paper", 1));
        assert_eq!(state.operation, MapOperation::Zoom);
        let (_, zoomed) = state.take().expect("zoom");
        let zoomed = zoomed.expect("données zoomées");
        assert_ne!(zoomed.id, id);
        assert_eq!(zoomed.scale, 1);
        let real = crate::world::map::map_data(zoomed.id).expect("carte zoomée");
        assert_eq!(real.scale, 1);
        assert_eq!(real.get_packed_color(2, 3), 0, "carte zoomée vide (Vanilla)");

        let mut lock = CartographyState::new();
        lock.set_slot_with_meta(
            MAP_SLOT,
            item("filled_map", 1),
            Some(&ItemMeta::with_map_id(id)),
        );
        lock.set_slot(ADDITIONAL_SLOT, item("glass_pane", 1));
        let (_, locked) = lock.take().expect("verrou");
        let locked = locked.expect("données verrouillées");
        assert!(locked.locked);
        let real = crate::world::map::map_data(locked.id).expect("carte verrouillée");
        assert!(real.locked);
        assert_eq!(
            real.get_packed_color(2, 3),
            crate::world::map::packed_id(11, crate::world::map::Brightness::Normal),
            "le verrou copie les couleurs"
        );
    }

    #[test]
    fn addition_invalide_sans_resultat_et_determinisme() {
        data();
        let mut state = state_with("filled_map", "stone");
        assert!(state.result.is_empty());
        assert_eq!(state.operation, MapOperation::None);

        let mut a = state_with("filled_map", "paper");
        let mut b = state_with("filled_map", "paper");
        assert_eq!(a.result, b.result);
        assert_eq!(a.result_data, b.result_data);
        assert_eq!(a.operation, b.operation);
        // Deux exécutions successives sur le même état restent identiques.
        a.refresh();
        b.refresh();
        assert_eq!(a.result, b.result);
        assert_eq!(a.result_data, b.result_data);
    }
}
