// app/containers.rs - ouverture / fermeture / clics des conteneurs.
use crate::container::furnace;
use crate::container::recipe_book;
use crate::container::recipe_book::RecipeBookType;
use crate::inventory::ItemStack;
use crate::world::block_entity::{
    self, BarrelState, BeaconState, BlockEntity, ChestState, HopperState, Pos, ShulkerBoxState,
    SignState, SHULKER_BOX_SLOTS,
};
use crate::*;
use winit::keyboard::KeyCode;

/// Zone cliquée dans l'**inventaire créatif** (résolue avant les actions).
enum CreativeHit {
    Tab(crate::container::CreativeTab),
    Search,
    /// Fraction (0..1) de clic sur la piste de défilement.
    Scrollbar(f32),
    Slot(menu::creative::CreativeSlotRef),
}

/// État observé avant une action de conteneur, pour déclencher les
/// advancements (`villager_trade`, `enchanted_item`) **uniquement** quand le
/// résultat est réellement retiré. Les piles sont `Copy`.
struct ContainerAdvancementSnapshot {
    /// `uses` par offre du marchand (`MerchantMenu.notifyTrade`).
    merchant_uses: Vec<u32>,
    /// Pile vendue par offre (indexée comme `uses`).
    merchant_sells: Vec<ItemStack>,
    /// Nombre d'enchantements appliqués par la table.
    enchant_applied: usize,
    /// Entrée item, métadonnées et lapis de la table avant l'action : tout
    /// changement déclenche `EnchantmentMenu.slotsChanged` (recomptage des
    /// bibliothèques et recalcul des offres).
    enchant_item: ItemStack,
    enchant_item_meta: Option<crate::minecraft_data::ItemMeta>,
    enchant_lapis: ItemStack,
    /// Graine de la table avant l'action (`Player.XpSeed`).
    enchant_seed: i64,
    /// Résultat de l'enclume avant l'action.
    anvil_result: Option<ItemStack>,
    /// Curseur et inventaire (détection d'un résultat d'enclume déplacé).
    cursor: ItemStack,
    inventory: Vec<ItemStack>,
    /// Nombre de recettes/patrons sélectionnables avant l'action : seules les
    /// sélections valides jouent `ui.*.select_*` (comme `clickMenuButton`).
    stonecutter_recipes: usize,
    loom_selectable: usize,
    /// `recipe_crafted` : recette et ingrédients de la grille avant le clic.
    craft_recipe: Option<String>,
    craft_ingredients: Vec<crate::advancements::ItemSnapshot>,
    craft_grid: [ItemStack; 9],
    craft_result: Option<ItemStack>,
    /// `brewed_potion` : fioles avant l'action (retrait d'une potion brassée).
    brew_bottles: [Option<crate::container::brewing::BrewedPotion>; 3],
    /// `recipe_crafted` (forge) : modèle de trim + résultat avant l'action.
    smithing_template: Option<String>,
    smithing_is_trim: bool,
    smithing_result: Option<ItemStack>,
}

impl App {
    /// Nom personnalisé de l'item en main (`ItemStack.hasCustomHoverName` :
    /// pile non vide + `display.Name`), utilisé par `LockCode.unlocksWith`.
    /// `None` si main vide ou pile sans nom personnalisé.
    fn main_hand_custom_name(&self) -> Option<&str> {
        let slot = self.inventory.selected_slot();
        if self
            .inventory
            .slots
            .get(slot)
            .is_none_or(|stack| stack.is_empty())
        {
            return None;
        }
        self.inventory
            .meta(slot)
            .and_then(|meta| meta.custom_name.as_deref())
    }

    /// `BaseContainerBlockEntity.canUnlock` pour un block entity conteneur à
    /// `pos` : spectateur toujours autorisé, sinon pas de verrou ou nom
    /// personnalisé de la main égal à la clé.
    fn can_unlock_container_at(&self, pos: Pos) -> bool {
        block_entity::can_unlock_at(
            pos,
            self.game_mode == crate::gamerules::GameMode::Spectator,
            self.main_hand_custom_name(),
        )
    }

    /// Un coffre (simple ou double) peut-il s'ouvrir ? Chaque moitié
    /// `ChestBlockEntity` a son propre `Lock` (`ChestBlock` vérifie
    /// `canOpen` sur les deux moitiés) : toute clé non satisfaite refuse.
    fn chest_can_unlock(&self, pos: Pos, partner: Option<Pos>) -> bool {
        let key = block_entity::chest::canonical_pos(pos, partner);
        let spectator = self.game_mode == crate::gamerules::GameMode::Spectator;
        let name = self.main_hand_custom_name();
        let mut keys = vec![key, pos];
        if let Some(partner) = partner {
            keys.push(partner);
        }
        keys.into_iter()
            .all(|key| block_entity::can_unlock_at(key, spectator, name))
    }

    /// `Minecraft.handleKeybinds` → touche inventaire sur une monture :
    /// `AbstractHorse.openCustomInventoryScreen` (cheval),
    /// `ChestBoat` (27 slots) et `MinecartChest`/`MinecartHopper` ouvrent leur
    /// conteneur au lieu de l'inventaire joueur. `false` si la monture n'a pas
    /// d'inventaire (bateau simple, wagonnet vide) ou si le joueur est à pied.
    pub fn open_mounted_inventory(&mut self) -> bool {
        let Some(riding) = self.player.and_then(|p| p.riding) else {
            return false;
        };
        match riding {
            crate::world::vehicle::VehicleRef::Horse(i) => self.open_horse_inventory(i),
            crate::world::vehicle::VehicleRef::Boat(i) => {
                let Some(boat) = self.worlds.boats.get(i) else {
                    return false;
                };
                if !boat.chest {
                    return false;
                }
                let slots = boat.inventory.clone();
                if self.container.is_some() {
                    self.close_container();
                }
                let mut c = Container::new(ContainerKind::Chest);
                c.chest = ChestState::single();
                for (dst, src) in c.chest.slots.iter_mut().zip(slots) {
                    *dst = src;
                }
                c.boat_entity = Some(i);
                c.refresh();
                self.install_container(c);
                self.inventory.open = true;
                self.game_state = GameState::Furnace;
                self.release_mouse();
                true
            }
            crate::world::vehicle::VehicleRef::Minecart(i) => {
                self.open_minecart_container(i)
            }
        }
    }

    /// Ouvre le conteneur d'un wagonnet (`MinecartChest` → `ChestMenu` 27 slots,
    /// `MinecartHopper` → `HopperMenu` 5 slots) que le joueur soit monté
    /// (`openMountedInventory`) ou non (`AbstractMinecartContainer.interact`).
    /// Retourne `false` pour les autres types de wagonnets.
    pub fn open_minecart_container(&mut self, i: usize) -> bool {
        let kind = match self.worlds.minecarts.get(i).map(|cart| cart.kind) {
            Some(crate::world::vehicle::MinecartKind::Chest) => ContainerKind::Chest,
            // `MinecartHopper` ouvre `HopperMenu` (5 slots, hopper.png).
            Some(crate::world::vehicle::MinecartKind::Hopper) => ContainerKind::Hopper,
            // `MinecartFurnace` n'a **aucun menu** en 1.20.1 : le
            // carburant s'ajoute par interaction, pas par un écran.
            _ => return false,
        };
        let player_luck = self.player_luck();
        let (slots, unpacked_loot_table) = {
            let mut rng = self.rng;
            let Some(cart) = self.worlds.minecarts.get_mut(i) else {
                return false;
            };
            // `AbstractMinecartContainer.createMenu` →
            // `ContainerEntity.unpackChestVehicleLootTable` : la table
            // de butin du wagonnet de mineshaft est tirée à la première
            // ouverture.
            let loot_table = cart.loot_table.clone();
            let unpacked = cart.unpack_loot_with_luck(player_luck, &mut rng);
            self.rng = rng;
            (cart.inventory.clone(), if unpacked { loot_table } else { None })
        };
        if let Some(table) = unpacked_loot_table {
            self.advancement_container_loot(&table);
        }
        if self.container.is_some() {
            self.close_container();
        }
        let mut c = Container::new(kind);
        match kind {
            ContainerKind::Chest => {
                c.chest = ChestState::single();
                for (dst, src) in c.chest.slots.iter_mut().zip(slots) {
                    *dst = src;
                }
            }
            ContainerKind::Hopper => {
                for (dst, src) in c.hopper.slots.iter_mut().zip(slots) {
                    *dst = src;
                }
            }
            _ => {}
        }
        c.minecart_entity = Some(i);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Ouvre l'écran d'édition du wagonnet de bloc de commande
    /// (`BaseCommandBlock.usedBy` → `MinecartCommandBlockEditScreen`) ; le
    /// wagonnet reste dans `WorldsUi::minecarts` (index stable), l'écran porte
    /// l'index pour appliquer commande/`TrackOutput` à `Done`.
    pub fn open_minecart_command_block_editor(&mut self, index: usize) -> bool {
        let Some(cart) = self.worlds.minecarts.get(index) else {
            return false;
        };
        if cart.kind != crate::world::vehicle::MinecartKind::CommandBlock {
            return false;
        }
        let Some(data) = cart.command_block.as_ref() else {
            return false;
        };
        let edit = crate::world::command_block::CommandBlockEdit {
            command: data.command.clone(),
            track_output: data.track_output,
            mode: data.mode,
            conditional: data.conditional,
            autoexec: data.is_always_active(),
        };
        let last_output = data.last_output.clone();
        if self.container.is_some() {
            self.close_container();
        }
        crate::ui::screens::command_block::open_minecart_editor(index, edit, last_output);
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Installe une fenêtre ouverte en lui transmettant le mode créatif du
    /// joueur (`Player.isCreative()`, lu par `ArmorSlot.mayPickup` pour la
    /// malédiction du lien).
    fn install_container(&mut self, mut c: Container) {
        c.set_station_creative(self.game_mode.is_creative_like());
        crate::container::set_limited_crafting(
            self.game_rules.get("doLimitedCrafting") != 0,
        );
        self.container = Some(c);
    }

    /// Ouvre une fenêtre de conteneur (inventaire 2×2, établi 3×3, fourneau,
    /// coffre, hopper).
    ///
    /// **État d'écran** : les fenêtres de block entity réutilisent
    /// `GameState::Furnace` comme état générique « fenêtre de block entity »
    /// (le variant est défini dans `main.rs`, hors périmètre) — le routage
    /// clavier/souris/rendu existant (`app/events.rs`, `app/gui.rs`,
    /// `app/keyboard.rs`, `app/frame.rs`) fonctionne donc sans modification.
    /// Si une fenêtre était déjà ouverte (cas anormal), elle est fermée
    /// proprement d'abord (restitution du curseur / de la grille).
    pub fn open_container(&mut self, kind: ContainerKind) {
        if self.container.is_some() {
            self.close_container();
        }
        // Livre de recettes : amorçage de session depuis l'inventaire (items
        // déjà obtenus) ; en créatif, toutes les recettes sont connues, comme
        // Vanilla (`hasInfiniteItems`).
        self.recipe_book_prologue();
        let mut c = Container::new(kind);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = match kind {
            ContainerKind::PlayerInventory => GameState::Inventory,
            ContainerKind::Crafting => GameState::Crafting,
            ContainerKind::Furnace
            | ContainerKind::Smoker
            | ContainerKind::BlastFurnace
            | ContainerKind::Chest
            | ContainerKind::ShulkerBox
            | ContainerKind::Hopper
            | ContainerKind::Dispenser => GameState::Furnace,
            ContainerKind::Enchanting
            | ContainerKind::Brewing
            | ContainerKind::Stonecutter
            | ContainerKind::Smithing
            | ContainerKind::Anvil
            | ContainerKind::Grindstone
            | ContainerKind::Loom
            | ContainerKind::CartographyTable
            | ContainerKind::Villager
            | ContainerKind::Beacon
            | ContainerKind::Horse => GameState::Furnace,
        };
        self.release_mouse();
    }

    /// Ouvre le **fourneau** du bloc `pos` (`FurnaceBlock.use` →
    /// `AbstractFurnaceMenu`) : l'état sauvegardé de cette position est repris
    /// (`container::furnace::take_state`), et les slots restent dans le bloc à
    /// la fermeture (`close_container` les sauvegarde dans le registre).
    ///
    /// À câbler par l'appelant (hors périmètre) : dans `app/gameplay.rs`,
    /// branche « clic droit sur un bloc interactif », à côté de l'établi :
    /// ```ignore
    /// if target_id == crate::world::chunk::BLOCK_FURNACE {
    ///     self.open_furnace(hit.block_pos);
    ///     return;
    /// }
    /// ```
    pub fn open_furnace(&mut self, pos: Pos) {
        // Le bloc du monde choisit la variante (`furnace` / `smoker` /
        // `blast_furnace`) ; sans chunk chargé, l'état sauvegardé fait foi
        // (repli fourneau historique).
        let kind = self
            .world
            .lock()
            .ok()
            .and_then(|world| {
                furnace::block_kind(world.get_block_world(pos.0, pos.1, pos.2))
            })
            .or_else(|| match block_entity::get(pos) {
                Some(BlockEntity::Furnace(state)) => Some(state.kind),
                _ => None,
            })
            .unwrap_or_default();
        self.open_furnace_kind(pos, kind);
    }

    /// Ouvre une **variante** de fourneau (`FurnaceBlock.use`,
    /// `SmokerBlock.use`, `BlastFurnaceBlock.use`) : `kind` choisit le menu
    /// (`FurnaceMenu` / `SmokerMenu` / `BlastFurnaceMenu`), la texture, le
    /// titre, le type de recettes et le livre de recettes associé.
    pub fn open_furnace_kind(&mut self, pos: Pos, kind: furnace::FurnaceKind) {
        // `BaseContainerBlockEntity.canUnlock` (`FurnaceBlock.use`).
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_furnace_kind(pos, kind);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre la **table d'enchantement** (`EnchantmentTableBlock.use` →
    /// `EnchantmentMenu`) : bibliothèques comptées dans le monde, niveaux et
    /// mode créatif du joueur.
    pub fn open_enchanting(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let bookshelves = self.count_bookshelves(pos);
        let levels = self.worlds.experience.level;
        let creative = self.game_mode.is_creative_like();
        // `EnchantmentTableBlock.getMenuProvider` : le titre vient du
        // `Nameable.getDisplayName` du block entity (`CustomName` éventuel).
        let title = match crate::world::block_entity::get(pos) {
            Some(crate::world::block_entity::BlockEntity::EnchantingTable(state)) => {
                state.custom_name
            }
            _ => None,
        };
        let seed = self.ensure_enchantment_seed();
        let mut c = Container::new_enchanting(pos);
        c.enchanting_title = title;
        c.set_enchanting_context(bookshelves, levels, creative);
        // `EnchantmentMenu` : `enchantmentSeed.set(player.getEnchantmentSeed())`.
        c.enchanting.set_seed(seed as i64);
        c.set_station_creative(creative);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre l'**alambic** (`BrewingStandBlock.use` → `BrewingStandMenu`).
    pub fn open_brewing(&mut self, pos: Pos) {
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_brewing(pos);
        // État persistant : l'alambic fermé vit dans sa table latérale ; on le
        // retire pour que la fenêtre ouverte soit la seule à le ticker.
        c.brewing = crate::container::brewing::take_state(pos).unwrap_or_default();
        c.levels = self.worlds.experience.level;
        c.set_station_creative(self.game_mode.is_creative_like());
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre le **tailleur de pierre** (`StonecutterBlock.use`).
    pub fn open_stonecutter(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_stonecutter(pos);
        c.levels = self.worlds.experience.level;
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre la **table de forge** (`SmithingTableBlock.use` → `SmithingMenu`).
    pub fn open_smithing(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_smithing(pos);
        c.levels = self.worlds.experience.level;
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre l'**enclume** (`AnvilBlock.use` → `AnvilMenu`) ; le coût en niveaux
    /// est débité à la prise du résultat, sauf en créatif.
    pub fn open_anvil(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_anvil(pos);
        c.levels = self.worlds.experience.level;
        c.set_station_creative(self.game_mode.is_creative_like());
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre la **meule** (`GrindstoneBlock.use` → `GrindstoneMenu`).
    pub fn open_grindstone(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_grindstone(pos);
        c.levels = self.worlds.experience.level;
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre le **métier à tisser** (`LoomBlock.use` → `LoomMenu`).
    pub fn open_loom(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_loom(pos);
        c.levels = self.worlds.experience.level;
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre la **table de cartographie**
    /// (`CartographyTableBlock.use` → `CartographyTableMenu`).
    pub fn open_cartography_table(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_cartography_table(pos);
        c.levels = self.worlds.experience.level;
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre une station artisanale à partir du nom registry de son bloc
    /// (`GrindstoneBlock`, `LoomBlock`, `CartographyTableBlock`) ; renvoie
    /// `false` si le bloc n'est pas une de ces trois stations.
    ///
    /// Ce point d'entrée évite de dupliquer la correspondance bloc → fenêtre
    /// dans `app/gameplay.rs` (fichier réservé à un autre lot).
    pub fn open_station_block(&mut self, block_name: &str, pos: Pos) -> bool {
        match block_name {
            "grindstone" => self.open_grindstone(pos),
            "loom" => self.open_loom(pos),
            "cartography_table" => self.open_cartography_table(pos),
            _ => return false,
        }
        true
    }

    /// Ouvre le **commerce d'un villageois** (`Villager.openTrading` →
    /// `MerchantMenu`). L'état (offres, `uses`, XP, niveau) est celui du mob ;
    /// l'appelant le récupère à la fermeture avec
    /// [`App::take_villager_state`] / [`crate::container::merchant::take_closed_villager`].
    ///
    /// À câbler par l'appelant (hors périmètre) dans `app/gameplay.rs`, sur le
    /// clic droit d'un mob `MobKind::Villager`.
    pub fn open_villager(&mut self, villager_state: crate::entity::villager::VillagerState) {
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut c = Container::new_villager(villager_state);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Alias Vanilla (`MerchantMenu`) de [`App::open_villager`].
    pub fn open_merchant(&mut self, villager_state: crate::entity::villager::VillagerState) {
        self.open_villager(villager_state);
    }

    /// Villageois de la fenêtre ouverte, sans la fermer.
    pub fn villager_state(&self) -> Option<&crate::entity::villager::VillagerState> {
        self.container.as_ref().and_then(|c| c.villager_state())
    }

    /// Retire l'état du villageois de la fenêtre ouverte (pour le réinstaller
    /// dans `Mob.villager`). Si la fenêtre est déjà fermée, récupère le dernier
    /// état mémorisé par [`App::close_container`].
    pub fn take_villager_state(&mut self) -> Option<crate::entity::villager::VillagerState> {
        self.container
            .as_mut()
            .and_then(|c| c.take_villager_state())
            .or_else(crate::container::merchant::take_closed_villager)
    }

    /// Ferme la fenêtre de commerce et retourne l'état mis à jour du villageois
    /// (les paiements restants sont rendus au joueur).
    pub fn close_villager(&mut self) -> Option<crate::entity::villager::VillagerState> {
        let state = self.take_villager_state();
        self.close_container();
        state
    }

    /// Position d'origine pour `findNearestMapStructure` d'une carte au trésor :
    /// position du villageois ouvert (ou à défaut du joueur, puis de l'ancre).
    fn merchant_offer_origin(&self) -> (i32, i32, i32) {
        if let Some(index) = self.worlds.open_villager {
            if let Some(mob) = self.mobs.get(index) {
                let p = mob.position;
                return (
                    p.x.floor() as i32,
                    p.y.floor() as i32,
                    p.z.floor() as i32,
                );
            }
        }
        if let Some(player) = &self.player {
            let p = player.position;
            return (
                p.x.floor() as i32,
                p.y.floor() as i32,
                p.z.floor() as i32,
            );
        }
        if let Some(state) = self.villager_state() {
            return (
                state.anchor.x.floor() as i32,
                state.anchor.y.floor() as i32,
                state.anchor.z.floor() as i32,
            );
        }
        (0, 0, 0)
    }

    /// `TreasureMapForEmeralds.getOffer` côté monde au moment de l'échange :
    /// si l'offre `index` est une carte sans cible, recherche la structure la
    /// plus proche (`world/map::create_treasure_map`) et fixe `map_id` + cible
    /// sur l'offre (`TradeOffer::set_treasure_target`).
    fn resolve_merchant_offer_treasure_target(&mut self, index: usize) {
        let kind = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .and_then(|m| m.offer(index))
            .and_then(|offer| match offer.sell_tag {
                crate::minecraft_data::TradeSellTag::TreasureMap {
                    kind,
                    map_id: None,
                    ..
                } => Some(kind),
                _ => None,
            });
        let Some(kind) = kind else { return };
        let origin = self.merchant_offer_origin();
        let (seed, dimension) = match self.world.lock() {
            Ok(world) => (world.generator.seed(), world.dimension),
            Err(_) => return,
        };
        let Some(target) =
            crate::world::map::create_treasure_map(kind, origin, seed, dimension)
        else {
            return;
        };
        if let Some(c) = &mut self.container {
            if let Some(m) = &mut c.merchant {
                if let Some(offer) = m.villager.offers.get_mut(index) {
                    offer.set_treasure_target(target.map_id, target.x, target.z);
                }
            }
        }
    }

    /// Shift-clic sur le résultat du marchand en conservant le NBT de l'offre
    /// (`sell_meta`) : `Inventory.addStack` + `MerchantMenu.notifyTrade`.
    fn quick_move_merchant_result_with_meta(&mut self) -> bool {
        let Some(index) = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .map(|m| m.selected)
        else {
            return false;
        };
        let Some(out) = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .and_then(|m| m.result())
        else {
            return false;
        };
        self.resolve_merchant_offer_treasure_target(index);
        let meta = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .and_then(|m| m.offer(index))
            .and_then(|offer| offer.sell_meta());
        let mut probe = self.inventory.clone();
        if !probe
            .add_stack_with_meta_remainder(out, meta.clone())
            .is_empty()
        {
            return false;
        }
        let sold = {
            let Some(c) = &mut self.container else {
                return false;
            };
            let Some(m) = c.merchant.as_mut() else {
                return false;
            };
            match m.take_result() {
                Some(sold) => sold,
                None => return false,
            }
        };
        let _ = sold;
        self.inventory = probe;
        true
    }

    /// Touche 1-9 sur le résultat du marchand : déplace le résultat vers la
    /// hotbar en conservant son `ItemMeta`.
    fn swap_merchant_result_to_hotbar(&mut self, hotbar: usize) -> bool {
        if hotbar >= self.inventory.slots.len() {
            return false;
        }
        if !self.inventory.slots[hotbar].is_empty() {
            return false;
        }
        if self
            .container
            .as_ref()
            .is_some_and(|c| !c.cursor.is_empty() || c.merchant.is_none())
        {
            return false;
        }
        let Some(index) = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .map(|m| m.selected)
        else {
            return false;
        };
        if self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .and_then(|m| m.result())
            .is_none()
        {
            return false;
        }
        self.resolve_merchant_offer_treasure_target(index);
        let meta = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .and_then(|m| m.offer(index))
            .and_then(|offer| offer.sell_meta());
        let sold = {
            let Some(c) = &mut self.container else {
                return false;
            };
            let Some(m) = c.merchant.as_mut() else {
                return false;
            };
            match m.take_result() {
                Some(sold) => sold,
                None => return false,
            }
        };
        self.inventory.slots[hotbar] = sold;
        self.inventory.set_meta(hotbar, meta);
        true
    }

    /// Applique le NBT de l'offre échangée (`sell_meta`) à la pile vendue
    /// (curseur, inventaire en shift-clic ou hotbar), après résolution de la
    /// cible de carte au trésor si nécessaire.
    fn apply_merchant_trade_meta(&mut self, before: &ContainerAdvancementSnapshot) {
        let traded_index = {
            let Some(c) = &self.container else { return };
            let Some(m) = &c.merchant else { return };
            m.villager
                .uses
                .iter()
                .enumerate()
                .find(|(i, uses)| {
                    **uses > before.merchant_uses.get(*i).copied().unwrap_or(0)
                })
                .map(|(i, _)| i)
        };
        let Some(index) = traded_index else { return };
        self.resolve_merchant_offer_treasure_target(index);
        let Some((sell, Some(meta))) = self
            .container
            .as_ref()
            .and_then(|c| c.merchant.as_ref())
            .and_then(|m| m.offer(index))
            .map(|offer| (offer.sell, offer.sell_meta()))
        else {
            return;
        };
        if sell.is_empty() {
            return;
        }
        let Some(c) = &mut self.container else { return };
        if !c.cursor.is_empty() && c.cursor.same_kind(sell) && c.cursor_meta.is_none() {
            c.cursor_meta = Some(meta);
            return;
        }
        for i in 0..self.inventory.slots.len().min(before.inventory.len()) {
            let current = self.inventory.slots[i];
            if current.is_empty()
                || !current.same_kind(sell)
                || self.inventory.meta(i).is_some()
            {
                continue;
            }
            let previous = before.inventory[i];
            if previous.is_empty() || current.count > previous.count {
                self.inventory.set_meta(i, Some(meta));
                return;
            }
        }
    }

    /// Bibliothèques valides autour d'une table (`EnchantmentTableBlock` :
    /// anneau extérieur à `|dx| ≤ 2, |dz| ≤ 2`, sur deux hauteurs,
    /// `#enchantment_power_provider` et bloqueur d'air
    /// `#enchantment_power_transmitter` à mi-chemin en X/Z).
    fn count_bookshelves(&self, pos: Pos) -> usize {
        use crate::world::block::block_of_state;
        let Ok(world) = self.world.lock() else {
            return 0;
        };
        let mut count = 0;
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                if dx.abs() <= 1 && dz.abs() <= 1 {
                    continue;
                }
                for dy in 0..=1 {
                    let provider = world.get_state_world(
                        pos.0 + dx,
                        pos.1 + dy,
                        pos.2 + dz,
                    );
                    let provider_block = block_of_state(provider);
                    if !crate::world::gen::tags::is_in_tag(
                        "enchantment_power_provider",
                        provider_block,
                    ) {
                        continue;
                    }
                    let transmitter = world.get_state_world(
                        pos.0 + dx / 2,
                        pos.1 + dy,
                        pos.2 + dz / 2,
                    );
                    // `#enchantment_power_transmitter` (1.20.1) = air,
                    // cave_air, void_air (`is_air_state`).
                    if crate::world::block::is_air_state(transmitter) {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Centre du bloc `pos` pour un son spatialisé (`BlockPos.getCenter`).
    fn block_center(pos: Pos) -> [f32; 3] {
        [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5]
    }

    /// Point d'émission du son d'un tonneau : `BarrelBlockEntity.playSound`
    /// décale le centre d'une demi-face dans la direction `facing`.
    fn barrel_sound_pos(&self, pos: Pos) -> [f32; 3] {
        let facing = self.world.lock().ok().and_then(|world| {
            let state = world.get_state_world(pos.0, pos.1, pos.2);
            crate::world::block::property(state, "facing").map(|f| f.to_string())
        });
        let (dx, dy, dz) = match facing.as_deref() {
            Some("north") => (0.0, 0.0, -0.5),
            Some("south") => (0.0, 0.0, 0.5),
            Some("west") => (-0.5, 0.0, 0.0),
            Some("east") => (0.5, 0.0, 0.0),
            Some("up") => (0.0, 0.5, 0.0),
            Some("down") => (0.0, -0.5, 0.0),
            _ => (0.0, 0.0, 0.0),
        };
        [
            pos.0 as f32 + 0.5 + dx,
            pos.1 as f32 + 0.5 + dy,
            pos.2 as f32 + 0.5 + dz,
        ]
    }

    /// Émission d'un événement de jeu de conteneur (`ContainerOpenersCounter` :
    /// `GameEvent.CONTAINER_OPEN` / `CONTAINER_CLOSE`, captés par les capteurs
    /// sculk et le Warden).
    fn emit_container_game_event(
        &mut self,
        event: crate::world::game_event::GameEvent,
        pos: Pos,
    ) {
        self.emit_container_game_event_at(
            event,
            [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
        );
    }

    /// Variante position monde arbitraire (wagonnet-coffre :
    /// `MinecartChest.interact` → `this.gameEvent(GameEvent.CONTAINER_OPEN, player)`).
    pub(crate) fn emit_container_game_event_at(
        &mut self,
        event: crate::world::game_event::GameEvent,
        pos: [f64; 3],
    ) {
        let Ok(mut world) = self.world.lock() else {
            return;
        };
        crate::world::game_event::emit(
            &mut world,
            event,
            pos,
            crate::world::game_event::GameEventContext::new(false, None),
        );
    }

    /// Met à jour la propriété `open` d'un tonneau (`BarrelBlockEntity.
    /// updateBlockState`) et demande le remaillage si elle a changé.
    fn set_barrel_open_state(&mut self, pos: Pos, open: bool) {
        let changed = self
            .world
            .lock()
            .ok()
            .map(|mut world| {
                let state = world.get_state_world(pos.0, pos.1, pos.2);
                let value = if open { "true" } else { "false" };
                if crate::world::block::property(state, "open") == Some(value) {
                    return false;
                }
                if crate::world::block::property(state, "open").is_none() {
                    return false;
                }
                let Some(next) =
                    crate::world::block::state_with_over(state, &[("open", value)])
                else {
                    return false;
                };
                world.set_state_world(pos.0, pos.1, pos.2, next);
                true
            })
            .unwrap_or(false);
        if changed {
            self.request_remesh(pos.0, pos.2);
        }
    }

    /// Ouvre le **coffre** du bloc `pos` (`ChestBlock.use` → `ChestMenu`).    ///
    /// Deux coffres adjacents sur l'axe X forment un **double coffre**
    /// (`ChestBlock.getContainer` combine la paire) : l'état de 54 slots est
    /// stocké à la position **canonique** (la plus à l'ouest), et le titre
    /// devient `container.chestDouble` (`Large Chest`).
    ///
    /// À câbler par l'appelant (hors périmètre) : dans `app/gameplay.rs`,
    /// branche « clic droit sur un bloc interactif » :
    /// ```ignore
    /// if crate::world::block_entity::chest::is_chest_block(target_id) {
    ///     self.open_chest(hit.block_pos);
    ///     return;
    /// }
    /// ```
    pub fn open_chest(&mut self, pos: Pos) {
        let partner = self.chest_partner(pos);
        // `BaseContainerBlockEntity.canUnlock` : refus sans ouvrir de menu
        // (et sans fermer la fenêtre en cours).
        if !self.chest_can_unlock(pos, partner) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let key = block_entity::chest::canonical_pos(pos, partner);
        // `pos` (la moitié **cliquée**) et non `key` : la fusion doit voir les
        // deux clés du couple quand les moitiés ont des états séparés.
        let mut state = block_entity::take_chest(pos, partner);
        // La vérité du couple vient du monde (le registre peut dater d'avant
        // la pose/casse d'une moitié).
        state.double = partner.is_some();
        // Coffre de structure : tirage **paresseux** de la table à la première
        // ouverture (`unpackLootTable`), une seule fois (la table est effacée).
        let loot_table = state
            .loot_table
            .and_then(crate::minecraft_data::loot::table_name)
            .map(str::to_string);
        let player_luck = self.player_luck();
        let mut rng = self.rng;
        let explore_world = self
            .world
            .lock()
            .ok()
            .map(|w| (w.generator.seed(), w.dimension));
        let resolve_map = |decoration: &str,
                           zoom: u8,
                           _radius: i32,
                           _skip: bool|
         -> Option<i32> {
            let (seed, dimension) = explore_world?;
            let kind = crate::world::map::MapDecorationType::by_name(decoration)
                .unwrap_or(crate::world::map::MapDecorationType::Mansion);
            crate::world::map::create_exploration_map(
                kind,
                zoom,
                (pos.0, pos.1, pos.2),
                seed,
                dimension,
            )
            .map(|target| target.map_id)
        };
        let unpacked = state.unpack_loot_with_luck_at_resolved(
            Some(key),
            player_luck,
            &mut rng,
            Some(&resolve_map),
        );
        self.rng = rng;
        if unpacked {
            if let Some(table) = loot_table {
                self.advancement_container_loot(&table);
            }
        }
        // `ChestBlockEntity.startOpen` → `ContainerOpenersCounter.incrementOpeners`
        // → `blockEvent(1, openCount)` → `ChestLidController.shouldBeOpen`.
        state.start_open();
        let mut c = Container::new_chest(key, state);
        if partner.is_none() {
            // Moitié **orpheline** : les slots 27..53 d'un ancien double coffre
            // n'ont plus de bloc. On les réintègre dans les 27 slots du coffre
            // simple (métadonnées comprises), le trop-plein tombe au sol.
            let overflow = c.chest.collapse_hidden_with_meta(&mut c.chest_meta);
            for (stack, meta) in overflow {
                self.drop_stack_with_meta(stack, meta);
            }
        }
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        // `ChestBlockEntity.startOpen` : son d'ouverture + vibration
        // `CONTAINER_OPEN` (un seul événement pour un double coffre).
        if let Some(a) = &mut self.audio {
            a.play_at(crate::audio::SoundEvent::ChestOpen, Self::block_center(pos));
        }
        self.emit_container_game_event(
            crate::world::game_event::GameEvent::ContainerOpen,
            key,
        );
        // `ChestBlock.use` → `getOpenChestStat()` : `OPEN_CHEST`, ou
        // `TRIGGER_TRAPPED_CHEST` pour un coffre piégé.
        let trapped = self
            .world
            .lock()
            .ok()
            .map(|w| {
                crate::minecraft_data::block_name(w.get_block_world(pos.0, pos.1, pos.2))
                    .ends_with("trapped_chest")
            })
            .unwrap_or(false);
        crate::statistics::stats().add_interaction(if trapped {
            crate::statistics::Interaction::TriggerTrappedChest
        } else {
            crate::statistics::Interaction::OpenChest
        });
        self.release_mouse();
    }

    /// Ouvre le **hopper** du bloc `pos` (`HopperBlock.use` → `HopperMenu`).
    ///
    /// À câbler par l'appelant (hors périmètre) :
    /// ```ignore
    /// if target_id == crate::world::block_entity::hopper::hopper_block_id() {
    ///     self.open_hopper(hit.block_pos);
    ///     return;
    /// }
    /// ```
    pub fn open_hopper(&mut self, pos: Pos) {
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let state = match block_entity::take(pos) {
            Some(BlockEntity::Hopper(h)) => h,
            Some(other) => {
                // Position occupée par un autre type : on la remet en place.
                block_entity::store(pos, other);
                HopperState::default()
            }
            None => HopperState::default(),
        };
        let mut c = Container::new_hopper(pos, state);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        // `HopperBlock.use` : `Stats.INSPECT_HOPPER`.
        crate::statistics::stats().add_interaction(crate::statistics::Interaction::InspectHopper);
        self.release_mouse();
    }

    /// Ouvre le **tonneau** du bloc `pos` (`BarrelBlock.use` →
    /// `BarrelBlockEntity.createMenu` → `ChestMenu.threeRows`) : 27 slots,
    /// mêmes règles de clic/shift-clic qu'un coffre simple.
    ///
    /// Un tonneau de **structure** (table `chests/<structure>` posée par NBT au
    /// worldgen, même carte d'attente que les coffres) est tiré paresseusement
    /// à la première ouverture (`unpackLootTable`), comme `open_chest`.
    ///
    /// À câbler par l'appelant : déjà branché dans `app/gameplay.rs`
    /// (`process_actions`, clic droit) — `block_entity::barrel::is_barrel_block`.
    pub fn open_barrel(&mut self, pos: Pos) {
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut state = match block_entity::take(pos) {
            Some(BlockEntity::Barrel(b)) => b,
            Some(other) => {
                // Position occupée par un autre type : on la remet en place.
                block_entity::store(pos, other);
                BarrelState::single()
            }
            None => BarrelState::single(),
        };
        if state.loot_table.is_none() {
            if let Some(entry) = block_entity::take_pending_chest_loot_entry(pos) {
                state.loot_table = Some(entry.table);
                state.loot_table_seed = entry.seed;
            }
        }
        let loot_table = state
            .loot_table
            .and_then(crate::minecraft_data::loot::table_name)
            .map(str::to_string);
        let player_luck = self.player_luck();
        let mut rng = self.rng;
        let explore_world = self
            .world
            .lock()
            .ok()
            .map(|w| (w.generator.seed(), w.dimension));
        let resolve_map = |decoration: &str,
                           zoom: u8,
                           _radius: i32,
                           _skip: bool|
         -> Option<i32> {
            let (seed, dimension) = explore_world?;
            let kind = crate::world::map::MapDecorationType::by_name(decoration)
                .unwrap_or(crate::world::map::MapDecorationType::Mansion);
            crate::world::map::create_exploration_map(
                kind,
                zoom,
                (pos.0, pos.1, pos.2),
                seed,
                dimension,
            )
            .map(|target| target.map_id)
        };
        let unpacked = state.unpack_loot_with_luck_at_resolved(
            Some(pos),
            player_luck,
            &mut rng,
            Some(&resolve_map),
        );
        self.rng = rng;
        if unpacked {
            if let Some(table) = loot_table {
                self.advancement_container_loot(&table);
            }
        }
        let mut c = Container::new_barrel(pos, state);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        // `BarrelBlockEntity.startOpen` : son (décalé selon `facing`),
        // propriété de bloc `open=true` et vibration `CONTAINER_OPEN`.
        let sound_pos = self.barrel_sound_pos(pos);
        if let Some(a) = &mut self.audio {
            a.play_at(crate::audio::SoundEvent::BarrelOpen, sound_pos);
        }
        self.set_barrel_open_state(pos, true);
        self.emit_container_game_event(
            crate::world::game_event::GameEvent::ContainerOpen,
            pos,
        );
        // `BarrelBlock.use` : `Stats.OPEN_BARREL`.
        crate::statistics::stats().add_interaction(crate::statistics::Interaction::OpenBarrel);
        self.release_mouse();
    }

    /// Identifiant du joueur propriétaire du coffre de l'Ender : UUID Java
    /// importé (`playerdata/<uuid>.dat`) ou UUID local d'un monde natif.
    pub(crate) fn ender_player_uuid(&self) -> [i32; 4] {
        self.java_player_source
            .as_ref()
            .and_then(|p| p.uuid)
            .unwrap_or(block_entity::ender_chest::LOCAL_PLAYER_UUID)
    }

    /// Ouvre la **boîte de shulker** du bloc `pos` (`ShulkerBoxBlock.use` →
    /// `ReopenedShulkerBoxMenu` / `ShulkerBoxMenu`) : 27 slots + inventaire
    /// joueur, titre `container.shulkerBox` ou nom personnalisé.
    ///
    /// L'état vit dans le registre (`BlockEntity::ShulkerBox`, table latérale
    /// des métadonnées par slot) et fait l'aller-retour à l'ouverture et à la
    /// fermeture ; une table de butin de structure en attente est tirée à la
    /// première ouverture (`unpackLootTable`). Sons
    /// `block.shulker_box.open`/`close` (volume 0.5, pitch 0.9..1.0) et
    /// événements `CONTAINER_OPEN/CLOSE` (`ShulkerBoxBlockEntity.startOpen`/
    /// `stopOpen`).
    pub fn open_shulker_box(&mut self, pos: Pos) {
        // `ShulkerBoxBlock.use` : spectateur → CONSUME sans ouvrir.
        if !self.game_mode.can_interact() {
            return;
        }
        // `ShulkerBoxBlock.canOpen` : une boîte fermée dont le couvercle
        // heurterait un bloc (ou une boîte déjà en mouvement) est refusée.
        let can_open = match self.world.lock() {
            Ok(world) => crate::world::block_entity::shulker_box::can_open(&world, pos),
            Err(_) => true,
        };
        if !can_open {
            return;
        }
        // `BaseContainerBlockEntity.canUnlock` (cadenas `Lock`).
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut state = match block_entity::take(pos) {
            Some(BlockEntity::ShulkerBox(s)) => s,
            Some(other) => {
                // Position occupée par un autre type : on la remet en place.
                block_entity::store(pos, other);
                ShulkerBoxState::new()
            }
            None => ShulkerBoxState::new(),
        };
        if state.loot_table.is_none() {
            if let Some(entry) = block_entity::take_pending_chest_loot_entry(pos) {
                state.loot_table = Some(entry.table);
                state.loot_table_seed = entry.seed;
            }
        }
        let loot_table = state
            .loot_table
            .and_then(crate::minecraft_data::loot::table_name)
            .map(str::to_string);
        let player_luck = self.player_luck();
        let mut rng = self.rng;
        let explore_world = self
            .world
            .lock()
            .ok()
            .map(|w| (w.generator.seed(), w.dimension));
        let resolve_map = |decoration: &str,
                           zoom: u8,
                           _radius: i32,
                           _skip: bool|
         -> Option<i32> {
            let (seed, dimension) = explore_world?;
            let kind = crate::world::map::MapDecorationType::by_name(decoration)
                .unwrap_or(crate::world::map::MapDecorationType::Mansion);
            crate::world::map::create_exploration_map(
                kind,
                zoom,
                (pos.0, pos.1, pos.2),
                seed,
                dimension,
            )
            .map(|target| target.map_id)
        };
        let unpacked = state.unpack_loot_with_luck_at_resolved(
            Some(pos),
            player_luck,
            &mut rng,
            Some(&resolve_map),
        );
        self.rng = rng;
        if unpacked {
            if let Some(table) = loot_table {
                self.advancement_container_loot(&table);
            }
        }
        // `ShulkerBoxBlockEntity.startOpen` : openCount 0 → 1 (animation
        // OPENING) + événement de bloc.
        state.start_open();
        let mut c = Container::new_shulker_box(pos, state);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        if let Some(a) = &mut self.audio {
            a.play_at(
                crate::audio::SoundEvent::ShulkerBoxOpen,
                Self::block_center(pos),
            );
        }
        self.emit_container_game_event(
            crate::world::game_event::GameEvent::ContainerOpen,
            pos,
        );
        // `ShulkerBoxBlock.use` : `Stats.OPEN_SHULKER_BOX`.
        crate::statistics::stats()
            .add_interaction(crate::statistics::Interaction::OpenShulkerBox);
        self.release_mouse();
    }

    /// Ouvre le **coffre de l'Ender** du bloc `pos` (`EnderChestBlock.use` →
    /// `ChestMenu.threeRows` sur le `PlayerEnderChestContainer` du joueur).
    ///
    /// Le bloc au-dessus doit ne pas être un conducteur de redstone
    /// (`isRedstoneConductor`), sinon `use` renvoie un succès sans ouvrir.
    /// Aucun état n'est stocké dans le bloc : l'inventaire 27 slots vit dans
    /// [`App::ender_chests`] par UUID de joueur, donc partagé entre tous les
    /// coffres de l'Ender et toutes les dimensions. Sons
    /// `block.ender_chest.open`/`close` et événements `CONTAINER_OPEN/CLOSE`
    /// (`EnderChestBlockEntity.startOpen`/`stopOpen`).
    pub fn open_ender_chest(&mut self, pos: Pos) {
        // `EnderChestBlock.use` : le joueur spectateur n'ouvre pas (filtré en
        // amont par `process_actions`, garde aussi l'entrée directe).
        if !self.game_mode.can_interact() {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        let blocked = match self.world.lock() {
            Ok(world) => block_entity::ender_chest::blocks_open_at(&world, pos),
            Err(_) => false,
        };
        if blocked {
            return;
        }
        self.recipe_book_prologue();
        let player = self.ender_player_uuid();
        let state = self.ender_chests.take(player);
        let mut c = Container::new_ender_chest(pos, player, state);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        // `EnderChestBlockEntity.startOpen` → `blockEvent(1, 1)`.
        block_entity::ender_chest::set_lid_open(pos, true);
        if let Some(a) = &mut self.audio {
            a.play_at(
                crate::audio::SoundEvent::EnderChestOpen,
                Self::block_center(pos),
            );
        }
        self.emit_container_game_event(
            crate::world::game_event::GameEvent::ContainerOpen,
            pos,
        );
        // `EnderChestBlock.use` : `Stats.OPEN_ENDERCHEST`.
        crate::statistics::stats()
            .add_interaction(crate::statistics::Interaction::OpenEnderChest);
        self.release_mouse();
    }

    /// Ouvre le **distributeur** ou **goutteur** du bloc `pos`
    /// (`DispenserBlock.use` → `Player.openMenu(DispenserBlockEntity)` →
    /// `DispenserMenu` ; `DropperBlock` hérite de `use` et son block entity
    /// porte le titre `container.dropper`).
    ///
    /// L'état vit dans `BlockEntity::Dispenser` (9 slots, `dropper`,
    /// `loot_table`) : aller-retour par le registre comme `open_hopper`, table
    /// de butin en attente tirée paresseusement à la première ouverture
    /// (`take_pending_chest_loot` + `unpack_loot`) puis effacée.
    ///
    /// Aucun son ni vibration `CONTAINER_OPEN` : Vanilla
    /// `DispenserBlockEntity`/`RandomizableContainerBlockEntity` n'a ni
    /// `startOpen` sonore ni `ContainerOpenersCounter`.
    pub fn open_dispenser(&mut self, pos: Pos) {
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        // Le type de bloc du monde tranche distributeur/goutteur ; hors monde
        // chargé on conserve le drapeau de l'état enregistré.
        let block_dropper = self.world.lock().ok().and_then(|world| {
            let id = world.get_block_world(pos.0, pos.1, pos.2);
            if crate::world::block_entity::dispenser::is_dropper_block(id) {
                Some(true)
            } else if crate::world::block_entity::dispenser::is_dispenser_block(id) {
                Some(false)
            } else {
                None
            }
        });
        let mut state = match block_entity::take(pos) {
            Some(BlockEntity::Dispenser(d)) => d,
            Some(other) => {
                // Position occupée par un autre type : on la remet en place.
                block_entity::store(pos, other);
                block_entity::DispenserState::new(block_dropper.unwrap_or(false))
            }
            None => block_entity::DispenserState::new(block_dropper.unwrap_or(false)),
        };
        if let Some(dropper) = block_dropper {
            state.dropper = dropper;
        }
        // Toujours consommer l'attente de structure : un état déjà porteur
        // d'une table (enregistré par `World::register_pending_containers`) ne
        // doit pas laisser une seconde table réutilisable à la casse.
        let pending = block_entity::take_pending_chest_loot_entry(pos);
        if state.loot_table.is_none() {
            if let Some(entry) = pending {
                state.loot_table = Some(entry.table);
                state.loot_table_seed = entry.seed;
            }
        }
        let loot_table = state
            .loot_table
            .and_then(crate::minecraft_data::loot::table_name)
            .map(str::to_string);
        let player_luck = self.player_luck();
        let mut rng = self.rng;
        let explore_world = self
            .world
            .lock()
            .ok()
            .map(|w| (w.generator.seed(), w.dimension));
        let resolve_map = |decoration: &str,
                           zoom: u8,
                           _radius: i32,
                           _skip: bool|
         -> Option<i32> {
            let (seed, dimension) = explore_world?;
            let kind = crate::world::map::MapDecorationType::by_name(decoration)
                .unwrap_or(crate::world::map::MapDecorationType::Mansion);
            crate::world::map::create_exploration_map(
                kind,
                zoom,
                (pos.0, pos.1, pos.2),
                seed,
                dimension,
            )
            .map(|target| target.map_id)
        };
        let unpacked = state.unpack_loot_with_luck_at_resolved(
            Some(pos),
            player_luck,
            &mut rng,
            Some(&resolve_map),
        );
        self.rng = rng;
        if unpacked {
            if let Some(table) = loot_table {
                self.advancement_container_loot(&table);
            }
        }
        let is_dropper = state.dropper;
        let mut c = Container::new_dispenser(pos, state);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        // `DispenserBlock.use` : `INSPECT_DROPPER` / `INSPECT_DISPENSER`.
        crate::statistics::stats().add_interaction(if is_dropper {
            crate::statistics::Interaction::InspectDropper
        } else {
            crate::statistics::Interaction::InspectDispenser
        });
        self.release_mouse();
    }

    /// Ouvre l'**écran de balise** (`BeaconBlock.use` → `BeaconMenu`) :
    /// `Container::new_beacon` porte le slot de paiement et les deux effets
    /// sélectionnés ; le niveau de pyramide est recalculé à l'ouverture
    /// (`BeaconBlockEntity.updateBase`).
    ///
    /// Le block entity est retiré du registre tant que la fenêtre est ouverte
    /// (comme les autres conteneurs) et réécrit à la confirmation/fermeture.
    pub fn open_beacon(&mut self, pos: Pos) {
        if !self.can_unlock_container_at(pos) {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        self.recipe_book_prologue();
        let mut state = match block_entity::get(pos) {
            Some(BlockEntity::Beacon(b)) => b,
            Some(_) => BeaconState::default(),
            None => BeaconState::default(),
        };
        // Pyramide : relue depuis le monde (`updateBase`).
        if let Ok(world) = self.world.lock() {
            // Bornes **locales** du moteur (0..height), pas les Y Vanilla.
            state.levels = crate::world::block_entity::beacon::update_base(
                |x, y, z| world.get_block_world(x, y, z),
                pos.0,
                pos.1,
                pos.2,
                0,
            );
        }
        let mut c = Container::new_beacon(pos, state.levels, state.primary, state.secondary);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        // `BeaconBlock.use` : `Stats.INTERACT_WITH_BEACON`.
        crate::statistics::stats().add_interaction(crate::statistics::Interaction::Beacon);
        self.release_mouse();
    }

    /// Ouvre l'**écran de saisie d'un panneau** droit, mural ou suspendu
    /// (`SignBlock.use` → `openTextEdit`) : `Container::new_sign` (kind
    /// `Hopper`, fenêtre sans livre) routé par `GameState::Furnace` ; la saisie
    /// passe par `on_container_text`/`on_container_backspace` (15 caractères
    /// par ligne), la ligne se choisit au clic (`on_sign_click`), Échap/Done
    /// ferme et sauvegarde dans le registre (`close_container`, champ
    /// `hanging` conservé). `open_sign_editor_face(pos, front)` édite la face
    /// regardée (`front_text` ou `back_text`, `SignBlockEntity.
    /// isFacingFrontText`) ; `open_sign_editor(pos)` garde la face avant.
    ///
    /// `mayBuild` Vanilla : survie/créatif uniquement (aventure/spectateur
    /// refusés, comme `Abilities.mayBuild`). Un panneau ciré (`is_waxed`) ne
    /// s'édite jamais (état remis au registre sans ouvrir d'écran).
    ///
    /// Le **rendu du texte dans le monde** est câblé dans `app/frame.rs` →
    /// `render/block_entity.rs` (données exposées par
    /// `block_entity::sign::front_lines_at(pos)` / `state_at(pos)`).
    pub fn open_sign_editor(&mut self, pos: Pos) {
        self.open_sign_editor_face(pos, true);
    }

    /// Variante de [`App::open_sign_editor`] pour la face regardée par le
    /// joueur (`SignBlockEntity.isFacingFrontText` → `openTextEdit(player,
    /// sign, isFrontText)`).
    pub fn open_sign_editor_face(&mut self, pos: Pos, front: bool) {
        if !self.game_mode.can_place() {
            return;
        }
        if self.container.is_some() {
            self.close_container();
        }
        let state = match block_entity::take(pos) {
            Some(BlockEntity::Sign(s)) => {
                if !s.is_editable() {
                    block_entity::store(pos, BlockEntity::Sign(s));
                    return;
                }
                s
            }
            Some(other) => {
                block_entity::store(pos, other);
                return;
            }
            None => {
                let mut s = SignState::default();
                if let Ok(world) = self.world.lock() {
                    let id = world.get_block_world(pos.0, pos.1, pos.2);
                    s.hanging = block_entity::sign::is_hanging_sign_block(id);
                }
                s
            }
        };
        let mut c = Container::new_sign(pos, state);
        c.sign_front = front;
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Ouvre l'**écran de lecture** d'un bureau (`LecternBlock.use` →
    /// `openScreen` → `LecternMenu`/`LecternScreen`).
    ///
    /// Le `BlockEntity::Lectern` reste dans le registre pendant toute la
    /// session (le comparateur et la casse voient la page courante) ; une
    /// fenêtre `Hopper` factice route `GameState::Furnace` vers l'écran dédié
    /// (`ui/screens/lectern.rs`), comme l'éditeur de structure. `None`/faux si
    /// aucun block entity de lectern n'existe à `pos`.
    pub fn open_lectern(&mut self, pos: Pos) -> bool {
        if !matches!(block_entity::get(pos), Some(BlockEntity::Lectern(_))) {
            return false;
        }
        if self.container.is_some() {
            self.close_container();
        }
        // `LecternScreen.createMenuControls` : bouton « Take Book » seulement
        // si `player.mayBuild()` (survie/créatif, pas aventure/spectateur).
        crate::ui::screens::lectern::open(pos, self.game_mode.can_place());
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Ouvre l'écran d'édition d'un livre modifiable
    /// (`WritableBookItem.use` → `LocalPlayer.openItemGui` →
    /// `BookEditScreen`). Le livre est lu dans le slot `slot` de l'inventaire ;
    /// `false` si ce n'est pas un `writable_book`.
    pub fn open_writable_book(&mut self, slot: usize) -> bool {
        let Some(stack) = self.inventory.slots.get(slot).copied() else {
            return false;
        };
        if block_entity::lectern::stack_name(&stack) != Some("writable_book") {
            return false;
        }
        if self.container.is_some() {
            self.close_container();
        }
        let pages = self
            .inventory
            .meta(slot)
            .map(|m| m.book_pages.clone())
            .unwrap_or_default();
        crate::ui::screens::book::open_editor(slot, pages);
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Ouvre l'écran de lecture d'un livre tenu en main
    /// (`WrittenBookItem.use`/`WritableBookItem.use` → `openItemGui` →
    /// `BookViewScreen`). Un `written_book` est résolu au passage
    /// (`WrittenBookItem.resolveBookComponents`). `false` pour tout autre item.
    pub fn open_book_in_hand(&mut self, slot: usize) -> bool {
        let Some(stack) = self.inventory.slots.get(slot).copied() else {
            return false;
        };
        let Some(name) = block_entity::lectern::stack_name(&stack) else {
            return false;
        };
        if !matches!(name, "written_book" | "writable_book") {
            return false;
        }
        if name == "written_book" {
            let current = self.inventory.meta(slot).cloned();
            if let Some(resolved) =
                block_entity::lectern::resolve_written_book_meta(current.as_ref())
            {
                self.inventory.set_meta(slot, Some(resolved));
            }
        }
        if self.container.is_some() {
            self.close_container();
        }
        let meta = self.inventory.meta(slot).cloned();
        crate::ui::screens::lectern::open_item(&stack, meta.as_ref());
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Applique l'enregistrement de `BookEditScreen` au slot d'inventaire
    /// (`ServerboundEditBookPacket` → `updateBookContents` / `signBook`).
    fn apply_book_save(&mut self, save: crate::ui::screens::book::BookSave) {
        let slot = save.slot;
        let Some(stack) = self.inventory.slots.get(slot).copied() else {
            return;
        };
        if block_entity::lectern::stack_name(&stack) != Some("writable_book") {
            return;
        }
        let mut meta = self.inventory.meta(slot).cloned().unwrap_or_default();
        if save.signed {
            let Some(written) = crate::minecraft_data::item_id_u16("written_book") else {
                return;
            };
            meta.book_pages = save.pages;
            meta.book_title = Some(save.title);
            meta.book_author = Some(self.player_name.clone());
            meta.book_generation = 0;
            meta.book_resolved = false;
            self.inventory.slots[slot] = ItemStack::new_item(written, 1);
            self.inventory.set_meta(slot, Some(meta));
        } else {
            meta.book_pages = save.pages;
            self.inventory.set_meta(slot, Some(meta));
        }
    }

    /// Exécute une action de l'éditeur de livre (`BookEditScreen`).
    pub(crate) fn handle_book_edit_action(&mut self, action: crate::ui::screens::book::BookEditAction) {
        use crate::ui::screens::book::BookEditAction;
        match action {
            BookEditAction::Consumed => {}
            BookEditAction::PageChanged => {
                if let Some(a) = &mut self.audio {
                    a.play_ui(crate::audio::SoundEvent::BookPageTurn);
                }
            }
            BookEditAction::Done => {
                if let Some(save) = crate::ui::screens::book::save_and_close(false) {
                    self.apply_book_save(save);
                }
                self.close_container();
            }
            BookEditAction::Finalize => {
                if let Some(save) = crate::ui::screens::book::save_and_close(true) {
                    self.apply_book_save(save);
                }
                self.close_container();
            }
        }
    }

    /// Change la page du bureau de lecture (`LecternMenu` boutons 1/2) : borne
    /// la page (`setPage`), met à jour le block entity, déclenche
    /// `signalPageChange` (`powered=true`, tick planifié 2 ticks) et joue
    /// `item.book.page_turn` (`levelEvent 1043`) uniquement si la page change.
    pub fn lectern_change_page(&mut self, pos: Pos, delta: i32) -> bool {
        let Some(BlockEntity::Lectern(state)) = block_entity::get(pos) else {
            return false;
        };
        let target = state.page.saturating_add(delta);
        self.lectern_set_page(pos, target)
    }

    /// Page absolue du bureau de lecture (`LecternMenu.clickMenuButton(100+k)`
    /// envoyé par `clickEvent` `change_page` → `LecternScreen.forcePage`) :
    /// `LecternBlockEntity.setPage` borne `0..pageCount-1` ; même mise à jour
    /// que [`Self::lectern_change_page`] si la page change.
    pub fn lectern_set_page(&mut self, pos: Pos, page: i32) -> bool {
        let Some(BlockEntity::Lectern(mut state)) = block_entity::get(pos) else {
            return false;
        };
        if !state.set_page(page) {
            return false;
        }
        block_entity::store(pos, BlockEntity::Lectern(state));
        let dirty = match self.world.lock() {
            Ok(mut world) => crate::world::block::lectern::signal_page_change(&mut world, pos),
            Err(_) => return true,
        };
        if let Some(mesher) = &self.mesher {
            for key in dirty {
                mesher.request_mesh(key);
            }
        }
        self.request_remesh(pos.0, pos.2);
        if let Some(a) = &mut self.audio {
            a.play_at(
                crate::audio::SoundEvent::LecternPageTurn,
                Self::block_center(pos),
            );
        }
        true
    }

    /// Retire le livre du bureau (`LecternMenu.clickMenuButton(3)` /
    /// `LecternBlockEntity.bookAccess.removeItemNoUpdate`) : `mayBuild`
    /// requis ; le livre (et ses métadonnées : pages, titre, auteur) part dans
    /// l'inventaire ou tombe devant le joueur si plein, puis le bureau est
    /// vidé (`page=0`, `has_book=false`, `powered=false`).
    pub fn lectern_take_book(&mut self, pos: Pos) -> bool {
        if !self.game_mode.can_place() {
            return false;
        }
        let Some(BlockEntity::Lectern(mut state)) = block_entity::get(pos) else {
            return false;
        };
        if state.book.is_empty() {
            return false;
        }
        let book = state.book;
        let meta = state.meta.clone();
        state.clear();
        block_entity::store(pos, BlockEntity::Lectern(state));
        let sneaking = self.player.map(|p| p.sneaking).unwrap_or(false);
        let dirty = match self.world.lock() {
            Ok(mut world) => {
                let dirty =
                    crate::world::block::lectern::reset_book_state(&mut world, pos, false);
                let next_state = world.get_state_world(pos.0, pos.1, pos.2);
                crate::world::game_event::emit(
                    &mut world,
                    crate::world::game_event::GameEvent::BlockChange,
                    [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
                    crate::world::game_event::GameEventContext::new(
                        sneaking,
                        Some(next_state),
                    ),
                );
                dirty
            }
            Err(_) => Vec::new(),
        };
        if let Some(mesher) = &self.mesher {
            for key in dirty {
                mesher.request_mesh(key);
            }
        }
        self.request_remesh(pos.0, pos.2);
        // `Player.getInventory().add(itemstack)` sinon `player.drop(itemstack, false)`.
        if !self.inventory.add_stack_with_meta(book, meta.clone()) {
            self.drop_stack_with_meta(book, meta);
        }
        true
    }

    /// Exécute un clic de l'écran de lecture (boutons de page, Done, Take Book).
    fn handle_lectern_click(&mut self, action: Option<crate::ui::screens::lectern::LecternClick>) {
        use crate::ui::screens::lectern::LecternClick;
        let item_screen = crate::ui::screens::lectern::is_item_open();
        let pos = crate::ui::screens::lectern::open_pos();
        if !item_screen && pos.is_none() {
            return;
        }
        match action {
            Some(LecternClick::PrevPage) => {
                if let Some(pos) = pos {
                    self.lectern_change_page(pos, -1);
                } else {
                    crate::ui::screens::lectern::item_turn_page(-1);
                }
            }
            Some(LecternClick::NextPage) => {
                if let Some(pos) = pos {
                    self.lectern_change_page(pos, 1);
                } else {
                    crate::ui::screens::lectern::item_turn_page(1);
                }
            }
            Some(LecternClick::TakeBook) => {
                if let Some(pos) = pos {
                    if self.lectern_take_book(pos) {
                        // `LecternBlockEntity.bookAccess.stillValid` devient faux :
                        // `ServerPlayer.tick` ferme le conteneur (fermeture
                        // immédiate ici).
                        self.close_container();
                    }
                }
            }
            Some(LecternClick::Done) => {
                self.close_container();
            }
            // `clickEvent` `change_page` : saut de page absolu (`forcePage`).
            Some(LecternClick::ChangePage(page)) => {
                if let Some(pos) = pos {
                    self.lectern_set_page(pos, page);
                } else {
                    crate::ui::screens::lectern::item_set_page(page);
                }
            }
            // `clickEvent` `run_command` : `Screen.handleComponentClicked`
            // envoie la commande (filtrée, préfixée `/`) puis
            // `BookViewScreen.closeScreen` ferme le conteneur.
            Some(LecternClick::RunCommand(command)) => {
                if let Some(cmd) = command.strip_prefix('/') {
                    if !cmd.trim().is_empty() {
                        let messages = crate::command::run_command(self, cmd);
                        self.chat_messages.extend(messages);
                    }
                }
                self.close_container();
            }
            // Clic hors bouton : consommé par l'écran, sans action.
            None => {}
        }
    }

    /// Ouvre l'**écran du bloc de structure** (`StructureBlock.use` →
    /// `usedBy` → `openStructureBlock`).
    ///
    /// L'état vit dans `ui/screens/structure.rs` (thread-local) car
    /// `container/**` est hors périmètre ; une fenêtre `Hopper` vide sert
    /// seulement à router `GameState::Furnace` (dessin/entrées). La fermeture
    /// (`App::close_container` ou Done/Cancel) réécrit le block entity et le
    /// mode de l'état de bloc.
    pub fn open_structure_editor(&mut self, pos: Pos) {
        if self.container.is_some() {
            self.close_container();
        }
        let fallback_mode = self
            .world
            .lock()
            .ok()
            .map(|world| {
                let state = world.get_state_world(pos.0, pos.1, pos.2);
                crate::world::block_entity::structure::StructureState::mode_from_state(state)
            })
            .unwrap_or_default();
        let mut state = match block_entity::take(pos) {
            Some(BlockEntity::Structure(s)) => s,
            Some(other) => {
                block_entity::store(pos, other);
                let mut s = crate::world::block_entity::StructureState::default();
                s.mode = fallback_mode;
                s
            }
            None => {
                let mut s = crate::world::block_entity::StructureState::default();
                s.mode = fallback_mode;
                s
            }
        };
        // Le mode du block entity et l'état de bloc doivent rester cohérents
        // (`StructureBlockEntity` construit depuis `StructureBlock.MODE`).
        state.mode = fallback_mode;
        crate::ui::screens::structure::open_editor(pos, state);
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Action de l'écran de structure (Done/Cancel/SAVE/LOAD/DETECT).
    fn handle_structure_action(
        &mut self,
        action: crate::ui::screens::structure::StructureAction,
    ) {
        use crate::ui::screens::structure::{self as ui, StructureAction};
        if action == StructureAction::Consumed {
            return;
        }
        let Some((pos, state)) = ui::with_editor(|e| (e.pos, e.state.clone())) else {
            return;
        };
        match action {
            StructureAction::Done => {
                if let Some(mut editor) = ui::close_editor() {
                    editor.apply_fields();
                    self.finish_structure_editor(pos, editor.state);
                }
            }
            StructureAction::Cancel => {
                if let Some(editor) = ui::close_editor() {
                    self.finish_structure_editor(editor.pos, editor.initial);
                }
            }
            StructureAction::Save => {
                let Some(world_dir) = self.world_dir.clone() else {
                    ui::set_message("Impossible de sauvegarder : monde non chargé");
                    return;
                };
                let root = crate::saves::world_path(&world_dir);
                // `fillFromWorld(..., includeEntities)` : capture aussi les
                // entités vivantes de l'app (joueurs exclus).
                let entities = self.collect_structure_entity_captures();
                let result = self.world.lock().ok().and_then(|world| {
                    state
                        .save_structure_at_with_entities(&world, &root, pos, &entities)
                        .ok()
                });
                match result {
                    Some(path) => {
                        if let Some(mut editor) = ui::close_editor() {
                            editor.apply_fields();
                            let mut done = editor.state;
                            done.mode = state.mode;
                            self.finish_structure_editor(pos, done);
                        }
                        let _ = path;
                    }
                    None => ui::set_message(format!(
                        "Unable to save structure '{}'",
                        state.name
                    )),
                }
            }
            StructureAction::Load => {
                let Some(world_dir) = self.world_dir.clone() else {
                    ui::set_message("Impossible de charger : monde non chargé");
                    return;
                };
                let root = crate::saves::world_path(&world_dir);
                let mut state = state;
                let result = self
                    .world
                    .lock()
                    .ok()
                    .map(|mut world| state.load_structure(&mut world, &root, pos, false));
                match result {
                    Some(Ok(_)) => {
                        if let Some(mut editor) = ui::close_editor() {
                            editor.apply_fields();
                            let mut done = state;
                            done.mode = editor.state.mode;
                            self.finish_structure_editor(pos, done);
                        }
                        // Entités du template (`placeEntities`) : instanciées
                        // immédiatement (comme le tick suivant).
                        self.spawn_pending_structure_entities();
                    }
                    Some(Err(error)) => ui::set_message(error),
                    None => ui::set_message("Monde indisponible"),
                }
            }
            StructureAction::Detect => {
                let detected = self
                    .world
                    .lock()
                    .ok()
                    .map(|world| {
                        let mut detected = state.clone();
                        let ok = detected.detect_size(&world, pos);
                        (ok, detected)
                    });
                if let Some((true, detected)) = detected {
                    ui::with_editor_mut(|editor| editor.set_state(detected));
                } else {
                    ui::set_message(
                        "Unable to detect structure size. Add corners with matching structure names",
                    );
                }
            }
            StructureAction::Consumed => {}
        }
    }

    /// Entrée dans l'écran de structure (`keyPressed` 257/335 → `onDone`).
    pub fn confirm_structure_editor(&mut self) {
        self.handle_structure_action(crate::ui::screens::structure::StructureAction::Done);
    }

    /// Tab / Shift+Tab dans l'écran de structure (`EditBox` suivant/précédent).
    pub fn cycle_structure_field(&mut self, backward: bool) {
        crate::ui::screens::structure::cycle_field(if backward { -1 } else { 1 });
    }

    /// Ferme l'écran de structure : réécrit l'état dans le registre et le mode
    /// dans l'état de bloc, puis ferme la fenêtre de routage.
    fn finish_structure_editor(
        &mut self,
        pos: Pos,
        state: crate::world::block_entity::StructureState,
    ) {
        if let Ok(mut world) = self.world.lock() {
            state.apply_mode_to_world(&mut world, pos);
        }
        block_entity::store(pos, BlockEntity::Structure(state));
        self.close_container();
    }

    /// Ouvre l'**écran d'édition d'un bloc de commande**
    /// (`CommandBlock.use` → `openCommandBlock` → `CommandBlockEditScreen`).
    ///
    /// L'état édité (`CommandBlockEdit`) vient du registre
    /// `World.command_blocks` (`data_for_state` créé à la demande si le bloc
    /// vient d'être importé) ; une fenêtre `Hopper` vide route
    /// `GameState::Furnace` vers le dessin/les entrées (`ui/screens/
    /// command_block.rs`). `Done` applique l'édition (`handleSetCommandBlock`).
    pub fn open_command_block_editor(&mut self, pos: Pos) -> bool {
        let world_arc = self.world.clone();
        let Ok(mut world) = world_arc.lock() else {
            return false;
        };
        self.open_command_block_editor_with_world(&mut world, pos)
    }

    /// Variante de [`Self::open_command_block_editor`] avec le monde **déjà
    /// verrouillé** (appelée par `use_block(&mut World)` : rappeler
    /// `self.world.lock()` y provoquerait un deadlock).
    pub fn open_command_block_editor_with_world(
        &mut self,
        world: &mut crate::world::world::World,
        pos: Pos,
    ) -> bool {
        if world.command_blocks.get(&pos).is_none() {
            let state = world.get_state_world(pos.0, pos.1, pos.2);
            let Some(live) = crate::world::command_block::data_for_state(state) else {
                return false;
            };
            world.command_blocks.register(pos, live);
        }
        let Some(edit) = world.command_blocks.edit_snapshot(pos) else {
            return false;
        };
        let last_output = world
            .command_blocks
            .get(&pos)
            .and_then(|data| data.last_output.clone());
        if self.container.is_some() {
            self.close_container();
        }
        crate::ui::screens::command_block::open_editor(pos, edit, last_output);
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
        true
    }

    /// Action de l'écran d'édition du bloc de commande
    /// (`CommandBlockAction::Done`/`Cancel`).
    fn handle_command_block_action(
        &mut self,
        action: crate::ui::screens::command_block::CommandBlockAction,
    ) {
        use crate::ui::screens::command_block::{self as ui, CommandBlockAction};
        match action {
            CommandBlockAction::Consumed => return,
            CommandBlockAction::Cancel => {
                ui::close_editor();
                self.close_container();
            }
            CommandBlockAction::Done => {
                let Some(editor) = ui::close_editor() else {
                    return;
                };
                let edit = editor.edit();
                if let Some(index) = editor.minecart {
                    // `MinecartCommandBlockEditScreen.populateAndSendPacket` →
                    // `ServerboundSetCommandMinecartPacket` : seule la commande
                    // et `TrackOutput` sont modifiables sur un wagonnet (pas de
                    // mode/conditional/autoexec).
                    if let Some(data) = self
                        .worlds
                        .minecarts
                        .get_mut(index)
                        .and_then(|cart| cart.command_block.as_mut())
                    {
                        data.command = edit.command;
                        data.success_count = 0;
                        data.track_output = edit.track_output;
                        if !edit.track_output {
                            data.last_output = None;
                        }
                    }
                    self.close_container();
                    return;
                }
                if let Ok(mut world) = self.world.lock() {
                    // `handleSetCommandBlock` : nouvelle variante de bloc si le
                    // mode change (`setBlock(..., 2)`), puis mise à jour du
                    // block entity (`setCommand`, `setTrackOutput` +
                    // `setLastOutput(null)` si décoché, `setAutomatic`).
                    if let Some(new_state) =
                        crate::world::command_block::edit_world_state(&world, editor.pos, &edit)
                    {
                        if new_state != world.get_state_world(editor.pos.0, editor.pos.1, editor.pos.2)
                        {
                            world.set_state_world(editor.pos.0, editor.pos.1, editor.pos.2, new_state);
                        }
                    }
                    if let Some(mode_changed) = world.command_blocks.apply_edit(editor.pos, &edit)
                    {
                        // `CommandBlockEntity.onModeSwitch` : rien à planifier
                        // ici, `tick_command_blocks` et `due_executions`
                        // exécutent les modes AUTO/repeating d'eux-mêmes.
                        let _ = mode_changed;
                    }
                }
                self.request_remesh(editor.pos.0, editor.pos.2);
                self.close_container();
            }
        }
    }

    /// Entrée dans l'écran du bloc de commande (`keyPressed` 257/335 →
    /// `onDone`).
    pub fn confirm_command_block_editor(&mut self) {
        if crate::ui::screens::command_block::editor_open() {
            self.handle_command_block_action(
                crate::ui::screens::command_block::CommandBlockAction::Done,
            );
        }
    }

    /// Ouvre l'**écran d'édition d'un bloc jigsaw** (`JigsawBlock.use` →
    /// `openJigsawBlock` → `JigsawBlockEditScreen`).
    pub fn open_jigsaw_editor(&mut self, pos: Pos) -> bool {
        let Some(BlockEntity::Jigsaw(state)) = block_entity::get(pos) else {
            return false;
        };
        let front_vertical = self
            .world
            .lock()
            .ok()
            .map(|world| Self::jigsaw_front_vertical(&world, pos))
            .unwrap_or(false);
        self.show_jigsaw_editor(pos, state, front_vertical);
        true
    }

    /// Variante de [`Self::open_jigsaw_editor`] avec le monde **déjà
    /// verrouillé** (appelée par `use_block(&mut World)` : rappeler
    /// `self.world.lock()` y provoquerait un deadlock).
    pub fn open_jigsaw_editor_with_world(
        &mut self,
        world: &crate::world::world::World,
        pos: Pos,
    ) -> bool {
        let Some(BlockEntity::Jigsaw(state)) = block_entity::get(pos) else {
            return false;
        };
        let front_vertical = Self::jigsaw_front_vertical(world, pos);
        self.show_jigsaw_editor(pos, state, front_vertical);
        true
    }

    fn jigsaw_front_vertical(world: &crate::world::world::World, pos: Pos) -> bool {
        let state = world.get_state_world(pos.0, pos.1, pos.2);
        crate::world::block_entity::jigsaw::orientation_front_vertical(
            crate::world::block::property(state, "orientation").unwrap_or("north_up"),
        )
    }

    fn show_jigsaw_editor(
        &mut self,
        pos: Pos,
        state: crate::world::block_entity::JigsawState,
        front_vertical: bool,
    ) {
        if self.container.is_some() {
            self.close_container();
        }
        crate::ui::screens::jigsaw::open_editor(pos, state, front_vertical);
        let mut c = Container::new(ContainerKind::Hopper);
        c.refresh();
        self.install_container(c);
        self.inventory.open = true;
        self.game_state = GameState::Furnace;
        self.release_mouse();
    }

    /// Action de l'écran jigsaw (`Done` = `ServerboundSetJigsawBlockPacket` ;
    /// `Generate` = `onDone` + `ServerboundJigsawGeneratePacket` ; `Cancel`).
    fn handle_jigsaw_action(&mut self, action: crate::ui::screens::jigsaw::JigsawAction) {
        use crate::ui::screens::jigsaw::{self as ui, JigsawAction};
        match action {
            JigsawAction::Consumed => {}
            JigsawAction::Cancel => {
                ui::close_editor();
                self.close_container();
            }
            JigsawAction::Done | JigsawAction::Generate(_) => {
                let generate = match action {
                    JigsawAction::Generate(g) => Some(g),
                    _ => None,
                };
                let Some(editor) = ui::close_editor() else {
                    return;
                };
                let edited = editor.edit_state();
                let pos = editor.pos;
                block_entity::store(pos, BlockEntity::Jigsaw(edited.clone()));
                if let Some(generate) = generate {
                    // `JigsawBlockEntity.generate` → `JigsawPlacement.
                    // generateJigsaw` : pièces posées dans le monde vivant
                    // (profondeur `levels`, `keepJigsaws`), entités des
                    // templates drainées par l'app.
                    self.generate_jigsaw_from_block(pos, &edited, generate);
                }
                self.close_container();
            }
        }
    }

    /// Entrée dans l'écran jigsaw (`keyPressed` : `doneButton.active` 257/335).
    pub fn confirm_jigsaw_editor(&mut self) {
        if crate::ui::screens::jigsaw::editor_open() {
            let action = crate::ui::screens::jigsaw::confirm();
            self.handle_jigsaw_action(action);
        }
    }

    /// Tab / Shift+Tab dans l'écran jigsaw.
    pub fn cycle_jigsaw_field(&mut self, backward: bool) {
        crate::ui::screens::jigsaw::cycle_field(backward);
    }

    /// `JigsawBlockEntity.generate(ServerLevel, levels, keepJigsaws)` :
    /// `pos` = bloc jigsaw, `front_pos` = `pos.relative(ORIENTATION.front())`
    /// (en coordonnées Vanilla pour le moteur, `y` local → `y` monde via
    /// `Dimension::to_vanilla_y`), puis `JigsawPlacement.generateJigsaw`
    /// (`max_distance_from_center = 128`, `max_depth = levels`,
    /// `start_jigsaw_name = target`, `start_pool = pool`). Les entités de
    /// templates mises en attente sont instanciées immédiatement.
    pub fn generate_jigsaw_from_block(
        &mut self,
        pos: Pos,
        state: &crate::world::block_entity::JigsawState,
        generate: crate::ui::screens::jigsaw::JigsawGenerate,
    ) -> bool {
        let (seed, dimension, front_vanilla) = {
            let Ok(world) = self.world.lock() else {
                return false;
            };
            let block_state = world.get_state_world(pos.0, pos.1, pos.2);
            let front = crate::world::block::property(block_state, "orientation")
                .and_then(
                    crate::world::gen::structure::piece::FrontAndTop::parse,
                )
                .map(|orientation| orientation.front)
                .unwrap_or(crate::world::gen::block_predicate::Dir::North);
            let step = front.step();
            let vanilla = (
                pos.0,
                world.dimension.to_vanilla_y(pos.1),
                pos.2,
            );
            let front_vanilla = (
                vanilla.0 + step.0,
                vanilla.1 + step.1,
                vanilla.2 + step.2,
            );
            (world.generator.seed(), world.dimension, front_vanilla)
        };
        let Some(gen_rc) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
            return false;
        };
        // Aléa de génération manuelle : dérivé de la graine du monde et de la
        // position du bloc (Vanilla utilise le RNG du niveau).
        let rng_seed =
            (crate::world::gen::rng::mth_get_seed(pos.0, pos.1, pos.2) as i64) ^ seed;
        let mut rng = crate::world::gen::rng::Rng::legacy_seed(rng_seed);
        let placed = {
            let Ok(mut world) = self.world.lock() else {
                return false;
            };
            crate::world::gen::structure::runtime::generate_jigsaw_in_world(
                &mut world,
                &gen_rc,
                front_vanilla,
                &state.pool,
                &state.target,
                generate.levels,
                generate.keep_jigsaws,
                &mut rng,
            )
        };
        if placed {
            self.spawn_pending_structure_entities();
        }
        placed
    }

    /// Actions redstone des blocs de structure (`StructureBlock.trigger`) en
    /// attente : SAVE/LOAD/CORNER sont exécutés ici avec le répertoire du
    /// monde. Appelé à 20 Hz par le tick de jeu (le noyau redstone est pur et
    /// ne connaît pas le disque).
    pub fn tick_structure_redstone(&mut self) {
        let Some(world_dir) = self.world_dir.clone() else {
            crate::world::block_entity::structure::clear_pending_redstone_triggers();
            return;
        };
        let root = crate::saves::world_path(&world_dir);
        // SAVE redstone (`saveStructure(false)`) capture aussi les entités.
        let entities = self.collect_structure_entity_captures();
        if let Ok(mut world) = self.world.lock() {
            crate::world::block_entity::structure::process_pending_redstone_triggers_with_entities(
                &mut world,
                &root,
                &entities,
            );
        }
        // LOAD redstone peut avoir posé des entités de templates.
        self.spawn_pending_structure_entities();
    }

    /// Clic dans l'écran de saisie du panneau : sélectionne la ligne cliquée
    /// (`AbstractSignEditScreen` ↑/↓ équivalent souris) ou ferme via le bouton
    /// « Done » (`gui.done`, `onDone`).
    fn on_sign_click(&mut self, mx: f32, my: f32) {
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let layout = menu::sign_editor_layout(sw as f32, sh as f32, scale);
        if crate::ui::hit(layout.done, mx, my) {
            self.close_container();
            return;
        }
        for (i, rect) in layout.lines.iter().enumerate() {
            if crate::ui::hit(*rect, mx, my) {
                if let Some(c) = &mut self.container {
                    c.sign_set_line(i);
                }
                return;
            }
        }
    }

    /// Ouvre l'**inventaire créatif** (picker) — touche `E` en mode créatif.
    ///
    /// Le lot « modes de jeu » expose `App::open_creative_inventory()`, qui
    /// délègue ici (cf. `app/gameplay.rs`) ; le câblage clavier
    /// (`app/keyboard.rs`) passe par cet API d'entrée.
    ///
    /// Le picker est un `Container` `PlayerInventory` + `CreativeState`
    /// (`Container::new_creative`) : l'onglet **Survival Inventory** affiche
    /// l'inventaire joueur normal (slots + hotbar), et l'état d'écran reste
    /// `GameState::Inventory` (routage clic/clavier/rendu existant).
    pub fn open_creative_picker(&mut self) {
        if self.container.is_some() {
            self.close_container();
        }
        // En créatif, toutes les recettes sont connues (`hasInfiniteItems`).
        self.recipe_book_prologue();
        let mut c = Container::new_creative();
        c.refresh();
        self.install_container(c);
        if std::env::var("MC_STATS").is_ok() {
            // Diagnostic de test : prouve que le picker s'ouvre, que sa grille
            // se construit (registre d'items chargé) et que les icônes des
            // cases visibles sont **résolues dans l'atlas** réel du renderer.
            let (tab, count) = match self.container.as_mut().and_then(|c| c.creative.as_mut()) {
                Some(state) => (state.tab.index(), state.items().len()),
                None => (0, 0),
            };
            let mut visible = 0usize;
            let mut resolved = 0usize;
            if let Some(gui) = self.renderer.as_ref().map(|r| &r.gui) {
                if let Some(state) = self.container.as_mut().and_then(|c| c.creative.as_mut()) {
                    for i in 0..crate::container::creative::GRID_COLS
                        * crate::container::creative::GRID_ROWS
                    {
                        let Some(id) = state.slot_item(i) else {
                            continue;
                        };
                        visible += 1;
                        let stack = crate::container::creative::creative_stack(id, 1);
                        if crate::ui::container::resolved_stack_icon(gui, stack)
                            .0
                            .is_some()
                        {
                            resolved += 1;
                        }
                    }
                }
            }
            eprintln!(
                "[CREATIVE] picker ouvert : onglet {tab} ({count} items), icônes résolues {resolved}/{visible}"
            );
        }
        self.inventory.open = true;
        self.game_state = GameState::Inventory;
        self.release_mouse();
    }

    /// L'inventaire **créatif** est-il ouvert ?
    pub fn creative_open(&self) -> bool {
        self.container
            .as_ref()
            .is_some_and(|c| c.creative.is_some())
    }

    /// Molette sur l'inventaire créatif : ±1 ligne par cran (le sens suit la
    /// molette, comme `CreativeModeInventoryScreen.mouseScrolled`).
    /// `false` si aucun picker n'est ouvert.
    pub fn on_creative_scroll(&mut self, delta: f32) -> bool {
        let Some(state) = self.container.as_mut().and_then(|c| c.creative.as_mut()) else {
            return false;
        };
        if delta == 0.0 {
            return false;
        }
        state.scroll_by(-(delta.signum() as i32));
        true
    }

    /// Saisie clavier dans la recherche du picker (`EditBox.charTyped`) ;
    /// `true` si consommée (champ focalisé).
    pub fn on_creative_text(&mut self, text: &str) -> bool {
        match self.container.as_mut().and_then(|c| c.creative.as_mut()) {
            Some(state) => state.search_push(text),
            None => false,
        }
    }

    /// Retour arrière dans la recherche du picker (`EditBox` ← Backspace).
    pub fn on_creative_backspace(&mut self) -> bool {
        match self.container.as_mut().and_then(|c| c.creative.as_mut()) {
            Some(state) => state.search_backspace(),
            None => false,
        }
    }

    /// Échap pendant le picker : défocalise d'abord la recherche (comme
    /// l'`EditBox` Vanilla) ; `true` si consommé (ne pas fermer la fenêtre).
    pub fn on_creative_escape(&mut self) -> bool {
        match self.container.as_mut().and_then(|c| c.creative.as_mut()) {
            Some(state) if state.search_focused => {
                state.search_focused = false;
                true
            }
            _ => false,
        }
    }

    /// Clic dans l'inventaire créatif : onglets, recherche, barre de défilement,
    /// grille (pile sur le curseur / shift → inventaire), slots du joueur,
    /// poubelle, clic hors fenêtre (jette le curseur).
    fn on_creative_click_full(&mut self, mx: f32, my: f32, right: bool, shift: bool) {
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let (swf, shf) = (sw as f32, sh as f32);
        let inside =
            |r: [f32; 4]| mx >= r[0] && mx <= r[0] + r[2] && my >= r[1] && my <= r[1] + r[3];

        // Phase 1 (emprunts immuables) : géométrie + zone touchée.
        let (layout, hit) = {
            let Some(c) = self.container.as_ref() else {
                return;
            };
            let Some(state) = c.creative.as_ref() else {
                return;
            };
            let layout = menu::creative::creative_layout(
                state.tab,
                !state.search.is_empty(),
                swf / scale,
                shf / scale,
                scale,
            );
            let hit = menu::creative::hit_tab(&layout, (mx, my))
                .map(CreativeHit::Tab)
                .or_else(|| {
                    menu::creative::hit_search(&layout, (mx, my)).then_some(CreativeHit::Search)
                })
                // Slots avant la barre : la poubelle chevauche le bas de la
                // piste (comme Vanilla, où c'est un vrai `Slot` du menu).
                .or_else(|| menu::creative::hit_slot(&layout, (mx, my)).map(CreativeHit::Slot))
                .or_else(|| {
                    menu::creative::scrollbar_fraction(&layout, (mx, my))
                        .map(CreativeHit::Scrollbar)
                });
            (layout, hit)
        };

        match hit {
            Some(CreativeHit::Tab(tab)) => {
                // `selectTab` : l'onglet Saved Hotbars reconstruit sa grille
                // depuis `HotbarManager` (9 groupes × 9 piles + papiers
                // verrouillés sur la diagonale des groupes vides).
                let hotbar_snapshot = (tab == crate::container::CreativeTab::Hotbar)
                    .then(|| self.creative_hotbars.snapshot());
                if let Some(c) = self.container.as_mut() {
                    if let Some(state) = c.creative.as_mut() {
                        state.set_tab(tab);
                        if let Some(snapshot) = hotbar_snapshot {
                            state.set_saved_hotbars(snapshot);
                        }
                    }
                }
            }
            Some(CreativeHit::Search) => {
                if let Some(c) = self.container.as_mut() {
                    if let Some(state) = c.creative.as_mut() {
                        state.search_focused = true;
                    }
                }
            }
            Some(CreativeHit::Scrollbar(fraction)) => {
                if let Some(c) = self.container.as_mut() {
                    if let Some(state) = c.creative.as_mut() {
                        state.scroll_to_fraction(fraction);
                        // Glissement : la barre suit la souris (frame.rs).
                        state.dragging_scrollbar = true;
                    }
                }
            }
            Some(CreativeHit::Slot(menu::creative::CreativeSlotRef::Destroy)) => {
                if let Some(c) = self.container.as_mut() {
                    c.cursor = ItemStack::EMPTY;
                    c.cursor_meta = None;
                }
            }
            Some(CreativeHit::Slot(menu::creative::CreativeSlotRef::Player(index))) => {
                let deferred = {
                    let Some(c) = self.container.as_mut() else {
                        return;
                    };
                    let _ = c.take_skip_release();
                    let double = c.note_click(SlotRef::Player(index), right);
                    c.quick_craft_cancel();
                    if shift {
                        c.quick_move(SlotRef::Player(index), &mut self.inventory);
                        false
                    } else if double && !right && !c.cursor.is_empty() {
                        c.pickup_all(SlotRef::Player(index), right, &mut self.inventory);
                        c.mark_skip_release();
                        false
                    } else if c.cursor.is_empty() {
                        // Main vide : clic immédiat. Les slots joueur du
                        // picker sont les vrais slots du menu.
                        c.click(SlotRef::Player(index), right, &mut self.inventory);
                        c.mark_skip_release();
                        false
                    } else {
                        // Curseur non vide : clic différé au relâchement pour
                        // laisser la place au glisser `QUICK_CRAFT`.
                        c.begin_quick_craft(SlotRef::Player(index), right, &mut self.inventory);
                        true
                    }
                };
                if deferred {
                    return;
                }
            }
            Some(CreativeHit::Slot(menu::creative::CreativeSlotRef::Grid(i))) => {
                // `CreativeModeInventoryScreen.slotClicked` : clic gauche/droit =
                // 1 exemplaire (ou ±1 avec le même item porté), shift = pile
                // maximale **sur le curseur** ; un curseur d'un autre item est
                // vidé (gauche) ou décrémenté (droit).
                let (single, full, item_meta, locked) = {
                    let Some(state) = self.container.as_mut().and_then(|c| c.creative.as_mut())
                    else {
                        return;
                    };
                    let single = state.slot_single_stack(i);
                    let full = state.slot_stack(i);
                    let item_meta = state.slot_meta(i);
                    let locked = state.slot_locked(i);
                    (single, full, item_meta, locked)
                };
                if locked {
                    // `CustomCreativeSlot.mayPickup` : papier verrouillé.
                    return;
                }
                let Some(single) = single else {
                    // Case vide : clic gauche vide le curseur, clic droit en
                    // retire un exemplaire (`slotClicked` branche `CONTAINER`).
                    if let Some(c) = self.container.as_mut() {
                        if !c.cursor.is_empty() {
                            if right {
                                c.cursor.count = c.cursor.count.saturating_sub(1);
                                if c.cursor.count == 0 {
                                    c.cursor = ItemStack::EMPTY;
                                    c.cursor_meta = None;
                                }
                            } else {
                                c.cursor = ItemStack::EMPTY;
                                c.cursor_meta = None;
                            }
                        }
                    }
                    return;
                };
                let Some(c) = self.container.as_mut() else {
                    return;
                };
                if shift {
                    c.cursor = full.unwrap_or(single);
                    c.cursor_meta = item_meta;
                    return;
                }
                if c.cursor.is_empty() {
                    c.cursor = single;
                    c.cursor_meta = item_meta;
                } else if c.cursor.id == single.id && c.cursor_meta == item_meta {
                    if right {
                        c.cursor.count = c.cursor.count.saturating_sub(1);
                        if c.cursor.count == 0 {
                            c.cursor = ItemStack::EMPTY;
                            c.cursor_meta = None;
                        }
                    } else {
                        let max = c.cursor.max_stack();
                        if c.cursor.count < max {
                            c.cursor.count += 1;
                        }
                    }
                } else if right {
                    c.cursor.count = c.cursor.count.saturating_sub(1);
                    if c.cursor.count == 0 {
                        c.cursor = ItemStack::EMPTY;
                        c.cursor_meta = None;
                    }
                } else {
                    c.cursor = ItemStack::EMPTY;
                    c.cursor_meta = None;
                }
            }
            None => {
                // Fond du panneau : la recherche perd le focus ; hors fenêtre :
                // le curseur est jeté (`slotId -999`), métadonnées comprises.
                if self
                    .container
                    .as_ref()
                    .is_some_and(|c| !inside(layout.panel) && !c.cursor.is_empty())
                {
                    self.drop_cursor_with_meta(right);
                } else if self
                    .container
                    .as_ref()
                    .is_some_and(|c| inside(layout.panel))
                {
                    if let Some(state) = self.container.as_mut().and_then(|c| c.creative.as_mut()) {
                        state.search_focused = false;
                    }
                }
            }
        }
    }

    // ─────────────────────── Barres créatives sauvegardées ───────────────────

    /// Touche `key.hotbar.<i>` en jeu (`Minecraft.handleKeybinds` l.1834-1848) :
    ///   · créatif, hors écran (`screen == null`), avec la touche
    ///     `key.loadToolbarActivator` ou `key.saveToolbarActivator` maintenue →
    ///     `CreativeModeInventoryScreen.handleHotbarLoadOrSave` ;
    ///   · sinon (ou spectateur) → sélection du slot `i`
    ///     (`player.getInventory().selected = i`).
    ///
    /// En spectateur, `Minecraft.handleKeybinds` route vers le menu
    /// spectateur (`SpectatorGui.onHotbarSelected`) avant la sélection ; ce
    /// cas est laissé à l'appelant historique de `Action::HotbarSlot`.
    pub fn on_hotbar_slot_action(&mut self, i: usize) {
        let creative_in_game = self.game_mode == crate::gamerules::GameMode::Creative
            && self.game_state == GameState::Playing
            && self.container.is_none()
            && !self.dead
            && self.worlds.loading.is_none();
        if creative_in_game {
            let save = crate::input::bind_held("key.saveToolbarActivator", &self.input_state);
            let load = crate::input::bind_held("key.loadToolbarActivator", &self.input_state);
            if save || load {
                self.handle_hotbar_load_or_save(i, load, save);
                return;
            }
        }
        self.inventory.select_slot(i);
    }

    /// `CreativeModeInventoryScreen.handleHotbarLoadOrSave` (l.738-762) :
    ///   · `load` : recopie le groupe `i` dans les 9 slots de la barre
    ///     d'action (métadonnées comprises) ;
    ///   · `save` : recopie les 9 slots de la barre dans le groupe `i`, écrit
    ///     `hotbar.nbt` et affiche `inventory.hotbarSaved` en action bar.
    pub fn handle_hotbar_load_or_save(&mut self, i: usize, load: bool, save: bool) {
        if i >= crate::container::creative_hotbars::HOTBAR_GROUPS {
            return;
        }
        if load {
            self.creative_hotbars.ensure_loaded();
            self.creative_hotbars.apply_to_inventory(i, &mut self.inventory);
        } else if save {
            self.creative_hotbars.ensure_loaded();
            self.creative_hotbars.store_inventory(i, &self.inventory);
            self.creative_hotbars.save();
            let message = crate::container::creative_hotbars::hotbar_saved_message(i);
            self.title_display
                .set_actionbar(vec![crate::command::TextSegment::plain(message)]);
        }
    }

    /// Moitié d'un **double coffre** adjacente sur l'axe X (la paire se
    /// combine comme `ChestBlock.getContainer`) ; `None` pour un coffre simple.
    /// La moitié ouest est essayée d'abord.
    fn chest_partner(&self, pos: Pos) -> Option<Pos> {
        let world = self.world.lock().ok()?;
        block_entity::chest::find_partner(pos, |x, y, z| world.get_block_world(x, y, z))
    }

    /// Confirme les effets de la balise (`BeaconMenu.updateEffects`) :
    /// consomme un lingot, écrit `Levels`/`Primary`/`Secondary` dans le block
    /// entity puis ferme (`BeaconScreen.BeaconConfirmButton.onPress`).
    fn beacon_confirm(&mut self) {
        let confirmed = {
            let Some(beacon) = self.container.as_mut().and_then(|c| c.beacon.as_mut()) else {
                return;
            };
            beacon.confirm().map(|effects| {
                (beacon.pos, beacon.levels, effects)
            })
        };
        let Some((pos, levels, (primary, secondary))) = confirmed else {
            return;
        };
        let mut state = match block_entity::get(pos) {
            Some(BlockEntity::Beacon(b)) => b,
            Some(_) | None => BeaconState::default(),
        };
        // `BeaconBlockEntity` (`ContainerData.set` de `primaryPower`) :
        // `BEACON_POWER_SELECT` quand un faisceau est déjà publié
        // (`!beamSections.isEmpty()`).
        let power_select = !state.beam_sections.is_empty();
        state.levels = levels;
        state.primary = primary;
        state.secondary = secondary;
        block_entity::store(pos, BlockEntity::Beacon(state));
        if power_select {
            if let Some(audio) = &mut self.audio {
                audio.play_named(
                    crate::world::block_entity::beacon::BeaconSound::PowerSelect.sound_name(),
                    crate::audio::SoundCategory::Blocks,
                    [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                    1.0,
                    1.0,
                );
            }
        }
        self.close_container();
    }

    /// Réécrit l'état d'une fenêtre de monture dans l'entité (`HorseInventoryMenu`,
    /// `ChestBoat`, `MinecartChest`/`Hopper`). Appelé à la fermeture et au tick.
    fn sync_mount_container(&mut self, c: &Container) {
        if let (Some(index), Some(state)) = (c.horse_entity, &c.horse) {
            if let Some(mob) = self.mobs.get_mut(index) {
                state.sync_to_mob(mob);
            }
        }
        if let Some(index) = c.boat_entity {
            if let Some(boat) = self.worlds.boats.get_mut(index) {
                if boat.chest {
                    boat.inventory = c.chest.slots.to_vec();
                }
            }
        }
        if let Some(index) = c.minecart_entity {
            if let Some(cart) = self.worlds.minecarts.get_mut(index) {
                match c.kind {
                    ContainerKind::Chest => {
                        cart.inventory = c.chest.slots[..27].to_vec();
                    }
                    ContainerKind::Hopper => {
                        cart.inventory = c.hopper.slots.to_vec();
                    }
                    _ => {}
                }
            }
        }
    }

    /// Ferme la fenêtre de conteneur (rend le curseur et la grille au joueur).
    /// Pour les block entities (fourneau, coffre, hopper, tonneau, panneau),
    /// les slots/texte restent dans le bloc (seul le curseur est rendu au
    /// joueur).
    pub fn close_container(&mut self) {
        if let Some(mut c) = self.container.take() {
            // `stopOpen` → `blockEvent(1, 0)` : le couvercle se referme au
            // tick client suivant (le son est joué ci-dessous).
            if c.kind == ContainerKind::Chest
                && c.chest_pos.is_some()
                && c.barrel.is_none()
                && c.ender.is_none()
            {
                c.chest.stop_open();
            }
            if c.ender.is_some() {
                if let Some(pos) = c.ender_pos {
                    block_entity::ender_chest::set_lid_open(pos, false);
                }
            }
            // Écran de lecture : l'état du bureau reste dans le registre, il
            // suffit de refermer l'écran dédié.
            if crate::ui::screens::lectern::is_open() {
                crate::ui::screens::lectern::close();
            }
            // Éditeur de livre : `Échap`/fermeture sans validation jette les
            // modifications locales (`BookEditScreen` ne sauvegarde que via
            // Done / Sign and Close).
            if crate::ui::screens::book::editor_open() {
                crate::ui::screens::book::close_editor();
            }
            // `ChestBlockEntity.stopOpen` / `BarrelBlockEntity.stopOpen` :
            // son de fermeture + vibration `CONTAINER_CLOSE`. Les montures
            // (bateau-coffre, wagonnet) n'ont pas de `chest_pos` de bloc.
            if c.barrel.is_some() {
                if let Some(pos) = c.barrel_pos {
                    let sound_pos = self.barrel_sound_pos(pos);
                    if let Some(a) = &mut self.audio {
                        a.play_at(crate::audio::SoundEvent::BarrelClose, sound_pos);
                    }
                    self.set_barrel_open_state(pos, false);
                    self.emit_container_game_event(
                        crate::world::game_event::GameEvent::ContainerClose,
                        pos,
                    );
                }
            } else if c.shulker.is_some() {
                if let Some(pos) = c.shulker_pos {
                    if let Some(a) = &mut self.audio {
                        a.play_at(
                            crate::audio::SoundEvent::ShulkerBoxClose,
                            Self::block_center(pos),
                        );
                    }
                    self.emit_container_game_event(
                        crate::world::game_event::GameEvent::ContainerClose,
                        pos,
                    );
                }
            } else if c.ender.is_some() {
                if let Some(pos) = c.ender_pos {
                    if let Some(a) = &mut self.audio {
                        a.play_at(
                            crate::audio::SoundEvent::EnderChestClose,
                            Self::block_center(pos),
                        );
                    }
                    self.emit_container_game_event(
                        crate::world::game_event::GameEvent::ContainerClose,
                        pos,
                    );
                }
            } else if c.kind == ContainerKind::Chest
                && c.boat_entity.is_none()
                && c.minecart_entity.is_none()
            {
                if let Some(pos) = c.chest_pos {
                    if let Some(a) = &mut self.audio {
                        a.play_at(
                            crate::audio::SoundEvent::ChestClose,
                            Self::block_center(pos),
                        );
                    }
                    self.emit_container_game_event(
                        crate::world::game_event::GameEvent::ContainerClose,
                        pos,
                    );
                }
            }
            // Écran du bloc de structure : Done/Escape réécrit l'état édité
            // dans le registre et le mode dans l'état de bloc.
            if crate::ui::screens::structure::editor_open() {
                if let Some(mut editor) = crate::ui::screens::structure::close_editor() {
                    editor.apply_fields();
                    if let Ok(mut world) = self.world.lock() {
                        editor.state.apply_mode_to_world(&mut world, editor.pos);
                    }
                    block_entity::store(
                        editor.pos,
                        BlockEntity::Structure(editor.state),
                    );
                }
            }
            // Écrans de bloc de commande / jigsaw : Échap ou fermeture sans
            // Done → Cancel (les modifications ne sont pas appliquées).
            if crate::ui::screens::command_block::editor_open() {
                crate::ui::screens::command_block::close_editor();
            }
            if crate::ui::screens::jigsaw::editor_open() {
                crate::ui::screens::jigsaw::close_editor();
            }
            // Montures : réécrit selle/armure/coffre du cheval et l'inventaire
            // du bateau-coffre / wagonnet **avant** de détruire la fenêtre
            // (un clic peut précéder le tick de synchronisation).
            self.sync_mount_container(&c);
            // Métadonnées NBT des items rangés : repliées dans la table latérale
            // du block entity avant de rendre l'état au registre.
            c.sync_block_entity_meta();
            if let Some(m) = c.merchant.as_mut() {
                // `Villager.stopTrading` → `resetSpecialPrices` avant de rendre
                // l'état au mob (la remise de réputation ne se cumule pas).
                m.villager.reset_special_prices();
                crate::container::merchant::store_closed_villager(m.villager.clone());
            }
            // Piles que l'inventaire plein n'a pas pu reprendre : elles sont
            // jetées au sol (`placeItemBackInInventory` Vanilla).
            let mut overflow: Vec<(ItemStack, Option<crate::minecraft_data::ItemMeta>)> =
                Vec::new();
            // Tonneau et panneau : états hors des variantes `ContainerKind`
            // (cf. `container::Container`), sauvegardés en premier. Le champ
            // `hanging` du `SignState` distingue panneau droit/Suspendu.
            if let (Some(sign), Some(pos)) = (c.sign.take(), c.sign_pos) {
                block_entity::store(pos, BlockEntity::Sign(sign));
            } else if let (Some(barrel), Some(pos)) = (c.barrel.take(), c.barrel_pos) {
                block_entity::store(pos, BlockEntity::Barrel(barrel));
            } else if let (Some(mut shulker), Some(pos)) = (c.shulker.take(), c.shulker_pos) {
                // `ShulkerBoxBlockEntity.stopOpen` : openCount décrémenté
                // (CLOSING) puis état replié dans le registre.
                shulker.stop_open();
                block_entity::store(pos, BlockEntity::ShulkerBox(shulker));
            } else {
                if let (Some(player), Some(state)) = (c.ender_player, c.ender.take()) {
                    // `EnderChestMenu.removed` → `stopOpen` :
                    // `PlayerEnderChestContainer.stopOpen` rend l'inventaire
                    // au joueur (table par UUID, indépendante du bloc).
                    self.ender_chests.store(player, state);
                }
                match c.kind {
                    ContainerKind::Furnace
                    | ContainerKind::Smoker
                    | ContainerKind::BlastFurnace => {
                        if let Some(pos) = c.furnace_pos {
                            furnace::store_state(pos, c.furnace);
                        }
                    }
                    ContainerKind::Chest => {
                        if let Some(pos) = c.chest_pos {
                            let partner = self.chest_partner(pos);
                            block_entity::store_chest(pos, partner, c.chest);
                        }
                    }
                    ContainerKind::Hopper => {
                        if let Some(pos) = c.hopper_pos {
                            block_entity::store(pos, BlockEntity::Hopper(c.hopper));
                        }
                    }
                    ContainerKind::Dispenser => {
                        if let (Some(state), Some(pos)) = (c.dispenser, c.dispenser_pos) {
                            block_entity::store(pos, BlockEntity::Dispenser(state));
                        }
                    }
                    ContainerKind::Brewing => {
                        // L'alambic persiste désormais : fermer puis rouvrir ne
                        // rend plus les fioles/l'ingrédient au joueur (Vanilla).
                        if let Some(pos) = c.brewing_pos {
                            crate::container::brewing::store_state(pos, c.brewing.clone());
                        }
                    }
                    ContainerKind::Enchanting
                    | ContainerKind::Stonecutter
                    | ContainerKind::Smithing
                    | ContainerKind::Anvil
                    | ContainerKind::Grindstone
                    | ContainerKind::Loom
                    | ContainerKind::CartographyTable
                    | ContainerKind::Villager => {
                        overflow.extend(c.return_station_items_remainder(&mut self.inventory))
                    }
                    ContainerKind::Beacon => {
                        // `BeaconMenu.removed` : le paiement restant est retiré
                        // du slot puis lâché au sol (`player.drop`).
                        if let Some(b) = &mut c.beacon {
                            let payment = b.take_payment();
                            if !payment.is_empty() {
                                overflow.push((payment, None));
                            }
                        }
                    }
                    _ => overflow.extend(c.return_grid_remainder(&mut self.inventory)),
                }
            }
            if let Some((stack, meta)) = c.return_cursor_remainder(&mut self.inventory) {
                overflow.push((stack, meta));
            }
            for (stack, meta) in overflow {
                self.drop_stack_with_meta(stack, meta);
            }
            // Expérience de fonte gagnée mais pas encore versée (fermeture
            // juste après le retrait du résultat).
            let pending_xp = c.take_pending_xp_with_rolls();
            if pending_xp.0 > 0 || !pending_xp.1.is_empty() {
                self.award_container_xp(pending_xp.1, pending_xp.0);
            }
        }
        // Réinstalle l'état mis à jour (offres/XP/stock) dans le Mob villageois.
        if let Some(index) = self.worlds.open_villager.take() {
            if let Some(state) = crate::container::merchant::take_closed_villager() {
                if let Some(mob) = self.mobs.get_mut(index) {
                    mob.villager = Some(state);
                }
            }
        }
        self.inventory.open = false;
        self.game_state = GameState::Playing;
        self.grab_mouse();
    }

    /// Un tick de block entities (20 Hz) — `serverTick` des `BlockEntity`
    /// Vanilla.
    ///
    /// À appeler **chaque tick de jeu** par l'appelant (hors périmètre), dans
    /// `app/frame.rs` à côté de `update_items`/`update_mobs` :
    /// ```ignore
    /// while self.tick_accumulator >= physics::TICK_SECONDS {
    ///     self.update_physics(&actions);
    ///     self.update_items();
    ///     self.update_mobs();
    ///     self.tick_block_entities();
    ///     ...
    /// }
    /// ```
    /// Le block entity **ouvert** est tické comme les autres : son état fait un
    /// aller-retour par le registre (`tick_block_entity_step`), un hopper voisin
    /// peut donc pousser/aspirer dedans. Les positions dont le chunk est chargé
    /// mais dont le bloc n'est plus du bon type sont oubliées (block entity
    /// détruite).
    pub fn tick_block_entities(&mut self) {
        self.tick_block_entity_step();
        self.prune_block_entity_registry();
    }

    /// Alias historique de [`App::tick_block_entities`] (le fourneau est
    /// intégré au registre générique).
    pub fn tick_furnaces(&mut self) {
        self.tick_block_entities();
    }

    /// Variante **par frame** : accumule `dt` (secondes réelles) et ticke à
    /// 20 Hz — à appeler chaque frame pour les états « en jeu »
    /// (`Playing | Inventory | Crafting | Furnace`). Elle fait cuire le
    /// fourneau et transférer les hoppers même quand la boucle de ticks du
    /// monde est gelée par l'écran de conteneur (ce moteur met le monde en
    /// pause dans les menus). Ne pas combiner avec
    /// [`App::tick_block_entities`] sur la même frame (double cadence).
    pub fn tick_block_entities_frame(&mut self, dt: f32) {
        let steps = block_entity::advance_clock(dt);
        if steps == 0 {
            return;
        }
        for _ in 0..steps {
            self.tick_block_entity_step();
        }
        self.prune_block_entity_registry();
    }

    /// Alias historique de [`App::tick_block_entities_frame`].
    pub fn tick_furnaces_frame(&mut self, dt: f32) {
        self.tick_block_entities_frame(dt);
    }

    /// Animations clientes des block entities (`lidAnimateTick` /
    /// `SkullBlockEntity.animation`) : le monde n'est verrouillé que si des
    /// entrées suivies existent.
    fn tick_block_entity_client_animations(&mut self) {
        use crate::world::block_entity::{ender_chest, skull, spawner};
        if ender_chest::has_lids() {
            if let Ok(world) = self.world.lock() {
                ender_chest::tick_lids(&world);
            }
        }
        if !block_entity::positions_of(block_entity::BlockEntityKind::Skull).is_empty() {
            if let Ok(world) = self.world.lock() {
                skull::tick_animations(&world);
            }
        }
        // `BaseSpawner.clientTick` (20 Hz) : rotation du mob affiché +
        // particules `SMOKE` puis `FLAME` à une position aléatoire dans le
        // bloc quand le joueur est à portée et que l'entité affichée existe.
        let player = self.player.map(|p| {
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ]
        });
        let active = spawner::client_tick_all(player);
        if !active.is_empty() {
            if let Some(renderer) = &mut self.renderer {
                let particles = renderer.particles_mut();
                for pos in active {
                    for kind in [
                        crate::render::particles::ParticleKind::Smoke,
                        crate::render::particles::ParticleKind::Flame,
                    ] {
                        let mut next_double = || {
                            particles.ambient_rng = particles
                                .ambient_rng
                                .wrapping_mul(1664525)
                                .wrapping_add(1013904223);
                            (particles.ambient_rng >> 8) as f64 / 16_777_216.0
                        };
                        let position = cgmath::Vector3::new(
                            pos.0 as f32 + next_double() as f32,
                            pos.1 as f32 + next_double() as f32,
                            pos.2 as f32 + next_double() as f32,
                        );
                        particles.spawn_with_velocity(
                            kind,
                            position,
                            cgmath::Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                }
            }
        }
    }

    /// `BeaconBlockEntity.tick` côté monde : balayage incrémental du faisceau
    /// (10 blocs/tick), pyramide (`updateBase`) et effets/son d'ambiance
    /// toutes les 80 ticks (`gameTime % 80 == 0`), sons activate/deactivate et
    /// advancement `construct_beacon`.
    ///
    /// Le registre est tické sans accès au monde : cette passe est appelée par
    /// [`App::tick_block_entity_step`] sous verrou.
    fn tick_beacons(&mut self) {
        use crate::world::block_entity::beacon;
        let positions = block_entity::positions_of(block_entity::BlockEntityKind::Beacon);
        if positions.is_empty() {
            return;
        }
        let Ok(world) = self.world.lock() else {
            return;
        };
        // Bornes **locales** du moteur (0..height) ; les Y Vanilla -64..319
        // ne s'appliquent pas aux accès `get_state_world`.
        let world_height = world.dimension.height();
        let game_time = world.ticks.now() as i64;
        let player = self.player.map(|p| {
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ]
        });
        let mut constructed_beacons: Vec<i32> = Vec::new();
        let mut sounds: Vec<(
            crate::world::block_entity::beacon::BeaconSound,
            Pos,
        )> = Vec::new();
        for pos in positions {
            let Some(block_entity::BlockEntity::Beacon(mut state)) =
                block_entity::take(pos)
            else {
                continue;
            };
            let surface =
                crate::world::wandering_trader::world_surface_y(&world, pos.0, pos.2);
            let min_y = 0;
            let outcome = beacon::tick_beacon(
                &mut state,
                game_time,
                &|x, y, z| world.get_state_world(x, y, z),
                pos.0,
                pos.1,
                pos.2,
                surface,
                min_y,
            );
            // `BeaconBlockEntity.tick` : `!flag && flag1` au commit du faisceau
            // avec un joueur dans l'AABB `inflate(10, 5, 10)` autour de la
            // balise → `CONSTRUCT_BEACON.trigger(player, levels)`.
            if outcome.construct_beacon.is_some() {
                if let Some(p) = player {
                    if (p[0] - pos.0 as f64).abs() <= 10.0
                        && (p[2] - pos.2 as f64).abs() <= 10.0
                        && p[1] >= pos.1 as f64 - 4.0 - 5.0
                        && p[1] <= pos.1 as f64 + 5.0
                    {
                        constructed_beacons.push(state.levels);
                    }
                }
            }
            if outcome.apply_effects {
                if let Some(p) = player {
                    if beacon::player_in_range(p, pos, state.levels, world_height) {
                        for effect in
                            beacon::apply_effects(state.levels, state.primary, state.secondary)
                        {
                            self.worlds.effects.add(effect);
                            self.player_health
                                .sync_absorption_effect(&self.worlds.effects);
                        }
                    }
                }
            }
            for sound in outcome.sounds {
                sounds.push((sound, pos));
            }
            block_entity::store(pos, block_entity::BlockEntity::Beacon(state));
        }
        drop(world);
        if let Some(audio) = &mut self.audio {
            for (sound, pos) in sounds {
                audio.play_named(
                    sound.sound_name(),
                    crate::audio::SoundCategory::Blocks,
                    [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                    1.0,
                    1.0,
                );
            }
        }
        for level in constructed_beacons {
            self.advancement_construct_beacon(level);
        }
    }

    /// `ConduitBlockEntity.serverTick` côté monde : structure
    /// (`updateShape`), `Conduit Power` (toutes les 40 ticks), cible de
    /// destruction et sons. Appelé par [`App::tick_block_entity_step`].
    fn tick_conduits(&mut self) {
        use crate::world::block_entity::conduit;
        let positions = block_entity::positions_of(block_entity::BlockEntityKind::Conduit);
        if positions.is_empty() {
            return;
        }
        let Ok(world) = self.world.lock() else {
            return;
        };
        let world_height = world.dimension.height();
        // `Entity.isInWaterOrRain` du joueur local (une seule session).
        let players: Vec<conduit::PlayerSample> = self
            .player
            .map(|p| {
                let x = p.position.x.floor() as i32;
                let y = p.position.y.floor() as i32;
                let z = p.position.z.floor() as i32;
                vec![conduit::PlayerSample {
                    position: [
                        p.position.x as f64,
                        p.position.y as f64,
                        p.position.z as f64,
                    ],
                    in_water_or_rain: conduit::is_in_water_or_rain(&world, x, y, z),
                }]
            })
            .unwrap_or_default();
        // `instanceof Enemy` = `MobCategory.Monster` (1.20.1).
        let mobs: Vec<conduit::MobSample> = self
            .mobs
            .iter()
            .map(|mob| {
                let x = mob.position.x.floor() as i32;
                let y = mob.position.y.floor() as i32;
                let z = mob.position.z.floor() as i32;
                conduit::MobSample {
                    position: [
                        mob.position.x as f64,
                        mob.position.y as f64,
                        mob.position.z as f64,
                    ],
                    uuid: mob.java_uuid,
                    hostile: mob.kind.info().category
                        == crate::entity::registry::MobCategory::Monster,
                    in_water_or_rain: conduit::is_in_water_or_rain(&world, x, y, z),
                    alive: !mob.is_dead(),
                }
            })
            .collect();
        let mut effects = Vec::new();
        let mut attacks: Vec<(usize, f32)> = Vec::new();
        let mut sounds = Vec::new();
        for pos in positions {
            let Some(block_entity::BlockEntity::Conduit(mut state)) =
                block_entity::take(pos)
            else {
                continue;
            };
            let events = conduit::server_tick(
                &mut state,
                pos,
                |x, y, z| world.get_state_world(x, y, z),
                &players,
                &mobs,
                world_height,
                &mut self.rng,
            );
            // `clientTick` : `++activeRotation` seulement quand le conduit est
            // actif (même processus client/serveur).
            if state.is_active {
                state.active_rotation += 1.0;
            }
            block_entity::store(pos, block_entity::BlockEntity::Conduit(state));
            effects.extend(events.effects);
            if let Some(attack) = events.attack {
                attacks.push(attack);
            }
            sounds.extend(events.sounds);
        }
        drop(world);
        for effect in effects {
            self.add_player_effect(effect);
        }
        for (index, damage) in attacks {
            if let Some(mob) = self.mobs.get_mut(index) {
                mob.hurt(damage);
            }
        }
        if let Some(audio) = &mut self.audio {
            for s in sounds {
                let ev = match s.sound {
                    conduit::ConduitSound::Activate => crate::audio::SoundEvent::ConduitActivate,
                    conduit::ConduitSound::Deactivate => crate::audio::SoundEvent::ConduitDeactivate,
                    conduit::ConduitSound::Ambient => crate::audio::SoundEvent::ConduitAmbient,
                    conduit::ConduitSound::AmbientShort => {
                        crate::audio::SoundEvent::ConduitAmbientShort
                    }
                    conduit::ConduitSound::Attack => crate::audio::SoundEvent::ConduitAttack,
                };
                audio.play_at(
                    ev,
                    [s.position[0] as f32, s.position[1] as f32, s.position[2] as f32],
                );
            }
        }
    }

    /// Un pas de 20 Hz : block entity ouvert + registre (sans élagage), puis
    /// effets différés (items cuits des feux de camp, vagues des générateurs).
    fn tick_block_entity_step(&mut self) {
        // Éditeur de livre (`BookEditScreen.tick`) : seul le compteur
        // d'animation du curseur avance (monde gelé en `GameState::Furnace`).
        if crate::ui::screens::book::editor_open() {
            crate::ui::screens::book::tick();
        }
        // Écran de lecture ouvert : le monde est gelé (`GameState::Furnace`),
        // on sert uniquement les ticks planifiés du bureau (retour de
        // `powered=false` après 2 ticks) au rythme 20 Hz de cet appel.
        if crate::ui::screens::lectern::open_pos().is_some() {
            let dirty = match self.world.lock() {
                Ok(mut world) => world.tick_lectern_screen(),
                Err(_) => Vec::new(),
            };
            if let Some(mesher) = &self.mesher {
                for key in dirty {
                    mesher.request_mesh(key);
                }
            }
        }
        // Contexte des générateurs : `BaseSpawner` teste
        // `Level.hasNearbyAlivePlayer` (16 blocs) mais le registre tick sans
        // accès au monde — la position du joueur est posée ici.
        crate::world::block_entity::spawner::set_player_position(self.player.map(|p| {
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ]
        }));

        // Balises : `BeaconBlockEntity.tick` a besoin du monde (pyramide,
        // faisceau, positions des joueurs) ; traité ici sous verrou.
        self.tick_beacons();

        // Conduits : `ConduitBlockEntity.tick` (structure, effets, cible).
        self.tick_conduits();

        // Animations clientes des block entities (20 Hz) : couvercle du coffre
        // de l'Ender (`ChestLidController`) et têtes dragon/piglin
        // (`SkullBlockEntity.animation` sous signal redstone).
        self.tick_block_entity_client_animations();

        // Fourneaux / fumoirs / hauts-fourneaux : réaligne la variante sur le
        // bloc du monde avant le tick (sauvegardes antérieures sans
        // `furnace_kind`), pour que recette et durée de carburant soient
        // correctes dès le premier tick.
        self.sync_furnace_states();

        // L'état ouvert fait un aller-retour par le registre pour que les
        // transferts de hopper le voient (comme le block entity du monde).
        let open_pos = self
            .container
            .as_ref()
            .and_then(|c| c.block_entity_state())
            .map(|(pos, be)| {
                block_entity::store(pos, be);
                pos
            });
        // Les hoppers et boîtes de shulker reçoivent le monde : la cible en
        // bas du hopper peut être un composteur (`ComposterBlock.InputContainer`),
        // et le couvercle de shulker lit `facing` / pousse les entités
        // (`moveCollidedEntities`) et rejoue les formes voisines. Le monde sert
        // aussi de filtre de chunks chargés pour tous les block entities : un
        // fourneau/coffre dans un chunk déchargé ne tique plus (Vanilla
        // `ServerLevel.tickBlockEntities`), et son état n'est pas cloné.
        let world_arc = self.world.clone();
        if let Ok(mut world) = world_arc.lock() {
            // Les entités item sont exposées aux hoppers (aspiration
            // `HopperBlockEntity.suckInItems` / `Hopper.SUCK`).
            block_entity::tick_all_with_world_items_and_carts(
                &mut world,
                Some(&mut self.items),
                Some(&mut self.worlds.minecarts),
            );
        } else {
            block_entity::tick_all();
        }
        if let Some(pos) = open_pos {
            if let Some(be) = block_entity::take(pos) {
                if let Some(c) = &mut self.container {
                    c.set_block_entity(be);
                    // Un item transféré par un hopper peut avoir apporté sa
                    // métadonnée NBT : la table du menu ouverte doit la voir
                    // (sinon le prochain `sync_block_entity_meta` l'écraserait).
                    c.reload_block_entity_meta();
                }
            }
        }
        self.apply_shulker_box_pushes();
        // Stations non persistées (alambic, enchantement…) : tick de l'état
        // ouvert (progression du brassage).
        if let Some(c) = &mut self.container {
            c.tick_stations();
        }
        // Fourneaux / fumoirs / hauts-fourneaux : report de `isLit()` sur la
        // propriété `lit` du bloc (lumière 13 + remaillage), y compris pour le
        // fourneau ouvert dont l'état vit dans le menu. La variante est aussi
        // réalignée sur le bloc du monde (sauvegardes antérieures / setblock).
        self.sync_furnace_states();
        // Composteurs : `levelEvent(1500)` émis par les transferts de hopper
        // (`ComposterBlock.InputContainer.setChanged`) et maturation 7 → 8 par
        // tick de bloc (`block.composter.ready`). Drainés ici, au rythme 20 Hz
        // des block entities, pour que le son et les particules jouent même
        // quand un écran de conteneur gèle la boucle de ticks du monde.
        let (composter_fills, composter_ready) = match self.world.lock() {
            Ok(mut world) => (
                world.take_composter_fills(),
                world.take_composter_ready(),
            ),
            Err(_) => (Vec::new(), Vec::new()),
        };
        for (pos, filled) in composter_fills {
            self.play_composter_fill_effects(pos, filled);
        }
        if let Some(a) = &mut self.audio {
            for pos in composter_ready {
                a.play_at(
                    crate::audio::SoundEvent::ComposterReady,
                    [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                );
            }
        }
        self.apply_block_entity_effects();
    }

    /// Reporte l'état `lit` des fourneaux/fumoirs/hauts-fourneaux sur leur
    /// bloc (`AbstractFurnaceBlockEntity.serverTick` → `setValue(LIT, isLit())`).
    /// Le fourneau ouvert (état hors registre pendant le tick) est inclus ;
    /// `World::set_state_world` met à jour la lumière et salit la section pour
    /// le remaillage.
    fn sync_furnace_states(&mut self) {
        let mut open = self.container.as_ref().and_then(|c| {
            c.kind.furnace_kind()?;
            let pos = c.furnace_pos?;
            Some((pos, c.furnace))
        });
        if open.is_none() && furnace::registered_positions().is_empty() {
            return;
        }
        let world_arc = self.world.clone();
        if let Ok(mut world) = world_arc.lock() {
            furnace::sync_block_states(&mut world, &mut open);
        }
        if let Some((pos, state)) = open {
            if let Some(c) = self.container.as_mut() {
                if c.furnace_pos == Some(pos) && c.kind.is_furnace() {
                    c.furnace = state;
                }
            }
        }
    }

    /// Met à jour vélocité horizontale après un déplacement poussé
    /// (`Entity.move` : les axes bloqués par collision sont remis à zéro).
    fn shulker_push_velocity(
        velocity: &mut cgmath::Vector3<f32>,
        delta: cgmath::Vector3<f32>,
        moved: cgmath::Vector3<f32>,
    ) {
        if (moved.x - delta.x).abs() > 1.0e-5 {
            velocity.x = 0.0;
        }
        if (moved.z - delta.z).abs() > 1.0e-5 {
            velocity.z = 0.0;
        }
    }

    /// Applique les poussées du couvercle des boîtes de shulker en cours
    /// d'ouverture (`ShulkerBoxBlockEntity.moveCollidedEntities`) aux entités
    /// du moteur, avec le balayage de collision de `Entity.move`.
    fn apply_shulker_box_pushes(&mut self) {
        use crate::physics::Aabb;
        use crate::world::block_entity::shulker_box;
        use cgmath::Point3;

        let pushes = shulker_box::take_collision_pushes();
        if pushes.is_empty() {
            return;
        }
        let world_arc = self.world.clone();
        let Ok(world) = world_arc.lock() else {
            return;
        };

        if let Some(p) = &mut self.player {
            for push in &pushes {
                let aabb = p.aabb();
                if !push.region.intersects(&aabb) {
                    continue;
                }
                let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                p.position.x += moved.x;
                p.position.y += moved.y;
                p.position.z += moved.z;
                Self::shulker_push_velocity(&mut p.velocity, push.delta, moved);
                p.on_ground =
                    push.delta.y < 0.0 && (moved.y - push.delta.y).abs() > 1.0e-5;
            }
        }
        for it in &mut self.items {
            for push in &pushes {
                let aabb = it.aabb();
                if !push.region.intersects(&aabb) {
                    continue;
                }
                let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                it.position += moved;
                Self::shulker_push_velocity(&mut it.velocity, push.delta, moved);
                it.on_ground =
                    push.delta.y < 0.0 && (moved.y - push.delta.y).abs() > 1.0e-5;
            }
        }
        for m in &mut self.mobs {
            for push in &pushes {
                let aabb = m.aabb();
                if !push.region.intersects(&aabb) {
                    continue;
                }
                let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                m.position += moved;
                Self::shulker_push_velocity(&mut m.velocity, push.delta, moved);
                m.on_ground =
                    push.delta.y < 0.0 && (moved.y - push.delta.y).abs() > 1.0e-5;
            }
        }
        for stand in &mut self.worlds.armor_stands {
            // `ArmorStand.getPistonPushReaction` : marqueur = `IGNORE`.
            if stand.marker {
                continue;
            }
            for push in &pushes {
                let aabb = stand.aabb();
                if !push.region.intersects(&aabb) {
                    continue;
                }
                if stand.no_gravity {
                    // `hasPhysics()` faux → `noPhysics` : `setPos` direct.
                    stand.position += push.delta;
                    continue;
                }
                let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                stand.position += moved;
                Self::shulker_push_velocity(&mut stand.velocity, push.delta, moved);
                stand.on_ground =
                    push.delta.y < 0.0 && (moved.y - push.delta.y).abs() > 1.0e-5;
            }
        }
        crate::entity::xp_orb::with_xp_orbs(|orbs| {
            for orb in orbs.iter_mut() {
                for push in &pushes {
                    let aabb = orb.aabb();
                    if !push.region.intersects(&aabb) {
                        continue;
                    }
                    let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                    orb.position += moved;
                    Self::shulker_push_velocity(&mut orb.velocity, push.delta, moved);
                }
            }
        });
        crate::entity::mob::projectile::with_projectiles(|list| {
            for proj in list.iter_mut() {
                if proj.is_removed() {
                    continue;
                }
                for push in &pushes {
                    let aabb = proj.aabb();
                    if !push.region.intersects(&aabb) {
                        continue;
                    }
                    if proj.no_physics {
                        proj.position += push.delta;
                        continue;
                    }
                    let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                    proj.position += moved;
                    Self::shulker_push_velocity(
                        &mut proj.velocity,
                        push.delta,
                        moved,
                    );
                }
            }
        });
        crate::entity::falling_block::with_falling_blocks(|list| {
            for fb in list.iter_mut() {
                for push in &pushes {
                    let aabb = fb.aabb();
                    if !push.region.intersects(&aabb) {
                        continue;
                    }
                    let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                    fb.position += moved;
                    Self::shulker_push_velocity(&mut fb.velocity, push.delta, moved);
                }
            }
        });
        for boat in &mut self.worlds.boats {
            for push in &pushes {
                let b = boat.aabb();
                let aabb = Aabb {
                    min: Point3::new(b[0], b[1], b[2]),
                    max: Point3::new(b[3], b[4], b[5]),
                };
                if !push.region.intersects(&aabb) {
                    continue;
                }
                let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                boat.position += moved;
                Self::shulker_push_velocity(&mut boat.velocity, push.delta, moved);
            }
        }
        for cart in &mut self.worlds.minecarts {
            for push in &pushes {
                // `EntityType.MINECART` : 0.98 × 0.7, position au centre de la base.
                let aabb = Aabb::new(
                    Point3::new(cart.position.x, cart.position.y, cart.position.z),
                    0.98,
                    0.7,
                );
                if !push.region.intersects(&aabb) {
                    continue;
                }
                let moved = shulker_box::sweep_push(&world, &aabb, push.delta);
                cart.position += moved;
                Self::shulker_push_velocity(&mut cart.velocity, push.delta, moved);
            }
        }
    }

    /// Effets différés du tick, hors verrou du registre : items cuits des feux
    /// de camp (`Containers.dropItemStack` → entités d'items) et vagues des
    /// générateurs (`BaseSpawner` → mobs, avec `noCollision` et
    /// `maxNearbyEntities` validés côté monde).
    fn apply_block_entity_effects(&mut self) {
        for (pos, stack) in block_entity::drain_campfire_drops() {
            self.drop_block_entity_stack(pos, stack);
        }
        // Extinction d'un feu de camp par l'eau (`CampfireBlock.placeLiquid`) :
        // son `entity.generic.extinguish_fire` (1,0/1,0) et la gerbe de
        // `CampfireBlock.dowse` côté client (20 fumées).
        for pos in block_entity::campfire::take_dowse_sound_positions() {
            let center = [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5];
            if let Some(a) = &mut self.audio {
                a.play_named(
                    "entity.generic.extinguish_fire",
                    crate::audio::SoundCategory::Blocks,
                    center,
                    1.0,
                    1.0,
                );
            }
            let signal = self.world.lock().ok().is_some_and(|world| {
                crate::world::block::property(
                    world.get_state_world(pos.0, pos.1, pos.2),
                    "signal_fire",
                ) == Some("true")
            });
            if let Some(r) = &mut self.renderer {
                let mut rng = self.rng;
                crate::render::particles_ambient::spawn_campfire_dowse(
                    r.particles_mut(),
                    &mut rng,
                    pos,
                    signal,
                );
                self.rng = rng;
            }
        }
        // Items éjectés par les distributeurs/goutteurs (`DefaultDispenseItem`
        // `spawnItem`, poudre de miel, …) : ajoutés aux entités d'items du
        // monde au tick des block entities.
        for ent in block_entity::dispenser::take_dispensed_items() {
            self.items.push(ent);
        }
        for wave in block_entity::drain_spawner_waves() {
            self.apply_spawn_wave(wave);
        }
        self.tick_bells();
        self.tick_enchanting_tables();
        self.sync_brewing_states();
        self.sync_jukebox_states();
        self.apply_jukebox_effects();
    }

    /// Avance l'animation cliente du livre des tables d'enchantement
    /// (`EnchantmentTableBlockEntity.bookAnimationTick`) au rythme 20 Hz,
    /// avec la position du joueur local : ouverture à moins de 3 blocs,
    /// orientation `atan2(dz, dx)` et battement aléatoire des pages ; sans
    /// joueur proche le livre se ferme et tourne lentement.
    fn tick_enchanting_tables(&mut self) {
        use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};
        let positions = block_entity::positions_of(BlockEntityKind::EnchantingTable);
        if positions.is_empty() {
            return;
        }
        let player = self.player.map(|p| {
            (
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            )
        });
        let mut rng = self.rng;
        for pos in positions {
            block_entity::with_entity_mut(pos, |be| {
                if let BlockEntity::EnchantingTable(state) = be {
                    state.book_animation_tick(pos, player, &mut rng);
                }
            });
        }
        self.rng = rng;
    }

    /// Reporte `has_bottle_0..2` sur les blocs `brewing_stand` («
    /// `BrewingStandBlockEntity.serverTick` : `getPotionBits()` →
    /// `setValue(HAS_BOTTLE[i], …)` »), y compris l'alambic ouvert.
    fn sync_brewing_states(&mut self) {
        use crate::container::brewing::{self, BrewingState};
        let mut states: Vec<((i32, i32, i32), BrewingState)> = Vec::new();
        for pos in brewing::registered_positions() {
            if let Some(state) = brewing::state_at(pos) {
                states.push((pos, state));
            }
        }
        if let Some(c) = &self.container {
            if let Some(pos) = c.brewing_pos {
                states.push((pos, c.brewing.clone()));
            }
        }
        if states.is_empty() {
            return;
        }
        let world_arc = self.world.clone();
        let mut dirty: Vec<(i32, i32)> = Vec::new();
        if let Ok(mut world) = world_arc.lock() {
            for (pos, state) in states {
                let current = world.get_state_world(pos.0, pos.1, pos.2);
                let id = crate::world::block::block_of_state(current);
                if crate::minecraft_data::block_name(id) != "brewing_stand" {
                    continue;
                }
                let mut next = current;
                for (i, slot) in [
                    "has_bottle_0",
                    "has_bottle_1",
                    "has_bottle_2",
                ]
                .iter()
                .enumerate()
                {
                    let want = if state.bottle(i).is_some()
                        || state.glass_bottles.get(i).copied().unwrap_or(false)
                    {
                        "true"
                    } else {
                        "false"
                    };
                    if crate::world::block::property(next, slot) == Some(want) {
                        continue;
                    }
                    let Some(updated) =
                        crate::world::block::state_with_over(next, &[(slot, want)])
                    else {
                        continue;
                    };
                    next = updated;
                }
                if next != current {
                    world.set_state_world(pos.0, pos.1, pos.2, next);
                    let key = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                    if !dirty.contains(&key) {
                        dirty.push(key);
                    }
                }
            }
        }
        for key in dirty {
            if let Some(mesher) = &self.mesher {
                mesher.request_mesh(key);
            }
        }
    }

    /// Tick serveur des cloches : résonance quand un raider est à moins de 32
    /// blocs (`BellBlockEntity.tick`), son `block.bell.resonate` au démarrage,
    /// puis `Glowing` 60 ticks et particules `ENTITY_EFFECT` à la fin des 40
    /// ticks de résonance. Le balancement (`ticks`/`shaking`) est avancé par
    /// `BlockEntity::tick_with_world`.
    fn tick_bells(&mut self) {
        use crate::world::block_entity::{bell, BlockEntity, BlockEntityKind};
        let positions = block_entity::positions_of(BlockEntityKind::Bell);
        if positions.is_empty() {
            return;
        }
        let mut finished = Vec::new();
        for pos in positions {
            let Some(BlockEntity::Bell(mut state)) = block_entity::get(pos) else {
                continue;
            };
            let bx = pos.0 as f32 + 0.5;
            let by = pos.1 as f32 + 0.5;
            let bz = pos.2 as f32 + 0.5;
            let r2 = (bell::HEAR_BELL_RADIUS as f32).powi(2);
            let raider_near = self.mobs.iter().any(|m| {
                !m.is_dead()
                    && !m.discarded
                    && crate::entity::mob::is_raider_kind(m.kind)
                    && (m.position.x - bx).powi(2)
                        + (m.position.y - by).powi(2)
                        + (m.position.z - bz).powi(2)
                        <= r2
            });
            if state.should_start_resonation(raider_near) {
                state.resonating = true;
                if let Some(a) = &mut self.audio {
                    a.play_named(
                        "block.bell.resonate",
                        crate::audio::SoundCategory::Blocks,
                        [bx, by, bz],
                        1.0,
                        1.0,
                    );
                }
            }
            if state.step_resonation() {
                finished.push(pos);
            }
            block_entity::store(pos, BlockEntity::Bell(state));
        }
        for pos in finished {
            self.bell_resonance_action(pos);
        }
    }

    /// `makeRaidersGlow` / `showBellParticles` : `Glowing` 60 ticks sur les
    /// raiders vivants à moins de 48 blocs et particules colorées
    /// (`MutableInt(16700985) += 5`, `j = clamp((i-21)/-2, 3, 15)`).
    fn bell_resonance_action(&mut self, pos: (i32, i32, i32)) {
        use crate::entity::effect::ActiveEffect;
        use crate::render::particles::ParticleKind;
        let bx = pos.0 as f32 + 0.5;
        let by = pos.1 as f32 + 0.5;
        let bz = pos.2 as f32 + 0.5;
        let r2 = (crate::world::block_entity::bell::HIGHLIGHT_RAIDERS_RADIUS as f32).powi(2);
        let alive_near = |m: &crate::entity::mob::Mob| {
            !m.is_dead()
                && !m.discarded
                && (m.position.x - bx).powi(2)
                    + (m.position.y - by).powi(2)
                    + (m.position.z - bz).powi(2)
                    <= r2
        };
        let mut nearby = self.mobs.iter().filter(|m| alive_near(m)).count() as i32;
        if let Some(p) = &self.player {
            if !self.dead {
                let aabb = p.aabb();
                let dx = (aabb.min.x + aabb.max.x) * 0.5 - bx;
                let dy = (aabb.min.y + aabb.max.y) * 0.5 - by;
                let dz = (aabb.min.z + aabb.max.z) * 0.5 - bz;
                if dx * dx + dy * dy + dz * dz <= r2 {
                    nearby += 1;
                }
            }
        }
        let mut raiders: Vec<(usize, f32, f32)> = Vec::new();
        for (i, m) in self.mobs.iter().enumerate() {
            if alive_near(m) && crate::entity::mob::is_raider_kind(m.kind) {
                raiders.push((i, m.position.x, m.position.z));
            }
        }
        if raiders.is_empty() {
            return;
        }
        for (i, _, _) in &raiders {
            if let Some(m) = self.mobs.get_mut(*i) {
                m.effects.add(ActiveEffect {
                    id: crate::entity::effect::GLOWING_EFFECT.to_string(),
                    amplifier: 0,
                    duration: crate::world::block_entity::bell::GLOW_DURATION,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                });
            }
        }
        let j = ((nearby - 21) / -2).clamp(3, 15);
        let mut mutableint: i32 = 16_700_985;
        let mut particles = Vec::new();
        for (_, mx, mz) in raiders {
            let dx = mx as f64 - pos.0 as f64;
            let dz = mz as f64 - pos.2 as f64;
            let d0 = (dx * dx + dz * dz).sqrt();
            let (d1, d2) = if d0 > 0.0 {
                (
                    pos.0 as f64 + 0.5 + dx / d0,
                    pos.2 as f64 + 0.5 + dz / d0,
                )
            } else {
                (pos.0 as f64 + 0.5, pos.2 as f64 + 0.5)
            };
            for _ in 0..j {
                mutableint = mutableint.wrapping_add(5);
                let l = mutableint as u32;
                let rgb = ((l >> 16) & 255) << 16 | ((l >> 8) & 255) << 8 | (l & 255);
                particles.push((d1 as f32, by, d2 as f32, rgb));
            }
        }
        if let Some(renderer) = &mut self.renderer {
            for (x, y, z, rgb) in particles {
                // `BellBlockEntity.showBellParticles` : `ENTITY_EFFECT` avec
                // la couleur passée en arguments de vitesse (`SpellParticle`).
                renderer.particles_mut().spawn_spell_particle(
                    cgmath::Vector3::new(x, y, z),
                    rgb,
                    false,
                );
            }
        }
    }

    /// Reporte `has_record = !disque vide` sur les blocs `jukebox` (hoppers,
    /// import, éjection) et rafraîchit le voisinage redstone.
    fn sync_jukebox_states(&mut self) {
        use crate::world::block_entity::{jukebox, BlockEntity, BlockEntityKind};
        let positions = block_entity::positions_of(BlockEntityKind::Jukebox);
        if positions.is_empty() {
            return;
        }
        let world_arc = self.world.clone();
        let mut changed: Vec<(i32, i32)> = Vec::new();
        if let Ok(mut world) = world_arc.lock() {
            for pos in positions {
                let Some(BlockEntity::Jukebox(j)) = block_entity::get(pos) else {
                    continue;
                };
                let state = world.get_state_world(pos.0, pos.1, pos.2);
                let id = crate::world::block::block_of_state(state);
                if !jukebox::is_jukebox_block(id) {
                    continue;
                }
                let want = if j.item.is_empty() { "false" } else { "true" };
                if crate::world::block::property(state, "has_record") == Some(want) {
                    continue;
                }
                let Some(next) = crate::world::block::state_with_over(
                    state,
                    &[("has_record", want)],
                ) else {
                    continue;
                };
                world.set_state_world(pos.0, pos.1, pos.2, next);
                for key in world.redstone_neighbor_changed(pos) {
                    if !changed.contains(&key) {
                        changed.push(key);
                    }
                }
                let key = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                if !changed.contains(&key) {
                    changed.push(key);
                }
            }
        }
        for key in changed {
            if let Some(mesher) = &self.mesher {
                mesher.request_mesh(key);
            }
        }
    }

    /// Effets différés des juke-box : audio du disque (`Start`/`Stop`),
    /// `GameEvent.JUKEBOX_PLAY` + particule `NOTE` toutes les 20 ticks.
    fn apply_jukebox_effects(&mut self) {
        use crate::world::block_entity::jukebox::{self, JukeboxEffect};
        for (pos, effect) in block_entity::drain_jukebox_effects() {
            match effect {
                JukeboxEffect::Start { item_id } => {
                    if let Some(disc) = jukebox::disc_info_item(item_id) {
                        if let Some(a) = &mut self.audio {
                            a.play_at(
                                crate::audio::SoundEvent::JukeboxDisc(disc.sound_key),
                                [
                                    pos.0 as f32 + 0.5,
                                    pos.1 as f32 + 0.5,
                                    pos.2 as f32 + 0.5,
                                ],
                            );
                        }
                    }
                }
                JukeboxEffect::Stop => {
                    if let Some(a) = &mut self.audio {
                        a.stop_jukebox();
                    }
                    let mut dirty = Vec::new();
                    if let Ok(mut world) = self.world.lock() {
                        let state = world.get_state_world(pos.0, pos.1, pos.2);
                        crate::world::game_event::emit(
                            &mut world,
                            crate::world::game_event::GameEvent::JukeboxStopPlay,
                            [
                                pos.0 as f64 + 0.5,
                                pos.1 as f64 + 0.5,
                                pos.2 as f64 + 0.5,
                            ],
                            crate::world::game_event::GameEventContext::new(
                                false,
                                Some(state),
                            ),
                        );
                        // `updateNeighborsAt` : le signal 15 du jukebox tombe
                        // quand la lecture s'arrête (le disque reste posé).
                        for key in world.redstone_neighbor_changed(pos) {
                            if !dirty.contains(&key) {
                                dirty.push(key);
                            }
                        }
                    }
                    for key in dirty {
                        if let Some(mesher) = &self.mesher {
                            mesher.request_mesh(key);
                        }
                    }
                }
                JukeboxEffect::Play => {
                    if let Ok(mut world) = self.world.lock() {
                        let state = world.get_state_world(pos.0, pos.1, pos.2);
                        crate::world::game_event::emit(
                            &mut world,
                            crate::world::game_event::GameEvent::JukeboxPlay,
                            [
                                pos.0 as f64 + 0.5,
                                pos.1 as f64 + 0.5,
                                pos.2 as f64 + 0.5,
                            ],
                            crate::world::game_event::GameEventContext::new(
                                false,
                                Some(state),
                            ),
                        );
                    }
                    let note = crate::entity::rand_int(&mut self.rng, 25) as u8;
                    let vx = crate::entity::rand_int(&mut self.rng, 4) as f32 / 24.0;
                    if let Some(renderer) = &mut self.renderer {
                        renderer.particles_mut().spawn_note(
                            cgmath::Vector3::new(
                                pos.0 as f32 + 0.5,
                                pos.1 as f32 + 1.2,
                                pos.2 as f32 + 0.5,
                            ),
                            note,
                            cgmath::Vector3::new(vx, 0.0, 0.0),
                        );
                    }
                }
            }
        }
    }

    /// Résout les demandes de tonte par un distributeur
    /// (`ShearsDispenseItemBehavior` → `tryShearLivingEntity`) sur `App::mobs` :
    /// cherche la première entité `Shearable` prête (`Sheep` adulte non tondu,
    /// `Mooshroom` adulte, `SnowGolem` avec citrouille) dont l'AABB intersecte
    /// le bloc devant le distributeur, applique `shear` (son, butin,
    /// `GameEvent::Shear` au bloc devant), puis `hurtAndBreak(1)` aux cisailles
    /// du slot tiré. En cas de succès, remplace dans `sounds` le
    /// `block.dispenser.fail` déjà mis en file par le distributeur par
    /// `block.dispenser.dispense` (levelEvent 1000 d'`OptionalDispenseItemBehavior`
    /// succès) ; sans entité tondable, l'échec et l'outil intact restent.
    pub(crate) fn resolve_dispenser_shears(
        &mut self,
        requests: Vec<crate::world::block_entity::dispenser::DispenserShearRequest>,
        sounds: &mut Vec<((i32, i32, i32), &'static str, f32, f32)>,
    ) {
        use crate::entity::registry::MobKind;
        for req in requests {
            let front = req.front;
            let (fx, fy, fz) = (front.0 as f32, front.1 as f32, front.2 as f32);
            let Some(index) = self.mobs.iter().position(|mob| {
                if mob.is_dead() || mob.discarded {
                    return false;
                }
                let ready = match mob.kind {
                    MobKind::Sheep => {
                        !mob.baby && mob.variants.sheep_sheared != Some(true)
                    }
                    MobKind::Mooshroom => !mob.baby,
                    MobKind::SnowGolem => {
                        mob.variants.snow_golem_pumpkin != Some(false)
                    }
                    _ => false,
                };
                if !ready {
                    return false;
                }
                let a = mob.aabb();
                a.max.x > fx
                    && a.min.x < fx + 1.0
                    && a.max.y > fy
                    && a.min.y < fy + 1.0
                    && a.max.z > fz
                    && a.min.z < fz + 1.0
            }) else {
                continue;
            };

            let kind = self.mobs[index].kind;
            let mob_pos = self.mobs[index].position;
            let center = [
                mob_pos.x,
                mob_pos.y + self.mobs[index].height() * 0.5,
                mob_pos.z,
            ];
            match kind {
                MobKind::Sheep => {
                    // `Sheep.shear` : son au mouton, puis `setSheared(true)`,
                    // `i = 1 + random.nextInt(3)` (aléa **du mouton**).
                    let (count, wool_name) = {
                        let mob = &mut self.mobs[index];
                        mob.variants.sheep_sheared = Some(true);
                        let color = mob.variants.sheep_color.unwrap_or_default();
                        let count = 1 + crate::entity::rand_int(&mut mob.rng, 3);
                        (count, color.wool_item_name())
                    };
                    if let Some(a) = &mut self.audio {
                        a.play_named(
                            "entity.sheep.shear",
                            crate::audio::SoundCategory::Blocks,
                            center,
                            1.0,
                            1.0,
                        );
                    }
                    if let Some(item_id) = crate::minecraft_data::item_id_u16(wool_name) {
                        let block_id = crate::container::furnace::visual_block(wool_name);
                        let mut mob_rng = self.mobs[index].rng;
                        for _ in 0..count {
                            let mut ent = crate::entity::ItemEntity::spawn_item(
                                item_id,
                                block_id,
                                1,
                                0,
                                0,
                                0,
                                &mut self.rng,
                            );
                            // `Entity.spawnAtLocation` : position exacte du mouton ;
                            // `ItemEntity` tire sa vélocité de base avec le hasard du
                            // niveau, `Sheep.shear` ajoute `(rand−rand)×0.1`,
                            // `rand×0.05`, `(rand−rand)×0.1` avec celui du mouton.
                            ent.position = mob_pos;
                            ent.prev_position = mob_pos;
                            let dx = (crate::entity::rand01(&mut mob_rng)
                                - crate::entity::rand01(&mut mob_rng))
                                * 0.1;
                            let dy = crate::entity::rand01(&mut mob_rng) * 0.05;
                            let dz = (crate::entity::rand01(&mut mob_rng)
                                - crate::entity::rand01(&mut mob_rng))
                                * 0.1;
                            ent.velocity += cgmath::Vector3::new(dx, dy, dz);
                            self.items.push(ent);
                        }
                        self.mobs[index].rng = mob_rng;
                    }
                }
                MobKind::Mooshroom => {
                    // `MushroomCow.shear` : son, puis remplacement par une
                    // vache (`MushroomCow` → `Cow`, mêmes position/santé/yaw),
                    // 5 champignons rouge/brun à `y + bbHeight` (`getY(1.0)`),
                    // `new ItemEntity` direct (pickup delay 0, pas de
                    // `setDefaultPickUpDelay`) avec vélocité par défaut.
                    let variant = self.mobs[index].variants.mooshroom.unwrap_or_default();
                    let height = self.mobs[index].height();
                    self.mobs[index].kind = MobKind::Cow;
                    self.mobs[index].variants.mooshroom = None;
                    self.mobs[index].variants.mooshroom_effect_id = None;
                    self.mobs[index].variants.mooshroom_effect_duration = 0;
                    if let Some(a) = &mut self.audio {
                        a.play_named(
                            "entity.mooshroom.shear",
                            crate::audio::SoundCategory::Blocks,
                            center,
                            1.0,
                            1.0,
                        );
                    }
                    let mushroom_name = match variant {
                        crate::entity::mob::MooshroomVariant::Red => "red_mushroom",
                        crate::entity::mob::MooshroomVariant::Brown => "brown_mushroom",
                    };
                    if let Some(item_id) = crate::minecraft_data::item_id_u16(mushroom_name) {
                        let block_id = crate::container::furnace::visual_block(mushroom_name);
                        for _ in 0..5 {
                            let mut ent = crate::entity::ItemEntity::spawn_item(
                                item_id,
                                block_id,
                                1,
                                0,
                                0,
                                0,
                                &mut self.rng,
                            );
                            ent.position =
                                cgmath::Vector3::new(mob_pos.x, mob_pos.y + height, mob_pos.z);
                            ent.prev_position = ent.position;
                            ent.pickup_delay = 0;
                            self.items.push(ent);
                        }
                    }
                }
                MobKind::SnowGolem => {
                    // `SnowGolem.shear` : retrait de la citrouille
                    // (`setPumpkin(false)`), `carved_pumpkin` lâchée à
                    // `spawnAtLocation(..., 1.7F)` (pickup delay par défaut).
                    self.mobs[index].variants.snow_golem_pumpkin = Some(false);
                    if let Some(a) = &mut self.audio {
                        a.play_named(
                            "entity.snow_golem.shear",
                            crate::audio::SoundCategory::Blocks,
                            center,
                            1.0,
                            1.0,
                        );
                    }
                    if let Some(item_id) = crate::minecraft_data::item_id_u16("carved_pumpkin") {
                        let block_id =
                            crate::container::furnace::visual_block("carved_pumpkin");
                        let mut ent = crate::entity::ItemEntity::spawn_item(
                            item_id,
                            block_id,
                            1,
                            0,
                            0,
                            0,
                            &mut self.rng,
                        );
                        ent.position =
                            cgmath::Vector3::new(mob_pos.x, mob_pos.y + 1.7, mob_pos.z);
                        ent.prev_position = ent.position;
                        self.items.push(ent);
                    }
                }
                _ => continue,
            }
            // `ShearsDispenseItemBehavior.tryShearLivingEntity` :
            // `gameEvent(null, GameEvent.SHEAR, blockpos)` au bloc devant.
            if let Ok(mut world) = self.world.lock() {
                crate::world::game_event::emit(
                    &mut world,
                    crate::world::game_event::GameEvent::Shear,
                    [
                        front.0 as f64 + 0.5,
                        front.1 as f64 + 0.5,
                        front.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, None),
                );
            }
            // `ItemStack.hurtAndBreak(1)` → `ItemStack.hurt(1)` sur le slot
            // des cisailles (durabilité `maxDamage` = 238, pile vidée à 0).
            let damaged = block_entity::with_entity_mut(req.dispenser, |be| {
                if let BlockEntity::Dispenser(d) = be {
                    let stack = &mut d.slots[req.slot];
                    if stack.item && stack.is_damageable() {
                        stack.damage = stack.damage.saturating_add(1);
                        if stack.damage >= stack.max_damage() {
                            *stack = ItemStack::EMPTY;
                        }
                        return true;
                    }
                }
                false
            })
            .unwrap_or(false);
            if damaged {
                Self::replace_dispenser_fail_sound(sounds, req.dispenser);
            }
        }
    }

    /// Remplace le `block.dispenser.fail` en file pour `dispenser` par
    /// `block.dispenser.dispense` (succès d'un `OptionalDispenseItemBehavior`).
    fn replace_dispenser_fail_sound(
        sounds: &mut Vec<((i32, i32, i32), &'static str, f32, f32)>,
        dispenser: Pos,
    ) {
        if let Some(i) = sounds
            .iter()
            .position(|(p, n, _, _)| *p == dispenser && *n == "block.dispenser.fail")
        {
            sounds.remove(i);
        }
        sounds.push((dispenser, "block.dispenser.dispense", 1.0, 1.0));
    }

    /// Consomme un exemplaire dans le slot `slot` du distributeur `pos`
    /// (résolution différée des comportements qui ont laissé la pile en place
    /// dans `dispense_from`).
    fn dispenser_consume_one(pos: Pos, slot: usize) {
        block_entity::with_entity_mut(pos, |be| {
            if let BlockEntity::Dispenser(d) = be {
                if let Some(stack) = d.slots.get_mut(slot) {
                    if stack.count <= 1 {
                        *stack = ItemStack::EMPTY;
                    } else {
                        stack.count -= 1;
                    }
                }
            }
        });
    }

    /// Ajoute les entités produites par les distributeurs (`frame.rs`) :
    /// bateaux, wagonnets, armor stands et mobs de motifs (golems/wither).
    pub(crate) fn apply_dispenser_spawns(
        &mut self,
        boats: Vec<crate::world::vehicle::Boat>,
        minecarts: Vec<crate::world::vehicle::Minecart>,
        armor_stands: Vec<crate::entity::armor_stand::ArmorStand>,
        mobs: Vec<crate::entity::mob::Mob>,
    ) {
        self.worlds.boats.extend(boats);
        self.worlds.minecarts.extend(minecarts);
        self.worlds.armor_stands.extend(armor_stands);
        self.mobs.extend(mobs);
    }

    /// Résout les demandes `ArmorItem.dispenseArmor` (`ArmorItem`, élytre,
    /// bouclier, têtes, têtes de wither/citrouille en repli) sur les **armor
    /// stands** devant le distributeur. Vanilla exige `LivingEntity.canTakeItem`
    /// et `Mob.getEquipmentSlotForItem` : l'armor stand accepte si le slot est
    /// vide et non désactivé (`DisabledSlots`/`ShowArms`). Le mode `optional`
    /// conserve l'item et le son `fail` en cas d'échec ; sinon l'item est
    /// consommé et éjecté (`DefaultDispenseItemBehavior`). En cas de succès,
    /// le slot du distributeur perd un exemplaire (et `fail` devient
    /// `dispense` en mode optionnel).
    pub(crate) fn resolve_dispenser_armor(
        &mut self,
        requests: Vec<crate::world::block_entity::dispenser::DispenserArmorRequest>,
        sounds: &mut Vec<((i32, i32, i32), &'static str, f32, f32)>,
    ) {
        use crate::entity::armor_stand::EquipSlot;
        use crate::world::block_entity::dispenser::DispenserEquipSlot;
        for req in requests {
            let front = req.front;
            let (fx, fy, fz) = (front.0 as f32, front.1 as f32, front.2 as f32);
            let equip_slot = match req.equip_slot {
                DispenserEquipSlot::Feet => EquipSlot::Feet,
                DispenserEquipSlot::Legs => EquipSlot::Legs,
                DispenserEquipSlot::Chest => EquipSlot::Chest,
                DispenserEquipSlot::Head => EquipSlot::Head,
                DispenserEquipSlot::MainHand => EquipSlot::MainHand,
                DispenserEquipSlot::OffHand => EquipSlot::OffHand,
            };
            let stand_index = self.worlds.armor_stands.iter().position(|stand| {
                let a = stand.aabb();
                let intersects = a.max.x > fx
                    && a.min.x < fx + 1.0
                    && a.max.y > fy
                    && a.min.y < fy + 1.0
                    && a.max.z > fz
                    && a.min.z < fz + 1.0;
                intersects
                    && !stand.has_item_in_slot(equip_slot)
                    && !stand.is_disabled(equip_slot)
            });
            if let Some(index) = stand_index {
                let stand = &mut self.worlds.armor_stands[index];
                let equipped = match equip_slot {
                    EquipSlot::Feet => &mut stand.equipment.feet,
                    EquipSlot::Legs => &mut stand.equipment.legs,
                    EquipSlot::Chest => &mut stand.equipment.chest,
                    EquipSlot::Head => &mut stand.equipment.head,
                    EquipSlot::MainHand => &mut stand.equipment.main_hand,
                    EquipSlot::OffHand => &mut stand.equipment.off_hand,
                };
                equipped.stack = req.item;
                equipped.meta = req.meta;
                equipped.raw = None;
                Self::dispenser_consume_one(req.dispenser, req.slot);
                if req.optional {
                    Self::replace_dispenser_fail_sound(sounds, req.dispenser);
                }
                // `LivingEntity.onEquipItem` : son d'équipement joué à
                // l'entité (premier tick non modélisé).
                sounds.push((front, req.equip_sound, 1.0, 1.0));
                continue;
            }
            // Mobs : `ArmorItem.dispenseArmor` prend la première `LivingEntity`
            // du bloc devant (`canTakeItem` = emplacement vide + canPickUpLoot ;
            // `Panda`/`Fox`/`Dolphin`/`Allay` refusent les armures/têtes).
            let mob_index = self.mobs.iter().position(|mob| {
                if mob.discarded {
                    return false;
                }
                let a = mob.aabb();
                let intersects = a.max.x > fx
                    && a.min.x < fx + 1.0
                    && a.max.y > fy
                    && a.min.y < fy + 1.0
                    && a.max.z > fz
                    && a.min.z < fz + 1.0;
                intersects && mob.can_take_dispensed_armor(req.equip_slot)
            });
            if let Some(index) = mob_index {
                self.mobs[index].equip_dispensed_armor(
                    req.equip_slot,
                    req.item,
                    req.meta,
                );
                Self::dispenser_consume_one(req.dispenser, req.slot);
                if req.optional {
                    Self::replace_dispenser_fail_sound(sounds, req.dispenser);
                }
                sounds.push((front, req.equip_sound, 1.0, 1.0));
                continue;
            }
            if !req.optional {
                Self::dispenser_consume_one(req.dispenser, req.slot);
                let ent = crate::world::block_entity::dispenser::make_dispensed_item(
                    req.dispenser,
                    req.facing,
                    req.item,
                    &mut self.rng,
                );
                self.items.push(ent);
            }
        }
    }

    /// Résout les demandes d'équipement de monture (selle, armure de cheval,
    /// tapis de lama, coffre) sur `App::mobs` dans l'AABB du bloc devant.
    /// `Saddle` : toute entité `Saddleable` de Vanilla
    /// (`Saddleable.isSaddleable() && !isSaddled()` : cochon/strider adulte
    /// vivant, équidé apprivoisé adulte, chameau) via
    /// `Mob::is_saddleable`/`is_saddled`/`equip_saddle` ; le son d'équipement
    /// (`entity.pig.saddle`/`entity.strider.saddle`, volume 0,5, pitch 1,0)
    /// est ajouté à `sounds` quand `equip_saddle` en renvoie un (les équidés
    /// le jouent côté tick, leur `equip_saddle` renvoie `None`).
    /// `HorseArmor` : cheval apprivoisé sans armure ; `Carpet` : lama apprivoisé
    /// sans tapis ; `Chest` : âne/mule/lama apprivoisé sans coffre. Succès =
    /// consommation d'un exemplaire ; échec = consommation + éjection par
    /// défaut (`DefaultDispenseItemBehavior`). Le son `dispense` a déjà été
    /// mis en file par le monde dans les deux cas.
    pub(crate) fn resolve_dispenser_mob_equip(
        &mut self,
        requests: Vec<crate::world::block_entity::dispenser::DispenserMobEquipRequest>,
        sounds: &mut Vec<((i32, i32, i32), &'static str, f32, f32)>,
    ) {
        use crate::entity::registry::MobKind;
        use crate::render::entity::variants::LlamaDecor;
        use crate::world::block_entity::dispenser::DispenserMobEquip;
        for req in requests {
            let front = req.front;
            let (fx, fy, fz) = (front.0 as f32, front.1 as f32, front.2 as f32);
            let in_front = |mob: &crate::entity::mob::Mob| -> bool {
                let a = mob.aabb();
                a.max.x > fx
                    && a.min.x < fx + 1.0
                    && a.max.y > fy
                    && a.min.y < fy + 1.0
                    && a.max.z > fz
                    && a.min.z < fz + 1.0
            };
            let success = match req.action {
                DispenserMobEquip::Saddle => {
                    // `DispenseItemBehavior.bootStrap` (SADDLE) :
                    // `getEntitiesOfClass(LivingEntity.class, new AABB(front))`
                    // filtré par `Saddleable.isSaddleable() && !isSaddled()`,
                    // premier résultat équipé (`equipSaddle(BLOCKS)`).
                    let saddle_sound = self
                        .mobs
                        .iter_mut()
                        .find(|mob| {
                            !mob.discarded
                                && mob.is_saddleable()
                                && !mob.is_saddled()
                                && in_front(mob)
                        })
                        .map(|mob| mob.equip_saddle());
                    match saddle_sound {
                        Some(sound) => {
                            if let Some(sound) = sound {
                                sounds.push((front, sound, 0.5, 1.0));
                            }
                            true
                        }
                        None => false,
                    }
                }
                DispenserMobEquip::HorseArmor(armor) => {
                    if let Some(mob) = self.mobs.iter_mut().find(|mob| {
                        !mob.discarded
                            && mob.is_alive()
                            && mob.kind == MobKind::Horse
                            && mob.horse_tamed
                            && mob.variants.horse_armor.is_none()
                            && in_front(mob)
                    }) {
                        mob.variants.horse_armor = Some(armor);
                        true
                    } else {
                        false
                    }
                }
                DispenserMobEquip::Carpet(color) => {
                    if let Some(mob) = self.mobs.iter_mut().find(|mob| {
                        !mob.discarded
                            && mob.is_alive()
                            && matches!(mob.kind, MobKind::Llama | MobKind::TraderLlama)
                            && mob.horse_tamed
                            && !matches!(
                                mob.variants.llama_decor,
                                Some(LlamaDecor::Carpet(_))
                            )
                            && in_front(mob)
                    }) {
                        mob.variants.llama_decor = Some(LlamaDecor::Carpet(color));
                        true
                    } else {
                        false
                    }
                }
                DispenserMobEquip::Chest => {
                    if let Some(mob) = self.mobs.iter_mut().find(|mob| {
                        !mob.discarded
                            && mob.is_alive()
                            && mob.horse_tamed
                            && mob.can_have_horse_chest()
                            && !mob.horse_chest
                            && in_front(mob)
                    }) {
                        mob.horse_chest = true;
                        let slots = mob.horse_storage_slots();
                        if mob.horse_storage.len() != slots {
                            mob.horse_storage.resize(slots, ItemStack::EMPTY);
                        }
                        true
                    } else {
                        false
                    }
                }
            };
            Self::dispenser_consume_one(req.dispenser, req.slot);
            if !success {
                let ent = crate::world::block_entity::dispenser::make_dispensed_item(
                    req.dispenser,
                    req.facing,
                    req.item,
                    &mut self.rng,
                );
                self.items.push(ent);
            }
        }
    }

    /// Applique une vague de générateur : pour chaque position tirée,
    /// `Level.noCollision` (l'AABB du mob n'intersecte aucune forme) puis
    /// plafond `maxNearbyEntities` du même type dans la boîte du spawner
    /// gonflée de `spawnRange` (`BaseSpawner.serverTick`) ; `complete_wave`
    /// reprend le délai si au moins un mob est né.
    fn apply_spawn_wave(&mut self, wave: block_entity::SpawnWave) {
        let spawned_any = self.spawn_wave_mobs(&wave);
        crate::world::block_entity::spawner::complete_wave(wave.pos, spawned_any);
    }

    /// Crée les mobs d'une vague de générateur (bloc ou wagonnet) sans
    /// terminer le délai : retourne `true` si au moins un mob est né.
    /// L'appelant relance le délai du générateur concerné (`complete_wave`
    /// pour un bloc, `SpawnerState::delay` pour `MinecartSpawner`).
    pub(crate) fn spawn_wave_mobs(&mut self, wave: &block_entity::SpawnWave) -> bool {
        let mut spawned_any = false;
        for p in &wave.attempts {
            let mob = Mob::new(wave.kind, Vector3::new(p[0], p[1], p[2]), &mut self.rng);
            if !self.mob_aabb_free(&mob.aabb()) {
                continue; // `Level.noCollision` faux : position sautée
            }
            if self.nearby_mob_count(wave.kind, wave.pos, wave.spawn_range) >= wave.max_nearby {
                break; // plafond atteint : la vague s'arrête (Vanilla : delay)
            }
            self.mobs.push(mob);
            spawned_any = true;
        }
        spawned_any
    }

    /// `Level.noCollision` pour l'AABB d'un mob : aucune forme de collision de
    /// bloc ne l'intersecte.
    fn mob_aabb_free(&self, aabb: &crate::physics::collision::Aabb) -> bool {
        let Ok(world) = self.world.lock() else {
            return false;
        };
        let eps = 1e-5;
        for x in (aabb.min.x - eps).floor() as i32..=(aabb.max.x + eps).floor() as i32 {
            for y in (aabb.min.y - eps).floor() as i32..=(aabb.max.y + eps).floor() as i32 {
                for z in (aabb.min.z - eps).floor() as i32..=(aabb.max.z + eps).floor() as i32 {
                    for b in crate::physics::collision::block_collision_boxes_for_state_at(
                        &world, x, y, z,
                    ) {
                        let block_aabb = crate::physics::collision::Aabb {
                            min: Point3::new(x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]),
                            max: Point3::new(x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]),
                        };
                        if aabb.intersects(&block_aabb) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// Entités **du même type** dans la boîte du spawner (`(x, y, z)` →
    /// `(x+1, y+1, z+1)`) gonflée de `spawn_range` (`maxNearbyEntities`).
    fn nearby_mob_count(
        &self,
        kind: crate::entity::registry::MobKind,
        pos: Pos,
        spawn_range: i32,
    ) -> i32 {
        let r = spawn_range as f32;
        let (x0, y0, z0) = (pos.0 as f32 - r, pos.1 as f32 - r, pos.2 as f32 - r);
        let (x1, y1, z1) = (
            pos.0 as f32 + 1.0 + r,
            pos.1 as f32 + 1.0 + r,
            pos.2 as f32 + 1.0 + r,
        );
        self.mobs
            .iter()
            .filter(|m| {
                !m.is_dead()
                    && m.kind == kind
                    && m.position.x >= x0
                    && m.position.x <= x1
                    && m.position.y >= y0
                    && m.position.y <= y1
                    && m.position.z >= z0
                    && m.position.z <= z1
            })
            .count() as i32
    }

    /// Oublie les block entities sauvegardés dont le bloc a disparu (chunk
    /// chargé). Un coffre est vérifié à sa clé canonique ; chaque type compare
    /// l'id du monde à son prédicat (`BlockEntityKind::matches_block` :
    /// panneau = toutes les essences, feu de camp = `campfire`/`soul_campfire`).
    fn prune_block_entity_registry(&mut self) {
        // Un seul verrou pour lire `(position, type)` (au lieu d'un
        // `registered_positions` + un `kind_at` par position), puis un seul
        // `forget_many` pour retirer les entrées périmées.
        let entries = block_entity::registered_entries();
        if entries.is_empty() {
            return;
        }
        let Ok(world) = self.world.lock() else { return };
        let mut stale: Vec<(i32, i32, i32)> = Vec::new();
        for (pos, kind) in entries {
            let (cx, cz) = (pos.0.div_euclid(16), pos.2.div_euclid(16));
            if !world.chunks.contains_key(&(cx, cz)) {
                continue; // chunk déchargé : on conserve l'état
            }
            let id = world.get_block_world(pos.0, pos.1, pos.2);
            if !kind.matches_block(id) {
                stale.push(pos);
            }
        }
        drop(world);
        if !stale.is_empty() {
            block_entity::forget_many(&stale);
            for pos in stale {
                crate::container::clear_block_entity_meta(pos);
            }
        }
    }

    /// **Drop du contenu à la casse** : retire le block entity de `pos`.
    /// Double coffre : seule la moitié cassée (27 slots) tombe, l'autre
    /// redevient un coffre simple avec son contenu ; tonneau : 27 slots +
    /// butin de structure ; feu de camp : slots + items cuits. Chaque pile
    /// apparaît au centre du bloc (`Block.popResource`).
    ///
    /// `block_id` est l'id du bloc **cassé** (déjà mis à l'air) : la paire de
    /// coffres n'est résolue que pour un vrai coffre, un tonneau voisin d'un
    /// coffre ne le vide jamais.
    ///
    /// À câbler par l'appelant : déjà branché dans `app/gameplay.rs` (casse à
    /// main nue) pour tous les blocs à block entity.
    pub fn drop_contents(&mut self, pos: Pos, block_id: u16) {
        if crate::world::block_entity::jukebox::is_jukebox_block(block_id) {
            // `JukeboxBlockEntity.popOutRecord` : le disque (avec son tag)
            // tombe au-dessus du bloc à la casse et la lecture s'arrête.
            if matches!(
                block_entity::get(pos),
                Some(BlockEntity::Jukebox(_))
            ) {
                if let Some(BlockEntity::Jukebox(state)) = block_entity::take(pos) {
                    if !state.item.is_empty() {
                        if let Some(a) = &mut self.audio {
                            a.stop_jukebox();
                        }
                        let name =
                            crate::minecraft_data::item_name_by_id(state.item.id as u32)
                                .unwrap_or("");
                        let block_id = crate::container::furnace::visual_block(name);
                        let mut ent = crate::entity::ItemEntity::spawn_item(
                            state.item.id,
                            block_id,
                            state.item.count as u32,
                            pos.0,
                            pos.1 + 1,
                            pos.2,
                            &mut self.rng,
                        );
                        ent.meta = state.meta;
                        self.items.push(ent);
                    }
                }
            }
            block_entity::clear_item_meta(pos);
            return;
        }
        if block_entity::shulker_box::is_shulker_box_block(block_id) {
            // `ShulkerBoxBlock.getDrops` (`set_contents`) +
            // `playerWillDestroy` : la boîte tombe avec son contenu dans
            // `BlockEntityTag.Items` (jamais le contenu séparément, aucune
            // condition Silk Touch en 1.20.1). En créatif, seule une boîte
            // **non vide** est déposée (`playerWillDestroy`).
            let (non_empty, meta) = self.take_shulker_box_drop_meta(pos);
            let creative = self.game_mode.is_creative_like();
            if !creative || non_empty {
                let stack = ItemStack::new(block_id, 1);
                self.drop_block_entity_stack_with_meta(pos, stack, meta);
            }
            return;
        }
        let partner = if block_entity::chest::is_chest_block(block_id) {
            self.chest_partner(pos)
        } else {
            None
        };
        self.drop_contents_with_partner(pos, partner);
    }

    /// Retire l'état et les métadonnées d'une boîte de shulker (y compris
    /// l'état vivant d'une fenêtre ouverte, détachée pour éviter toute
    /// résurrection à la fermeture), tire une éventuelle table de butin puis
    /// construit le `ItemMeta` `BlockEntityTag.Items` + nom personnalisé.
    /// Retourne `(non_vide, meta)` ; `meta` vaut `None` si vide sans nom.
    pub fn take_shulker_box_drop_meta(&mut self, pos: Pos) -> (bool, Option<crate::minecraft_data::ItemMeta>) {
        let open_state = self.container.as_mut().and_then(|c| {
            if c.shulker.is_some() && c.shulker_pos == Some(pos) {
                c.sync_block_entity_meta();
                let state = c.shulker.take();
                c.shulker_pos = None;
                state
            } else {
                None
            }
        });
        let mut state = if let Some(s) = open_state {
            s
        } else {
            match block_entity::take(pos) {
                Some(BlockEntity::ShulkerBox(s)) => s,
                Some(other) => {
                    block_entity::store(pos, other);
                    ShulkerBoxState::new()
                }
                None => ShulkerBoxState::new(),
            }
        };
        if state.loot_table.is_none() {
            if let Some(entry) = block_entity::take_pending_chest_loot_entry(pos) {
                state.loot_table = Some(entry.table);
                state.loot_table_seed = entry.seed;
            }
        }
        let mut rng = self.rng;
        state.unpack_loot_with_luck_at(Some(pos), 0.0, &mut rng);
        self.rng = rng;
        let metas = crate::container::block_entity_meta_at(pos)
            .unwrap_or_else(|| vec![None; SHULKER_BOX_SLOTS]);
        let non_empty = !state.is_empty();
        let meta = block_entity::shulker_box::item_meta_from_state(
            &state,
            &metas,
            |slot| block_entity::raw_item_meta_at(pos, slot),
        );
        let meta = (!meta.is_empty()).then_some(meta);
        // Vide le registre et les tables latérales (aucun item fantôme).
        block_entity::forget(pos);
        (non_empty, meta)
    }

    /// Variante de [`Self::drop_contents`] où la moitié voisine est fournie par
    /// l'appelant : la casse tient déjà le verrou du monde, et `chest_partner`
    /// le reprendrait sur le **même** `Mutex` (interblocage).
    pub fn drop_contents_with_partner(&mut self, pos: Pos, partner: Option<Pos>) {
        // Alambic : sa table latérale dédiée porte les métadonnées complètes
        // (potions personnalisées, bouteilles de verre, `ItemMeta` de
        // l'ingrédient/carburant) ; `drop_at` ne rend que des piles nues.
        // On le draine ici pour que chaque drop conserve son NBT Vanilla.
        if let Some(mut state) = crate::container::brewing::take_state(pos) {
            crate::container::brewing::clear_state(pos);
            crate::world::block_entity::clear_lock_code(pos);
            crate::world::block_entity::clear_item_meta(pos);
            for (stack, meta) in state.drain_with_meta() {
                self.drop_block_entity_stack_with_meta(pos, stack, meta);
            }
            return;
        }
        let open_shulker = self
            .container
            .as_ref()
            .is_some_and(|c| c.shulker.is_some() && c.shulker_pos == Some(pos));
        if open_shulker || matches!(block_entity::get(pos), Some(BlockEntity::ShulkerBox(_))) {
            let block_id = self
                .world
                .try_lock()
                .ok()
                .and_then(|world| {
                    let id = world.get_block_world(pos.0, pos.1, pos.2);
                    block_entity::shulker_box::is_shulker_box_block(id).then_some(id)
                })
                .or_else(|| {
                    // Hors monde chargé / bloc déjà mis à l'air : variante de base.
                    block_entity::shulker_box::shulker_box_block_id()
                });
            if let Some(block_id) = block_id {
                self.drop_contents(pos, block_id);
                return;
            }
        }
        // Écran de lecture ouvert sur un bureau cassé (explosion, commande…) :
        // on referme l'écran, l'état du block entity reste dans le registre
        // pour le drop ci-dessous.
        if crate::ui::screens::lectern::is_open_at(pos) {
            self.close_container();
        }
        // Livre d'un bureau : ses métadonnées vivent dans `LecternState` et
        // `drop_at` ne rend que des piles ; on les capture avant le retrait.
        let lectern_meta = match block_entity::get(pos) {
            Some(BlockEntity::Lectern(l)) => l.meta.clone(),
            _ => None,
        };
        // Si la fenêtre ouverte porte le coffre cassé (explosion, commande,
        // autre joueur…), son état est plus récent que le registre. On le
        // replie **sans verrouiller le monde** (l'appelant de la casse le tient
        // déjà), puis on détache la fenêtre pour qu'une fermeture ultérieure ne
        // réécrive pas un coffre à la position devenue de l'air (contenu
        // dupliqué / block entity fantôme).
        let open_state = self.container.as_ref().and_then(|c| {
            (c.kind == ContainerKind::Chest
                && c.barrel.is_none()
                && c.chest_pos.is_some_and(|p| p == pos || Some(p) == partner))
            .then(|| c.chest)
        });
        if let Some(state) = open_state {
            if let Some(c) = self.container.as_ref() {
                c.sync_block_entity_meta();
            }
            block_entity::store_chest(pos, partner, state);
            if let Some(c) = self.container.as_mut() {
                c.chest = ChestState::single();
                c.chest_pos = None;
            }
        }
        // Même règle pour un **tonneau ouvert** : l'état vivant est dans la
        // fenêtre, pas dans le registre. On le replie avant `drop_at` puis on
        // détache la fenêtre (aucune résurrection à la fermeture).
        let open_barrel = self.container.as_ref().and_then(|c| {
            (c.barrel.is_some() && c.barrel_pos == Some(pos))
                .then(|| c.barrel)
                .flatten()
        });
        if let Some(state) = open_barrel {
            if let Some(c) = self.container.as_ref() {
                c.sync_block_entity_meta();
            }
            block_entity::store(pos, BlockEntity::Barrel(state));
            if let Some(c) = self.container.as_mut() {
                c.barrel = None;
                c.barrel_pos = None;
            }
        }
        // Distributeur/goutteur ouvert : même repli avant `drop_at` et
        // détachement pour éviter toute résurrection à la fermeture.
        let open_dispenser = self.container.as_ref().and_then(|c| {
            (c.kind == ContainerKind::Dispenser && c.dispenser_pos == Some(pos))
                .then(|| c.dispenser)
                .flatten()
        });
        if let Some(state) = open_dispenser {
            if let Some(c) = self.container.as_ref() {
                c.sync_block_entity_meta();
            }
            block_entity::store(pos, BlockEntity::Dispenser(state));
            if let Some(c) = self.container.as_mut() {
                c.dispenser = None;
                c.dispenser_pos = None;
            }
        }
        let drops = block_entity::drop_at_with_meta(pos, partner, &mut self.rng);
        for (stack, meta) in drops {
            let meta = meta.or_else(|| lectern_meta.clone());
            if meta.is_some() {
                self.drop_block_entity_stack_with_meta(pos, stack, meta);
            } else {
                self.drop_block_entity_stack(pos, stack);
            }
        }
        // `drop_at` gère lui-même les métadonnées : pour un double coffre,
        // celles de la moitié survivante sont conservées (et décalées).
    }

    /// Variante de [`Self::drop_block_entity_stack`] conservant les
    /// métadonnées NBT de la pile (livre d'un bureau de lecture cassé).
    pub(crate) fn drop_block_entity_stack_with_meta(
        &mut self,
        pos: Pos,
        stack: ItemStack,
        meta: Option<crate::minecraft_data::ItemMeta>,
    ) {
        if stack.is_empty() {
            return;
        }
        self.drop_block_entity_stack(pos, stack);
        if meta.is_some() {
            if let Some(ent) = self.items.last_mut() {
                ent.meta = meta;
            }
        }
    }

    /// Fait apparaître une pile au centre du bloc `pos` (`Block.popResource` :
    /// jitter ±0.25, vélocité 0.2, `pickupDelay` 10 ticks).
    fn drop_block_entity_stack(&mut self, pos: Pos, stack: ItemStack) {
        if stack.is_empty() {
            return;
        }
        // L'entité porte **l'id d'item** (icône d'item de l'atlas au sol) et
        // l'id de bloc visuel (`ItemEntity`) : pour une pile de bloc, l'item
        // est celui qui pose le bloc (`item_for_block`).
        let (item_id, block_id) = if stack.item {
            let name = crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("");
            (stack.id, crate::container::furnace::visual_block(name))
        } else {
            (
                crate::minecraft_data::item_for_block(stack.id).unwrap_or(stack.id),
                stack.id,
            )
        };
        let ent = ItemEntity::spawn_item(
            item_id,
            block_id,
            stack.count as u32,
            pos.0,
            pos.1,
            pos.2,
            &mut self.rng,
        );
        self.items.push(ent);
    }

    // ───────────────────── Persistance des block entities ────────────────────

    /// Replie l'état du block entity ouvert dans le registre (sans fermer la
    /// fenêtre) — la sauvegarde voit ainsi le contenu affiché.
    pub fn flush_open_block_entity(&mut self) {
        if let Some((pos, be)) = self.container.as_ref().and_then(|c| c.block_entity_state()) {
            block_entity::store(pos, be);
        }
    }

    /// Tous les block entities du monde courant, pour
    /// `saves::write_block_entities` (l'état ouvert est d'abord replié dans le
    /// registre).
    ///
    /// À câbler par l'appelant (hors périmètre) dans `App::save_world`, à côté
    /// de `saves::write_blocks` :
    /// ```ignore
    /// saves::write_block_entities(dir, &self.block_entities_snapshot());
    /// ```
    pub fn block_entities_snapshot(&mut self) -> Vec<saves::SavedBlockEntity> {
        self.flush_open_block_entity();
        let mut list = block_entity::export_all();
        // L'alambic ouvert n'est pas dans le registre générique : sa fenêtre
        // porte l'état (retiré de sa table à l'ouverture). On l'ajoute pour que
        // la sauvegarde voie la progression affichée, sans le remettre dans la
        // table (sinon `tick_all` le tickerait en plus du menu).
        if let Some(c) = &self.container {
            if c.kind == ContainerKind::Brewing {
                if let Some(pos) = c.brewing_pos {
                    list.push(c.brewing.to_saved(pos));
                }
            }
        }
        // Blocs de commande : registre du monde (`World.command_blocks`, hors
        // registre global des block entities) sérialisés dans le même fichier.
        if let Ok(world) = self.world.try_lock() {
            for (pos, data) in &world.command_blocks.blocks {
                list.push(crate::world::command_block::to_saved(*pos, data));
            }
            // Passerelles de l'End (`TheEndGatewayBlockEntity`) : carte du
            // monde `World::end_gateways`, persistée dans le même fichier
            // (`Age`/`ExitPortal`/`ExactTeleport`).
            for (pos, state) in &world.end_gateways {
                list.push(crate::world::block_entity::end_gateway::to_saved(
                    *pos, state,
                ));
            }
        }
        // Ruches/nids : registre dédié (`beehive::hives`, hors registre global).
        list.extend(crate::world::block_entity::beehive::saved_entries());
        list.sort_by_key(|saved| saved.pos);
        list
    }

    /// Remplace le registre par les block entities d'un monde sauvegardé
    /// (`saves::load_block_entities`) — retourne le nombre restauré. À appeler
    /// au chargement d'un monde (`App::finish_world_load`) et à l'arrivée d'un
    /// voyage de dimension.
    pub fn restore_block_entities(&mut self, list: &[saves::SavedBlockEntity]) -> usize {
        let mut regular: Vec<saves::SavedBlockEntity> = Vec::new();
        let mut commands = Vec::new();
        let mut hives = Vec::new();
        let mut gateways = Vec::new();
        for saved in list {
            if let Some((pos, data)) = crate::world::command_block::from_saved(saved) {
                commands.push((pos, data));
            } else if let Some((pos, state)) =
                crate::world::block_entity::beehive::from_saved(saved)
            {
                hives.push((pos, state));
            } else if let Some((pos, state)) =
                crate::world::block_entity::end_gateway::from_saved(saved)
            {
                gateways.push((pos, state));
            } else {
                regular.push(saved.clone());
            }
        }
        let mut restored = block_entity::import_all(&regular);
        crate::world::block_entity::beehive::clear_all();
        for (pos, state) in hives {
            crate::world::block_entity::beehive::store_state(pos, state);
            restored += 1;
        }
        if let Ok(mut world) = self.world.lock() {
            world.command_blocks.clear();
            for (pos, data) in commands {
                world.command_blocks.register(pos, data);
                restored += 1;
            }
            // Passerelles de l'End : les états sauvegardés recouvrent ceux
            // créés à la pose / par la décoration (même position).
            for (pos, state) in gateways {
                world.end_gateways.insert(pos, state);
                restored += 1;
            }
        }
        restored
    }

    /// Enregistre un block entity **par défaut** pour un bloc posé (fourneau,
    /// hopper, générateur, feu de camp, panneau, coffre, tonneau, boîte de
    /// shulker, bannière, bibliothèque sculptée, pot décoré…) :
    /// `EntityBlock.newBlockEntity` existe dès la pose Vanilla. Le tick des
    /// block entities ne parcourt que le registre, un bloc posé mais jamais
    /// ouvert resterait sinon inerte (ni cuisson ni transfert ni spawn), et
    /// `/data get block` ou un hopper voisin verraient un conteneur absent.
    pub fn register_placed_block_entity(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let id = crate::world::block::block_of_state(state);
        if let Some(kind) = crate::container::furnace::block_kind(id) {
            crate::container::furnace::store_state(
                (x, y, z),
                crate::container::furnace::FurnaceState::new(kind),
            );
        } else if crate::world::block_entity::hopper::is_hopper_block(id) {
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Hopper(
                    crate::world::block_entity::HopperState::default(),
                ),
            );
        } else if crate::world::block_entity::dispenser::is_dispenser_block(id)
            || crate::world::block_entity::dispenser::is_dropper_block(id)
        {
            // Distributeur/goutteur posé : état enregistré pour que les
            // hoppers voisins et la casse voient le block entity sans attendre
            // une première ouverture (`DispenserBlockEntity` existe à la pose).
            let dropper = crate::world::block_entity::dispenser::is_dropper_block(id);
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Dispenser(
                    crate::world::block_entity::DispenserState::new(dropper),
                ),
            );
        } else if crate::world::block_entity::spawner::is_spawner_block(id) {
            // Sans entité (`SpawnData.id` vide) : inerte tant qu'un appelant
            // (`spawner::set_entity`, worldgen, `/setblock` enrichi) ne l'a pas
            // peuplé — documenté dans `world/block_entity/spawner.rs`.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Spawner(
                    crate::world::block_entity::SpawnerState::default(),
                ),
            );
        } else if crate::world::block_entity::campfire::is_campfire_block(id) {
            // `lit` suit la propriété de bloc posée (`CampfireBlock.LIT`).
            let lit = crate::world::block::property(state, "lit") == Some("true");
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Campfire(
                    crate::world::block_entity::CampfireState::new(lit),
                ),
            );
        } else if crate::world::block_entity::beehive::is_beehive_block(id) {
            let mut hive = crate::world::block_entity::beehive::BeehiveState::default();
            hive.honey_level = crate::world::block::property(state, "honey_level")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0)
                .min(crate::entity::mob::BEEHIVE_MAX_HONEY);
            crate::world::block_entity::beehive::store_state(
                crate::world::gen::feature::Pos::new(x, y, z),
                hive,
            );
        } else if crate::world::block_entity::sign::is_sign_block(id)
            || crate::world::block_entity::sign::is_hanging_sign_block(id)
        {
            // Panneau droit/mural ou suspendu : état vide enregistré à la pose
            // (le rendu lit le texte via `sign::state_at` / `front_lines_at`).
            let mut state = crate::world::block_entity::SignState::default();
            state.hanging = crate::world::block_entity::sign::is_hanging_sign_block(id);
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Sign(state),
            );
        } else if crate::world::block_entity::skull::is_skull_block(id) {
            // Crâne/tête : `SkullBlockEntity` existe dès la pose ; le profil
            // et `note_block_sound` éventuels sont recopiés par `place_block`.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Skull(
                    crate::world::block_entity::SkullState::new(),
                ),
            );
        } else if crate::world::block_entity::jukebox::is_jukebox_block(id) {
            // Juke-box : `JukeboxBlock.newBlockEntity` crée un état vide dès
            // la pose (disque et lecture ajoutés par `use_block` / hopper).
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Jukebox(
                    crate::world::block_entity::JukeboxState::new(),
                ),
            );
        } else if crate::world::block_entity::bell::is_bell_block(id) {
            // Cloche : `BellBlock.newBlockEntity` crée l'état transient
            // (balancement/résonance) dès la pose.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Bell(
                    crate::world::block_entity::BellState::new(),
                ),
            );
        } else if crate::world::block_entity::enchanting_table::is_enchanting_table_block(id) {
            // Table d'enchantement : `EnchantmentTableBlock.newBlockEntity`
            // crée l'état (nom personnalisé + animation) dès la pose.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::EnchantingTable(
                    crate::world::block_entity::EnchantingTableState::new(),
                ),
            );
        } else if crate::world::block_entity::jigsaw::is_jigsaw_block(id) {
            // Bloc jigsaw : `JigsawBlock.newBlockEntity` crée l'état (champs
            // `name`/`target`/`pool`/`final_state`/`joint`) dès la pose.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Jigsaw(
                    crate::world::block_entity::JigsawState::new(),
                ),
            );
        } else if crate::minecraft_data::block_name(id) == "brewing_stand" {
            // Alambic : `BrewingStandBlock.newBlockEntity` crée l'état vide
            // dès la pose (progression, fioles, ingrédient, carburant).
            crate::container::brewing::store_state(
                (x, y, z),
                crate::container::brewing::BrewingState::new(),
            );
        } else if crate::world::block_entity::structure::StructureState::is_structure_block(id) {
            // Bloc de structure : mode initial lu sur l'état de bloc
            // (`StructureBlock.MODE`) ; l'auteur est renseigné à l'édition.
            let mode = crate::world::block_entity::structure::StructureState::mode_from_state(state);
            let mut structure = crate::world::block_entity::StructureState::default();
            structure.mode = mode;
            if !self.player_name.is_empty() {
                structure.created_by(&self.player_name);
            }
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Structure(structure),
            );
        } else if crate::world::block_entity::beacon::is_beacon_block(id) {
            // Balise : état par défaut pour que la pyramide/le faisceau soient
            // évalués sans devoir ouvrir l'écran (`BeaconBlock.newBlockEntity`).
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Beacon(
                    crate::world::block_entity::BeaconState::default(),
                ),
            );
        } else if crate::world::block_entity::conduit::is_conduit_block(id) {
            // Conduit : état par défaut (`ConduitBlock.newBlockEntity`) ; la
            // structure est recalculée au tick suivant.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Conduit(
                    crate::world::block_entity::ConduitState::default(),
                ),
            );
        } else if crate::world::block_entity::lectern::is_block(id) {
            // Bureau de lecture : `LecternBlock.newBlockEntity` crée un état
            // vide dès la pose (comparateur, pose de livre, casse).
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Lectern(
                    crate::world::block_entity::LecternState::new(),
                ),
            );
        } else if crate::world::block_entity::brushable::is_brushable_block(id) {
            // Bloc suspect posé par le joueur : aucune `LootTable` par défaut
            // (Vanilla `BlockItem` ne porte pas de NBT) ; le brossage
            // transformera le bloc en `sand`/`gravel` sans drop.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Brushable(
                    crate::world::block_entity::BrushableState::new(),
                ),
            );
        } else if crate::world::block_entity::chiseled_bookshelf::is_block(id) {
            // `ChiseledBookShelfBlock.newBlockEntity` : six slots vides et
            // `last_interacted_slot = -1` dès la pose (comparateur/hopper).
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::ChiseledBookShelf(
                    crate::world::block_entity::ChiseledBookShelfState::new(),
                ),
            );
        } else if crate::world::block_entity::decorated_pot::is_block(id) {
            // `DecoratedPotBlock.newBlockEntity` : pot en briques par défaut.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::DecoratedPot(
                    crate::world::block_entity::PotDecorations::bricks(),
                ),
            );
        } else if crate::world::block_entity::banner::is_banner_block(id) {
            // `BannerBlock.newBlockEntity` : bannière sans motif, couleur de
            // base lue sur l'état de bloc.
            if let Some(base_color) =
                crate::world::block_entity::banner::base_color_of_block(id)
            {
                crate::world::block_entity::store(
                    (x, y, z),
                    crate::world::block_entity::BlockEntity::Banner(
                        crate::world::block_entity::BannerState::new(base_color),
                    ),
                );
            }
        } else if matches!(
            crate::minecraft_data::block_name(id),
            "chest" | "trapped_chest"
        ) {
            // `ChestBlock.newBlockEntity` : coffre simple vide (la fusion en
            // double coffre est résolue par `ChestBlock.updateShape`).
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Chest(
                    crate::world::block_entity::ChestState::single(),
                ),
            );
        } else if crate::minecraft_data::block_name(id) == "barrel" {
            // `BarrelBlock.newBlockEntity` : 27 slots vides dès la pose.
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Barrel(
                    crate::world::block_entity::BarrelState::single(),
                ),
            );
        } else if crate::minecraft_data::block_name(id).ends_with("shulker_box") {
            // `ShulkerBoxBlock.newBlockEntity` : boîte vide (couleur portée par
            // l'état de bloc et le rendu, pas par l'état du block entity).
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::ShulkerBox(
                    crate::world::block_entity::ShulkerBoxState::new(),
                ),
            );
        } else if crate::world::block_entity::bed::is_bed_block(id) {
            let color = crate::world::block_entity::bed::color_from_block_id(id).unwrap_or(0);
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Bed(
                    crate::world::block_entity::BedState::new(color),
                ),
            );
        } else if crate::world::block_entity::comparator::is_comparator_block(id) {
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::Comparator(
                    crate::world::block_entity::ComparatorState::new(),
                ),
            );
        } else if crate::world::block_entity::markers::is_daylight_detector_block(id) {
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::DaylightDetector(
                    crate::world::block_entity::DaylightDetectorState::new(),
                ),
            );
        } else if crate::world::block_entity::markers::is_end_portal_block(id) {
            crate::world::block_entity::store(
                (x, y, z),
                crate::world::block_entity::BlockEntity::EndPortal(
                    crate::world::block_entity::EndPortalState::new(),
                ),
            );
        }
    }

    /// Gère un clic souris dans une fenêtre de conteneur (équivalent `SlotClicked`).
    ///
    /// · slot : clic gauche/droit (`ClickType.PICKUP`) ou **shift-clic**
    ///   (transfert rapide, `quickMoveStack` — le shift est lu dans l'état
    ///   clavier, comme `AbstractContainerScreen.hasShiftDown`) ;
    /// · **hors de la fenêtre** avec un item porté : le jette (`slotId -999`) —
    ///   gauche = toute la pile, droite = un item.
    ///
    /// À câbler par l'appelant (hors périmètre) : `app/events.rs` doit router
    /// `GameState::Furnace` vers cette fonction, à côté de
    /// `GameState::Inventory | GameState::Crafting` :
    /// ```ignore
    /// GameState::Inventory | GameState::Crafting | GameState::Furnace => {
    ///     if *button == MouseButton::Left || *button == MouseButton::Right {
    ///         self.on_container_click(mx, my, *button == MouseButton::Right);
    ///     }
    /// }
    /// ```
    pub fn on_container_click(&mut self, mx: f32, my: f32, right: bool) {
        let shift = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
            || self.input_state.is_key_pressed(KeyCode::ShiftRight);
        self.on_container_click_full(mx, my, right, shift);
    }

    /// Molette sur une fenêtre de conteneur ouverte. Le commerce de villageois
    /// défile sa liste (7 offres visibles) ; les autres fenêtres retournent
    /// `false` (la molette reste à la hotbar / au livre).
    pub fn on_container_scroll(&mut self, delta: f32) -> bool {
        if self
            .container
            .as_ref()
            .is_some_and(|c| c.merchant.is_some())
        {
            return self
                .container
                .as_mut()
                .is_some_and(|c| c.merchant_scroll_by(-(delta.signum() as i32)));
        }
        if self
            .container
            .as_ref()
            .is_some_and(|c| c.kind == ContainerKind::Loom)
        {
            return self
                .container
                .as_mut()
                .is_some_and(|c| c.loom_scroll(delta));
        }
        false
    }

    /// Variante explicite du clic (shift fourni : tests / appelants qui n'ont
    /// pas l'état clavier).
    ///
    /// Le livre de recettes, ouvert, recouvre le fond du conteneur sur les
    /// écrans étroits : ses clics sont d'abord résolus par [`menu::book_click`]
    /// puis par le bouton livre (`AbstractRecipeBookScreen`), avant les slots.
    pub fn on_container_click_full(&mut self, mx: f32, my: f32, right: bool, shift: bool) {
        // L'inventaire créatif a sa propre résolution de clic (onglets,
        // recherche, grille, poubelle) — avant la géométrie des conteneurs.
        if self.creative_open() {
            self.on_creative_click_full(mx, my, right, shift);
            return;
        }
        // Éditeur de livre (`BookEditScreen`) : boutons, pages et curseur
        // dédiés.
        if crate::ui::screens::book::editor_open() {
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let shift = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
                || self.input_state.is_key_pressed(KeyCode::ShiftRight);
            let action = if right {
                crate::ui::screens::book::BookEditAction::Consumed
            } else {
                crate::ui::screens::book::click(mx, my, sw as f32, sh as f32, scale, shift)
            };
            self.handle_book_edit_action(action);
            return;
        }
        // Écran de lecture du bureau de lecture (`LecternScreen`) : écran
        // dédié avec sa propre géométrie ; seuls les boutons réagissent au
        // clic gauche (comme `AbstractWidget.mouseClicked`).
        if crate::ui::screens::lectern::is_open() {
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let action = if right {
                None
            } else {
                crate::ui::screens::lectern::hit_action(
                    mx,
                    my,
                    sw as f32,
                    sh as f32,
                    scale,
                )
            };
            self.handle_lectern_click(action);
            return;
        }
        // Écran d'édition du bloc de commande (`CommandBlockEditScreen`) :
        // widgets et champs dédiés.
        if crate::ui::screens::command_block::editor_open() {
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let action = if right {
                crate::ui::screens::command_block::CommandBlockAction::Consumed
            } else {
                crate::ui::screens::command_block::click_mod(
                    mx,
                    my,
                    sw as f32,
                    sh as f32,
                    scale,
                    shift,
                )
            };
            self.handle_command_block_action(action);
            return;
        }
        // Écran d'édition jigsaw (`JigsawBlockEditScreen`).
        if crate::ui::screens::jigsaw::editor_open() {
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let action = if right {
                crate::ui::screens::jigsaw::JigsawAction::Consumed
            } else {
                crate::ui::screens::jigsaw::click_mod(
                    mx,
                    my,
                    sw as f32,
                    sh as f32,
                    scale,
                    shift,
                )
            };
            self.handle_jigsaw_action(action);
            return;
        }
        // L'écran du bloc de structure a sa propre géométrie Vanilla.
        if crate::ui::screens::structure::editor_open() {
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let action = crate::ui::screens::structure::click(
                mx,
                my,
                sw as f32,
                sh as f32,
                scale,
            );
            self.handle_structure_action(action);
            return;
        }
        // L'écran de saisie du panneau a sa propre géométrie (4 lignes + Done).
        if self.container.as_ref().is_some_and(|c| c.sign_editor()) {
            self.on_sign_click(mx, my);
            return;
        }
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let (swf, shf) = (sw as f32, sh as f32);
        let inside =
            |r: [f32; 4]| mx >= r[0] && mx <= r[0] + r[2] && my >= r[1] && my <= r[1] + r[3];

        // Phase 1 (emprunts immuables) : layout, livre, action éventuelle.
        let (layout, book_action, kind) = {
            let Some(c) = &self.container else { return };
            let layout = menu::container_layout_with_horse_columns(
                c.kind,
                c.chest_double(),
                c.horse.as_ref().is_some_and(|h| h.has_chest),
                c.horse
                    .as_ref()
                    .map(|h| h.columns)
                    .unwrap_or(crate::world::vehicle::HORSE_CHEST_COLUMNS),
                swf,
                shf,
                scale,
            );
            let book_ui = menu::container_book_ui(c.kind, layout.panel[0], swf, shf, scale);
            let action = match &book_ui {
                Some(ui) if inside(ui.button) => menu::BookClick::ToggleBook,
                Some(ui) if ui.open => {
                    match recipe_book::view(c.kind, &self.inventory, &c.grid, c.dim()) {
                        Some(view) => menu::book_click(&view, ui, (mx, my), shift),
                        None => menu::BookClick::None,
                    }
                }
                _ => menu::BookClick::None,
            };
            (layout, action, c.kind)
        };
        let book_type = RecipeBookType::for_container(kind);
        match book_action {
            menu::BookClick::None => {}
            menu::BookClick::Consume => return,
            menu::BookClick::ToggleBook => {
                if let Some(bt) = book_type {
                    recipe_book::toggle_open(bt);
                }
                return;
            }
            menu::BookClick::ToggleFilter => {
                if let Some(bt) = book_type {
                    recipe_book::toggle_filter(bt);
                }
                return;
            }
            menu::BookClick::SelectTab(tab) => {
                if let Some(bt) = book_type {
                    recipe_book::set_selected_tab(bt, tab);
                }
                return;
            }
            menu::BookClick::SetPage(page) => {
                if let Some(bt) = book_type {
                    recipe_book::set_page(bt, page);
                }
                // `PageButton.playDownSound` → `item.book.page_turn`.
                if let Some(a) = &mut self.audio {
                    a.play_ui(crate::audio::SoundEvent::BookPageTurn);
                }
                return;
            }
            menu::BookClick::FocusSearch(focused) => {
                recipe_book::set_search_focused(focused);
                return;
            }
            menu::BookClick::Place(recipe, max) => {
                self.recipe_book_place(recipe, max);
                return;
            }
        }

        // Métier à tisser : piste de défilement (`LoomScreen.mouseClicked`,
        // x=119, y=9, 12×56) avant les cases de motifs.
        if kind == ContainerKind::Loom {
            let track = [
                layout.panel[0] + 119.0 * scale,
                layout.panel[1] + 9.0 * scale,
                12.0 * scale,
                56.0 * scale,
            ];
            if inside(track) {
                let j = layout.panel[1] + 13.0 * scale;
                let fraction =
                    ((my - j - 7.5 * scale) / (41.0 * scale)).clamp(0.0, 1.0);
                if let Some(c) = &mut self.container {
                    c.loom_scroll_to_fraction(fraction);
                }
                return;
            }
        }

        let picked = layout
            .slots
            .iter()
            .find(|gs| inside(menu::slot_hit_rect(gs.rect)))
            .map(|gs| gs.slot);

        // Villageois : clic sur la piste de défilement (`MerchantScreen.mouseClicked`
        // → `isDragging = true`) avant les slots (la piste est hors des slots).
        if kind == ContainerKind::Villager {
            if let Some(sprites) = &layout.merchant_sprites {
                let track = [
                    sprites.scrollbar_track[0] - 2.0 * scale,
                    sprites.scrollbar_track[1],
                    sprites.scrollbar_track[2] + 4.0 * scale,
                    sprites.scrollbar_track[3],
                ];
                if inside(track) {
                    let max = self
                        .container
                        .as_ref()
                        .and_then(|c| c.merchant.as_ref())
                        .map(|m| m.max_scroll())
                        .unwrap_or(0);
                    if max > 0 {
                        let fraction = ((my - track[1] - 13.5 * scale)
                            / (track[3] - 27.0 * scale).max(1.0))
                        .clamp(0.0, 1.0);
                        if let Some(c) = &mut self.container {
                            if let Some(m) = &mut c.merchant {
                                m.scroll_to_fraction(fraction);
                            }
                        }
                    }
                    return;
                }
            }
        }

        if let Some(slot) = picked {
            // `AbstractContainerScreen.mouseClicked` ignore les slots inactifs
            // (`slot.isActive()`) : selle/armure de cheval selon les drapeaux.
            if self
                .container
                .as_ref()
                .is_some_and(|c| !menu::slot_active(c, slot))
            {
                return;
            }
            // Balise : les boutons Done/Cancel ferment la fenêtre et écrivent
            // le block entity (`BeaconScreen.BeaconConfirmButton.onPress`).
            match slot {
                SlotRef::BeaconCancel => {
                    self.close_container();
                    return;
                }
                SlotRef::BeaconConfirm => {
                    self.beacon_confirm();
                    return;
                }
                // Boutons d'effets : widgets Vanilla, actifs quel que soit
                // l'item porté (traités avant les slots).
                SlotRef::BeaconEffect(..) | SlotRef::BeaconUpgrade => {
                    if let Some(c) = &mut self.container {
                        c.click(slot, right, &mut self.inventory);
                    }
                    return;
                }
                _ => {}
            }
            // Les lignes de la liste sont indexées relativement au défilement ;
            // `MerchantScreen.postButtonClick` ajoute `scrollOff`.
            let slot = match slot {
                SlotRef::VillagerOffer(row) => {
                    let scroll = self
                        .container
                        .as_ref()
                        .and_then(|c| c.merchant.as_ref())
                        .map(|m| m.scroll)
                        .unwrap_or(0);
                    SlotRef::VillagerOffer(scroll + row)
                }
                other => other,
            };
            let before_level = self.worlds.experience.level;
            let before = self.container_advancement_snapshot();
            // Double-clic (`PICKUP_ALL`) : même slot + même bouton en moins de
            // 250 ms (`AbstractContainerScreen.doubleclick`).
            let double = self
                .container
                .as_mut()
                .is_some_and(|c| c.note_click(slot, right));
            if shift
                && slot == SlotRef::VillagerResult
                && self
                    .container
                    .as_ref()
                    .is_some_and(|c| c.cursor.is_empty() && c.merchant.is_some())
            {
                if let Some(c) = &mut self.container {
                    let _ = c.take_skip_release();
                    c.quick_craft_cancel();
                }
                let _ = self.quick_move_merchant_result_with_meta();
                self.finish_container_action(before_level, &before, Some(slot));
                return;
            }
            let deferred = {
                let Some(c) = &mut self.container else { return };
                // Un nouvel appui invalide toujours le `skipNextRelease` d'un
                // clic précédent (le relâchement a eu lieu entre les deux).
                let _ = c.take_skip_release();
                if shift && c.cursor.is_empty() {
                    // `QUICK_MOVE` : joué immédiatement, mais seulement main
                    // vide. Avec un curseur non vide, Vanilla ignore Shift et
                    // démarre `QUICK_CRAFT` (`AbstractContainerScreen`).
                    c.quick_craft_cancel();
                    c.quick_move(slot, &mut self.inventory);
                    false
                } else if double && !right && !c.cursor.is_empty() {
                    // `AbstractContainerScreen.mouseReleased` : le PICKUP_ALL
                    // est joué au **relâchement**, pas à l'appui. On arme
                    // l'action et on ne touche pas aux slots maintenant.
                    c.quick_craft_cancel();
                    c.set_pending_pickup_all(slot);
                    true
                } else if c.cursor.is_empty() {
                    // Clic normal avec main vide : joué à l'appui
                    // (`AbstractContainerScreen.mouseClicked`).
                    c.quick_craft_cancel();
                    c.click(slot, right, &mut self.inventory);
                    c.mark_skip_release();
                    false
                } else {
                    // Curseur non vide : le clic est différé au relâchement,
                    // pour laisser la place au glisser `QUICK_CRAFT`.
                    c.begin_quick_craft(slot, right, &mut self.inventory);
                    true
                }
            };
            if deferred {
                return;
            }
            self.finish_container_action(before_level, &before, Some(slot));
        } else if !inside(layout.panel) {
            // Hors de la fenêtre : jette l'item porté (`slotId -999`), NBT
            // conservé sur l'entité au sol.
            if let Some(c) = &mut self.container {
                c.quick_craft_cancel();
            }
            self.drop_cursor_with_meta(right);
        } else if let Some(c) = &mut self.container {
            // Clic hors slot mais dans la fenêtre : Vanilla enregistre
            // `slotId -999`, donc le prochain clic sur un slot n'est jamais un
            // double-clic.
            c.reset_click_tracking();
        }
    }

    /// Graine d'enchantement du joueur (`Player.XpSeed`), initialisée au
    /// chargement ou à la première utilisation si absente/nulle
    /// (`Player.readAdditionalSaveData` : `XpSeed == 0` → tirage).
    ///
    /// Écart documenté : le tirage initial est dérivé de la graine du monde
    /// et de l'expérience plutôt que d'un `RandomSource` non persisté.
    fn ensure_enchantment_seed(&mut self) -> i32 {
        if let Some(seed) = self.worlds.xp_seed.filter(|seed| *seed != 0) {
            return seed;
        }
        let world_seed = self
            .world
            .lock()
            .map(|world| world.generator.seed() as i64)
            .unwrap_or(0);
        let seed = crate::container::enchanting::next_enchantment_seed(
            world_seed,
            (self.worlds.experience.total as i64) ^ (self.worlds.experience.level as i64),
        );
        self.worlds.xp_seed = Some(seed);
        seed
    }

    /// Synchronise la table d'enchantement ouverte après une action :
    ///   · `EnchantmentMenu.slotsChanged` recompte les bibliothèques du monde
    ///     et régénère les offres dès que l'item ou le lapis change ;
    ///   · `Player.onEnchantmentPerformed` tire une nouvelle graine joueur
    ///     (`XpSeed`, persistée) après une offre appliquée.
    fn sync_enchanting_after_action(&mut self, before: &ContainerAdvancementSnapshot) {
        let Some(c) = self.container.as_ref() else {
            return;
        };
        if c.kind != crate::container::ContainerKind::Enchanting {
            return;
        }
        let applied = c.enchanting.applied.len() > before.enchant_applied;
        let slots_changed = c.enchanting.item != before.enchant_item
            || c.enchanting.item_meta != before.enchant_item_meta
            || c.enchanting.lapis != before.enchant_lapis;
        if !applied && !slots_changed {
            return;
        }
        if applied {
            // `EnchantmentMenu.clickMenuButton` : `Stats.ENCHANT_ITEM`.
            crate::statistics::stats().add_enchant_item();
        }
        let pos = c.enchanting_pos;
        let prev_seed = before.enchant_seed;
        let new_seed = if applied {
            let salt = (self.worlds.experience.total as i64)
                ^ (self.worlds.experience.level as i64)
                ^ pos
                    .map(|(x, _, z)| ((x as i64) << 32) ^ (z as i64 & 0xFFFF_FFFF))
                    .unwrap_or(0);
            let seed = crate::container::enchanting::next_enchantment_seed(prev_seed, salt);
            self.worlds.xp_seed = Some(seed);
            Some(seed)
        } else {
            None
        };
        let bookshelves = pos.map(|p| self.count_bookshelves(p)).unwrap_or(0);
        if let Some(c) = self.container.as_mut() {
            if let Some(seed) = new_seed {
                c.enchanting.set_seed(seed as i64);
            }
            c.enchanting.set_bookshelves(bookshelves);
        }
    }

    /// Effets communs après une action de conteneur (niveaux d'enclume /
    /// enchantement, XP de fonte, advancements).
    fn finish_container_action(
        &mut self,
        before_level: i32,
        before: &ContainerAdvancementSnapshot,
        slot: Option<SlotRef>,
    ) {
        self.play_pending_bundle_sound();
        let new_level = self.container.as_ref().map(|c| c.levels).unwrap_or(0);
        // Enclume / enchantement : les niveaux débités dans la station sont
        // reportés sur l'expérience du joueur (progression préservée).
        if new_level < before_level {
            self.worlds.experience.add_points(
                crate::entity::experience::Experience::total_xp_for_level(new_level)
                    - crate::entity::experience::Experience::total_xp_for_level(before_level),
            );
        }
        self.sync_enchanting_after_action(before);
        // Restes de recette non rangés (inventaire plein) : `ResultSlot.onTake`
        // → `player.drop(remainder, false)`.
        let craft_overflow = self
            .container
            .as_mut()
            .map(|c| c.take_craft_overflow())
            .unwrap_or_default();
        for (stack, meta) in craft_overflow {
            self.drop_stack_with_meta(stack, meta);
        }
        // Fonte : expérience accumulée versée à la prise du résultat.
        self.drain_container_xp();
        // NBT de l'offre du marchand (enchantements, potion, carte au trésor)
        // appliqué à la pile vendue.
        self.apply_merchant_trade_meta(before);
        // Sons des stations (sélection de recette/motif, retrait du résultat,
        // utilisation de la table d'enchantement).
        self.play_container_action_sounds(before, slot);
        // Enclume : `AnvilMenu.onTake` → usure 12 % (`AnvilBlock.damage`) et
        // sons de niveau 1029/1030.
        self.apply_anvil_take_effects(before, slot);
        // `villager_trade` / `enchanted_item` : uniquement si l'action a
        // réellement consommé une offre ou retiré le résultat.
        self.apply_container_advancements(before, slot);
    }

    /// Joue le son de sac (`item.bundle.insert` / `item.bundle.remove_one`)
    /// mis en file par `Container::try_bundle_override` : `Entity.playSound`
    /// au joueur, volume 0.8, pitch `0.8 + rand(0..1) × 0.4`.
    fn play_pending_bundle_sound(&mut self) {
        let sound = self
            .container
            .as_mut()
            .and_then(|c| c.pending_bundle_sound.take());
        let Some(sound) = sound else { return };
        let Some(player) = self.player else { return };
        let pitch = 0.8 + crate::entity::rand01(&mut self.rng) * 0.4;
        if let Some(a) = &mut self.audio {
            a.play_named(
                sound,
                crate::audio::SoundCategory::Player,
                [player.position.x, player.position.y, player.position.z],
                0.8,
                pitch,
            );
        }
    }

    /// Sons Vanilla émis par une action de station réussie :
    ///   · `ui.stonecutter.select_recipe` / `ui.loom.select_pattern` (relatifs,
    ///     `SimpleSoundInstance.forUI` volume 0.25) ;
    ///   · `ui.{stonecutter,loom,cartography_table}.take_result` (spatialisés
    ///     au bloc, volume 1.0, seulement si le résultat a été déplacé) ;
    ///   · `block.enchantment_table.use` à l'application d'une offre.
    fn play_container_action_sounds(
        &mut self,
        before: &ContainerAdvancementSnapshot,
        slot: Option<SlotRef>,
    ) {
        let Some(slot) = slot else { return };
        let moved = self
            .container
            .as_ref()
            .is_some_and(|c| c.cursor != before.cursor)
            || before.inventory.as_slice() != self.inventory.slots;
        let (ui_event, block_event) = {
            let Some(c) = &self.container else {
                return;
            };
            let mut ui_event = None;
            let mut block_event: Option<(crate::audio::SoundEvent, [f32; 3])> = None;
            match slot {
                SlotRef::StonecutterRecipe(i) if i < before.stonecutter_recipes => {
                    ui_event = Some(crate::audio::SoundEvent::UiStonecutterSelectRecipe);
                }
                SlotRef::LoomPattern(i) if i < before.loom_selectable => {
                    ui_event = Some(crate::audio::SoundEvent::UiLoomSelectPattern);
                }
                SlotRef::EnchantOffer(_)
                    if c.enchanting.applied.len() > before.enchant_applied =>
                {
                    if let Some(pos) = c.enchanting_pos {
                        block_event = Some((
                            crate::audio::SoundEvent::EnchantmentTableUse,
                            Self::block_center(pos),
                        ));
                    }
                }
                SlotRef::StonecutterResult if moved => {
                    if let Some(pos) = c.stonecutter_pos {
                        block_event = Some((
                            crate::audio::SoundEvent::UiStonecutterTakeResult,
                            Self::block_center(pos),
                        ));
                    }
                }
                SlotRef::Loom(3) if moved => {
                    if let Some(pos) = c.loom_pos {
                        block_event = Some((
                            crate::audio::SoundEvent::UiLoomTakeResult,
                            Self::block_center(pos),
                        ));
                    }
                }
                SlotRef::Cartography(2) if moved => {
                    if let Some(pos) = c.cartography_pos {
                        block_event = Some((
                            crate::audio::SoundEvent::UiCartographyTableTakeResult,
                            Self::block_center(pos),
                        ));
                    }
                }
                _ => {}
            }
            (ui_event, block_event)
        };
        if let Some(a) = &mut self.audio {
            if let Some(ev) = ui_event {
                a.play_ui(ev);
            }
            if let Some((ev, pos)) = block_event {
                a.play_at(ev, pos);
            }
        }
    }

    /// `AnvilMenu.onTake` : à la prise effective d'un résultat (curseur ou
    /// inventaire modifié), hors créatif, 12 % de chance de dégrader
    /// l'enclume (`anvil` → `chipped_anvil` → `damaged_anvil` → air) en
    /// conservant `facing` ; joue `block.anvil.use` (`levelEvent 1030`) ou
    /// `block.anvil.destroy` (`levelEvent 1029`) au centre du bloc.
    fn apply_anvil_take_effects(
        &mut self,
        before: &ContainerAdvancementSnapshot,
        slot: Option<SlotRef>,
    ) {
        if slot != Some(SlotRef::AnvilResult) {
            return;
        }
        let Some(c) = self.container.as_ref() else {
            return;
        };
        if c.kind != ContainerKind::Anvil {
            return;
        }
        let moved = c.cursor != before.cursor
            || before.inventory.as_slice() != self.inventory.slots;
        if before.anvil_result.is_none() || !moved {
            return;
        }
        let Some(pos) = c.anvil_pos else { return };
        let creative = c.anvil.creative;
        let degrade = !creative
            && crate::entity::rand01(&mut self.rng)
                < crate::container::anvil::ANVIL_DEGRADE_CHANCE;
        let mut event = crate::audio::SoundEvent::AnvilUse;
        let mut remesh = None;
        if degrade {
            let mut broke = false;
            let mut changed = false;
            if let Ok(mut world) = self.world.lock() {
                let state = world.get_state_world(pos.0, pos.1, pos.2);
                let block = crate::world::block::block_of_state(state);
                let name = crate::minecraft_data::block_name(block);
                let damage = crate::container::anvil::damage_anvil(name);
                match damage {
                    crate::container::anvil::AnvilDamage::Chipped
                    | crate::container::anvil::AnvilDamage::Damaged => {
                        let next_name = damage.next_block().unwrap_or(name);
                        if let Some(target) = crate::minecraft_data::id_by_name(next_name) {
                            let facing =
                                crate::world::block::property(state, "facing").unwrap_or("north");
                            let next_state =
                                crate::world::block::state_with(target, &[("facing", facing)])
                                    .unwrap_or_else(|| crate::world::block::default_state(target));
                            world.set_state_world(pos.0, pos.1, pos.2, next_state);
                            changed = true;
                        }
                    }
                    crate::container::anvil::AnvilDamage::Broken => {
                        world.set_state_world(
                            pos.0,
                            pos.1,
                            pos.2,
                            crate::world::chunk::BLOCK_AIR,
                        );
                        changed = true;
                        broke = true;
                    }
                    crate::container::anvil::AnvilDamage::NotAnvil => {}
                }
            }
            if broke {
                event = crate::audio::SoundEvent::AnvilDestroy;
            }
            if changed {
                remesh = Some((pos.0, pos.2));
            }
        }
        if let Some((x, z)) = remesh {
            self.request_remesh(x, z);
        }
        if let Some(a) = &mut self.audio {
            a.play_at(event, Self::block_center(pos));
        }
    }

    // ─────────────────── Glisser / relâchement / molette ────────────────────

    /// Slot sous la souris dans la fenêtre de conteneur ouverte (hors
    /// picker créatif et éditeur de panneau), avec l'offset de défilement des
    /// offres du marchand.
    fn container_slot_at(&self, mx: f32, my: f32) -> Option<SlotRef> {
        let c = self.container.as_ref()?;
        if c.creative.is_some() || c.sign_editor() {
            return None;
        }
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let layout = menu::container_layout_with_horse_columns(
            c.kind,
            c.chest_double(),
            c.horse.as_ref().is_some_and(|h| h.has_chest),
            c.horse
                .as_ref()
                .map(|h| h.columns)
                .unwrap_or(crate::world::vehicle::HORSE_CHEST_COLUMNS),
            sw as f32,
            sh as f32,
            scale,
        );
        // Le livre ouvert recouvre les slots : le glisser ne peint pas dessous.
        if let Some(ui) =
            menu::container_book_ui(c.kind, layout.panel[0], sw as f32, sh as f32, scale)
        {
            let over_book = crate::ui::hit(ui.geometry.panel, mx, my)
                || ui.geometry.tabs.iter().any(|r| crate::ui::hit(*r, mx, my))
                || crate::ui::hit(ui.button, mx, my);
            if ui.open && over_book {
                return None;
            }
        }
        let slot = layout
            .slots
            .iter()
            .find(|gs| {
                crate::ui::hit(menu::slot_hit_rect(gs.rect), mx, my)
                    && menu::slot_active(c, gs.slot)
            })
            .map(|gs| gs.slot)?;
        match slot {
            SlotRef::VillagerOffer(row) => {
                let scroll = c.merchant.as_ref().map(|m| m.scroll).unwrap_or(0);
                Some(SlotRef::VillagerOffer(scroll + row))
            }
            other => Some(other),
        }
    }

    /// Slot joueur sous la souris dans l'inventaire créatif (`Player` seulement,
    /// la grille du picker n'est pas un slot de menu).
    fn creative_player_slot_at(&self, mx: f32, my: f32) -> Option<SlotRef> {
        let c = self.container.as_ref()?;
        let state = c.creative.as_ref()?;
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let layout = menu::creative::creative_layout(
            state.tab,
            !state.search.is_empty(),
            sw as f32 / scale,
            sh as f32 / scale,
            scale,
        );
        match menu::creative::hit_slot(&layout, (mx, my)) {
            Some(menu::creative::CreativeSlotRef::Player(index)) => Some(SlotRef::Player(index)),
            _ => None,
        }
    }

    /// CursorMove pendant un glisser : peint le slot survolé
    /// (`AbstractContainerScreen.mouseDragged` → `QUICK_CRAFT` continue).
    pub fn on_container_drag(&mut self, mx: f32, my: f32) {
        let active = self
            .container
            .as_ref()
            .is_some_and(|c| c.quick_craft_active());
        if !active {
            return;
        }
        let slot = if self.creative_open() {
            self.creative_player_slot_at(mx, my)
        } else {
            self.container_slot_at(mx, my)
        };
        if let Some(slot) = slot {
            if let Some(c) = &mut self.container {
                c.quick_craft_add(slot, &mut self.inventory);
            }
        }
    }

    /// Relâchement du bouton dans une fenêtre : termine le glisser
    /// (`QuickCraftToSlots`) ou joue le clic différé (curseur non vide).
    pub fn on_container_release(&mut self, mx: f32, my: f32, right: bool) {
        let Some(c) = &self.container else { return };
        if c.sign_editor() {
            return;
        }
        let before_level = self.worlds.experience.level;
        let before = self.container_advancement_snapshot();
        let hovered = if self.creative_open() {
            self.creative_player_slot_at(mx, my)
        } else {
            self.container_slot_at(mx, my)
        };
        let inside_panel = self.container_panel_contains(mx, my);
        // Un glisser ouvert au relâchement peut jeter le curseur hors fenêtre
        // (`slotId -999`) ; un clic sur un bouton du livre ne jette jamais.
        let was_dragging = self
            .container
            .as_ref()
            .is_some_and(|c| c.quick_craft_active());
        let mut acted_slot = hovered;
        let mut skipped = false;
        let acted = {
            let Some(c) = &mut self.container else { return };
            // Bouton relâché différent de celui du glisser : annulation
            // (`AbstractContainerScreen.mouseReleased`).
            if c.quick_craft_active()
                && c.quick_craft_mode()
                    .is_some_and(|mode| (mode == crate::container::QuickCraftMode::One) != right)
            {
                c.quick_craft_cancel();
                skipped = true;
            }
            if skipped {
                false
            } else if c.take_skip_release() {
                // Clic déjà exécuté à l'appui (`skipNextRelease`).
                c.quick_craft_cancel();
                skipped = true;
                false
            } else if let Some(slot) = c.take_pending_pickup_all() {
                // Double-clic gauche : `PICKUP_ALL` au relâchement.
                c.quick_craft_cancel();
                c.pickup_all(slot, right, &mut self.inventory);
                true
            } else if c.quick_craft_active() {
                if c.quick_craft_slots().is_empty() {
                    c.quick_craft_cancel();
                    if let Some(slot) = hovered {
                        // Aucun slot peint : clic normal au relâchement.
                        c.click(slot, right, &mut self.inventory);
                        true
                    } else {
                        acted_slot = None;
                        false
                    }
                } else {
                    c.quick_craft_commit(&mut self.inventory)
                }
            } else {
                false
            }
        };
        if skipped {
            return;
        }
        let cursor_empty = self
            .container
            .as_ref()
            .map_or(true, |c| c.cursor.is_empty());
        if !acted && was_dragging && !inside_panel && !cursor_empty {
            // Curseur non vide relâché hors fenêtre (`slotId -999`).
            self.drop_cursor_with_meta(right);
        } else if acted {
            self.finish_container_action(before_level, &before, acted_slot);
        }
    }

    /// Le point est-il dans le fond de la fenêtre ouverte ?
    fn container_panel_contains(&self, mx: f32, my: f32) -> bool {
        let Some(c) = &self.container else {
            return false;
        };
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        if c.creative.is_some() {
            let Some(state) = c.creative.as_ref() else {
                return false;
            };
            let layout = menu::creative::creative_layout(
                state.tab,
                !state.search.is_empty(),
                sw as f32 / scale,
                sh as f32 / scale,
                scale,
            );
            return crate::ui::hit(layout.panel, mx, my);
        }
        let layout =
            menu::container_layout_ex(c.kind, c.chest_double(), sw as f32, sh as f32, scale);
        crate::ui::hit(layout.panel, mx, my)
    }

    /// Clic molette (`ClickType.CLONE`) : copie une pile pleine dans le curseur,
    /// uniquement en créatif et avec un curseur vide (Vanilla `hasInfiniteMaterials`).
    ///
    /// Dans le picker, la grille d'items est aussi un slot de menu
    /// (`CreativeScreenHandler`) : un clic molette y copie la pile pleine sans
    /// consommer l'entrée.
    pub fn on_container_middle_click(&mut self, mx: f32, my: f32) {
        if !self.game_mode.is_creative_like() {
            return;
        }
        if self.creative_open() {
            let hit = {
                let Some(c) = self.container.as_ref() else {
                    return;
                };
                let Some(state) = c.creative.as_ref() else {
                    return;
                };
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let layout = menu::creative::creative_layout(
                    state.tab,
                    !state.search.is_empty(),
                    sw as f32 / scale,
                    sh as f32 / scale,
                    scale,
                );
                menu::creative::hit_slot(&layout, (mx, my))
            };
            match hit {
                Some(menu::creative::CreativeSlotRef::Player(index)) => {
                    if let Some(c) = &mut self.container {
                        c.clone_slot(SlotRef::Player(index), &mut self.inventory);
                    }
                }
                Some(menu::creative::CreativeSlotRef::Grid(index)) => {
                    let picked = self
                        .container
                        .as_mut()
                        .and_then(|c| c.creative.as_mut())
                        .and_then(|state| {
                            let meta = state.slot_meta(index);
                            state.slot_stack(index).map(|stack| (stack, meta))
                        });
                    if let (Some((stack, meta)), Some(c)) = (picked, self.container.as_mut()) {
                        if c.cursor.is_empty() {
                            c.cursor = stack;
                            c.cursor_meta = meta;
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if let Some(slot) = self.container_slot_at(mx, my) {
            if let Some(c) = &mut self.container {
                c.clone_slot(slot, &mut self.inventory);
            }
        }
    }

    // ─────────────────────────── Livre de recettes ───────────────────────────

    /// Le livre de la fenêtre ouverte est-il ouvert ?
    pub fn recipe_book_open(&self) -> bool {
        self.container
            .as_ref()
            .and_then(|c| c.recipe_book_type())
            .is_some_and(recipe_book::is_open)
    }

    /// Bascule le livre de la fenêtre ouverte (bouton ou touche dédiée, ex. R) ;
    /// retourne le nouvel état (`false` sans livre).
    pub fn recipe_book_toggle(&mut self) -> bool {
        let Some(bt) = self.container.as_ref().and_then(|c| c.recipe_book_type()) else {
            return false;
        };
        recipe_book::seed_if_needed(&self.inventory);
        recipe_book::toggle_open(bt)
    }

    /// Saisie clavier dans la fenêtre ouverte : l'éditeur de panneau reçoit les
    /// caractères (`EditBox.charTyped`, 15 par ligne), sinon la recherche du
    /// livre (`RecipeBookComponent.charTyped`) ; `true` si consommée.
    ///
    /// À câbler par l'appelant : déjà routé par `app/keyboard.rs`
    /// (`GameState::Inventory | Crafting | Furnace` → `on_container_text`).
    pub fn on_container_text(&mut self, text: &str) -> bool {
        if self.container.is_none() {
            return false;
        }
        // Éditeur de livre : page courante ou titre en signature.
        if crate::ui::screens::book::editor_open() {
            return crate::ui::screens::book::text(text);
        }
        // Écran d'édition du bloc de commande : `commandEdit`.
        if crate::ui::screens::command_block::editor_open() {
            return crate::ui::screens::command_block::text(text);
        }
        // Écran jigsaw : champ actif (`pool`/`name`/`target`/`final_state`).
        if crate::ui::screens::jigsaw::editor_open() {
            return crate::ui::screens::jigsaw::text(text);
        }
        // Écran du bloc de structure : EditBox du champ actif.
        if crate::ui::screens::structure::editor_open() {
            return crate::ui::screens::structure::text(text);
        }
        // Éditeur de panneau : chaque caractère est borné par
        // `Container::sign_push_char` (15 par ligne).
        if self.container.as_ref().is_some_and(|c| c.sign_editor()) {
            let mut consumed = false;
            for ch in text.chars() {
                if let Some(c) = &mut self.container {
                    consumed |= c.sign_push_char(ch);
                }
            }
            return consumed;
        }
        // Enclume : champ de renommage (`AnvilScreen` EditBox).
        if self
            .container
            .as_ref()
            .is_some_and(|c| c.kind == ContainerKind::Anvil)
        {
            let mut consumed = false;
            for ch in text.chars() {
                if let Some(c) = &mut self.container {
                    consumed |= c.anvil_push_char(ch);
                }
            }
            return consumed;
        }
        recipe_book::search_push(text)
    }

    /// Retour arrière dans la fenêtre ouverte : ligne du panneau ou recherche
    /// du livre (`EditBox` ← Backspace).
    pub fn on_container_backspace(&mut self) -> bool {
        if self.container.is_none() {
            return false;
        }
        if crate::ui::screens::book::editor_open() {
            return crate::ui::screens::book::backspace();
        }
        if crate::ui::screens::command_block::editor_open() {
            return crate::ui::screens::command_block::backspace();
        }
        if crate::ui::screens::jigsaw::editor_open() {
            return crate::ui::screens::jigsaw::backspace();
        }
        if crate::ui::screens::structure::editor_open() {
            return crate::ui::screens::structure::backspace();
        }
        if self.container.as_ref().is_some_and(|c| c.sign_editor()) {
            return self.container.as_mut().is_some_and(|c| c.sign_backspace());
        }
        if self
            .container
            .as_ref()
            .is_some_and(|c| c.kind == ContainerKind::Anvil)
        {
            return self.container.as_mut().is_some_and(|c| c.anvil_backspace());
        }
        recipe_book::search_backspace()
    }

    /// Échap pendant une fenêtre de conteneur : rend d'abord le focus au champ
    /// de recherche, sinon ferme le livre ; `true` si consommé (l'appelant ne
    /// doit alors pas fermer la fenêtre).
    pub fn on_container_escape(&mut self) -> bool {
        let Some(bt) = self.container.as_ref().and_then(|c| c.recipe_book_type()) else {
            return false;
        };
        if !recipe_book::is_open(bt) {
            return false;
        }
        if recipe_book::search_focused() {
            recipe_book::set_search_focused(false);
            return true;
        }
        recipe_book::set_open(bt, false);
        true
    }

    /// `RecipeBookMenu.handlePlacement` : pose la recette. Sans `max`, la
    /// grille affiche un **fantôme** (aucune consommation, re-clic = effacer) ;
    /// avec `max` (shift-clic), les ingrédients sont réellement consommés et
    /// le résultat déposé dans l'inventaire, l'excédent lâché au sol.
    pub fn recipe_book_place(
        &mut self,
        recipe: crate::minecraft_data::RecipeRef,
        max: bool,
    ) -> bool {
        if !recipe_book::is_known(recipe) {
            return false;
        }
        if !max {
            let Some(c) = &mut self.container else {
                return false;
            };
            if c.ghost.recipe == Some(recipe) {
                c.clear_ghost();
                return true;
            }
            return c.set_ghost(recipe, &self.inventory);
        }
        // Craft répété : la grille est d'abord rendue au joueur (Vanilla
        // `ServerPlaceRecipe`), puis on consomme depuis l'inventaire.
        let crafts;
        let overflow;
        {
            let Some(c) = &mut self.container else {
                return false;
            };
            if recipe_book::placement(recipe, c.kind).is_none() {
                return false;
            }
            overflow = c.return_grid_remainder(&mut self.inventory);
            let pool = recipe_book::ItemPool::with_grid(&self.inventory, &c.grid, c.dim());
            crafts = recipe_book::max_crafts(recipe, &pool);
            if crafts > 0 {
                recipe_book::consume_crafts(recipe, crafts, &mut self.inventory);
            }
            c.clear_ghost();
            c.refresh();
        }
        for (stack, meta) in overflow {
            self.drop_stack_with_meta(stack, meta);
        }
        if crafts == 0 {
            return false;
        }
        let Some(result) = recipe.result().map(|r| r.to_stack()) else {
            return false;
        };
        if result.is_empty() {
            return false;
        }
        let mut remaining = result.count as u32 * crafts;
        while remaining > 0 {
            let chunk = remaining.min(crate::inventory::MAX_STACK as u32) as u8;
            let leftover = self.inventory.add_stack_remainder(ItemStack {
                count: chunk,
                ..result
            });
            if !leftover.is_empty() {
                self.drop_item_stack(leftover);
            }
            remaining -= chunk as u32;
        }
        // Obtenir le résultat débloque les recettes qui l'utilisent.
        recipe_book::note_stack(result);
        // `ResultSlot.onTake` → `RECIPE_CRAFTED.trigger` : la recette
        // `placeRecipe(shift)` a consommé les ingrédients depuis l'inventaire
        // (`ingredients` non conservés par ce chemin → liste vide, honnête).
        if let Some(source) = recipe
            .source()
            .or_else(|| recipe.stonecutting().map(|r| r.source.as_str()))
            .or_else(|| recipe.smithing_transform().map(|r| r.source.as_str()))
        {
            let id = source.trim_end_matches(".json");
            let id = id.strip_prefix("minecraft:").unwrap_or(id);
            let _ = self.advancement_recipe_crafted(id, Vec::new());
        }
        true
    }

    /// Réinitialise le livre de recettes (nouvelle session/monde). Appelé par
    /// `app::session::finish_world_load` (qui restaure ensuite `progress.json`
    /// via `recipe_book::load_saved`). L'état est persisté dans `progress.json`.
    pub fn recipe_book_reset(&mut self) {
        recipe_book::reset_session();
    }

    /// Amorçage de session du livre avant l'ouverture d'une fenêtre : recettes
    /// des items déjà possédés, ou **toutes** en créatif (Vanilla
    /// `hasInfiniteItems`).
    fn recipe_book_prologue(&mut self) {
        if self.game_mode.is_creative_like() {
            recipe_book::learn_all();
        }
        recipe_book::seed_if_needed(&self.inventory);
    }

    /// Signale l'obtention d'une pile hors des chemins internes (ex. `/give`),
    /// ce qui débloque ses recettes ; retourne le nombre de recettes apprises.
    /// Appelé notamment par `exec_give` (`/give`).
    pub fn recipe_book_note_gained(&mut self, stack: ItemStack) -> usize {
        recipe_book::note_stack(stack)
    }

    /// Touches **1-9** pendant qu'une fenêtre est ouverte : échange le slot
    /// survolé avec la hotbar (`ClickType.SWAP`). Le slot survolé vient de la
    /// position souris (`AbstractContainerScreen.getHoveredSlot`).
    ///
    /// À câbler par l'appelant (hors périmètre) : dans `app/keyboard.rs`, pour
    /// `GameState::Inventory | GameState::Crafting | GameState::Furnace`,
    /// router `KeyCode::Digit1..Digit9` vers `on_container_hotbar_key(0..8)`.
    pub fn on_container_hotbar_key(&mut self, hotbar: usize) {
        self.container_swap_key(hotbar, false);
    }

    /// Touches **1-9** routées depuis `app/keyboard.rs` : dans l'éditeur de
    /// panneau (`SignEditScreen`), le chiffre est saisi dans la ligne active
    /// (`on_container_text`) ; partout ailleurs il déclenche l'échange hotbar
    /// (`ClickType.SWAP`).
    pub fn on_container_digit_key(&mut self, digit: usize, text: Option<&str>) {
        if self.container.as_ref().is_some_and(|c| c.sign_editor()) {
            if let Some(text) = text {
                self.on_container_text(text);
            }
        } else {
            self.on_container_hotbar_key(digit);
        }
    }

    /// Touche **F** pendant une fenêtre : échange le slot survolé avec
    /// l'off-hand (`ClickType.SWAP` bouton 40, `InventoryMenu.SHIELD_SLOT`).
    pub fn on_container_offhand_key(&mut self) {
        self.container_swap_key(0, true);
    }

    /// Touche **F** en jeu (hors fenêtre) : échange la hotbar sélectionnée avec
    /// l'off-hand (`MinecraftClient` → `SWAP_ITEM_WITH_OFFHAND`).
    pub fn swap_offhand_hotbar(&mut self) -> bool {
        self.inventory.swap_with_offhand()
    }

    fn container_swap_key(&mut self, hotbar: usize, offhand: bool) {
        // L'inventaire créatif n'a pas la grille 2×2 de l'inventaire survie :
        // les touches 1-9 n'y échangent rien (l'onglet Survival Inventory agit
        // par clic direct sur la hotbar visible). L'off-hand reste disponible
        // sur les vrais slots joueur (`handleHotbarKeyPressed` Vanilla).
        if self.creative_open() && !offhand {
            return;
        }
        // Éditeur de panneau : aucune hotbar à échanger (l'écran n'a pas de
        // slots) ; `app/keyboard.rs` route les chiffres 1-9 vers la saisie
        // (`on_container_digit_key`), ce garde-fou reste défensif.
        if self.container.as_ref().is_some_and(|c| c.sign_editor()) {
            return;
        }
        // `checkHotbarKeyPressed` : seulement si le curseur est vide.
        if self
            .container
            .as_ref()
            .is_some_and(|c| !c.cursor.is_empty())
        {
            return;
        }
        let (mx, my) = self.input_state.mouse_position;
        let (mx, my) = (mx as f32, my as f32);
        let slot = if self.creative_open() {
            self.creative_player_slot_at(mx, my)
        } else {
            self.container_slot_at(mx, my)
        };
        let Some(slot) = slot else {
            return;
        };
        let before_level = self.worlds.experience.level;
        let before = self.container_advancement_snapshot();
        if !offhand
            && slot == SlotRef::VillagerResult
            && self.swap_merchant_result_to_hotbar(hotbar)
        {
            self.finish_container_action(before_level, &before, Some(slot));
            return;
        }
        let Some(c) = &mut self.container else { return };
        if offhand {
            c.swap_with_offhand(slot, &mut self.inventory);
        } else {
            c.swap_with_hotbar(slot, hotbar, &mut self.inventory);
        }
        self.finish_container_action(before_level, &before, Some(slot));
    }

    /// Capture l'état des résultats avant une action de conteneur (les
    /// advancements ne se déclenchent qu'à la prise effective du résultat).
    fn container_advancement_snapshot(&self) -> ContainerAdvancementSnapshot {
        let Some(c) = &self.container else {
            return ContainerAdvancementSnapshot {
                merchant_uses: Vec::new(),
                merchant_sells: Vec::new(),
                enchant_applied: 0,
                enchant_item: ItemStack::EMPTY,
                enchant_item_meta: None,
                enchant_lapis: ItemStack::EMPTY,
                enchant_seed: 0,
                anvil_result: None,
                cursor: ItemStack::EMPTY,
                inventory: self.inventory.slots.to_vec(),
                stonecutter_recipes: 0,
                loom_selectable: 0,
                craft_recipe: None,
                craft_ingredients: Vec::new(),
                craft_grid: [ItemStack::EMPTY; 9],
                craft_result: None,
                brew_bottles: [None; 3],
                smithing_template: None,
                smithing_is_trim: false,
                smithing_result: None,
            };
        };
        let (merchant_uses, merchant_sells) = match &c.merchant {
            Some(m) => (
                m.villager.uses.clone(),
                m.offers().iter().map(|offer| offer.sell).collect(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let (craft_recipe, craft_ingredients) = Self::advancement_craft_snapshot(c);
        let smithing_result = c.smithing.result().map(|output| output.stack());
        let smithing_is_trim = c.smithing.result().and_then(|o| o.trim()).is_some();
        let smithing_template = if smithing_result.is_some() {
            Self::advancement_item_name(&c.smithing.template).map(str::to_string)
        } else {
            None
        };
        ContainerAdvancementSnapshot {
            merchant_uses,
            merchant_sells,
            enchant_applied: c.enchanting.applied.len(),
            enchant_item: c.enchanting.item,
            enchant_item_meta: c.enchanting.item_meta.clone(),
            enchant_lapis: c.enchanting.lapis,
            enchant_seed: c.enchanting.seed,
            anvil_result: c.anvil.result().map(|result| result.item.stack),
            cursor: c.cursor,
            inventory: self.inventory.slots.to_vec(),
            stonecutter_recipes: c.stonecutter.recipe_count(),
            loom_selectable: c.loom.selectable.len(),
            craft_recipe,
            craft_ingredients,
            craft_grid: c.grid,
            craft_result: c.result,
            brew_bottles: c.brewing.bottles.clone(),
            smithing_template,
            smithing_is_trim,
            smithing_result,
        }
    }

    /// Recette façonnée/sans forme correspondant à la grille ouverte et piles
    /// d'ingrédients (instantanés complets pour `RecipeCraftedTrigger`).
    fn advancement_craft_snapshot(
        c: &crate::container::Container,
    ) -> (Option<String>, Vec<crate::advancements::ItemSnapshot>) {
        if c.kind.grid_dim() == 0 {
            return (None, Vec::new());
        }
        let d = c.dim();
        let mut cells: [Option<ItemStack>; 9] = [None; 9];
        let mut metas: [Option<crate::minecraft_data::ItemMeta>; 9] = std::array::from_fn(|_| None);
        let mut ingredients = Vec::new();
        let mut row = 0;
        while row < d {
            let mut col = 0;
            while col < d {
                let index = row * d + col;
                let stack = c.grid[index];
                if !stack.is_empty() {
                    cells[row * 3 + col] = Some(stack);
                    metas[row * 3 + col] = c.grid_meta[index].clone();
                    if let Some(snapshot) =
                        Self::advancement_item_snapshot(stack, c.grid_meta[index].as_ref())
                    {
                        ingredients.push(snapshot);
                    }
                }
                col += 1;
            }
            row += 1;
        }
        // Recette spéciale du pot décoré : le registre typé la compte sans
        // l'instancier ; `RecipeCraftedTrigger` doit recevoir `decorated_pot`
        // avec les quatre ingrédients de la croix (cases 1, 3, 5, 7).
        let source = if crate::container::decorated_pot::matches(&cells, d) {
            Some("minecraft:decorated_pot.json")
        } else if let Some(special) =
            crate::container::special_recipes::match_special_recipe(&cells, &metas, d)
        {
            Some(special.source)
        } else {
            crate::minecraft_data::match_crafting_recipe(&cells, d)
                .map(|recipe| recipe.source.as_str())
                .or_else(|| {
                    crate::minecraft_data::match_shapeless_recipe(&cells, d)
                        .map(|recipe| recipe.source.as_str())
                })
        };
        let recipe = source.map(|source| {
            source
                .trim_end_matches(".json")
                .strip_prefix("minecraft:")
                .unwrap_or(source.trim_end_matches(".json"))
                .to_string()
        });
        (recipe, ingredients)
    }

    /// `GrindstoneMenu.getExperienceAmount` : ajoute `nextInt(i1)` à chaque
    /// base `i1 > 0` de meule puis verse le total (base + bonus) à l'XP.
    fn award_container_xp(&mut self, grindstone_bases: Vec<i32>, base: i32) {
        let mut total = base;
        for i1 in grindstone_bases {
            if i1 > 0 {
                total += crate::entity::rand_int(&mut self.rng, i1 as u32) as i32;
            }
        }
        if total > 0 {
            self.worlds.experience.add_points(total);
        }
    }

    /// Verse au joueur l'expérience gagnée dans la fenêtre ouverte (fonte,
    /// meule avec le bonus `nextInt(i1)` de `getExperienceAmount`).
    fn drain_container_xp(&mut self) {
        let (base, rolls) = self
            .container
            .as_mut()
            .map(|c| c.take_pending_xp_with_rolls())
            .unwrap_or_default();
        if base > 0 || !rolls.is_empty() {
            self.award_container_xp(rolls, base);
        }
    }

    /// Déclenche les advancements liés à une action de conteneur :
    /// `villager_trade` (une offre consommée), `enchanted_item` (table
    /// d'enchantement ou résultat d'enclume retiré). Le test « avant/après »
    /// évite tout doublon (un clic refusé ne change rien).
    fn apply_container_advancements(
        &mut self,
        before: &ContainerAdvancementSnapshot,
        result_slot: Option<SlotRef>,
    ) {
        let mut traded: Option<&'static str> = None;
        let mut enchanted: Option<&'static str> = None;
        let mut anvil_taken: Option<&'static str> = None;
        let mut crafted: Option<(String, Vec<crate::advancements::ItemSnapshot>)> = None;
        let mut brewed: Option<Option<String>> = None;
        let mut smithed_trim: Option<String> = None;
        {
            let Some(c) = &self.container else { return };
            if let Some(m) = &c.merchant {
                let traded_index = m
                    .villager
                    .uses
                    .iter()
                    .enumerate()
                    .find(|(i, uses)| **uses > before.merchant_uses.get(*i).copied().unwrap_or(0))
                    .map(|(i, _)| i);
                if let Some(index) = traded_index {
                    traded = before
                        .merchant_sells
                        .get(index)
                        .copied()
                        .or_else(|| m.result())
                        .and_then(|stack| Self::advancement_item_name(&stack));
                }
            }
            if c.enchanting.applied.len() > before.enchant_applied {
                enchanted = Self::advancement_item_name(&c.enchanting.item);
            }
            if result_slot == Some(SlotRef::AnvilResult) {
                if let Some(result) = before.anvil_result {
                    let result_changed =
                        c.anvil.result().map(|r| r.item.stack) != before.anvil_result;
                    let moved = c.cursor != before.cursor
                        || before.inventory.as_slice() != self.inventory.slots;
                    if result_changed || moved {
                        anvil_taken = Self::advancement_item_name(&result);
                    }
                }
            }
            if let Some(recipe) = &before.craft_recipe {
                if result_slot == Some(SlotRef::Result)
                    && (c.grid != before.craft_grid
                        || c.result != before.craft_result
                        || c.cursor != before.cursor
                        || before.inventory.as_slice() != self.inventory.slots)
                {
                    crafted = Some((recipe.clone(), before.craft_ingredients.clone()));
                }
            }
            if let Some(SlotRef::Brew(index)) = result_slot {
                let index = index as usize;
                if index < 3 {
                    if let Some(previous) = before.brew_bottles[index] {
                        if c.brewing.bottle(index) != Some(previous) {
                            brewed = Some(Some(Self::advancement_potion_id(previous)));
                        }
                    }
                }
            }
            if before.smithing_is_trim && result_slot == Some(SlotRef::Smithing(3)) {
                if let Some(template) = &before.smithing_template {
                    let after_result = c.smithing.result().map(|output| output.stack());
                    let moved = c.cursor != before.cursor
                        || before.inventory.as_slice() != self.inventory.slots;
                    if after_result != before.smithing_result || moved {
                        // `SmithingResultSlot` → `RECIPE_CRAFTED` : le fichier
                        // Vanilla est `<modèle>_smithing_trim.json`.
                        smithed_trim = Some(format!("{template}_smithing_trim"));
                    }
                }
            }
        }
        if let Some(item) = traded {
            // `MerchantResultSlot.onTake` : `Stats.TRADED_WITH_VILLAGER`.
            crate::statistics::stats().add_traded_with_villager();
            let _ = self.advancement_villager_traded(item);
        }
        if let Some(item) = enchanted {
            let _ = self.advancement_item_enchanted(item);
        }
        if let Some(item) = anvil_taken {
            let _ = self.advancement_item_enchanted(item);
        }
        if let Some((recipe, ingredients)) = crafted {
            let _ = self.advancement_recipe_crafted(&recipe, ingredients);
        }
        if let Some(potion) = brewed {
            let _ = self.advancement_brewed_potion(potion.as_deref());
        }
        if let Some(recipe) = smithed_trim {
            let _ = self.advancement_recipe_crafted(&recipe, Vec::new());
        }
    }

    /// Identifiant Vanilla (`Potion` du registre) d'une potion brassée.
    fn advancement_potion_id(potion: crate::container::brewing::BrewedPotion) -> String {
        use crate::container::brewing::{PotionKind as K, PotionVariant as V};
        let base = match potion.kind {
            K::Water => "water",
            K::Mundane => "mundane",
            K::Thick => "thick",
            K::Awkward => "awkward",
            K::NightVision => "night_vision",
            K::Invisibility => "invisibility",
            K::Leaping => "leaping",
            K::Slowness => "slowness",
            K::Swiftness => "swiftness",
            K::Healing => "healing",
            K::Harming => "harming",
            K::Poison => "poison",
            K::Regeneration => "regeneration",
            K::FireResistance => "fire_resistance",
            K::WaterBreathing => "water_breathing",
            K::Strength => "strength",
            K::Weakness => "weakness",
            K::Luck => "luck",
            K::SlowFalling => "slow_falling",
            K::TurtleMaster => "turtle_master",
        };
        match potion.variant {
            V::Normal => base.to_string(),
            V::Long => format!("long_{base}"),
            V::Strong => format!("strong_{base}"),
        }
    }

    /// Nom d'item d'une pile (item pur ou bloc convertible), sans namespace —
    /// même règle que `gameplay::stack_item_name`, inaccessible depuis ce
    /// module frère.
    fn advancement_item_name(stack: &ItemStack) -> Option<&'static str> {
        if stack.is_empty() {
            return None;
        }
        if stack.item {
            return crate::minecraft_data::item_name_by_id(stack.id as u32);
        }
        crate::minecraft_data::item_for_block(stack.id)
            .and_then(|id| crate::minecraft_data::item_name_by_id(id as u32))
            .or_else(|| Some(crate::minecraft_data::block_name(stack.id)))
    }

    /// Q / Ctrl+Q dans un conteneur ouvert : `AbstractContainerScreen.keyPressed`
    /// envoie `ClickType.THROW` sur le slot survolé (bouton 1 = un exemplaire,
    /// bouton 0 = toute la pile).
    pub fn container_throw_hovered(&mut self, all: bool) -> bool {
        let (mx, my) = self.input_state.mouse_position;
        let (mx, my) = (mx as f32, my as f32);
        let (sw, sh) = self
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let (swf, shf) = (sw as f32, sh as f32);
        let hit = {
            let Some(c) = &self.container else {
                return false;
            };
            let layout = menu::container_layout_with_horse_columns(
                c.kind,
                c.chest_double(),
                c.horse.as_ref().is_some_and(|h| h.has_chest),
                c.horse
                    .as_ref()
                    .map(|h| h.columns)
                    .unwrap_or(crate::world::vehicle::HORSE_CHEST_COLUMNS),
                swf,
                shf,
                scale,
            );
            layout
                .slots
                .iter()
                .find(|gs| {
                    let r = menu::slot_hit_rect(gs.rect);
                    mx >= r[0]
                        && mx <= r[0] + r[2]
                        && my >= r[1]
                        && my <= r[1] + r[3]
                        && menu::slot_active(c, gs.slot)
                })
                .map(|gs| gs.slot)
        };
        let Some(slot) = hit else { return false };
        // `all` (Ctrl) = pile entière → `single = false`.
        let thrown = {
            let Some(c) = self.container.as_mut() else {
                return false;
            };
            c.throw_slot(slot, &mut self.inventory, !all)
        };
        let Some((stack, meta)) = thrown else {
            return false;
        };
        self.drop_stack_with_meta(stack, meta);
        // `ServerPlayer.drop` par le joueur : `Stats.DROP`.
        crate::statistics::stats().add_item_dropped();
        true
    }

    /// Fait apparaître une pile à une position donnée, sans délai de ramassage,
    /// avec son NBT (`ItemUtils.onContainerDestroyed` : contenu d'un sac détruit,
    /// `new ItemEntity(level, x, y, z, stack)` → `pickupDelay = 0`).
    pub(crate) fn spawn_item_stack_at(
        &mut self,
        stack: ItemStack,
        meta: Option<crate::minecraft_data::ItemMeta>,
        position: cgmath::Vector3<f32>,
    ) {
        if stack.is_empty() {
            return;
        }
        let (item_id, block_id) = if stack.item {
            let name = crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("");
            (stack.id, crate::container::furnace::visual_block(name))
        } else {
            (
                crate::minecraft_data::item_for_block(stack.id).unwrap_or(stack.id),
                stack.id,
            )
        };
        let mut ent = ItemEntity::spawn_item(
            item_id,
            block_id,
            stack.count as u32,
            0,
            0,
            0,
            &mut self.rng,
        );
        ent.position = position;
        ent.prev_position = position;
        ent.pickup_delay = 0;
        ent.meta = meta;
        self.items.push(ent);
    }

    /// Jette la pile portée par le curseur (`slotId -999`) en conservant ses
    /// métadonnées NBT : clic droit = un exemplaire (les métadonnées restent
    /// aussi sur le reste de la pile), clic gauche = toute la pile.
    fn drop_cursor_with_meta(&mut self, one: bool) {
        let (dropped, meta) = match self.container.as_mut() {
            Some(c) if !c.cursor.is_empty() => {
                let dropped = c.drop_cursor(one);
                let meta = if c.cursor.is_empty() {
                    c.cursor_meta.take()
                } else {
                    c.cursor_meta.clone()
                };
                (dropped, meta)
            }
            _ => (ItemStack::EMPTY, None),
        };
        if !dropped.is_empty() {
            self.drop_stack_with_meta(dropped, meta);
            crate::statistics::stats().add_item_dropped();
        }
    }

    /// Jette une pile au sol comme `Player.drop` : position des yeux − 0.3,
    /// vélocité selon le regard (±0.3), `pickupDelay` 40 ticks. L'entité porte
    /// l'id d'item (`item_for_block` pour une pile de bloc) : le rendu au sol
    /// utilise l'icône d'item de l'atlas pour les items purs et le cube du bloc
    /// pour les blocs (`render::models::build_item_vertices`).
    pub fn drop_item_stack(&mut self, stack: ItemStack) {
        if stack.is_empty() {
            return;
        }
        let (item_id, block_id) = if stack.item {
            let name = crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("");
            (stack.id, crate::container::furnace::visual_block(name))
        } else {
            (
                crate::minecraft_data::item_for_block(stack.id).unwrap_or(stack.id),
                stack.id,
            )
        };
        let mut ent = ItemEntity::spawn_item(
            item_id,
            block_id,
            stack.count as u32,
            0,
            0,
            0,
            &mut self.rng,
        );
        // `Player.drop(stack, false, true)` : `setThrower(this.getUUID())`.
        if self.player.is_some() {
            ent.owner = Some(crate::entity::ItemOwner::Player);
        }
        match &self.player {
            Some(p) => {
                let eye = p.eye_position();
                let dir = p.camera.forward_vector();
                // `Player.drop(ItemStack, false, true)` : direction du regard
                // ×0.3, +0.1 vertical, dispersion aléatoire cos/sin(f5)·0.02
                // et ±0.1 vertical.
                let f5 = crate::entity::rand01(&mut self.rng) * std::f32::consts::TAU;
                let f6 = 0.02 * crate::entity::rand01(&mut self.rng);
                let ry = (crate::entity::rand01(&mut self.rng)
                    - crate::entity::rand01(&mut self.rng))
                    * 0.1;
                ent.position = Vector3::new(eye.x, eye.y - 0.3, eye.z);
                ent.prev_position = ent.position;
                ent.velocity = Vector3::new(
                    dir.x * 0.3 + f5.cos() * f6,
                    dir.y * 0.3 + 0.1 + ry,
                    dir.z * 0.3 + f5.sin() * f6,
                );
                ent.pickup_delay = 40;
            }
            None => {
                ent.position = Vector3::new(self.spawn_pos.x, self.spawn_pos.y, self.spawn_pos.z);
                ent.prev_position = ent.position;
            }
        }
        self.items.push(ent);
    }

    /// `Player.drop(stack, true, false)` : lâcher **aléatoire** au sol utilisé
    /// par `Player.dropEquipment` → `Inventory.dropAll()` à la mort
    /// (`f = random × 0.5`, angle `2π`, vélocité `(-sin·f, 0.2, cos·f)`,
    /// position aux pieds/yeux `eyeY − 0.3`, `pickupDelay` 40 ticks).
    /// Les métadonnées de la pile (enchantements, nom, dégâts NBT) sont
    /// conservées sur l'entité au sol.
    pub fn drop_item_stack_on_death(
        &mut self,
        stack: ItemStack,
        meta: Option<crate::minecraft_data::ItemMeta>,
    ) {
        if stack.is_empty() {
            return;
        }
        let (item_id, block_id) = if stack.item {
            let name = crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("");
            (stack.id, crate::container::furnace::visual_block(name))
        } else {
            (
                crate::minecraft_data::item_for_block(stack.id).unwrap_or(stack.id),
                stack.id,
            )
        };
        let mut ent = ItemEntity::spawn_item(
            item_id,
            block_id,
            stack.count as u32,
            0,
            0,
            0,
            &mut self.rng,
        );
        match &self.player {
            Some(p) => {
                let f = crate::entity::rand01(&mut self.rng) * 0.5;
                let f1 = crate::entity::rand01(&mut self.rng) * std::f32::consts::TAU;
                let eye_y = p.eye_position().y;
                ent.position = Vector3::new(p.position.x, eye_y - 0.3, p.position.z);
                ent.prev_position = ent.position;
                ent.velocity = Vector3::new(-f1.sin() * f, 0.2, f1.cos() * f);
                ent.pickup_delay = 40;
            }
            None => {
                ent.position =
                    Vector3::new(self.spawn_pos.x, self.spawn_pos.y, self.spawn_pos.z);
                ent.prev_position = ent.position;
            }
        }
        ent.meta = meta;
        self.items.push(ent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_DIRT, BLOCK_FURNACE, BLOCK_IRON_ORE, BLOCK_OAK_PLANKS, BLOCK_STONE,
    };

    fn stack_of(name: &str, count: u8) -> ItemStack {
        ItemStack::new_item(
            crate::minecraft_data::item_id_u16(name).expect("item Vanilla"),
            count,
        )
    }

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app
    }

    /// Registre des block entities **global** : `tick_all` peut faire avancer
    /// l'état d'un autre test (compteurs de fourneau, cooldown de hopper,
    /// effets différés des feux de camp/générateurs). Les tests de ce module se
    /// sérialisent sur le verrou partagé de `world::block_entity`
    /// (`block_entity::test_lock`, pris aussi par le test de drain du module).
    fn test_app_registry() -> (App, std::sync::MutexGuard<'static, ()>) {
        let guard = crate::world::block_entity::test_lock();
        (test_app(), guard)
    }

    /// Centre du slot tel qu'il est rendu (mêmes paramètres que l'App).
    fn slot_center(app: &mut App, slot: SlotRef) -> (f32, f32) {
        let (sw, sh) = app
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let (swf, shf) = (sw as f32, sh as f32);
        let kind = app.container.as_ref().unwrap().kind;
        let layout = menu::container_layout_ex(kind, false, swf, shf, scale);
        let rect = layout
            .slots
            .iter()
            .find(|gs| gs.slot == slot)
            .unwrap_or_else(|| panic!("slot {slot:?} absent du layout"))
            .rect;
        (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
    }

    /// Un fourneau/hopper **posé** est enregistré immédiatement : il tick
    /// (cuisson/transfert) sans devoir être ouvert d'abord.
    #[test]
    fn block_entity_pose_est_enregistre_pour_le_tick() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();

        let furnace = crate::minecraft_data::id_by_name("furnace").expect("furnace");
        app.register_placed_block_entity(61, 40, 61, crate::world::block::default_state(furnace));
        assert!(
            crate::container::furnace::is_registered((61, 40, 61)),
            "fourneau posé enregistré"
        );

        let hopper = crate::minecraft_data::id_by_name("hopper").expect("hopper");
        app.register_placed_block_entity(62, 40, 61, crate::world::block::default_state(hopper));
        assert_eq!(
            crate::world::block_entity::kind_at((62, 40, 61)),
            Some(crate::world::block_entity::BlockEntityKind::Hopper),
            "hopper posé enregistré"
        );
        let dispenser = crate::minecraft_data::id_by_name("dispenser").expect("dispenser");
        app.register_placed_block_entity(
            63,
            40,
            61,
            crate::world::block::default_state(dispenser),
        );
        assert_eq!(
            crate::world::block_entity::kind_at((63, 40, 61)),
            Some(crate::world::block_entity::BlockEntityKind::Dispenser),
            "distributeur posé enregistré"
        );
        let dropper = crate::minecraft_data::id_by_name("dropper").expect("dropper");
        app.register_placed_block_entity(64, 40, 61, crate::world::block::default_state(dropper));
        assert_eq!(
            crate::world::block_entity::kind_at((64, 40, 61)),
            Some(crate::world::block_entity::BlockEntityKind::Dropper),
            "goutteur posé enregistré"
        );

        // Nettoyage (positions uniques au test).
        crate::container::furnace::take_state((61, 40, 61));
        crate::world::block_entity::take((62, 40, 61));
        crate::world::block_entity::take((63, 40, 61));
        crate::world::block_entity::take((64, 40, 61));
    }

    /// `StructureBlock.setPlacedBy` : l'auteur du bloc de structure est le nom
    /// du joueur local qui l'a posé.
    #[test]
    fn structure_block_pose_renseigne_l_auteur_du_joueur_local() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.player_name = "Alice".to_string();
        let structure = crate::minecraft_data::id_by_name("structure_block").expect("structure_block");
        app.register_placed_block_entity(
            63,
            40,
            61,
            crate::world::block::default_state(structure),
        );
        match crate::world::block_entity::get((63, 40, 61)) {
            Some(crate::world::block_entity::BlockEntity::Structure(state)) => {
                assert_eq!(state.author, "Alice");
            }
            other => panic!("bloc de structure attendu, obtenu {other:?}"),
        }
        crate::world::block_entity::take((63, 40, 61));
    }

    #[test]
    fn open_furnace_sets_state_and_restores_saved_state() {
        let (mut app, _registry_guard) = test_app_registry();
        // État sauvegardé à la position (comme un fourneau déjà utilisé).
        let mut saved = crate::container::FurnaceState::default();
        saved.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 5);
        saved.lit_time = 123;
        crate::container::furnace::store_state((4, 65, 6), saved);

        app.open_furnace((4, 65, 6));
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(app.inventory.open);
        let c = app.container.as_ref().expect("conteneur ouvert");
        assert_eq!(c.kind, ContainerKind::Furnace);
        assert_eq!(c.furnace.slots[crate::container::SLOT_INPUT].count, 5);
        assert_eq!(c.furnace.lit_time, 123);

        // Fermeture : l'état retourne dans le registre, les slots restent.
        app.close_container();
        assert_eq!(app.game_state, GameState::Playing);
        assert!(app.container.is_none());
        let restored = crate::container::furnace::take_state((4, 65, 6));
        assert_eq!(restored.slots[crate::container::SLOT_INPUT].count, 5);
        assert_eq!(restored.lit_time, 123);
    }

    /// Variantes : ouverture d'un fumoir / haut-fourneau, cuisson `smoking` /
    /// `blasting` en 100 ticks, `lit=true` reporté sur le bloc (lumière 13 +
    /// section sale pour le remaillage), persistance de la variante à la
    /// fermeture, extinction quand le carburant (divisé par 2) s'épuise.
    #[test]
    fn furnace_variants_open_cook_light_and_persist() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::container::furnace::FurnaceKind;
        use crate::world::block::property;
        let (mut app, _registry_guard) = test_app_registry();
        let chunk = (120, 120);
        let smoker_pos = (chunk.0 * 16 + 4, 64, chunk.1 * 16 + 4);
        let blast_pos = (chunk.0 * 16 + 6, 64, chunk.1 * 16 + 4);
        {
            let Ok(mut world) = app.world.lock() else {
                panic!("monde");
            };
            world.get_or_create_chunk(chunk.0, chunk.1);
            world.set_block_world(
                smoker_pos.0,
                smoker_pos.1,
                smoker_pos.2,
                crate::world::chunk::BLOCK_SMOKER,
            );
            world.set_block_world(
                blast_pos.0,
                blast_pos.1,
                blast_pos.2,
                crate::world::chunk::BLOCK_BLAST_FURNACE,
            );
            world.flush_light();
            world.dirty_sections.clear();
        }

        // Fumoir : bœuf cru + planches (300/2 = 150 ticks de carburant).
        app.open_furnace_kind(smoker_pos, FurnaceKind::Smoker);
        {
            let c = app.container.as_mut().unwrap();
            assert_eq!(c.kind, ContainerKind::Smoker);
            assert_eq!(c.furnace.kind, FurnaceKind::Smoker);
            assert_eq!(c.furnace.cooking_total_time, 100);
            c.furnace.slots[crate::container::SLOT_INPUT] = ItemStack::new_item(
                crate::minecraft_data::item_id_u16("beef").unwrap(),
                1,
            );
            c.furnace.slots[crate::container::SLOT_FUEL] =
                ItemStack::new(BLOCK_OAK_PLANKS, 1);
        }
        for _ in 0..100 {
            app.tick_furnaces();
        }
        let cooked = crate::minecraft_data::item_id_u16("cooked_beef").unwrap();
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].id, cooked);
            assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].count, 1);
            assert!(c.furnace.slots[crate::container::SLOT_INPUT].is_empty());
            assert_eq!(c.furnace.lit_duration, 150, "carburant /2 au fumoir");
            assert!(c.furnace.is_lit());
        }
        {
            let Ok(world) = app.world.lock() else {
                panic!("monde");
            };
            let state = world.get_state_world(smoker_pos.0, smoker_pos.1, smoker_pos.2);
            assert_eq!(property(state, "lit"), Some("true"));
            assert_eq!(crate::world::chunk::light::state_light_emission(state), 13);
            assert_eq!(
                crate::world::chunk::light::block_light_of(
                    world.get_light_world(smoker_pos.0, smoker_pos.1, smoker_pos.2)
                ),
                13,
                "lumière du fumoir allumé"
            );
            assert!(
                !world.dirty_sections.is_empty(),
                "section salie : le modèle allumé est remaillé"
            );
        }
        app.close_container();
        let saved = furnace::take_state(smoker_pos);
        assert_eq!(saved.kind, FurnaceKind::Smoker, "variante persistée");
        assert_eq!(saved.slots[crate::container::SLOT_RESULT].id, cooked);

        // Fourneau fermé : le carburant restant s'épuise, `lit` repasse à false.
        furnace::store_state(smoker_pos, saved);
        for _ in 0..51 {
            app.tick_furnaces();
        }
        {
            let Ok(world) = app.world.lock() else {
                panic!("monde");
            };
            let state = world.get_state_world(smoker_pos.0, smoker_pos.1, smoker_pos.2);
            assert_eq!(property(state, "lit"), Some("false"), "fumoir éteint");
            assert_eq!(
                crate::world::chunk::light::block_light_of(
                    world.get_light_world(smoker_pos.0, smoker_pos.1, smoker_pos.2)
                ),
                0
            );
        }
        assert!(!furnace::take_state(smoker_pos).is_lit());

        // Haut-fourneau : minerai de fer → lingot en 100 ticks (0.7 XP).
        app.open_furnace_kind(blast_pos, FurnaceKind::BlastFurnace);
        {
            let c = app.container.as_mut().unwrap();
            assert_eq!(c.kind, ContainerKind::BlastFurnace);
            assert_eq!(c.furnace.kind, FurnaceKind::BlastFurnace);
            c.furnace.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
            c.furnace.slots[crate::container::SLOT_FUEL] = ItemStack::new(
                crate::minecraft_data::id_by_name("coal_block").unwrap(),
                1,
            );
        }
        for _ in 0..99 {
            app.tick_furnaces();
        }
        assert!(app
            .container
            .as_ref()
            .unwrap()
            .furnace
            .slots[crate::container::SLOT_RESULT]
            .is_empty());
        app.tick_furnaces();
        let ingot = crate::minecraft_data::item_id_u16("iron_ingot").unwrap();
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].id, ingot);
            assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].count, 1);
            assert_eq!(c.furnace.stored_xp_milli, 700);
        }
        app.close_container();
        let saved = furnace::take_state(blast_pos);
        assert_eq!(saved.kind, FurnaceKind::BlastFurnace);
        assert_eq!(saved.slots[crate::container::SLOT_RESULT].id, ingot);
        assert_eq!(saved.stored_xp_milli, 700);
        furnace::forget(blast_pos);
        furnace::forget(smoker_pos);
    }

    /// Hopper au-dessus / à côté d'un **fumoir** fermé : transfert entrée +
    /// carburant, cuisson `smoking` au tick du registre, résultat aspiré par
    /// le hopper du dessous (`BlockEntity::Furnace` inchangé pour les hoppers).
    #[test]
    fn hopper_feeds_and_extracts_smoker_closed() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let chunk = (121, 121);
        let pos = (chunk.0 * 16 + 4, 64, chunk.1 * 16 + 4);
        let above = (pos.0, pos.1 + 1, pos.2);
        let side = (pos.0 - 1, pos.1, pos.2);
        let below = (pos.0, pos.1 - 1, pos.2);
        {
            let Ok(mut world) = app.world.lock() else {
                panic!("monde");
            };
            world.get_or_create_chunk(chunk.0, chunk.1);
            world.set_block_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_SMOKER);
            let hopper_id = crate::world::block_entity::hopper::hopper_block_id();
            for p in [above, below] {
                world.set_block_world(p.0, p.1, p.2, hopper_id);
            }
            // Le hopper latéral doit regarder vers le fumoir (`facing=east`).
            let side_state = crate::world::block::state_with(
                hopper_id,
                &[("facing", "east"), ("enabled", "true")],
            )
            .unwrap();
            world.set_state_world(side.0, side.1, side.2, side_state);
        }
        app.register_placed_block_entity(
            pos.0,
            pos.1,
            pos.2,
            crate::world::block::default_state(crate::world::chunk::BLOCK_SMOKER),
        );
        let beef =
            ItemStack::new_item(crate::minecraft_data::item_id_u16("beef").unwrap(), 1);
        let mut h = HopperState::default();
        h.slots[0] = beef;
        block_entity::store(above, BlockEntity::Hopper(h));
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        block_entity::store(side, BlockEntity::Hopper(h));
        block_entity::store(
            below,
            BlockEntity::Hopper(HopperState::default()),
        );

        // 1 tick : les deux hoppers poussent (entrée + carburant), le fumoir
        // s'allume ; 100 ticks de cuisson puis 8 ticks pour l'aspiration.
        for _ in 0..112 {
            app.tick_block_entities();
        }
        let cooked = crate::minecraft_data::item_id_u16("cooked_beef").unwrap();
        match block_entity::take(below) {
            Some(BlockEntity::Hopper(h)) => assert!(
                h.slots.iter().any(|s| s.id == cooked && !s.is_empty()),
                "le résultat cuit doit être aspiré par le hopper du dessous"
            ),
            other => panic!("hopper du dessous attendu, obtenu {other:?}"),
        }
        if let Some(BlockEntity::Furnace(f)) = block_entity::get(pos) {
            assert_eq!(f.kind, furnace::FurnaceKind::Smoker);
            assert_eq!(f.stored_xp_milli, 350, "XP de fumage accumulée");
        }
        // Nettoyage (positions uniques au test).
        for p in [pos, above, side, below] {
            block_entity::forget(p);
        }
    }

    #[test]
    fn furnace_cooks_while_open_via_tick_furnaces() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (7, 64, 9);
        app.open_furnace(pos);
        let c = app.container.as_mut().unwrap();
        c.furnace.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        c.furnace.slots[crate::container::SLOT_FUEL] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        for _ in 0..200 {
            app.tick_furnaces();
        }
        let c = app.container.as_ref().unwrap();
        let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
        assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].id, ingot);
        assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].count, 1);
        assert!(c.furnace.slots[crate::container::SLOT_INPUT].is_empty());
        // Le registre ne double-tick pas le fourneau ouvert (position absente).
        assert!(!crate::container::furnace::is_registered(pos));
    }

    /// Clic sur le résultat d'un fourneau : l'expérience accumulée par la
    /// fonte est versée au joueur (et le résultat va sur le curseur).
    #[test]
    fn furnace_output_click_awards_xp_to_player() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.open_furnace((9, 64, 9));
        {
            let c = app.container.as_mut().unwrap();
            c.furnace.slots[crate::container::SLOT_RESULT] =
                ItemStack::new(crate::world::chunk::BLOCK_CRAFTING_TABLE, 1);
            c.furnace.stored_xp_milli = 1400;
        }
        let before = app.worlds.experience.total;
        let (x, y) = slot_center(&mut app, SlotRef::Furnace(crate::container::SLOT_RESULT));
        app.on_container_click_full(x, y, false, false);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.cursor.id, crate::world::chunk::BLOCK_CRAFTING_TABLE);
        assert_eq!(c.furnace.stored_xp_milli, 0);
        assert_eq!(app.worlds.experience.total, before + 1, "1.4 XP → 1 point");
    }

    #[test]
    fn click_outside_drops_carried_item() {
        let (mut app, _registry_guard) = test_app_registry();
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        app.open_container(ContainerKind::PlayerInventory);
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_OAK_PLANKS, 3);
        let meta = crate::minecraft_data::ItemMeta {
            custom_name: Some("Pile nommée".to_string()),
            ..Default::default()
        };
        app.container.as_mut().unwrap().cursor_meta = Some(meta.clone());

        // Clic gauche hors du panneau (fenêtre 1280×720, échelle 3 → panneau
        // à x 376..904) : toute la pile est jetée.
        app.on_container_click_full(2.0, 2.0, false, false);
        assert!(app.container.as_ref().unwrap().cursor.is_empty());
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 3);
        assert_eq!(app.items[0].block_id, BLOCK_OAK_PLANKS);
        assert_eq!(app.items[0].pickup_delay, 40, "Player.drop");
        assert_eq!(
            app.items[0]
                .meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref()),
            Some("Pile nommée"),
            "NBT conservé sur l'item jeté"
        );

        // Clic droit : un seul item, métadonnées partagées avec le reste.
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_STONE, 5);
        app.container.as_mut().unwrap().cursor_meta = Some(meta.clone());
        app.on_container_click_full(2.0, 2.0, true, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 4);
        assert_eq!(app.items.len(), 2);
        assert_eq!(app.items[1].count, 1);
        assert_eq!(app.items[1].block_id, BLOCK_STONE);
        assert_eq!(
            app.items[1]
                .meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref()),
            Some("Pile nommée")
        );
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .cursor_meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref()),
            Some("Pile nommée"),
            "le reste de la pile garde son NBT"
        );
    }

    #[test]
    fn click_inside_panel_does_not_drop() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::PlayerInventory);
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_STONE, 5);
        // Point du panneau hors de tout slot : GUI locale (88, 40) →
        // (125.33+88)*3 = 640, (37+40)*3 = 231 en pixels.
        app.on_container_click_full(640.0, 231.0, false, false);
        assert_eq!(app.items.len(), 0);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 5);
    }

    /// Hitbox de slot Vanilla **18×18** : 1 GUI px autour de l'icône prend la
    /// pile ; au-delà de la marge, non.
    #[test]
    fn slot_hitbox_is_18px_for_clicks() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::PlayerInventory);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_STONE, 12);
        let scale = menu::gui_scale(1280, 720);
        let l = menu::container_layout(ContainerKind::PlayerInventory, 1280.0, 720.0, scale);
        let gs = l
            .slots
            .iter()
            .find(|gs| gs.slot == SlotRef::Player(9))
            .unwrap();
        let cy = gs.rect[1] + gs.rect[3] / 2.0;
        // Marge de 1 GUI px (= `scale` px physiques) : au-delà, aucun ramassage.
        app.on_container_click_full(gs.rect[0] - scale - 1.0, cy, false, false);
        assert!(
            app.container.as_ref().unwrap().cursor.is_empty(),
            "au-delà de la marge : aucun ramassage"
        );
        assert_eq!(app.inventory.slots[9].count, 12);
        app.on_container_click_full(gs.rect[0] - 1.0, cy, false, false);
        assert_eq!(
            app.container.as_ref().unwrap().cursor.count,
            12,
            "1 px dans la marge : ramassage"
        );
        app.on_container_click_full(gs.rect[0] + gs.rect[2] / 2.0, cy, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 12);
        assert!(app.inventory.slots[9].is_empty());
    }

    #[test]
    fn shift_click_from_app_moves_stack() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::Crafting);
        // Vide l'inventaire et place une pile dans le sac (slot 9 = menu 10).
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        // Clic shift sur le slot (8+0*18, 84) du panneau : 1280/3 = 426.67 →
        // panneau à (125.33, 37) ; le slot menu 10 est à (133.33, 121) en GUI
        // → (400, 363) en pixels.
        let (sw, sh) = (1280.0, 720.0);
        let scale = menu::gui_scale(1280, 720);
        let l = menu::container_layout(ContainerKind::Crafting, sw, sh, scale);
        let gs = l
            .slots
            .iter()
            .find(|gs| gs.slot == SlotRef::Player(9))
            .unwrap();
        let hit = menu::slot_hit_rect(gs.rect);
        app.on_container_click_full(hit[0] + hit[2] / 2.0, hit[1] + hit[3] / 2.0, false, true);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.grid[0].count, 4, "shift-clic → grille de craft");
        assert!(app.inventory.slots[9].is_empty());
    }

    #[test]
    fn hotbar_key_swaps_hovered_slot() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::PlayerInventory);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_STONE, 12);
        app.inventory.slots[3] = ItemStack::new(BLOCK_OAK_PLANKS, 7);
        let scale = menu::gui_scale(1280, 720);
        let l = menu::container_layout(ContainerKind::PlayerInventory, 1280.0, 720.0, scale);
        let gs = l
            .slots
            .iter()
            .find(|gs| gs.slot == SlotRef::Player(9))
            .unwrap();
        let hit = menu::slot_hit_rect(gs.rect);
        app.input_state.mouse_position = (
            (hit[0] + hit[2] / 2.0) as f64,
            (hit[1] + hit[3] / 2.0) as f64,
        );
        app.on_container_hotbar_key(3);
        assert_eq!(app.inventory.slots[9].id, BLOCK_OAK_PLANKS);
        assert_eq!(app.inventory.slots[9].count, 7);
        assert_eq!(app.inventory.slots[3].id, BLOCK_STONE);
        assert_eq!(app.inventory.slots[3].count, 12);
    }

    /// Double-clic dans une fenêtre : premier clic = prise de pile, second clic
    /// rapproché = ramassage de tous les exemplaires identiques (`PICKUP_ALL`).
    #[test]
    fn double_click_gathers_matching_stacks() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_chest((40, 64, 40));
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        {
            let c = app.container.as_mut().unwrap();
            c.chest.slots[0] = ItemStack::new(BLOCK_STONE, 10);
            c.chest.slots[1] = ItemStack::new(BLOCK_STONE, 5);
        }
        let (x, y) = slot_center(&mut app, SlotRef::Chest(0));
        app.on_container_click_full(x, y, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 10);
        app.on_container_release(x, y, false);
        // Second clic rapproché : le `PICKUP_ALL` est joué au relâchement.
        app.on_container_click_full(x, y, false, false);
        assert_eq!(
            app.container.as_ref().unwrap().cursor.count,
            10,
            "PICKUP_ALL pas encore joué à l'appui"
        );
        app.on_container_release(x, y, false);
        assert_eq!(
            app.container.as_ref().unwrap().cursor.count,
            15,
            "second clic = ramassage des piles identiques"
        );
        assert!(app.container.as_ref().unwrap().chest.slots[1].is_empty());
    }

    /// Double-clic **droit** : Vanilla ne déclenche `PICKUP_ALL` qu'au bouton
    /// gauche (`AbstractContainerScreen.mouseReleased`, `button == 0`). Le
    /// second clic droit reste donc un clic normal.
    #[test]
    fn right_double_click_does_not_pickup_all() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_chest((41, 64, 40));
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        {
            let c = app.container.as_mut().unwrap();
            c.chest.slots[0] = ItemStack::new(BLOCK_STONE, 1);
            c.chest.slots[1] = ItemStack::new(BLOCK_STONE, 5);
        }
        let (x, y) = slot_center(&mut app, SlotRef::Chest(0));
        // 1er clic droit : moitié haute de 1 → tout sur le curseur, slot vide.
        app.on_container_click_full(x, y, true, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 1);
        // 2e clic droit rapproché : repose l'exemplaire, sans aspirer le slot 1.
        app.on_container_click_full(x, y, true, false);
        app.on_container_release(x, y, true);
        let c = app.container.as_ref().unwrap();
        assert!(c.cursor.is_empty(), "clic droit normal : exemplaire reposé");
        assert_eq!(c.chest.slots[0].count, 1);
        assert_eq!(
            c.chest.slots[1].count, 5,
            "PICKUP_ALL interdit au bouton droit"
        );
    }

    /// Glisser gauche dans une fenêtre : appui sur un slot avec pile portée,
    /// passage sur deux autres slots, relâchement → répartition égale.
    #[test]
    fn drag_split_distributes_across_painted_slots() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::PlayerInventory);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_STONE, 10);
        let (x9, y9) = slot_center(&mut app, SlotRef::Player(9));
        app.on_container_click_full(x9, y9, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 10);

        let (x0, y0) = slot_center(&mut app, SlotRef::Player(0));
        let (x1, y1) = slot_center(&mut app, SlotRef::Player(1));
        let (x2, y2) = slot_center(&mut app, SlotRef::Player(2));
        // Appui avec curseur non vide : clic différé, glisser ouvert.
        app.on_container_click_full(x0, y0, false, false);
        app.on_container_drag(x1, y1);
        app.on_container_drag(x2, y2);
        app.on_container_release(x2, y2, false);
        assert_eq!(app.inventory.slots[0].count, 3);
        assert_eq!(app.inventory.slots[1].count, 3);
        assert_eq!(app.inventory.slots[2].count, 3);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 1);
    }

    /// Glisser dans le picker créatif : les slots **joueur** du menu suivent le
    /// même `QUICK_CRAFT` que l'inventaire survie (pas de clic immédiat quand
    /// le curseur porte une pile).
    #[test]
    fn creative_drag_splits_across_player_slots() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.game_mode = crate::gamerules::GameMode::Creative;
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_STONE, 10);
        app.container
            .as_mut()
            .unwrap()
            .creative
            .as_mut()
            .unwrap()
            .set_tab(CreativeTab::Inventory);

        let layout = picker_layout(&mut app);
        let rect = |slot| {
            layout
                .slots
                .iter()
                .find(|s| s.slot == slot)
                .unwrap_or_else(|| panic!("slot {slot:?} absent"))
                .rect
        };
        let (x9, y9) = center(rect(CreativeSlotRef::Player(9)));
        let (x0, y0) = center(rect(CreativeSlotRef::Player(0)));
        let (x1, y1) = center(rect(CreativeSlotRef::Player(1)));
        let (x2, y2) = center(rect(CreativeSlotRef::Player(2)));

        app.on_container_click_full(x9, y9, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 10);
        // Appui avec curseur non vide : clic différé + glisser.
        app.on_container_click_full(x0, y0, false, false);
        app.on_container_drag(x1, y1);
        app.on_container_drag(x2, y2);
        app.on_container_release(x2, y2, false);
        assert_eq!(app.inventory.slots[0].count, 3);
        assert_eq!(app.inventory.slots[1].count, 3);
        assert_eq!(app.inventory.slots[2].count, 3);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 1);
    }

    /// Clic molette sur la grille du picker : la case est un vrai slot de menu
    /// (`CreativeScreenHandler`), la pile pleine va sur le curseur sans vider
    /// la grille.
    #[test]
    fn middle_click_creative_grid_clones_full_stack() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.game_mode = crate::gamerules::GameMode::Creative;
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let layout = picker_layout(&mut app);
        let grid0 = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Grid(0))
            .expect("case 0 du picker")
            .rect;
        let expected = app
            .container
            .as_mut()
            .unwrap()
            .creative
            .as_mut()
            .unwrap()
            .slot_stack(0)
            .expect("item dans la case 0");
        let (x, y) = center(grid0);
        app.on_container_middle_click(x, y);
        assert_eq!(app.container.as_ref().unwrap().cursor, expected);
        assert!(expected.count > 1, "pile pleine");
        // Curseur non vide : le clone est refusé, pas de remplacement.
        let before = app.container.as_ref().unwrap().cursor;
        app.on_container_middle_click(x, y);
        assert_eq!(app.container.as_ref().unwrap().cursor, before);
    }

    /// Clic molette en créatif : pile pleine copiée dans le curseur sans
    /// consommer le slot survolé (`ClickType.CLONE`).
    #[test]
    fn middle_click_clones_stack_in_creative() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.game_mode = crate::gamerules::GameMode::Creative;
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_STONE, 7);
        app.container
            .as_mut()
            .unwrap()
            .creative
            .as_mut()
            .unwrap()
            .set_tab(CreativeTab::Inventory);
        let layout = picker_layout(&mut app);
        let rect = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Player(9))
            .expect("slot joueur du picker")
            .rect;
        let (x, y) = center(rect);
        app.on_container_middle_click(x, y);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 64);
        assert_eq!(app.inventory.slots[9].count, 7, "slot intact");
    }

    /// Touche F : échange le slot survolé avec l'off-hand.
    #[test]
    fn offhand_key_swaps_hovered_slot() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::PlayerInventory);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_IRON_ORE, 4);
        app.inventory.slots[crate::inventory::OFFHAND_SLOT] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        let (x, y) = slot_center(&mut app, SlotRef::Player(9));
        app.input_state.mouse_position = (x as f64, y as f64);
        app.on_container_offhand_key();
        assert_eq!(app.inventory.slots[9].id, BLOCK_OAK_PLANKS);
        assert_eq!(
            app.inventory.slots[crate::inventory::OFFHAND_SLOT].id,
            BLOCK_IRON_ORE
        );
    }

    /// Touche F dans le picker créatif : échange l'off-hand avec le slot joueur
    /// survolé (les slots du picker sont les vrais slots du menu).
    #[test]
    fn offhand_key_swaps_hovered_creative_player_slot() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.game_mode = crate::gamerules::GameMode::Creative;
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_IRON_ORE, 4);
        app.container
            .as_mut()
            .unwrap()
            .creative
            .as_mut()
            .unwrap()
            .set_tab(CreativeTab::Inventory);
        let layout = picker_layout(&mut app);
        let rect = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Player(9))
            .expect("slot joueur 9")
            .rect;
        let (x, y) = center(rect);
        app.input_state.mouse_position = (x as f64, y as f64);
        app.on_container_offhand_key();
        assert_eq!(
            app.inventory.slots[crate::inventory::OFFHAND_SLOT].id,
            BLOCK_IRON_ORE
        );
        assert!(app.inventory.slots[9].is_empty());
    }

    /// Touche F en jeu (fenêtre fermée) : échange la hotbar sélectionnée avec
    /// l'off-hand, métadonnées comprises (`key.swapOffhand`).
    #[test]
    fn offhand_key_outside_container_swaps_selected_hotbar() {
        let (mut app, _registry_guard) = test_app_registry();
        app.inventory.select_slot(3);
        app.inventory.slots[3] = ItemStack::new(BLOCK_STONE, 4);
        app.inventory.slots[crate::inventory::OFFHAND_SLOT] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        let hotbar_meta = crate::minecraft_data::ItemMeta {
            custom_name: Some("Pioche".to_string()),
            ..Default::default()
        };
        let offhand_meta = crate::minecraft_data::ItemMeta {
            custom_name: Some("Bouclier".to_string()),
            ..Default::default()
        };
        app.inventory.set_meta(3, Some(hotbar_meta.clone()));
        app.inventory
            .set_meta(crate::inventory::OFFHAND_SLOT, Some(offhand_meta.clone()));

        assert!(app.swap_offhand_hotbar());
        assert_eq!(app.inventory.slots[3].id, BLOCK_OAK_PLANKS);
        assert_eq!(app.inventory.slots[3].count, 2);
        assert_eq!(
            app.inventory.meta(3),
            Some(&offhand_meta),
            "NBT de l'off-hand suit la pile"
        );
        assert_eq!(
            app.inventory.slots[crate::inventory::OFFHAND_SLOT].id,
            BLOCK_STONE
        );
        assert_eq!(
            app.inventory.meta(crate::inventory::OFFHAND_SLOT),
            Some(&hotbar_meta)
        );

        // Second échange : retour à l'état initial.
        assert!(app.swap_offhand_hotbar());
        assert_eq!(app.inventory.slots[3].id, BLOCK_STONE);
        assert_eq!(
            app.inventory.slots[crate::inventory::OFFHAND_SLOT].id,
            BLOCK_OAK_PLANKS
        );
    }

    /// Fermeture avec inventaire plein : l'excédent du curseur est jeté au sol
    /// (`placeItemBackInInventory`, Vanilla), jamais perdu silencieusement.
    #[test]
    fn closing_with_full_inventory_drops_cursor_overflow() {
        let (mut app, _registry_guard) = test_app_registry();
        app.player = Some(PlayerPhysics::new(Point3::new(2.5, 70.0, 2.5)));
        app.open_container(ContainerKind::PlayerInventory);
        for i in 0..crate::inventory::HOTBAR_SIZE + crate::inventory::INVENTORY_MAIN_SIZE {
            app.inventory.slots[i] = ItemStack::new(BLOCK_STONE, 64);
        }
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_OAK_PLANKS, 3);
        app.close_container();
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 3);
        assert_eq!(app.items[0].block_id, BLOCK_OAK_PLANKS);
    }

    /// Fermeture d'une station avec inventaire plein : l'item et le lapis non
    /// repris sont jetés avec leur NBT, comme `clearContainer` Vanilla.
    #[test]
    fn closing_station_with_full_inventory_drops_inputs() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.player = Some(PlayerPhysics::new(Point3::new(2.5, 70.0, 2.5)));
        app.open_enchanting((0, 64, 0));
        for i in 0..crate::inventory::HOTBAR_SIZE + crate::inventory::INVENTORY_MAIN_SIZE {
            app.inventory.slots[i] = ItemStack::new(BLOCK_STONE, 64);
        }
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let lapis = crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16;
        let meta = crate::minecraft_data::ItemMeta {
            custom_name: Some("Diamant nommé".to_string()),
            ..Default::default()
        };
        {
            let c = app.container.as_mut().unwrap();
            c.enchanting.item = ItemStack::new_item(diamond, 2);
            c.enchanting.item_meta = Some(meta.clone());
            c.enchanting.lapis = ItemStack::new_item(lapis, 3);
        }
        app.close_container();

        assert_eq!(app.items.len(), 2, "item + lapis jetés");
        let diamond_drop = app
            .items
            .iter()
            .find(|it| it.item_id == diamond)
            .expect("diamant jeté");
        assert_eq!(diamond_drop.count, 2);
        assert_eq!(
            diamond_drop
                .meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref()),
            Some("Diamant nommé"),
            "NBT conservé sur l'excédent"
        );
        let lapis_drop = app
            .items
            .iter()
            .find(|it| it.item_id == lapis)
            .expect("lapis jeté");
        assert_eq!(lapis_drop.count, 3);
    }

    #[test]
    fn dropping_a_smelted_item_uses_its_visual_block() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 70.0, 0.5)));
        app.open_furnace((0, 64, 0));
        let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
        app.container.as_mut().unwrap().cursor = ItemStack::new_item(ingot, 2);
        app.on_container_click_full(2.0, 2.0, false, false);
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].item_id, ingot, "l'entité connaît l'item pur");
        assert_eq!(
            app.items[0].block_id,
            crate::minecraft_data::id_by_name("iron_block").unwrap()
        );
        assert_eq!(app.items[0].count, 2);
    }

    /// Horloge par frame : 20 Hz, bornée à 5 pas, et cuisson du fourneau
    /// ouvert sans boucle de ticks du monde (`tick_furnaces_frame`).
    #[test]
    fn frame_clock_cooks_open_furnace_without_world_ticks() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::container::furnace::reset_clock();
        // dt d'une frame de 60 fps ≈ 16 ms : rien au premier appel.
        assert_eq!(crate::container::furnace::advance_clock(0.016), 0);
        // 250 ms d'un coup → 5 pas (borné comme la boucle de physique).
        assert_eq!(crate::container::furnace::advance_clock(0.25), 5);

        crate::container::furnace::reset_clock();
        let (mut app, _registry_guard) = test_app_registry();
        app.open_furnace((11, 64, 13));
        let c = app.container.as_mut().unwrap();
        c.furnace.slots[crate::container::SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        c.furnace.slots[crate::container::SLOT_FUEL] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        // 205 frames de 50 ms ≈ 200 ticks : la cuisson se termine même si la
        // boucle de ticks du monde est gelée par l'écran de fourneau.
        for _ in 0..205 {
            app.tick_furnaces_frame(0.05);
        }
        let c = app.container.as_ref().unwrap();
        let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
        assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].id, ingot);
        assert_eq!(c.furnace.slots[crate::container::SLOT_RESULT].count, 1);
        assert!(c.furnace.slots[crate::container::SLOT_INPUT].is_empty());
        crate::container::furnace::reset_clock();
    }

    #[test]
    fn prune_forgets_furnaces_without_block() {
        let (mut app, _registry_guard) = test_app_registry();
        // Chunk (20, 20) : exclusif à ce test (le registre des block entities
        // est global et l'élagage parcourt **toutes** les positions).
        let pos = (320, 64, 320);
        let (cx, cz) = (20, 20);
        crate::container::furnace::store_state(pos, crate::container::FurnaceState::default());
        // Monde sans chunk chargé : rien n'est oublié.
        app.tick_furnaces();
        assert!(crate::container::furnace::is_registered(pos));
        // Avec le chunk chargé mais un bloc non-fourneau : oublié.
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(cx, cz);
        }
        app.tick_furnaces();
        assert!(!crate::container::furnace::is_registered(pos));
        // Contrôle : un vrai bloc fourneau est conservé.
        if let Ok(mut world) = app.world.lock() {
            world.set_block_world(pos.0, pos.1, pos.2, BLOCK_FURNACE);
        }
        crate::container::furnace::store_state(pos, crate::container::FurnaceState::default());
        app.tick_furnaces();
        assert!(crate::container::furnace::is_registered(pos));
        crate::container::furnace::forget(pos);
    }

    // ───────────────────────── Coffres et hoppers ───────────────────────────

    /// Ouvre un coffre simple : état repris du registre, fermeture → état
    /// re-sauvegardé ; `GameState::Furnace` sert d'état d'écran générique.
    #[test]
    fn open_chest_single_round_trip() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (24, 64, 24);
        let mut state = ChestState::single();
        state.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        block_entity::store(pos, BlockEntity::Chest(state));

        app.open_chest(pos);
        assert_eq!(app.game_state, GameState::Furnace, "état d'écran générique");
        assert!(app.inventory.open);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.kind, ContainerKind::Chest);
        assert!(!c.chest_double());
        assert_eq!(c.chest.slots[0].count, 5);

        app.close_container();
        assert!(app.container.is_none());
        assert_eq!(app.game_state, GameState::Playing);
        match block_entity::take(pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].count, 5),
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
    }

    /// Statistiques d'ouverture : `open_chest` (coffre simple/piégé),
    /// `open_hopper` (`inspect_hopper`), `open_barrel`, `open_shulker_box`,
    /// `open_dispenser`/`open_dropper`, `open_beacon`, `open_ender_chest`.
    #[test]
    fn open_containers_increment_vanilla_stats() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let base = (400, 64, 400); // chunk (25, 25)
        {
            let mut w = app.world.lock().unwrap();
            w.get_or_create_chunk(25, 25);
            for x in (base.0 - 2)..=(base.0 + 20) {
                for y in (base.1 - 1)..=(base.1 + 3) {
                    for z in (base.2 - 2)..=(base.2 + 2) {
                        w.set_block_world(x, y, z, crate::world::chunk::BLOCK_AIR);
                    }
                }
            }
        }
        let before = crate::statistics::snapshot();

        // Coffre simple.
        let chest = crate::minecraft_data::id_by_name("chest").unwrap();
        app.world.lock().unwrap().set_block_world(base.0, base.1, base.2, chest);
        app.open_chest(base);
        app.close_container();
        assert_eq!(
            crate::statistics::snapshot().open_chest,
            before.open_chest + 1
        );

        // Coffre piégé → `trigger_trapped_chest`, pas `open_chest`.
        let trapped = crate::minecraft_data::id_by_name("trapped_chest").unwrap();
        let pos = (base.0 + 2, base.1, base.2);
        app.world.lock().unwrap().set_block_world(pos.0, pos.1, pos.2, trapped);
        app.open_chest(pos);
        app.close_container();
        let s = crate::statistics::snapshot();
        assert_eq!(s.open_chest, before.open_chest + 1);
        assert_eq!(s.trigger_trapped_chest, before.trigger_trapped_chest + 1);

        // Entonnoir.
        let hopper = crate::world::block_entity::hopper::hopper_block_id();
        let pos = (base.0 + 4, base.1, base.2);
        app.world.lock().unwrap().set_block_world(pos.0, pos.1, pos.2, hopper);
        app.open_hopper(pos);
        app.close_container();
        assert_eq!(
            crate::statistics::snapshot().inspect_hopper,
            before.inspect_hopper + 1
        );

        // Tonneau.
        let barrel = crate::minecraft_data::id_by_name("barrel").unwrap();
        let pos = (base.0 + 6, base.1, base.2);
        app.world.lock().unwrap().set_block_world(pos.0, pos.1, pos.2, barrel);
        app.open_barrel(pos);
        app.close_container();
        assert_eq!(
            crate::statistics::snapshot().open_barrel,
            before.open_barrel + 1
        );

        // Boîte de shulker.
        let shulker = crate::minecraft_data::id_by_name("shulker_box").unwrap();
        let pos = (base.0 + 8, base.1, base.2);
        app.world.lock().unwrap().set_block_world(pos.0, pos.1, pos.2, shulker);
        app.open_shulker_box(pos);
        app.close_container();
        assert_eq!(
            crate::statistics::snapshot().open_shulker_box,
            before.open_shulker_box + 1
        );

        // Distributeur et goutteur.
        let dispenser = crate::minecraft_data::id_by_name("dispenser").unwrap();
        let dropper = crate::minecraft_data::id_by_name("dropper").unwrap();
        let p1 = (base.0 + 10, base.1, base.2);
        let p2 = (base.0 + 12, base.1, base.2);
        {
            let mut w = app.world.lock().unwrap();
            w.set_block_world(p1.0, p1.1, p1.2, dispenser);
            w.set_block_world(p2.0, p2.1, p2.2, dropper);
        }
        app.open_dispenser(p1);
        app.close_container();
        app.open_dispenser(p2);
        app.close_container();
        let s = crate::statistics::snapshot();
        assert_eq!(s.inspect_dispenser, before.inspect_dispenser + 1);
        assert_eq!(s.inspect_dropper, before.inspect_dropper + 1);

        // Balise.
        let beacon = crate::minecraft_data::id_by_name("beacon").unwrap();
        let pos = (base.0 + 14, base.1, base.2);
        app.world.lock().unwrap().set_block_world(pos.0, pos.1, pos.2, beacon);
        app.open_beacon(pos);
        app.close_container();
        assert_eq!(
            crate::statistics::snapshot().interact_with_beacon,
            before.interact_with_beacon + 1
        );

        // Coffre de l'Ender (air au-dessus).
        let ender = crate::minecraft_data::id_by_name("ender_chest").unwrap();
        let pos = (base.0 + 16, base.1, base.2);
        {
            let mut w = app.world.lock().unwrap();
            w.set_block_world(pos.0, pos.1, pos.2, ender);
            w.set_block_world(pos.0, pos.1 + 1, pos.2, crate::world::chunk::BLOCK_AIR);
        }
        app.open_ender_chest(pos);
        app.close_container();
        assert_eq!(
            crate::statistics::snapshot().open_enderchest,
            before.open_enderchest + 1
        );
    }

    /// Le coffre ouvert est replié dans le registre avant chaque rendu
    /// (`App::flush_open_block_entity`) : sans cela, `snapshot_all` ne le voit
    /// plus et le bloc **disparaît** dès l'ouverture.
    #[test]
    fn open_chest_is_flushed_for_rendering() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (26, 64, 26);
        let mut state = ChestState::single();
        state.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        block_entity::store(pos, BlockEntity::Chest(state));

        app.open_chest(pos);
        assert!(
            !block_entity::is_registered(pos),
            "état ouvert porté par la fenêtre"
        );
        app.flush_open_block_entity();
        match block_entity::get(pos) {
            Some(BlockEntity::Chest(c)) => assert_eq!(c.slots[0].count, 2),
            other => panic!("coffre visible attendu, obtenu {other:?}"),
        }
        app.close_container();
        block_entity::forget(pos);
    }

    /// Deux coffres adjacents sur l'axe X = **double coffre** : 54 slots
    /// partagés, état à la clé canonique (ouest), ouverture par la moitié est.
    #[test]
    fn open_chest_double_shares_54_slots() {
        let (mut app, _registry_guard) = test_app_registry();
        let west = (32, 64, 32);
        let east = (33, 64, 32);
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(2, 2);
            world.set_block_world(west.0, west.1, west.2, chest_id);
            world.set_block_world(east.0, east.1, east.2, chest_id);
        }
        // État du couple au slot 30 (inaccessible pour un coffre simple).
        let mut state = ChestState::double();
        state.slots[30] = ItemStack::new(BLOCK_STONE, 9);
        block_entity::store_chest(west, Some(east), state);

        // Ouverture par la moitié **est** : retrouve l'état du couple.
        app.open_chest(east);
        let c = app.container.as_ref().unwrap();
        assert!(c.chest_double());
        assert_eq!(c.chest.slot_count(), 54);
        assert_eq!(c.chest.slots[30].count, 9);
        assert_eq!(c.chest_pos, Some(west), "clé canonique ouest");
        assert_eq!(c.kind.title_double(c.chest_double()), "Large Chest");

        app.close_container();
        assert!(
            block_entity::is_registered(west),
            "état sauvegardé à l'ouest"
        );
        assert!(!block_entity::is_registered(east));
        block_entity::forget(west);
    }

    /// Deux moitiés de coffre ouvertes **séparément** (états simples distincts)
    /// sont fusionnées à l'ouverture : aucun contenu n'est perdu, ouest puis
    /// est (comme `CompoundContainer`).
    #[test]
    fn open_chest_merges_separately_opened_halves() {
        let (mut app, _registry_guard) = test_app_registry();
        let west = (52, 64, 52);
        let east = (53, 64, 52);
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(3, 3);
            world.set_block_world(west.0, west.1, west.2, chest_id);
            world.set_block_world(east.0, east.1, east.2, chest_id);
        }
        let mut w = ChestState::single();
        w.slots[0] = ItemStack::new(BLOCK_STONE, 3);
        let mut e = ChestState::single();
        e.slots[0] = ItemStack::new(BLOCK_IRON_ORE, 7);
        block_entity::store_chest(west, None, w);
        block_entity::store_chest(east, None, e);

        // Ouverture par l'est : l'état fusionné de 54 slots est à l'ouest.
        app.open_chest(east);
        let c = app.container.as_ref().unwrap();
        assert!(c.chest_double());
        assert_eq!(c.chest.slots[0].id, BLOCK_STONE);
        assert!(
            c.chest.slots[27..]
                .iter()
                .any(|s| s.id == BLOCK_IRON_ORE && s.count == 7),
            "contenu de la moitié est conservé"
        );
        app.close_container();
        match block_entity::take_chest(west, Some(east)) {
            state => {
                assert!(state.double);
                assert_eq!(state.slots[0].count, 3);
                assert!(state.slots[27..].iter().any(|s| s.id == BLOCK_IRON_ORE));
            }
        }
        block_entity::forget(west);
        block_entity::forget(east);
    }

    /// Coffre de **structure** (table en attente posée au worldgen) : l'ouverture
    /// tire la table une seule fois (`unpackLootTable`), le contenu persiste à
    /// la fermeture et la table n'est plus attachée.
    #[test]
    fn open_structure_chest_unpacks_loot_once() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (120, 64, 120); // chunk (7, 7), exclusif à ce test
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(7, 7);
            world.set_block_world(pos.0, pos.1, pos.2, chest_id);
        }
        block_entity::set_pending_chest_loot(pos, "chests/desert_pyramid");
        assert!(
            block_entity::pending_chest_loot(pos).is_some(),
            "table en attente"
        );

        app.open_chest(pos);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.kind, ContainerKind::Chest);
        assert_eq!(c.chest.loot_table, None, "table tirée puis effacée");
        let filled = (0..27).filter(|&i| !c.chest.slots[i].is_empty()).count();
        // Vanilla `shuffleAndSplitItems` découpe les piles > 1 tant qu'il
        // reste des slots libres (jusqu'à 27 pour un coffre simple).
        assert!(
            (1..=27).contains(&filled),
            "coffre de structure rempli ({filled})"
        );
        assert!(
            c.chest.slots[27..].iter().all(|s| s.is_empty()),
            "aucun butin hors des 27 slots du coffre simple"
        );
        let contents: Vec<ItemStack> = c.chest.slots[..27].to_vec();

        app.close_container();
        match block_entity::take(pos) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[..27], contents[..], "contenu persisté");
                assert_eq!(c.loot_table, None, "plus de table après tirage");
                assert!(!c.is_empty());
                // Repose l'état pour la réouverture (le `take` l'a retiré).
                block_entity::store_chest(pos, None, c);
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }

        // Rouvrir : contenu repris tel quel, aucun second tirage.
        app.open_chest(pos);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.chest.slots[..27], contents[..]);
        app.close_container();
        block_entity::forget(pos);
    }

    /// Shift-clic dans un coffre : sac → coffre puis coffre → joueur (hotbar,
    /// en partant de la fin), via le vrai routage de clic.
    #[test]
    fn shift_click_in_chest_moves_both_ways() {
        let (mut app, _registry_guard) = test_app_registry();
        app.open_chest((40, 64, 40));
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);

        let scale = menu::gui_scale(1280, 720);
        let l = menu::container_layout_ex(ContainerKind::Chest, false, 1280.0, 720.0, scale);
        let click_slot = |app: &mut App, slot: SlotRef| {
            let gs = l.slots.iter().find(|gs| gs.slot == slot).unwrap();
            let hit = menu::slot_hit_rect(gs.rect);
            app.on_container_click_full(hit[0] + hit[2] / 2.0, hit[1] + hit[3] / 2.0, false, true);
        };
        click_slot(&mut app, SlotRef::Player(9));
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.chest.slots[0].count, 4, "sac → coffre");
        assert!(app.inventory.slots[9].is_empty());

        click_slot(&mut app, SlotRef::Chest(0));
        let c = app.container.as_ref().unwrap();
        assert!(c.chest.slots[0].is_empty(), "coffre → joueur");
        assert_eq!(
            app.inventory.slots[8].count, 4,
            "hotbar slot 8 (première libre en partant de la fin)"
        );
    }

    /// `drop_contents` : le contenu du coffre est jeté au sol (au centre du
    /// bloc, comme `Block.popResource`) et l'état est oublié.
    #[test]
    fn drop_contents_drops_stacks_and_forgets() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (48, 64, 48);
        let mut state = ChestState::single();
        state.slots[0] = ItemStack::new(BLOCK_STONE, 3);
        state.slots[10] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        block_entity::store(pos, BlockEntity::Chest(state));
        let chest_id = block_entity::chest::chest_block_id();

        app.drop_contents(pos, chest_id);
        assert_eq!(app.items.len(), 2);
        assert_eq!(app.items[0].count, 3);
        assert_eq!(app.items[0].block_id, BLOCK_STONE);
        assert_eq!(
            app.items[0].position.x.floor() as i32,
            48,
            "drop au centre du bloc"
        );
        assert_eq!(app.items[0].position.z.floor() as i32, 48);
        assert!(
            !block_entity::is_registered(pos),
            "état oublié après le drop"
        );
        // Position déjà vide : rien de plus.
        app.drop_contents(pos, chest_id);
        assert_eq!(app.items.len(), 2);
    }

    /// Casse d'un coffre : le jeu tient déjà le verrou du monde, donc la
    /// moitié voisine est lue **sous ce verrou** et passée à
    /// `drop_contents_with_partner`. Un `self.world.lock()` supplémentaire
    /// figerait le jeu (Mutex non réentrant).
    #[test]
    fn break_double_chest_reuses_held_world_lock_for_partner() {
        let (mut app, _registry_guard) = test_app_registry();
        let west = (58, 64, 58);
        let east = (59, 64, 58);
        let chest_id = block_entity::chest::chest_block_id();
        let world = app.world.clone();
        if let Ok(mut w) = world.lock() {
            w.get_or_create_chunk(3, 3);
            w.set_block_world(west.0, west.1, west.2, chest_id);
            w.set_block_world(east.0, east.1, east.2, chest_id);
        }
        let mut state = ChestState::double();
        state.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        state.slots[27] = ItemStack::new(BLOCK_IRON_ORE, 4);
        block_entity::store_chest(west, Some(east), state);

        let mut w = world.lock().unwrap();
        let partner = block_entity::chest::find_partner(west, |x, y, z| {
            w.get_block_world(x, y, z)
        });
        app.drop_contents_with_partner(west, partner);
        drop(w);

        assert_eq!(partner, Some(east));
        assert_eq!(app.items.len(), 1, "seule la moitié ouest tombe");
        assert_eq!(app.items[0].block_id, BLOCK_STONE);
        assert_eq!(app.items[0].count, 2);
        match block_entity::get(east) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[0].count, 4, "contenu est conservé et décalé");
                assert!(!c.double, "la moitié survivante redevient simple");
            }
            other => panic!("moitié est attendue, obtenu {other:?}"),
        }
        block_entity::forget(east);
    }

    /// Moitié orpheline (l'autre bloc a disparu hors du chemin de casse) :
    /// l'ouverture replie les slots 27..53 dans le coffre simple, sans les
    /// perdre ni les laisser inaccessibles.
    #[test]
    fn open_orphan_double_chest_collapses_hidden_half() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (70, 64, 70);
        let mut state = ChestState::double();
        state.slots[30] = ItemStack::new(BLOCK_IRON_ORE, 7);
        block_entity::store(pos, BlockEntity::Chest(state));

        app.open_chest(pos);
        let c = app.container.as_ref().unwrap();
        assert!(!c.chest_double());
        assert_eq!(c.chest.slot_count(), 27);
        assert_eq!(c.chest.slots[0].count, 7, "moitié est repliée");
        assert!(c.chest.slots[27..].iter().all(|s| s.is_empty()));

        app.close_container();
        match block_entity::take(pos) {
            Some(BlockEntity::Chest(c)) => {
                assert!(!c.double);
                assert_eq!(c.slots[0].count, 7);
                assert!(c.slots[27..].iter().all(|s| s.is_empty()));
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        for slot in app.inventory.slots.iter_mut() {
            *slot = ItemStack::EMPTY;
        }
    }

    /// Casse d'un coffre **ouvert** (explosion, commande, autre joueur) :
    /// l'état de la fenêtre est plus récent que le registre, il doit être jeté
    /// au sol, et la fenêtre détachée pour qu'une fermeture ultérieure ne
    /// recrée pas un bloc entity fantôme à la position devenue de l'air.
    #[test]
    fn break_open_chest_drops_latest_contents_without_resurrection() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (64, 64, 64);
        app.open_chest(pos);
        {
            let c = app.container.as_mut().unwrap();
            c.chest.slots[0] = ItemStack::new(BLOCK_STONE, 5);
            // Slot masqué d'un coffre simple : ne doit pas tomber.
            c.chest.slots[30] = ItemStack::new(BLOCK_IRON_ORE, 2);
        }
        app.drop_contents_with_partner(pos, None);
        assert_eq!(app.items.len(), 1, "seul le slot accessible tombe");
        assert_eq!(app.items[0].block_id, BLOCK_STONE);
        assert_eq!(app.items[0].count, 5);
        assert!(
            !block_entity::is_registered(pos),
            "aucun état réécrit après la casse"
        );
        let c = app.container.as_ref().expect("fenêtre encore ouverte");
        assert_eq!(c.chest_pos, None, "fenêtre détachée du bloc cassé");
        assert!(c.chest.is_empty());
        // Une fermeture ne doit rien réécrire.
        app.close_container();
        assert!(!block_entity::is_registered(pos));
        for slot in app.inventory.slots.iter_mut() {
            *slot = ItemStack::EMPTY;
        }
    }

    /// Casse de la moitié ouest d'un **double coffre ouvert** : le contenu le
    /// plus récent de la fenêtre est pris en compte, la moitié est tombe
    /// seule, et la moitié est survit avec ses propres slots (décalés).
    #[test]
    fn break_open_double_chest_keeps_other_half_contents() {
        let (mut app, _registry_guard) = test_app_registry();
        let west = (66, 64, 66);
        let east = (67, 64, 66);
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(4, 4);
            world.set_block_world(west.0, west.1, west.2, chest_id);
            world.set_block_world(east.0, east.1, east.2, chest_id);
        }
        let mut state = ChestState::double();
        state.slots[0] = ItemStack::new(BLOCK_STONE, 2); // ouest
        state.slots[27] = ItemStack::new(BLOCK_IRON_ORE, 4); // est
        block_entity::store_chest(west, Some(east), state);

        app.open_chest(west);
        // Modification la plus récente, pas encore repliée dans le registre.
        app.container.as_mut().unwrap().chest.slots[0].count = 3;
        app.drop_contents_with_partner(west, Some(east));

        assert_eq!(app.items.len(), 1, "moitié ouest seule");
        assert_eq!(app.items[0].block_id, BLOCK_STONE);
        assert_eq!(app.items[0].count, 3, "état de la fenêtre prioritaire");
        match block_entity::get(east) {
            Some(BlockEntity::Chest(c)) => {
                assert!(!c.double, "la moitié survivante redevient simple");
                assert_eq!(c.slots[0].count, 4, "contenu est conservé");
            }
            other => panic!("moitié est attendue, obtenu {other:?}"),
        }
        assert!(
            !block_entity::is_registered(west),
            "pas de doublon à l'ouest"
        );
        let c = app.container.as_ref().expect("fenêtre encore ouverte");
        assert_eq!(c.chest_pos, None);
        app.close_container();
        assert!(
            !block_entity::is_registered(west),
            "fermeture sans résurrection"
        );
        block_entity::forget(east);
        for slot in app.inventory.slots.iter_mut() {
            *slot = ItemStack::EMPTY;
        }
    }

    /// Cycle complet sans panique : double coffre, ouverture par la moitié
    /// est, shift-clic, snapshot/sauvegarde, fermeture, casse des deux
    /// moitiés, réouverture. Vérifie au passage que les slots 27..53 restent
    /// accessibles et que rien ne sort des bornes.
    #[test]
    fn chest_double_lifecycle_save_break_no_panic() {
        let (mut app, _registry_guard) = test_app_registry();
        let west = (68, 64, 68);
        let east = (69, 64, 68);
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(4, 4);
            world.set_block_world(west.0, west.1, west.2, chest_id);
            world.set_block_world(east.0, east.1, east.2, chest_id);
        }
        let mut state = ChestState::double();
        state.slots[53] = ItemStack::new(BLOCK_STONE, 1);
        block_entity::store_chest(west, Some(east), state);

        app.open_chest(east);
        assert!(app.container.as_ref().unwrap().chest_double());
        for i in 0..crate::world::block_entity::DOUBLE_CHEST_SLOTS {
            // Lecture/écriture de chaque slot via les accesseurs publics : aucun
            // index ne doit paniquer, y compris les slots de la moitié est.
            let stack = app
                .container
                .as_ref()
                .unwrap()
                .slot_stack(crate::container::SlotRef::Chest(i), &app.inventory);
            assert!(stack.count <= crate::inventory::MAX_STACK);
        }
        app.container.as_mut().unwrap().chest.slots[30] = ItemStack::new(BLOCK_IRON_ORE, 7);
        let snapshot = app.block_entities_snapshot();
        assert!(snapshot.iter().any(|s| {
            s.pos == [west.0 as i64, west.1 as i64, west.2 as i64]
        }));
        app.restore_block_entities(&snapshot);
        app.close_container();

        // Casse de la moitié ouest, puis de l'est : aucune panique, aucun
        // contenu dupliqué.
        app.drop_contents_with_partner(west, Some(east));
        let dropped = app.items.len();
        block_entity::forget(east);
        app.drop_contents_with_partner(east, None);
        assert!(app.items.len() >= dropped);
        block_entity::forget(west);
        block_entity::forget(east);
    }

    /// Hopper au-dessus d'un coffre **ouvert** : le transfert (toutes les
    /// 8 ticks, premier immédiat) est visible dans la fenêtre ouverte.
    #[test]
    fn hopper_transfers_into_open_chest() {
        let (mut app, _registry_guard) = test_app_registry();
        let chest_pos = (56, 64, 56);
        let hopper_pos = (56, 65, 56);
        app.open_chest(chest_pos);
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        block_entity::store(hopper_pos, BlockEntity::Hopper(h));

        app.tick_block_entities(); // premier tick : poussée immédiate
        let c = app.container.as_ref().unwrap();
        assert_eq!(
            c.chest.slots[0].count, 1,
            "coffre ouvert alimenté par le hopper"
        );

        // 7 ticks plus tard : rien ; 8e : deuxième item.
        for _ in 0..7 {
            app.tick_block_entities();
        }
        assert_eq!(app.container.as_ref().unwrap().chest.slots[0].count, 1);
        app.tick_block_entities();
        assert_eq!(app.container.as_ref().unwrap().chest.slots[0].count, 2);

        app.close_container();
        block_entity::forget(chest_pos);
        block_entity::forget(hopper_pos);
    }

    /// Hopper au-dessus d'un **composteur** : l'item compostable est poussé
    /// dans `ComposterBlock.InputContainer` (niveau 0 → 1 garanti), consommé
    /// côté hopper, cooldown 8, et le `levelEvent(1500)` est mis en file pour
    /// le son/les particules.
    #[test]
    fn hopper_feeds_composter() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let composter_pos = (60, 64, 60);
        let hopper_pos = (60, 65, 60);
        let composter_id = crate::minecraft_data::id_by_name("composter").unwrap();
        let hopper_id = crate::world::block_entity::hopper::hopper_block_id();
        {
            let Ok(mut world) = app.world.lock() else {
                panic!("monde");
            };
            world.get_or_create_chunk(3, 3);
            world.set_state_world(
                composter_pos.0,
                composter_pos.1,
                composter_pos.2,
                crate::world::block::default_state(composter_id),
            );
            world.set_block_world(
                hopper_pos.0,
                hopper_pos.1,
                hopper_pos.2,
                hopper_id,
            );
        }
        let cake = crate::minecraft_data::item_id_by_name("cake").unwrap() as u16;
        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new_item(cake, 2);
        block_entity::store(hopper_pos, BlockEntity::Hopper(h));

        app.tick_block_entities(); // cooldown 0 : premier transfert immédiat

        let restant = match block_entity::take(hopper_pos) {
            Some(BlockEntity::Hopper(h)) => {
                assert_eq!(
                    h.cooldown,
                    crate::world::block_entity::HOPPER_MOVE_SPEED,
                    "cooldown 8 après le transfert"
                );
                h.slots[0].count
            }
            other => panic!("hopper attendu, obtenu {other:?}"),
        };
        assert_eq!(restant, 1, "un exemplaire poussé dans le composteur");
        {
            let Ok(mut world) = app.world.lock() else {
                panic!("monde");
            };
            let state = world.get_state_world(
                composter_pos.0,
                composter_pos.1,
                composter_pos.2,
            );
            assert_eq!(
                crate::world::block::composter::level(state),
                Some(1),
                "niveau 0 + compostable : montée garantie"
            );
            assert!(
                world.take_composter_fills().is_empty(),
                "levelEvent 1500 drainé par le tick des block entities"
            );
        }
    }

    /// Ouvre un hopper : état repris (slots + compteur), fermeture → état
    /// re-sauvegardé.
    #[test]
    fn open_hopper_round_trip() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (80, 64, 80);
        let mut h = HopperState::default();
        h.slots[2] = ItemStack::new(BLOCK_STONE, 1);
        h.cooldown = 3;
        block_entity::store(pos, BlockEntity::Hopper(h));

        app.open_hopper(pos);
        assert_eq!(app.game_state, GameState::Furnace);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.kind, ContainerKind::Hopper);
        assert_eq!(c.hopper.slots[2].count, 1);

        app.close_container();
        match block_entity::take(pos) {
            Some(BlockEntity::Hopper(h)) => {
                assert_eq!(h.slots[2].count, 1);
                assert_eq!(h.cooldown, 3);
            }
            other => panic!("hopper attendu, obtenu {other:?}"),
        }
    }

    /// Élagage générique : un coffre dont le bloc a disparu est oublié (chunk
    /// chargé), un vrai bloc coffre est conservé.
    #[test]
    fn prune_forgets_chests_and_hoppers() {
        let (mut app, _registry_guard) = test_app_registry();
        // Chunk (21, 21) : exclusif à ce test (registre global).
        let pos = (336, 64, 336);
        let (cx, cz) = (21, 21);
        block_entity::store(pos, BlockEntity::Chest(ChestState::single()));
        // Chunk non chargé : conservé.
        app.tick_block_entities();
        assert!(block_entity::is_registered(pos));
        // Chunk chargé mais bloc non-coffre : oublié.
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(cx, cz);
        }
        app.tick_block_entities();
        assert!(!block_entity::is_registered(pos));
        // Un vrai bloc coffre est conservé.
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.set_block_world(pos.0, pos.1, pos.2, chest_id);
        }
        block_entity::store(pos, BlockEntity::Chest(ChestState::single()));
        app.tick_block_entities();
        assert!(block_entity::is_registered(pos));
        block_entity::forget(pos);
    }

    // ───────────────────── Tonneaux, panneaux, spawners, feux ────────────────

    /// Ouvre un tonneau : état repris du registre, fermeture → re-sauvegardé
    /// en `BlockEntity::Barrel` ; un tonneau de **structure** (table en attente
    /// `chests/<structure>`) est tiré une seule fois à l'ouverture.
    #[test]
    fn open_barrel_round_trip_and_structure_loot() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (432, 64, 432);
        let mut b = BarrelState::single();
        b.slots[2] = ItemStack::new(BLOCK_STONE, 7);
        block_entity::store(pos, BlockEntity::Barrel(b));

        app.open_barrel(pos);
        assert_eq!(app.game_state, GameState::Furnace, "état d'écran générique");
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.kind, ContainerKind::Chest, "menu de coffre simple");
            assert_eq!(c.container_slots(), 27);
            assert_eq!(c.barrel.as_ref().unwrap().slots[2].count, 7);
        }
        app.close_container();
        match block_entity::take(pos) {
            Some(BlockEntity::Barrel(b)) => assert_eq!(b.slots[2].count, 7),
            other => panic!("tonneau attendu, obtenu {other:?}"),
        }

        // Tonneau de structure jamais ouvert : tirage paresseux à l'ouverture.
        let pos2 = (433, 64, 432);
        block_entity::set_pending_chest_loot(pos2, "chests/pillager_outpost");
        app.open_barrel(pos2);
        {
            let c = app.container.as_ref().unwrap();
            let b = c.barrel.as_ref().unwrap();
            assert_eq!(b.loot_table, None, "table tirée puis effacée");
            assert!(b.slots.iter().any(|s| !s.is_empty()), "butin tiré");
        }
        app.close_container();
        block_entity::forget(pos2);
    }

    /// Ouverture/fermeture d'un tonneau et d'un coffre : la propriété `open`
    /// du tonneau suit l'état (`BarrelBlockEntity.updateBlockState`) et les
    /// vibrations `CONTAINER_OPEN`/`CONTAINER_CLOSE` sont émises (capteurs
    /// sculk / Warden).
    #[test]
    fn container_open_close_emits_events_and_updates_barrel_state() {
        use crate::world::game_event::GameEvent;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let barrel_id = crate::minecraft_data::id_by_name("barrel").unwrap();
        let chest_id = block_entity::chest::chest_block_id();
        let barrel_pos: Pos = (436, 64, 436);
        let chest_pos: Pos = (438, 64, 436);
        {
            let mut world = app.world.lock().unwrap();
            world.get_or_create_chunk(barrel_pos.0.div_euclid(16), barrel_pos.2.div_euclid(16));
            world.set_block_world(
                barrel_pos.0,
                barrel_pos.1,
                barrel_pos.2,
                crate::world::block::default_state(barrel_id),
            );
            world.set_block_world(
                chest_pos.0,
                chest_pos.1,
                chest_pos.2,
                crate::world::block::default_state(chest_id),
            );
            world.vibration_log.clear();
        }

        app.open_barrel(barrel_pos);
        {
            let world = app.world.lock().unwrap();
            let state = world.get_state_world(barrel_pos.0, barrel_pos.1, barrel_pos.2);
            assert_eq!(
                crate::world::block::property(state, "open"),
                Some("true"),
                "tonneau ouvert dans l'état de bloc"
            );
            let open_event = world
                .vibration_log
                .iter()
                .find(|(_, ev, _)| *ev == GameEvent::ContainerOpen)
                .expect("CONTAINER_OPEN émis");
            assert_eq!(open_event.2, [436.5, 64.5, 436.5]);
        }
        app.close_container();
        {
            let world = app.world.lock().unwrap();
            let state = world.get_state_world(barrel_pos.0, barrel_pos.1, barrel_pos.2);
            assert_eq!(
                crate::world::block::property(state, "open"),
                Some("false"),
                "tonneau refermé"
            );
            assert!(
                world
                    .vibration_log
                    .iter()
                    .any(|(_, ev, _)| *ev == GameEvent::ContainerClose),
                "CONTAINER_CLOSE émis"
            );
        }

        // Coffre : même couple d'événements à sa position canonique.
        app.world.lock().unwrap().vibration_log.clear();
        app.open_chest(chest_pos);
        app.close_container();
        let world = app.world.lock().unwrap();
        let events: Vec<GameEvent> = world
            .vibration_log
            .iter()
            .map(|(_, ev, _)| *ev)
            .collect();
        assert!(events.contains(&GameEvent::ContainerOpen));
        assert!(events.contains(&GameEvent::ContainerClose));
        block_entity::forget(barrel_pos);
        block_entity::forget(chest_pos);
    }

    /// Casse d'un tonneau **ouvert** : le contenu le plus récent de la fenêtre
    /// tombe, puis la fenêtre est détachée pour ne pas ressusciter le bloc à
    /// la fermeture (`BarrelBlockEntity` vit dans le menu tant qu'il est ouvert).
    #[test]
    fn breaking_open_barrel_drops_latest_contents_without_resurrection() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (441, 64, 441);
        let mut b = BarrelState::single();
        b.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        block_entity::store(pos, BlockEntity::Barrel(b));
        app.open_barrel(pos);
        app.container
            .as_mut()
            .unwrap()
            .barrel
            .as_mut()
            .unwrap()
            .slots[0]
            .count = 6;
        let barrel_id = crate::minecraft_data::id_by_name("barrel").expect("barrel");
        app.drop_contents(pos, barrel_id);
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 6, "contenu vivant du tonneau ouvert");
        assert!(app.container.as_ref().unwrap().barrel.is_none(), "fenêtre détachée");
        app.close_container();
        assert!(
            !block_entity::is_registered(pos),
            "aucune résurrection à la fermeture"
        );
    }

    /// Distributeur : ouverture par API, dépôt/retrait par coordonnées de
    /// clic, shift-clic dans les deux sens, fermeture → état re-sauvegardé.
    #[test]
    fn open_dispenser_round_trip_and_clicks() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (442, 64, 442);
        let mut state = block_entity::DispenserState::new(false);
        state.slots[4] = ItemStack::new(BLOCK_STONE, 3);
        block_entity::store(pos, BlockEntity::Dispenser(state));

        app.open_dispenser(pos);
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(app.inventory.open);
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.kind, ContainerKind::Dispenser);
            assert_eq!(c.container_slots(), 9);
            assert_eq!(c.dispenser_pos, Some(pos));
            assert_eq!(c.dispenser.as_ref().unwrap().slots[4].count, 3);
            assert_eq!(c.menu_slots().len(), 9 + 27 + 9);
        }
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);

        // Dépôt : clic gauche sur Player(9) puis Dispenser(2).
        let (px, py) = slot_center(&mut app, SlotRef::Player(9));
        app.on_container_click_full(px, py, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 4);
        let (dx, dy) = slot_center(&mut app, SlotRef::Dispenser(2));
        app.on_container_click_full(dx, dy, false, false);
        app.on_container_release(dx, dy, false);
        {
            let c = app.container.as_ref().unwrap();
            assert!(c.cursor.is_empty());
            assert_eq!(c.dispenser.as_ref().unwrap().slots[2].id, BLOCK_OAK_PLANKS);
            assert_eq!(c.dispenser.as_ref().unwrap().slots[2].count, 4);
        }

        // Retrait : clic Dispenser(4) (pierre ×3) puis Player(10).
        let (x4, y4) = slot_center(&mut app, SlotRef::Dispenser(4));
        app.on_container_click_full(x4, y4, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.id, BLOCK_STONE);
        let (x10, y10) = slot_center(&mut app, SlotRef::Player(10));
        app.on_container_click_full(x10, y10, false, false);
        app.on_container_release(x10, y10, false);
        assert_eq!(app.inventory.slots[10].count, 3);
        assert!(app
            .container
            .as_ref()
            .unwrap()
            .dispenser
            .as_ref()
            .unwrap()
            .slots[4]
            .is_empty());

        // Shift-clic : sac → machine puis machine → joueur.
        app.inventory.slots[11] = ItemStack::new(BLOCK_IRON_ORE, 6);
        let (x11, y11) = slot_center(&mut app, SlotRef::Player(11));
        app.on_container_click_full(x11, y11, false, true);
        {
            let d = app
                .container
                .as_ref()
                .unwrap()
                .dispenser
                .as_ref()
                .unwrap();
            assert_eq!(d.slots[0].id, BLOCK_IRON_ORE);
            assert_eq!(d.slots[0].count, 6);
        }
        assert!(app.inventory.slots[11].is_empty());
        let (x0, y0) = slot_center(&mut app, SlotRef::Dispenser(0));
        app.on_container_click_full(x0, y0, false, true);
        assert!(app
            .container
            .as_ref()
            .unwrap()
            .dispenser
            .as_ref()
            .unwrap()
            .slots[0]
            .is_empty());
        assert_eq!(
            app.inventory.slots[8].id, BLOCK_IRON_ORE,
            "hotbar, première case libre en partant de la fin"
        );

        // Fermeture : le slot modifié est re-sauvegardé dans le bloc.
        app.close_container();
        assert!(app.container.is_none());
        assert!(!app.inventory.open);
        assert_eq!(app.game_state, GameState::Playing);
        match block_entity::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(!d.dropper);
                assert_eq!(d.slots[2].id, BLOCK_OAK_PLANKS);
                assert_eq!(d.slots[2].count, 4);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
    }

    /// Goutteur : `dropper = true` déduit du bloc, titre `Dropper`, table de
    /// butin en attente tirée une seule fois à la première ouverture.
    #[test]
    fn open_dropper_unpacks_loot_once_and_keeps_flag() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (443, 64, 443);
        let dropper_id = crate::minecraft_data::id_by_name("dropper").expect("dropper");
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(27, 27);
            world.set_block_world(
                pos.0,
                pos.1,
                pos.2,
                crate::world::block::default_state(dropper_id),
            );
        }
        block_entity::set_pending_chest_loot(pos, "chests/desert_pyramid");
        app.open_dispenser(pos);
        let contents;
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.kind, ContainerKind::Dispenser);
            let d = c.dispenser.as_ref().unwrap();
            assert!(d.dropper, "drapeau goutteur lu depuis le bloc");
            assert_eq!(d.loot_table, None, "table tirée puis effacée");
            assert!(d.slots.iter().any(|s| !s.is_empty()), "butin tiré");
            contents = d.slots;
        }
        let layout = menu::container_layout(ContainerKind::Dispenser, 1280.0, 720.0, 3.0);
        assert_eq!(
            menu::container_title(app.container.as_ref().unwrap(), &layout),
            "Dropper"
        );
        assert_eq!(block_entity::pending_chest_loot(pos), None, "attente consommée");

        app.close_container();
        match block_entity::take(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert!(d.dropper, "le goutteur reste un goutteur");
                assert_eq!(d.slots, contents);
                assert_eq!(d.loot_table, None);
                block_entity::store(pos, BlockEntity::Dispenser(d));
            }
            other => panic!("goutteur attendu, obtenu {other:?}"),
        }
        // Réouverture : même contenu, aucun second tirage (RNG inchangé).
        let rng_before = app.rng;
        app.open_dispenser(pos);
        {
            let d = app
                .container
                .as_ref()
                .unwrap()
                .dispenser
                .as_ref()
                .unwrap();
            assert_eq!(d.slots, contents);
            assert_eq!(d.loot_table, None);
        }
        assert_eq!(app.rng, rng_before, "pas de second tirage de butin");
        app.close_container();
        block_entity::forget(pos);
    }

    /// Clic hors fenêtre (jette le curseur) et fermeture par Échap ; excédent
    /// du curseur jeté au sol à la fermeture si l'inventaire est plein.
    #[test]
    fn dispenser_click_outside_escape_and_close_overflow() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (444, 64, 444);
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        app.open_dispenser(pos);
        assert_eq!(app.game_state, GameState::Furnace);

        // Clic gauche hors panneau : toute la pile portée tombe au sol.
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_STONE, 3);
        app.on_container_click_full(2.0, 2.0, false, false);
        assert!(app.container.as_ref().unwrap().cursor.is_empty());
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 3);
        // Clic droit hors panneau : un seul exemplaire.
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_STONE, 5);
        app.on_container_click_full(2.0, 2.0, true, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 4);
        assert_eq!(app.items.len(), 2);
        assert_eq!(app.items[1].count, 1);

        // Pas de livre de recettes : Échap ne consomme pas d'abord le livre.
        assert!(!app.on_container_escape());
        app.close_container();
        assert!(app.container.is_none());
        assert_eq!(app.game_state, GameState::Playing);

        // Curseur non vide à la fermeture avec inventaire plein : excédent
        // lâché au sol (`placeItemBackInInventory`), aucune pile perdue.
        app.open_dispenser(pos);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let n = crate::inventory::HOTBAR_SIZE + crate::inventory::INVENTORY_MAIN_SIZE;
        for s in app.inventory.slots.iter_mut().take(n) {
            *s = ItemStack::new(BLOCK_STONE, 64);
        }
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_OAK_PLANKS, 5);
        let before = app.items.len();
        app.close_container();
        assert_eq!(app.items.len(), before + 1);
        let last = app.items.last().unwrap();
        assert_eq!(last.block_id, BLOCK_OAK_PLANKS);
        assert_eq!(last.count, 5);
        block_entity::forget(pos);
    }

    /// Casse d'un distributeur ouvert : le contenu vivant de la fenêtre tombe,
    /// la fenêtre est détachée et rien ne ressuscite à la fermeture.
    #[test]
    fn breaking_open_dispenser_drops_latest_contents_without_resurrection() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (445, 64, 445);
        let mut d = block_entity::DispenserState::new(false);
        d.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        block_entity::store(pos, BlockEntity::Dispenser(d));
        app.open_dispenser(pos);
        app.container
            .as_mut()
            .unwrap()
            .dispenser
            .as_mut()
            .unwrap()
            .slots[0]
            .count = 6;
        let dispenser_id = crate::minecraft_data::id_by_name("dispenser").expect("dispenser");
        app.drop_contents(pos, dispenser_id);
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 6, "contenu vivant du distributeur ouvert");
        assert!(
            app.container.as_ref().unwrap().dispenser.is_none(),
            "fenêtre détachée"
        );
        app.close_container();
        assert!(
            !block_entity::is_registered(pos),
            "aucune résurrection à la fermeture"
        );
    }

    /// Hopper au-dessus d'un distributeur **ouvert** : l'aller-retour par le
    /// registre du tick (`tick_block_entity_step`) voit l'item poussé sans
    /// perdre les items ni les métadonnées NBT existants.
    #[test]
    fn hopper_transfers_into_open_dispenser_preserves_meta() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (446, 64, 446);
        let hopper_pos = (446, 65, 446);
        let meta_a = crate::minecraft_data::ItemMeta {
            custom_name: Some("Pierre nommée".to_string()),
            ..Default::default()
        };
        let meta_b = crate::minecraft_data::ItemMeta {
            custom_name: Some("Planches nommées".to_string()),
            ..Default::default()
        };
        let mut d = block_entity::DispenserState::new(false);
        d.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        block_entity::store(pos, BlockEntity::Dispenser(d));
        let mut metas: Vec<Option<crate::minecraft_data::ItemMeta>> =
            vec![None; block_entity::DISPENSER_SLOTS];
        metas[0] = Some(meta_a.clone());
        crate::container::store_block_entity_meta(pos, metas);

        let mut h = HopperState::default();
        h.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        block_entity::store(hopper_pos, BlockEntity::Hopper(h));
        crate::container::store_block_entity_meta(
            hopper_pos,
            vec![Some(meta_b.clone()), None, None, None, None],
        );

        app.open_dispenser(pos);
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .slot_meta(SlotRef::Dispenser(0), &app.inventory),
            Some(meta_a.clone())
        );

        app.tick_block_entities(); // le hopper pousse immédiatement (cooldown 0)
        {
            let c = app.container.as_ref().unwrap();
            let d = c.dispenser.as_ref().unwrap();
            assert_eq!(d.slots[0].id, BLOCK_STONE);
            assert_eq!(d.slots[0].count, 1, "item existant conservé");
            assert_eq!(d.slots[1].id, BLOCK_OAK_PLANKS, "item poussé visible");
            assert_eq!(d.slots[1].count, 1);
            assert_eq!(
                c.slot_meta(SlotRef::Dispenser(0), &app.inventory),
                Some(meta_a.clone()),
                "méta du slot existant conservée"
            );
            assert_eq!(
                c.slot_meta(SlotRef::Dispenser(1), &app.inventory),
                Some(meta_b.clone()),
                "méta de l'item poussé reprise"
            );
        }

        // Ajout dans la fenêtre puis fermeture : tout persiste au registre.
        app.container
            .as_mut()
            .unwrap()
            .dispenser
            .as_mut()
            .unwrap()
            .slots[2] = ItemStack::new(BLOCK_IRON_ORE, 2);
        app.close_container();
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].id, BLOCK_STONE);
                assert_eq!(d.slots[1].id, BLOCK_OAK_PLANKS);
                assert_eq!(d.slots[2].count, 2);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        let stored = crate::container::block_entity_meta_at(pos).expect("métadonnées");
        assert_eq!(stored[0], Some(meta_a));
        assert_eq!(stored[1], Some(meta_b));
        block_entity::forget(pos);
        block_entity::forget(hopper_pos);
    }

    /// Couvercle de coffre : `ChestLidController` lissé à 20 Hz par le tick des
    /// block entities (ouverture 0 → 1 en 10 ticks, fermeture 1 → 0 en 10
    /// ticks), y compris pendant que le coffre est ouvert (état dans le menu).
    #[test]
    fn chest_lid_lisse_a_l_ouverture_et_a_la_fermeture() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (437, 64, 434);
        let chest_id = block_entity::chest::chest_block_id();
        {
            let mut world = app.world.lock().unwrap();
            world.get_or_create_chunk(pos.0.div_euclid(16), pos.2.div_euclid(16));
            world.set_block_world(pos.0, pos.1, pos.2, chest_id);
        }
        app.open_chest(pos);
        app.tick_block_entities();
        {
            let c = app.container.as_ref().unwrap();
            assert!((c.chest.lid_open_at(0.0) - 0.0).abs() < 1e-6);
            assert!((c.chest.lid_open_at(1.0) - 0.1).abs() < 1e-6);
        }
        for _ in 0..9 {
            app.tick_block_entities();
        }
        {
            let c = app.container.as_ref().unwrap();
            assert!((c.chest.lid_open_at(1.0) - 1.0).abs() < 1e-6);
        }
        app.close_container();
        for _ in 0..10 {
            app.tick_block_entities();
        }
        match block_entity::get(pos) {
            Some(BlockEntity::Chest(c)) => {
                assert!(c.lid_open_at(1.0).abs() < 1e-6, "refermé à 0")
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    /// Écran de saisie du panneau : texte borné (15), ligne choisie au clic,
    /// bouton Done, et persistance `BlockEntity::Sign` à la fermeture.
    #[test]
    fn open_sign_editor_edits_bounded_text_and_persists() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (434, 64, 434);
        app.open_sign_editor(pos);
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(app.container.as_ref().unwrap().sign_editor());
        assert!(
            app.on_container_text("abcdefghijklmnopqrst"),
            "20 caractères"
        );
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.sign.as_ref().unwrap().front[0].chars().count(), 15);
        }
        assert!(app.on_container_backspace());
        assert!(app.on_container_text("Z"));

        // Clic sur la 3e ligne : elle devient la ligne éditée.
        let scale = menu::gui_scale(1280, 720);
        let l = menu::sign_editor_layout(1280.0, 720.0, scale);
        let (cx, cy) = (
            l.lines[2][0] + l.lines[2][2] / 2.0,
            l.lines[2][1] + l.lines[2][3] / 2.0,
        );
        app.on_container_click_full(cx, cy, false, false);
        assert_eq!(app.container.as_ref().unwrap().sign_line, 2);
        assert!(app.on_container_text("ligne 3"));

        // Bouton Done : ferme et sauvegarde.
        let (dx, dy) = (l.done[0] + l.done[2] / 2.0, l.done[1] + l.done[3] / 2.0);
        app.on_container_click_full(dx, dy, false, false);
        assert!(app.container.is_none(), "Done ferme l'éditeur");
        assert_eq!(app.game_state, GameState::Playing);
        match block_entity::get(pos) {
            Some(BlockEntity::Sign(s)) => {
                assert_eq!(s.front[0], "abcdefghijklmnZ");
                assert_eq!(s.front[2], "ligne 3");
            }
            other => panic!("panneau attendu, obtenu {other:?}"),
        }
        // Réouverture : le texte est relu.
        app.open_sign_editor(pos);
        assert_eq!(
            app.container.as_ref().unwrap().sign.as_ref().unwrap().front[0],
            "abcdefghijklmnZ"
        );
        app.close_container();
        block_entity::forget(pos);
    }

    /// Édition de la face **arrière** (`isFacingFrontText=false`) : la saisie
    /// écrit `back_text`, `front_text` reste intact, et la couleur/glow/clickEvent
    /// des deux faces sont conservés.
    #[test]
    fn open_sign_editor_face_arriere_edite_back_text() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (436, 64, 434);
        let mut state = SignState::default();
        state.front[0] = "Avant".into();
        state.back_color = "blue".into();
        block_entity::store(pos, BlockEntity::Sign(state));
        app.open_sign_editor_face(pos, false);
        assert!(app.container.as_ref().unwrap().sign_editor());
        assert!(!app.container.as_ref().unwrap().sign_front);
        assert!(app.on_container_text("Dos"));
        app.close_container();
        match block_entity::get(pos) {
            Some(BlockEntity::Sign(s)) => {
                assert_eq!(s.front[0], "Avant", "face avant intacte");
                assert_eq!(s.back[0], "Dos", "face arrière éditée");
                assert_eq!(s.back_color, "blue");
            }
            other => panic!("panneau attendu, obtenu {other:?}"),
        }
        // Réouverture face avant par défaut.
        app.open_sign_editor(pos);
        assert!(app.container.as_ref().unwrap().sign_front);
        app.close_container();
        block_entity::forget(pos);
    }

    /// Panneau suspendu : l'éditeur existant édite et sauvegarde l'état avec
    /// `hanging = true` (type `hanging_sign`), refuse un panneau ciré et les
    /// modes aventure/spectateur (`mayBuild`).
    #[test]
    fn open_sign_editor_hanging_persists_and_refuses_waxed_or_restricted_modes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (435, 64, 434);
        let mut state = SignState::default();
        state.hanging = true;
        block_entity::store(pos, BlockEntity::Sign(state));
        app.open_sign_editor(pos);
        assert!(app.container.as_ref().unwrap().sign_editor());
        assert!(app.on_container_text("Hang"));
        app.close_container();
        match block_entity::get(pos) {
            Some(BlockEntity::Sign(s)) => {
                assert!(s.hanging, "hanging conservé à la fermeture");
                assert_eq!(s.front[0], "Hang");
            }
            other => panic!("panneau suspendu attendu, obtenu {other:?}"),
        }
        assert_eq!(
            block_entity::kind_at(pos),
            Some(block_entity::BlockEntityKind::HangingSign)
        );

        // Ciré : aucun écran ouvert, état intact.
        block_entity::forget(pos);
        let mut waxed = SignState::default();
        waxed.hanging = true;
        waxed.waxed = true;
        block_entity::store(pos, BlockEntity::Sign(waxed.clone()));
        app.open_sign_editor(pos);
        assert!(app.container.is_none(), "panneau ciré non éditable");
        assert_eq!(block_entity::get(pos), Some(BlockEntity::Sign(waxed)));

        // Aventure / spectateur : `mayBuild` faux → éditeur refusé.
        block_entity::forget(pos);
        let mut plain = SignState::default();
        plain.hanging = true;
        for mode in [
            crate::gamerules::GameMode::Adventure,
            crate::gamerules::GameMode::Spectator,
        ] {
            block_entity::store(pos, BlockEntity::Sign(plain.clone()));
            app.game_mode = mode;
            app.open_sign_editor(pos);
            assert!(app.container.is_none(), "{mode:?} : pas d'éditeur");
            assert_eq!(block_entity::get(pos), Some(BlockEntity::Sign(plain.clone())));
        }
        app.game_mode = crate::gamerules::GameMode::Creative;
        block_entity::store(pos, BlockEntity::Sign(plain.clone()));
        app.open_sign_editor(pos);
        assert!(
            app.container.as_ref().is_some_and(|c| c.sign_editor()),
            "créatif : édition autorisée (mayBuild)"
        );
        app.close_container();
        block_entity::forget(pos);

        // Pose d'un panneau suspendu mural : BE `hanging_sign`.
        let hanging = crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap();
        let p2 = (66, 40, 61);
        app.register_placed_block_entity(
            p2.0,
            p2.1,
            p2.2,
            crate::world::block::default_state(hanging),
        );
        assert_eq!(
            block_entity::kind_at(p2),
            Some(block_entity::BlockEntityKind::HangingSign)
        );
        assert!(block_entity::sign::state_at(p2).is_some_and(|s| s.hanging));
        block_entity::forget(p2);
    }

    /// Générateur : une vague produit jusqu'à 4 mobs du type configuré
    /// (`cave_spider`, exemple mineshaft), le plafond `maxNearbyEntities` et la
    /// portée d'activation joueur (16) sont respectés.
    #[test]
    fn spawner_wave_spawns_capped_mobs_gated_by_player_range() {
        use crate::entity::registry::MobKind;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (400, 300, 400); // chunk (25, 25), exclusif à ce test
        let spawner_id = crate::minecraft_data::id_by_name("spawner").expect("spawner");
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(25, 25);
            world.set_block_world(pos.0, pos.1, pos.2, spawner_id);
        }
        app.player = Some(PlayerPhysics::new(Point3::new(400.5, 300.0, 400.5)));
        let mut sp = block_entity::SpawnerState::default();
        sp.set_entity(MobKind::CaveSpider);
        sp.spawn_delay = 0;
        block_entity::store(pos, BlockEntity::Spawner(sp));
        app.mobs.clear();

        app.tick_block_entities();
        let spawned = app.mobs.len();
        assert!((1..=4).contains(&spawned), "spawnCount ≤ 4 ({spawned})");
        assert!(app.mobs.iter().all(|m| m.kind == MobKind::CaveSpider));
        // `complete_wave(true)` : délai repris (200..800).
        match block_entity::get(pos) {
            Some(BlockEntity::Spawner(s)) => {
                assert!(
                    (200..800).contains(&s.spawn_delay),
                    "délai repris après vague ({})",
                    s.spawn_delay
                );
            }
            other => panic!("générateur attendu, obtenu {other:?}"),
        }

        // Plafond `maxNearbyEntities` = 6 : 6 araignées autour → aucune vague.
        app.mobs.clear();
        let mut rng = app.rng;
        for i in 0..6 {
            app.mobs.push(Mob::new(
                MobKind::CaveSpider,
                Vector3::new(400.5 + i as f32 * 0.5, 300.0, 400.5),
                &mut rng,
            ));
        }
        app.rng = rng;
        if let Some(BlockEntity::Spawner(mut s)) = block_entity::take(pos) {
            s.spawn_delay = 0;
            block_entity::store(pos, BlockEntity::Spawner(s));
        }
        app.tick_block_entities();
        assert_eq!(app.mobs.len(), 6, "plafond atteint : aucun nouveau mob");

        // Hors portée (16 blocs) : le délai est gelé, aucune vague.
        app.mobs.clear();
        app.player = Some(PlayerPhysics::new(Point3::new(500.5, 300.0, 400.5)));
        if let Some(BlockEntity::Spawner(mut s)) = block_entity::take(pos) {
            s.spawn_delay = 0;
            block_entity::store(pos, BlockEntity::Spawner(s));
        }
        app.tick_block_entities();
        assert!(app.mobs.is_empty(), "aucun spawn hors portée");
        match block_entity::get(pos) {
            Some(BlockEntity::Spawner(s)) => assert_eq!(s.spawn_delay, 0, "délai gelé hors portée"),
            other => panic!("générateur attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    /// Feu de camp : 600 ticks de cuisson (via le tick de l'app), l'item cuit
    /// tombe au sol (`Containers.dropItemStack`) ; la casse droppe le contenu.
    #[test]
    fn campfire_cooks_and_drops_via_app_tick() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (410, 300, 400);
        let campfire_id = crate::minecraft_data::id_by_name("campfire").expect("campfire");
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(25, 25);
            world.set_block_world(pos.0, pos.1, pos.2, campfire_id);
        }
        let beef = crate::minecraft_data::item_id_u16("beef").expect("beef");
        let mut c = block_entity::CampfireState::new(true);
        assert!(c.place_food(ItemStack::new_item(beef, 1), 600));
        block_entity::store(pos, BlockEntity::Campfire(c));

        for _ in 0..600 {
            app.tick_block_entities();
        }
        let cooked = crate::minecraft_data::item_id_u16("cooked_beef").expect("cooked_beef");
        let dropped = app
            .items
            .iter()
            .find(|it| it.item_id == cooked)
            .expect("bœuf cuit tombé au sol");
        assert_eq!(dropped.count, 1);
        match block_entity::get(pos) {
            Some(BlockEntity::Campfire(c)) => assert!(c.slots[0].is_empty(), "slot vidé"),
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        }

        // Casse : les slots restants tombent (ici plus rien) — l'état est oublié.
        app.drop_contents(pos, campfire_id);
        assert!(!block_entity::is_registered(pos));
    }

    /// **Régression** : casser un tonneau voisin d'un coffre ne vide jamais le
    /// coffre (`drop_contents` ne résout la paire que pour un vrai coffre).
    #[test]
    fn drop_contents_barrel_keeps_neighbor_chest() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (436, 64, 436);
        let chest_pos = (437, 64, 436);
        let mut chest = ChestState::single();
        chest.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        block_entity::store(chest_pos, BlockEntity::Chest(chest));
        let mut b = BarrelState::single();
        b.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        block_entity::store(pos, BlockEntity::Barrel(b));

        let barrel_id = crate::minecraft_data::id_by_name("barrel").expect("barrel");
        app.drop_contents(pos, barrel_id);
        assert!(
            block_entity::is_registered(chest_pos),
            "coffre voisin conservé"
        );
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 2);
        block_entity::forget(chest_pos);
    }

    /// Élagage des nouveaux types : sans bloc correspondant (chunk chargé), le
    /// registre est purgé ; avec le vrai bloc, il est conservé.
    #[test]
    fn prune_forgets_new_kinds_without_block() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let (cx, cz) = (27, 27);
        let sign_pos = (432, 300, 432);
        let barrel_pos = (433, 300, 432);
        let spawner_pos = (434, 300, 432);
        let campfire_pos = (435, 300, 432);
        block_entity::store(sign_pos, BlockEntity::Sign(SignState::default()));
        block_entity::store(barrel_pos, BlockEntity::Barrel(BarrelState::single()));
        block_entity::store(
            spawner_pos,
            BlockEntity::Spawner(block_entity::SpawnerState::default()),
        );
        block_entity::store(
            campfire_pos,
            BlockEntity::Campfire(block_entity::CampfireState::new(true)),
        );
        // Chunk non chargé : conservés.
        app.tick_block_entities();
        for pos in [sign_pos, barrel_pos, spawner_pos, campfire_pos] {
            assert!(block_entity::is_registered(pos));
        }
        // Chunk chargé, blocs absents : oubliés.
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(cx, cz);
        }
        app.tick_block_entities();
        for pos in [sign_pos, barrel_pos, spawner_pos, campfire_pos] {
            assert!(!block_entity::is_registered(pos), "{pos:?} élagué");
        }
        // Vrais blocs : conservés.
        if let Ok(mut world) = app.world.lock() {
            world.set_block_world(
                sign_pos.0,
                sign_pos.1,
                sign_pos.2,
                crate::minecraft_data::id_by_name("oak_sign").unwrap(),
            );
            world.set_block_world(
                barrel_pos.0,
                barrel_pos.1,
                barrel_pos.2,
                crate::minecraft_data::id_by_name("barrel").unwrap(),
            );
            world.set_block_world(
                spawner_pos.0,
                spawner_pos.1,
                spawner_pos.2,
                crate::minecraft_data::id_by_name("spawner").unwrap(),
            );
            world.set_block_world(
                campfire_pos.0,
                campfire_pos.1,
                campfire_pos.2,
                crate::minecraft_data::id_by_name("campfire").unwrap(),
            );
        }
        block_entity::store(sign_pos, BlockEntity::Sign(SignState::default()));
        block_entity::store(barrel_pos, BlockEntity::Barrel(BarrelState::single()));
        block_entity::store(
            spawner_pos,
            BlockEntity::Spawner(block_entity::SpawnerState::default()),
        );
        block_entity::store(
            campfire_pos,
            BlockEntity::Campfire(block_entity::CampfireState::new(true)),
        );
        app.tick_block_entities();
        for pos in [sign_pos, barrel_pos, spawner_pos, campfire_pos] {
            assert!(block_entity::is_registered(pos), "{pos:?} conservé");
            block_entity::forget(pos);
        }
    }

    // ───────────────────────── Livre de recettes ─────────────────────────────

    /// Snapshot de sauvegarde : l'état du coffre **ouvert** est inclus (la
    /// fenêtre est repliée dans le registre sans être fermée).
    #[test]
    fn snapshot_includes_open_chest_state() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (72, 64, 72);
        app.open_chest(pos);
        app.container.as_mut().unwrap().chest.slots[1] = ItemStack::new(BLOCK_STONE, 7);

        let list = app.block_entities_snapshot();
        let saved = list
            .iter()
            .find(|s| s.pos == [72, 64, 72])
            .expect("coffre dans le snapshot");
        assert_eq!(saved.kind, "chest");
        assert_eq!(
            saved.slots[1],
            Some(crate::saves::SavedStack {
                id: BLOCK_STONE,
                count: 7,
                item: false,
                damage: None,
                meta: None,
            })
        );
        // La sauvegarde ne ferme pas la fenêtre.
        assert_eq!(app.container.as_ref().unwrap().chest.slots[1].count, 7);
        block_entity::forget(pos);
    }

    /// `BaseContainerBlockEntity.canUnlock` : coffre verrouillé refusé sans
    /// menu tant que l'item en main n'a pas le nom personnalisé exact ; sans
    /// verrou, l'ouverture reste normale.
    #[test]
    fn lock_cadenas_coffre_selon_nom_item_en_main() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (4401, 64, 4401);
        block_entity::forget(pos);
        block_entity::store(pos, BlockEntity::Chest(ChestState::single()));
        block_entity::store_lock_code(pos, block_entity::LockCode::new("Sésame"));
        app.inventory.hotbar_selected = 0;
        for slot in app.inventory.slots.iter_mut() {
            *slot = ItemStack::EMPTY;
        }

        // Main vide : refus, aucun menu ouvert, état intact.
        app.open_chest(pos);
        assert!(app.container.is_none(), "coffre verrouillé : aucune fenêtre");
        assert!(matches!(
            block_entity::get(pos),
            Some(BlockEntity::Chest(_))
        ));

        // Item sans nom personnalisé : refus.
        let stick = crate::minecraft_data::item_id_u16("stick").expect("stick");
        app.inventory.slots[0] = ItemStack::new_item(stick, 1);
        app.open_chest(pos);
        assert!(app.container.is_none());

        // Nom différent : refus.
        let mut wrong = crate::minecraft_data::ItemMeta::new();
        wrong.custom_name = Some("Mauvais".into());
        app.inventory.set_meta(0, Some(wrong));
        app.open_chest(pos);
        assert!(app.container.is_none());

        // Nom exact : ouverture autorisée.
        let mut right = crate::minecraft_data::ItemMeta::new();
        right.custom_name = Some("Sésame".into());
        app.inventory.set_meta(0, Some(right));
        app.open_chest(pos);
        assert!(app.container.is_some(), "nom exact : coffre ouvert");
        app.close_container();

        // Seule la main compte : un item renommé dans un autre slot n'ouvre pas.
        app.inventory.set_meta(0, None);
        app.inventory.slots[0] = ItemStack::EMPTY;
        app.inventory.slots[1] = ItemStack::new_item(stick, 1);
        let mut other_slot = crate::minecraft_data::ItemMeta::new();
        other_slot.custom_name = Some("Sésame".into());
        app.inventory.set_meta(1, Some(other_slot));
        app.inventory.hotbar_selected = 0;
        app.open_chest(pos);
        assert!(app.container.is_none(), "seule la main est testée");

        // Verrou retiré : ouverture sans item.
        block_entity::clear_lock_code(pos);
        app.inventory.slots[1] = ItemStack::EMPTY;
        app.inventory.set_meta(1, None);
        app.open_chest(pos);
        assert!(app.container.is_some(), "sans verrou : coffre ouvert");
        app.close_container();

        block_entity::forget(pos);
        block_entity::clear_lock_code(pos);
    }

    /// Verrou `Lock` câblé sur les autres `BaseContainerBlockEntity` :
    /// tonneau, hopper, fourneau, distributeur, balise, alambic et boîte de
    /// shulker refusent l'ouverture sans le nom exact en main.
    #[test]
    fn lock_cadenas_autres_conteneurs_et_shulker() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let stick = crate::minecraft_data::item_id_u16("stick").expect("stick");
        for slot in app.inventory.slots.iter_mut() {
            *slot = ItemStack::EMPTY;
        }
        app.inventory.hotbar_selected = 0;
        app.inventory.slots[0] = ItemStack::new_item(stick, 1);
        let mut named = crate::minecraft_data::ItemMeta::new();
        named.custom_name = Some("Code".into());

        fn check<F: FnMut(&mut App, Pos)>(
            app: &mut App,
            pos: Pos,
            named: &crate::minecraft_data::ItemMeta,
            mut open: F,
        ) {
            app.inventory.set_meta(0, None);
            open(app, pos);
            assert!(app.container.is_none(), "verrouillé refusé en {pos:?}");
            app.inventory.set_meta(0, Some(named.clone()));
            open(app, pos);
            assert!(app.container.is_some(), "nom exact ouvre en {pos:?}");
            app.close_container();
            assert!(!app.inventory.open);
        }

        let lock = block_entity::LockCode::new("Code");

        // Tonneau.
        let barrel_pos = (4410, 64, 4410);
        block_entity::forget(barrel_pos);
        block_entity::store(barrel_pos, BlockEntity::Barrel(BarrelState::single()));
        block_entity::store_lock_code(barrel_pos, lock.clone());
        check(&mut app, barrel_pos, &named, |app, pos| app.open_barrel(pos));
        block_entity::forget(barrel_pos);
        block_entity::clear_lock_code(barrel_pos);

        // Hopper.
        let hopper_pos = (4411, 64, 4411);
        block_entity::forget(hopper_pos);
        block_entity::store(hopper_pos, BlockEntity::Hopper(HopperState::default()));
        block_entity::store_lock_code(hopper_pos, lock.clone());
        check(&mut app, hopper_pos, &named, |app, pos| app.open_hopper(pos));
        block_entity::forget(hopper_pos);
        block_entity::clear_lock_code(hopper_pos);

        // Fourneau.
        let furnace_pos = (4412, 64, 4412);
        block_entity::forget(furnace_pos);
        crate::container::furnace::store_state(
            furnace_pos,
            crate::container::furnace::FurnaceState::default(),
        );
        block_entity::store_lock_code(furnace_pos, lock.clone());
        check(&mut app, furnace_pos, &named, |app, pos| app.open_furnace(pos));
        crate::container::furnace::take_state(furnace_pos);
        block_entity::forget(furnace_pos);
        block_entity::clear_lock_code(furnace_pos);

        // Distributeur.
        let dispenser_pos = (4413, 64, 4413);
        block_entity::forget(dispenser_pos);
        block_entity::store(
            dispenser_pos,
            BlockEntity::Dispenser(crate::world::block_entity::DispenserState::new(false)),
        );
        block_entity::store_lock_code(dispenser_pos, lock.clone());
        check(&mut app, dispenser_pos, &named, |app, pos| app.open_dispenser(pos));
        block_entity::forget(dispenser_pos);
        block_entity::clear_lock_code(dispenser_pos);

        // Balise.
        let beacon_pos = (4414, 64, 4414);
        block_entity::forget(beacon_pos);
        block_entity::store(beacon_pos, BlockEntity::Beacon(BeaconState::default()));
        block_entity::store_lock_code(beacon_pos, lock.clone());
        check(&mut app, beacon_pos, &named, |app, pos| app.open_beacon(pos));
        block_entity::forget(beacon_pos);
        block_entity::clear_lock_code(beacon_pos);

        // Alambic.
        let brew_pos = (4415, 64, 4415);
        crate::container::brewing::clear_state(brew_pos);
        crate::container::brewing::store_state(brew_pos, crate::container::brewing::BrewingState::new());
        block_entity::store_lock_code(brew_pos, lock.clone());
        check(&mut app, brew_pos, &named, |app, pos| app.open_brewing(pos));
        crate::container::brewing::clear_state(brew_pos);
        block_entity::clear_lock_code(brew_pos);

        // Boîte de shulker : verrou porté par `ShulkerBoxState.lock`.
        let shulker_pos = (4416, 64, 4416);
        block_entity::forget(shulker_pos);
        {
            let chunk = (
                shulker_pos.0.div_euclid(16),
                shulker_pos.2.div_euclid(16),
            );
            let mut world = crate::world::world::World::new();
            world.chunks.insert(
                chunk,
                std::sync::Arc::new(std::sync::Mutex::new(
                    crate::world::chunk::Chunk::new(chunk.0, chunk.1),
                )),
            );
            if let Some(id) = block_entity::shulker_box::shulker_box_block_id() {
                world.set_state_world(
                    shulker_pos.0,
                    shulker_pos.1,
                    shulker_pos.2,
                    crate::world::block::default_state(id),
                );
            }
            app.world = std::sync::Arc::new(std::sync::Mutex::new(world));
        }
        let mut shulker = ShulkerBoxState::new();
        shulker.lock = lock;
        block_entity::store(shulker_pos, BlockEntity::ShulkerBox(shulker));
        check(&mut app, shulker_pos, &named, |app, pos| {
            app.open_shulker_box(pos)
        });
        block_entity::forget(shulker_pos);
    }

    /// Le bouton « livre » ouvre/ferme le panneau et décale le conteneur de
    /// +77 GUI quand il est ouvert (`AbstractRecipeBookScreen`).
    #[test]
    fn recipe_book_button_toggles_and_shifts_container() {
        let (mut app, _registry_guard) = test_app_registry();
        // Le livre s'amorce depuis l'inventaire (vide par défaut) : on fournit
        // des planches pour qu'au moins une recette soit connue.
        app.inventory.slots[0] =
            crate::inventory::ItemStack::new(crate::world::chunk::BLOCK_OAK_PLANKS, 64);
        crate::container::recipe_book::reset_session();
        app.open_container(ContainerKind::Crafting);
        let scale = menu::gui_scale(1280, 720);
        let (sw, sh) = (1280.0, 720.0);
        let click_button = |app: &mut App| {
            let l = menu::container_layout_ex(ContainerKind::Crafting, false, sw, sh, scale);
            let ui = menu::container_book_ui(ContainerKind::Crafting, l.panel[0], sw, sh, scale)
                .expect("livre établi");
            app.on_container_click_full(
                ui.button[0] + ui.button[2] / 2.0,
                ui.button[1] + ui.button[3] / 2.0,
                false,
                false,
            );
        };
        let base = menu::container_layout_ex(ContainerKind::Crafting, false, sw, sh, scale);
        assert!(!app.recipe_book_open());
        click_button(&mut app);
        assert!(app.recipe_book_open());
        let open = menu::container_layout_ex(ContainerKind::Crafting, false, sw, sh, scale);
        assert!(
            (open.panel[0] - base.panel[0] - 77.0 * scale).abs() < 0.01,
            "+77 GUI"
        );
        click_button(&mut app);
        assert!(!app.recipe_book_open());
        let closed = menu::container_layout_ex(ContainerKind::Crafting, false, sw, sh, scale);
        assert!(
            (closed.panel[0] - base.panel[0]).abs() < 0.01,
            "revenu à gauche"
        );
        crate::container::recipe_book::reset_session();
    }

    /// Clic sur une recette : **fantôme** (aucune consommation), re-clic =
    /// effacer, shift-clic = craft réel avec consommation et résultat.
    #[test]
    fn recipe_book_click_ghosts_then_shift_crafts() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.open_container(ContainerKind::Crafting);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        // Le livre ne connaît que la table de craft.
        crate::container::recipe_book::reset_session();
        let table = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("crafting_table.json"))
            .expect("table de craft");
        crate::container::recipe_book::learn(table);
        // Ouvre le livre sans amorçage (celui-ci est couvert par le test
        // `recipe_book_search_and_escape_wiring`).
        crate::container::recipe_book::set_open(
            crate::container::recipe_book::RecipeBookType::Crafting,
            true,
        );
        assert!(app.recipe_book_open(), "livre ouvert");

        let scale = menu::gui_scale(1280, 720);
        let (sw, sh) = (1280.0, 720.0);
        let l = menu::container_layout_ex(ContainerKind::Crafting, false, sw, sh, scale);
        let ui =
            menu::container_book_ui(ContainerKind::Crafting, l.panel[0], sw, sh, scale).unwrap();
        assert!(ui.open);
        let cx = ui.geometry.grid[0][0] + ui.geometry.grid[0][2] / 2.0;
        let cy = ui.geometry.grid[0][1] + ui.geometry.grid[0][3] / 2.0;

        // Clic gauche : fantôme posé sur la grille, rien de consommé.
        app.on_container_click_full(cx, cy, false, false);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.ghost.recipe, Some(table));
        assert_eq!(c.ghost.cells.len(), 4, "2×2 de planches");
        assert_eq!(
            c.ghost.stack_at(SlotRef::Craft(0)).map(|s| s.id),
            Some(BLOCK_OAK_PLANKS)
        );
        assert_eq!(app.inventory.slots[9].count, 4, "fantôme non consommé");

        // Re-clic : fantôme effacé (bascule Vanilla).
        app.on_container_click_full(cx, cy, false, false);
        assert!(app.container.as_ref().unwrap().ghost.is_empty());

        // Fantôme puis shift-clic : craft réel.
        app.on_container_click_full(cx, cy, false, false);
        assert!(!app.container.as_ref().unwrap().ghost.is_empty());
        app.on_container_click_full(cx, cy, false, true);
        let c = app.container.as_ref().unwrap();
        assert!(c.ghost.is_empty(), "le fantôme disparaît après le craft");
        assert_eq!(
            app.inventory
                .slots
                .iter()
                .filter(|s| s.id == BLOCK_OAK_PLANKS && !s.is_empty())
                .count(),
            0,
            "4 planches consommées"
        );
        let table_id = crate::minecraft_data::id_by_name("crafting_table").unwrap();
        assert!(
            app.inventory
                .slots
                .iter()
                .any(|s| s.id == table_id && s.count == 1),
            "résultat dans l'inventaire"
        );
        crate::container::recipe_book::reset_session();
    }

    /// Inventaire plein : le résultat du shift-craft ne rentre pas et tombe au
    /// sol (`Block.popResource` / `ServerPlaceRecipe`).
    #[test]
    fn shift_craft_drops_overflow_when_inventory_full() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        app.open_container(ContainerKind::Crafting);
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        for i in 0..36 {
            app.inventory.slots[i] = ItemStack::new(BLOCK_DIRT, 64);
        }
        // 5 planches : 4 sont consommées, il en reste 1 → le slot ne se libère
        // pas et le résultat n'a nulle part où aller.
        app.inventory.slots[8] = ItemStack::new(BLOCK_OAK_PLANKS, 5);
        crate::container::recipe_book::reset_session();
        let table = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("crafting_table.json"))
            .expect("table de craft");
        crate::container::recipe_book::learn(table);

        assert!(app.recipe_book_place(table, true), "craft répété exécuté");
        let table_id = crate::minecraft_data::id_by_name("crafting_table").unwrap();
        assert_eq!(app.inventory.slots[8].count, 1, "1 planche restante");
        assert!(
            app.inventory.slots.iter().all(|s| s.id != table_id),
            "la table ne rentre pas"
        );
        let dropped = app
            .items
            .iter()
            .find(|it| it.block_id == table_id)
            .expect("table lâchée au sol (inventaire plein)");
        assert_eq!(dropped.count, 1);
        assert_eq!(dropped.pickup_delay, 40, "Player.drop");
        crate::container::recipe_book::reset_session();
    }

    /// Saisie / retour arrière dans la recherche du livre, Échap (focus puis
    /// fermeture), et amorçage de session (`seed_if_needed` à l'ouverture).
    #[test]
    fn recipe_book_search_and_escape_wiring() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::container::recipe_book::reset_session();
        // L'inventaire de départ est vide (Vanilla) : un stack de planches
        // donne au livre au moins une recette à débloquer à l'amorçage.
        app.inventory.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        app.open_container(ContainerKind::Crafting);
        assert!(app.recipe_book_toggle());
        // Sans focus, la saisie est ignorée (comme l'EditBox Vanilla).
        assert!(!app.on_container_text("planks"));
        crate::container::recipe_book::set_search_focused(true);
        assert!(app.on_container_text("plan"));
        assert_eq!(crate::container::recipe_book::search(), "plan");
        assert!(app.on_container_backspace());
        assert_eq!(crate::container::recipe_book::search(), "pla");
        // Échap : rend d'abord le focus, puis ferme le livre.
        assert!(app.on_container_escape());
        assert!(!crate::container::recipe_book::search_focused());
        assert!(app.recipe_book_open(), "livre toujours ouvert");
        assert!(app.on_container_escape());
        assert!(!app.recipe_book_open());
        assert!(!app.on_container_escape(), "livre fermé : Échap libre");
        // L'ouverture a amorcé le livre depuis l'inventaire de départ.
        assert!(crate::container::recipe_book::is_seeded());
        assert!(crate::container::recipe_book::known_count() > 0);
        crate::container::recipe_book::reset_session();
    }

    // ───────────────────────── Inventaire créatif ───────────────────────────

    use crate::container::CreativeTab;
    use crate::ui::creative::CreativeSlotRef;

    /// Géométrie courante du picker (mêmes paramètres que l'App).
    fn picker_layout(app: &mut App) -> menu::creative::CreativeLayout {
        let (sw, sh) = app
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
        menu::creative::creative_layout(
            state.tab,
            !state.search.is_empty(),
            sw as f32 / scale,
            sh as f32 / scale,
            scale,
        )
    }

    fn center(rect: [f32; 4]) -> (f32, f32) {
        (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
    }

    fn click(app: &mut App, rect: [f32; 4], right: bool, shift: bool) {
        let (x, y) = center(rect);
        app.on_container_click_full(x, y, right, shift);
    }

    #[test]
    fn open_creative_picker_sets_state() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        assert_eq!(app.game_state, GameState::Inventory, "écran d'inventaire");
        assert!(app.creative_open());
        assert!(app.inventory.open);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.kind, ContainerKind::PlayerInventory);
        assert_eq!(
            c.creative.as_ref().unwrap().tab,
            CreativeTab::BuildingBlocks
        );
        app.close_container();
        assert!(!app.creative_open());
        assert_eq!(app.game_state, GameState::Playing);
        assert!(app.container.is_none());
    }

    /// Item de la grille : clic gauche = 1 (+1 par clic), droit = 1/−1,
    /// shift = pile maximale sur le curseur ; la poubelle vide le curseur.
    #[test]
    fn creative_grid_click_gives_full_stack_and_destroy_clears() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let layout = picker_layout(&mut app);
        let grid0 = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Grid(0))
            .unwrap()
            .rect;
        let expected = {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            let id = state.slot_item(0).expect("case 0 remplie");
            crate::container::creative::full_stack(id, 1)
        };
        assert!(expected.count > 1, "pile complète ({})", expected.count);

        // Clic gauche : un exemplaire (Vanilla), pas la pile complète.
        click(&mut app, grid0, false, false);
        let cursor = app.container.as_ref().unwrap().cursor;
        assert_eq!(cursor.id, expected.id);
        assert_eq!(cursor.count, 1, "clic gauche = 1");
        assert!(
            app.inventory.slots.iter().all(|s| s.is_empty()),
            "rien dans l'inventaire"
        );

        // Même item : +1 par clic gauche (plafonné à la pile max).
        click(&mut app, grid0, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 2);

        // Clic droit : −1 (ou 1 si curseur vide).
        click(&mut app, grid0, true, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 1);
        app.container.as_mut().unwrap().cursor = ItemStack::EMPTY;
        click(&mut app, grid0, true, false);
        assert_eq!(app.container.as_ref().unwrap().cursor.count, 1);

        // Shift : pile maximale sur le curseur (pas dans l'inventaire).
        app.container.as_mut().unwrap().cursor = ItemStack::EMPTY;
        click(&mut app, grid0, false, true);
        assert_eq!(app.container.as_ref().unwrap().cursor, expected);
        assert!(app.inventory.slots.iter().all(|s| s.is_empty()));

        // Curseur d'un autre item : clic gauche le vide.
        let other = {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            state
                .slot_single_stack(1)
                .unwrap_or_else(|| crate::container::creative::full_stack(1, 1))
        };
        app.container.as_mut().unwrap().cursor = other;
        click(&mut app, grid0, false, false);
        assert!(app.container.as_ref().unwrap().cursor.is_empty());

        // La poubelle n'existe que sur l'onglet Survival Inventory : son
        // ancien emplacement ne supprime rien sur un onglet d'items.
        let layout = picker_layout(&mut app);
        assert!(layout.destroy.is_none(), "pas de poubelle hors inventaire");
        let (sw, sh) = app
            .renderer
            .as_ref()
            .map(|r| r.screen_size())
            .unwrap_or((1280, 720));
        let scale = menu::gui_scale(sw, sh);
        let inventory_layout = menu::creative::creative_layout(
            CreativeTab::Inventory,
            false,
            sw as f32 / scale,
            sh as f32 / scale,
            scale,
        );
        let stale_destroy = inventory_layout.destroy.expect("poubelle inventaire");
        let before = app.container.as_ref().unwrap().cursor;
        click(&mut app, stale_destroy, false, false);
        assert_eq!(
            app.container.as_ref().unwrap().cursor,
            before,
            "clic hors onglet inventaire : curseur intact"
        );

        // Onglet Survival Inventory : la poubelle vide le curseur.
        app.container
            .as_mut()
            .unwrap()
            .creative
            .as_mut()
            .unwrap()
            .set_tab(CreativeTab::Inventory);
        let layout = picker_layout(&mut app);
        let destroy = layout.destroy.expect("poubelle sur l'onglet inventaire");
        click(&mut app, destroy, false, false);
        assert!(app.container.as_ref().unwrap().cursor.is_empty());
    }

    /// Shift-clic sur un item → pile maximale **sur le curseur** (Vanilla),
    /// pas dans l'inventaire.
    #[test]
    fn creative_shift_click_puts_full_stack_on_cursor() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let layout = picker_layout(&mut app);
        let grid0 = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Grid(0))
            .unwrap()
            .rect;
        let expected = {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            let id = state.slot_item(0).unwrap();
            crate::container::creative::full_stack(id, 1)
        };
        click(&mut app, grid0, false, true);
        assert_eq!(app.container.as_ref().unwrap().cursor, expected);
        assert!(app.inventory.slots.iter().all(|s| s.is_empty()));
    }

    /// Onglets : clic → change l'onglet, l'onglet Inventory affiche les slots
    /// du joueur (clic curseur → hotbar), l'onglet Spawn Eggs est rempli
    /// (spawner + 75 œufs, `CreativeModeTabs.java`).
    #[test]
    fn creative_tabs_switch_and_inventory_tab_holds_player_slots() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        let layout = picker_layout(&mut app);

        // Clic sur l'onglet Combat (index 7, rangée du bas : Tools 6, Combat 7).
        click(&mut app, layout.tabs[7], false, false);
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .tab,
            CreativeTab::Combat
        );

        // Clic sur l'onglet Spawn Eggs (index 10) : spawner + 75 œufs.
        let layout = picker_layout(&mut app);
        click(&mut app, layout.tabs[10], false, false);
        {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            assert_eq!(state.tab, CreativeTab::SpawnEggs);
            assert!(!state.items().is_empty(), "onglet Spawn Eggs rempli");
        }

        // Onglet Survival Inventory (index 11).
        let layout = picker_layout(&mut app);
        click(&mut app, layout.tabs[11], false, false);
        let layout = picker_layout(&mut app);
        assert!(layout.scrollbar.is_none());
        let hotbar3 = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Player(3))
            .unwrap()
            .rect;

        // Curseur → slot hotbar 3 de l'inventaire joueur.
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.container.as_mut().unwrap().cursor = ItemStack::new(BLOCK_STONE, 5);
        click(&mut app, hotbar3, false, false);
        // Curseur non vide : le clic est différé au relâchement (place au
        // slot survolé, comme `AbstractContainerScreen.mouseReleased`).
        let (x, y) = center(hotbar3);
        app.on_container_release(x, y, false);
        assert_eq!(app.inventory.slots[3], ItemStack::new(BLOCK_STONE, 5));
        assert!(app.container.as_ref().unwrap().cursor.is_empty());
    }

    /// Recherche : clic dans le champ → focus, saisie filtre **tous** les
    /// items ; Échap rend le focus ; le clic sur un résultat donne l'item.
    #[test]
    fn creative_search_filters_and_gives_items() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        let layout = picker_layout(&mut app);

        // Sans focus, la saisie est ignorée.
        assert!(!app.on_creative_text("diamond"));
        click(&mut app, layout.search, false, false);
        assert!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .search_focused
        );
        assert!(app.on_creative_text("diamond"));
        {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            assert_eq!(state.search, "diamond");
            assert!(!state.items().is_empty());
            assert!(state
                .items()
                .iter()
                .all(|&id| crate::minecraft_data::item_registry_name(id)
                    .unwrap()
                    .contains("diamond")));
        }
        // Clic gauche sur le premier résultat : **1** exemplaire (Vanilla).
        let expected = {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            state.slot_single_stack(0).unwrap()
        };
        let layout = picker_layout(&mut app);
        let grid0 = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Grid(0))
            .unwrap()
            .rect;
        click(&mut app, grid0, false, false);
        assert_eq!(app.container.as_ref().unwrap().cursor, expected);

        // Échap : défocalise sans fermer ; une seconde fois, laisse fermer.
        assert!(app.on_creative_escape());
        assert!(
            !app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .search_focused
        );
        assert!(!app.on_creative_escape());
        assert!(app.creative_open());

        // Retour arrière dans le champ.
        app.container
            .as_mut()
            .unwrap()
            .creative
            .as_mut()
            .unwrap()
            .search_focused = true;
        assert!(app.on_creative_backspace());
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .search,
            "diamon"
        );
    }

    /// Pagination : la molette change de ligne, bornée ; la barre de
    /// défilement saute à une fraction.
    #[test]
    fn creative_scroll_wheel_and_bar() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        // Onglet All Items : plusieurs pages.
        {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            state.set_tab(CreativeTab::AllItems);
            assert!(state.row_count() > 5);
        }
        // Molette bas → ligne suivante ; molette haut → précédente (sens de
        // `input_state.consume_scroll`, comme la hotbar).
        assert!(app.on_creative_scroll(-1.0));
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .scroll_row,
            1
        );
        assert!(app.on_creative_scroll(-1.0));
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .scroll_row,
            2
        );
        assert!(app.on_creative_scroll(1.0));
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .scroll_row,
            1
        );
        let max = {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            state.max_scroll()
        };
        // Un cran de molette = une ligne ; au-delà, borné à `max`.
        for _ in 0..max + 10 {
            assert!(app.on_creative_scroll(-1.0));
        }
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .scroll_row,
            max
        );
        assert!(app.on_creative_scroll(-1.0));
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .creative
                .as_ref()
                .unwrap()
                .scroll_row,
            max,
            "borné"
        );
        // Clic au milieu de la piste : moitié du défilement.
        let layout = picker_layout(&mut app);
        let track = layout.scrollbar.unwrap();
        click(&mut app, track, false, false);
        let row = app
            .container
            .as_ref()
            .unwrap()
            .creative
            .as_ref()
            .unwrap()
            .scroll_row;
        assert!(row <= max && row > 0, "row={row} max={max}");
        // Hors picker : pas de consommation.
        app.close_container();
        assert!(!app.on_creative_scroll(1.0));
    }

    /// Le picker ouvert en créatif garde la **pose/casse** de l'autre lot :
    /// ici on vérifie seulement que le curseur retourne à l'inventaire à la
    /// fermeture (aucune pile perdue).
    #[test]
    fn creative_close_returns_cursor() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.container.as_mut().unwrap().cursor = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16,
            3,
        );
        app.close_container();
        assert!(app.inventory.slots.iter().any(|s| s.count == 3 && s.item));
    }

    /// Un drop de **bloc** porte l'id d'item qui le pose (`item_for_block`) :
    /// l'entité peut rendre la vraie icône et le ramassage reste un bloc.
    #[test]
    fn dropped_block_stack_carries_item_identity() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        app.drop_item_stack(ItemStack::new(BLOCK_OAK_PLANKS, 2));
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].block_id, BLOCK_OAK_PLANKS);
        assert_eq!(
            app.items[0].item_id,
            crate::minecraft_data::item_for_block(BLOCK_OAK_PLANKS).unwrap(),
            "id d'item ≠ id de bloc (planches : 23 vs 13)"
        );
        assert_ne!(app.items[0].item_id, app.items[0].block_id);
    }

    /// Commerce de villageois : ouverture, sélection/remplissage, achat,
    /// consommation, fermeture sans perte de paiement.
    #[test]
    fn villager_trade_buy_consume_and_close_returns_payments() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Farmer,
            0x1234,
        );
        let offer = *state.offers.first().expect("offre");
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack {
            count: 64,
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            app.inventory.slots[10] = ItemStack { count: 64, ..buy2 };
        }
        app.open_villager(state);
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(app.inventory.open);
        let c = app.container.as_mut().unwrap();
        assert_eq!(c.kind, ContainerKind::Villager);
        assert_eq!(c.kind, ContainerKind::Merchant, "alias Vanilla");
        assert!(c.merchant.is_some());

        assert!(c.select_merchant_offer(0, &mut app.inventory));
        assert_eq!(
            c.slot_stack(SlotRef::VillagerInput(0), &app.inventory)
                .count,
            offer.modified_buy_count()
        );
        assert_eq!(
            c.slot_stack(SlotRef::VillagerResult, &app.inventory),
            offer.sell
        );

        c.click(SlotRef::VillagerResult, false, &mut app.inventory);
        assert_eq!(c.cursor, offer.sell, "résultat sur le curseur");
        let m = c.merchant.as_ref().unwrap();
        assert_eq!(m.remaining_uses(0), offer.max_uses - 1);
        assert_eq!(m.villager.xp(), offer.xp);
        assert_eq!(m.input1, ItemStack::EMPTY, "paiement consommé");

        // Nouvelle sélection : les paiements prélevés doivent revenir à la
        // fermeture (inventaire final = 64 − un seul paiement consommé).
        assert!(c.select_merchant_offer(0, &mut app.inventory));
        app.close_container();
        assert!(!app.inventory.open);
        assert_eq!(app.game_state, GameState::Playing);
        assert_eq!(
            app.inventory.slots[9].count,
            64 - offer.modified_buy_count(),
            "paiement rendu à la fermeture"
        );
        assert!(
            crate::container::merchant::take_closed_villager().is_some_and(|s| s
                .uses
                .first()
                .copied()
                == Some(1)),
            "uses mis à jour récupérables par l'IA"
        );
    }

    /// Shift-clic : le résultat part directement dans l'inventaire et consomme
    /// l'offre ; un paiement shift-cliqué revient aussi à l'inventaire.
    #[test]
    fn villager_shift_click_trades_and_returns_payment() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Librarian,
            99,
        );
        let offer = *state.offers.first().expect("offre");
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack {
            count: 64,
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            app.inventory.slots[10] = ItemStack { count: 64, ..buy2 };
        }
        app.open_villager(state);
        let c = app.container.as_mut().unwrap();
        assert!(c.select_merchant_offer(0, &mut app.inventory));

        // Paiement shift-cliqué → inventaire.
        let payment = c.slot_stack(SlotRef::VillagerInput(0), &app.inventory);
        assert!(!payment.is_empty());
        c.quick_move(SlotRef::VillagerInput(0), &mut app.inventory);
        assert!(c
            .slot_stack(SlotRef::VillagerInput(0), &app.inventory)
            .is_empty());

        // Remplissage à nouveau puis résultat shift-cliqué.
        assert!(c.select_merchant_offer(0, &mut app.inventory));
        c.quick_move(SlotRef::VillagerResult, &mut app.inventory);
        assert_eq!(
            c.merchant.as_ref().unwrap().remaining_uses(0),
            offer.max_uses - 1
        );
        assert!(
            app.inventory.slots.iter().any(|s| s.same_kind(offer.sell)),
            "vente ajoutée directement à l'inventaire"
        );
    }

    /// Clic souris : la ligne d'offre sélectionne et remplit les paiements,
    /// puis le slot de résultat vend (mêmes coordonnées que le rendu).
    #[test]
    fn villager_click_offer_and_result_match_layout() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Farmer,
            11,
        );
        let offer = *state.offers.first().expect("offre");
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.slots[9] = ItemStack {
            count: 64,
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            app.inventory.slots[10] = ItemStack { count: 64, ..buy2 };
        }
        app.open_villager(state);
        let (sw, sh) = (1280.0, 720.0);
        let scale = menu::gui_scale(sw as u32, sh as u32);
        let layout = menu::container_layout(ContainerKind::Villager, sw, sh, scale);
        let row = layout.merchant_sprites.as_ref().unwrap().rows[0];
        app.on_container_click_full(row[0] + row[2] / 2.0, row[1] + row[3] / 2.0, false, false);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.merchant.as_ref().unwrap().selected, 0);
        assert!(c.merchant.as_ref().unwrap().result().is_some());
        assert!(
            !app.advancement_done("adventure/trade"),
            "aucun échange avant la prise du résultat"
        );
        let result = layout
            .slots
            .iter()
            .find(|s| s.slot == SlotRef::VillagerResult)
            .unwrap()
            .rect;
        app.on_container_click_full(
            result[0] + 8.0 * scale,
            result[1] + 8.0 * scale,
            false,
            false,
        );
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.cursor, offer.sell);
        assert!(
            app.advancement_done("adventure/trade"),
            "résultat de commerce retiré → villager_trade"
        );
        assert!(
            app.worlds
                .java_advancements
                .iter()
                .any(|entry| entry.id == "minecraft:adventure/trade"
                    && entry.done
                    && entry.criteria.contains_key("traded")),
            "done + critère recopiés dans la liste Java"
        );
        assert_eq!(
            c.merchant.as_ref().unwrap().remaining_uses(0),
            offer.max_uses - 1
        );
    }

    /// Liste > 7 offres : le défilement borne la sélection, et une offre
    /// épuisée n'a plus de résultat (restock la réactive).
    #[test]
    fn villager_offer_scroll_out_of_stock_and_restock() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let mut state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Farmer,
            5,
        );
        while state.offers.len() <= crate::container::VISIBLE_TRADES {
            let o = state.offers[0];
            state.offers.push(o);
            state.uses.push(0);
        }
        let mut offer = state.offers[0];
        offer.max_uses = 1;
        offer.xp = 0;
        state.offers[0] = offer;
        state.uses[0] = 0;
        app.open_villager(state);
        let c = app.container.as_mut().unwrap();
        assert!(c.merchant_scroll_by(1));
        assert_eq!(c.merchant.as_ref().unwrap().scroll, 1);
        c.select_merchant_offer(0, &mut app.inventory);
        let m = c.merchant.as_mut().unwrap();
        m.select(0);
        m.input1 = ItemStack {
            count: offer.modified_buy_count(),
            ..offer.buy
        };
        if let Some(buy2) = offer.buy2 {
            m.input2 = buy2;
        }
        assert!(m.result().is_some());
        let _ = m.take_result();
        assert!(m.is_out_of_stock(0));
        assert_eq!(m.result(), None);
        m.restock();
        assert!(!m.is_out_of_stock(0));
    }

    /// Table d'enchantement : cliquer une offre applique réellement les
    /// enchantements et déclenche `enchanted_item` une seule fois.
    #[test]
    fn enchanting_apply_triggers_enchanted_item() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.open_enchanting((0, 64, 0));
        let c = app.container.as_mut().unwrap();
        c.set_enchanting_context(15, 30, true);
        c.enchanting.set_item(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
            1,
        ));
        c.enchanting.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            64,
        ));
        let slot = (0..crate::container::enchanting::OFFER_COUNT)
            .find(|i| {
                c.enchanting
                    .offer(*i)
                    .is_some_and(|o| !o.enchantments.is_empty())
            })
            .expect("au moins une offre enchanteresse");
        assert!(
            !app.advancement_done("story/enchant_item"),
            "aucun enchantement avant l'application"
        );
        let (x, y) = slot_center(&mut app, SlotRef::EnchantOffer(slot));
        app.on_container_click_full(x, y, false, false);
        assert!(
            app.advancement_done("story/enchant_item"),
            "application de l'offre → enchanted_item"
        );
        assert!(app
            .worlds
            .java_advancements
            .iter()
            .any(|entry| entry.id == "minecraft:story/enchant_item"
                && entry.done
                && entry.criteria.contains_key("enchanted_item")));
        assert!(!app
            .container
            .as_ref()
            .unwrap()
            .enchanting
            .applied
            .is_empty());

        // Un clic droit (ou un second clic identique) n'ajoute pas de doublon.
        let before = app.worlds.java_advancements.len();
        app.on_container_click_full(x, y, true, false);
        assert_eq!(app.worlds.java_advancements.len(), before);
    }

    /// Table d'enchantement : les indices envoyés à l'écran
    /// (`enchantClue`/`levelClue`) suivent les offres recalculées et repartent
    /// à `-1` dès que l'item n'est plus enchantable (parcours d'ouverture réel).
    #[test]
    fn enchanting_clues_follow_offers_in_open_container() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.open_enchanting((0, 64, 0));
        let c = app.container.as_mut().unwrap();
        c.set_enchanting_context(15, 30, false);
        c.enchanting.set_seed(42);
        c.enchanting.set_item(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
            1,
        ));
        // Mêmes tirages que `EnchantmentMenu` (graine 42) : l'indice de
        // l'offre 2 est `sweeping 3`, tiré parmi deux enchantements.
        assert_eq!(c.enchanting.enchant_clue, [13, 13, 19]);
        assert_eq!(c.enchanting.level_clue, [1, 2, 3]);
        let clue = c.enchanting.clue(2).expect("indice offre 2");
        assert_eq!((clue.id.as_str(), clue.level), ("sweeping", 3));
        // Noms SGA des boutons : `EnchantmentNames` réamorcé avec la graine
        // de la table, uniquement pour les coûts non nuls.
        let costs: [i32; 3] = std::array::from_fn(|i| c.enchanting.offer(i).map_or(0, |o| o.power));
        let names =
            crate::container::enchanting::enchantment_names_for_costs(c.enchanting.seed, &costs);
        assert_eq!(
            names[2].as_deref(),
            Some("the air rlyeh rlyeh"),
            "nom de l'offre 2 pour la graine 42"
        );

        // Item retiré : `slotsChanged` remet les six valeurs à `-1`.
        c.enchanting.set_item(ItemStack::EMPTY);
        assert_eq!(c.enchanting.enchant_clue, [-1; 3]);
        assert_eq!(c.enchanting.level_clue, [-1; 3]);
        assert!((0..3).all(|i| c.enchanting.clue(i).is_none()));
    }

    /// Table d'enchantement : `Player.XpSeed` initialisée et persistée,
    /// bibliothèques recomptées à chaque changement des slots item/lapis
    /// (`EnchantmentMenu.slotsChanged`), et nouvelle graine tirée après une
    /// offre appliquée (`Player.onEnchantmentPerformed`).
    #[test]
    fn table_enchantement_graine_joueur_recompte_et_change_apres_offre() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::world::block_entity::clear_registry();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let pos = (3, 64, 3);
        let table = crate::minecraft_data::id_by_name("enchanting_table").unwrap();
        let shelf = crate::minecraft_data::id_by_name("bookshelf").unwrap();
        {
            let mut w = app.world.lock().unwrap();
            w.get_or_create_chunk(0, 0);
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=1 {
                        w.set_block_world(
                            pos.0 + dx,
                            pos.1 + dy,
                            pos.2 + dz,
                            crate::world::chunk::BLOCK_AIR,
                        );
                    }
                }
            }
            w.set_block_world(pos.0, pos.1, pos.2, table);
        }
        app.worlds.experience.set_from_java(30, 0.0, 1395);
        app.open_enchanting(pos);
        let seed = app.worlds.xp_seed.expect("XpSeed initialisée à l'ouverture");
        assert_ne!(seed, 0, "0 est réservé à « graine absente »");
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.enchanting.seed, seed as i64);
            assert_eq!(c.enchanting.bookshelves, 0);
        }

        // Pose 15 bibliothèques pendant que la table est ouverte, puis changement
        // de l'item : le recomptage a lieu sur `slotsChanged`.
        {
            let mut w = app.world.lock().unwrap();
            let mut placed = 0;
            'outer: for dy in 0..=1 {
                for dx in -2i32..=2 {
                    for dz in -2i32..=2 {
                        if dx.abs() <= 1 && dz.abs() <= 1 {
                            continue;
                        }
                        w.set_block_world(pos.0 + dx, pos.1 + dy, pos.2 + dz, shelf);
                        placed += 1;
                        if placed >= 15 {
                            break 'outer;
                        }
                    }
                }
            }
        }
        let sword = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
            1,
        );
        let before_level = app.worlds.experience.level;
        let before = app.container_advancement_snapshot();
        app.container.as_mut().unwrap().enchanting.set_item(sword);
        app.finish_container_action(before_level, &before, Some(SlotRef::EnchantItem));
        let (slot, old_seed) = {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.enchanting.bookshelves, 15, "bibliothèques recomptées");
            assert_eq!(c.enchanting.seed, seed as i64, "graine conservée");
            let slot = (0..crate::container::enchanting::OFFER_COUNT)
                .find(|i| {
                    c.enchanting
                        .offer(*i)
                        .is_some_and(|o| !o.enchantments.is_empty())
                })
                .expect("au moins une offre avec 15 bibliothèques");
            (slot, c.enchanting.seed)
        };
        app.container.as_mut().unwrap().enchanting.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            64,
        ));
        let (x, y) = slot_center(&mut app, SlotRef::EnchantOffer(slot));
        app.on_container_click_full(x, y, false, false);
        let new_seed = app.worlds.xp_seed.expect("nouvelle graine joueur");
        assert_ne!(new_seed, 0);
        assert_ne!(new_seed as i64, old_seed, "nouvelle graine après enchantement");
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.enchanting.seed, new_seed as i64, "table synchronisée sur XpSeed");
            assert!(!c.enchanting.applied.is_empty(), "enchantement appliqué");
            assert_eq!(c.enchanting.bookshelves, 15, "bibliothèques recomptées après offre");
            assert!(c.enchanting.offers.iter().all(|o| o.is_none()) || c.enchanting.offer(slot).is_none());
        }
        assert_eq!(
            app.worlds.experience.level,
            30 - (slot as i32 + 1),
            "niveaux débités reportés sur l'expérience du joueur"
        );
        crate::world::block_entity::clear_registry();
    }

    /// Table d'enchantement : le BE enregistré fournit le titre
    /// personnalisé (`getMenuProvider`), le tick fait avancer l'animation du
    /// livre selon la position du joueur et seuls les supports valides
    /// (`#enchantment_power_provider` + bloqueur d'air) comptent.
    #[test]
    fn table_enchantement_titre_animation_et_bibliotheques() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::world::block_entity::clear_registry();
        let pos = (3, 64, 3);
        let table = crate::minecraft_data::id_by_name("enchanting_table").unwrap();
        let shelf = crate::minecraft_data::id_by_name("bookshelf").unwrap();
        let chiseled =
            crate::minecraft_data::id_by_name("chiseled_bookshelf").unwrap();
        {
            let mut w = app.world.lock().unwrap();
            w.get_or_create_chunk(0, 0);
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=1 {
                        w.set_block_world(
                            pos.0 + dx,
                            pos.1 + dy,
                            pos.2 + dz,
                            crate::world::chunk::BLOCK_AIR,
                        );
                    }
                }
            }
            w.set_block_world(pos.0, pos.1, pos.2, table);
            // Valides : étagère est et chiseled ouest (air à mi-chemin).
            w.set_block_world(pos.0 + 2, pos.1, pos.2, shelf);
            w.set_block_world(pos.0 - 2, pos.1, pos.2, chiseled);
            // Invalide : support derrière un bloc plein en Z.
            w.set_block_world(pos.0, pos.1, pos.2 + 2, shelf);
            w.set_block_world(
                pos.0,
                pos.1,
                pos.2 + 1,
                crate::world::chunk::BLOCK_STONE,
            );
            w.set_block_world(pos.0, pos.1, pos.2, table);
        }
        crate::world::block_entity::store(
            pos,
            BlockEntity::EnchantingTable(crate::world::block_entity::EnchantingTableState {
                custom_name: Some("Table savante".to_string()),
                ..Default::default()
            }),
        );
        app.player = Some(crate::physics::PlayerPhysics::new(Point3::new(
            pos.0 as f32 + 0.5,
            pos.1 as f32,
            pos.2 as f32 + 1.5,
        )));
        app.open_enchanting(pos);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.enchanting.bookshelves, 2);
        assert_eq!(c.enchanting_title.as_deref(), Some("Table savante"));
        let layout = menu::container_layout(ContainerKind::Enchanting, 320.0, 240.0, 1.0);
        assert_eq!(menu::container_title(c, &layout), "Table savante");

        // Joueur proche : ouverture progressive et rotation vers lui.
        app.tick_block_entities();
        match crate::world::block_entity::get(pos) {
            Some(BlockEntity::EnchantingTable(state)) => {
                assert_eq!(state.time, 1);
                assert!((state.open - 0.1).abs() < 1e-5);
                assert_eq!(state.o_open, 0.0);
            }
            other => panic!("table d'enchantement attendue, obtenu {other:?}"),
        }
        // Plus de joueur : le livre se referme.
        app.player = None;
        app.tick_block_entities();
        match crate::world::block_entity::get(pos) {
            Some(BlockEntity::EnchantingTable(state)) => {
                assert_eq!(state.time, 2);
                assert_eq!(state.open, 0.0);
            }
            other => panic!("table d'enchantement attendue, obtenu {other:?}"),
        }

        // Sans `CustomName`, `getMenuProvider` retombe sur `container.enchant`.
        crate::world::block_entity::store(
            pos,
            BlockEntity::EnchantingTable(crate::world::block_entity::EnchantingTableState::new()),
        );
        app.open_enchanting(pos);
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.enchanting_title, None);
        assert_eq!(menu::container_title(c, &layout), "Enchant");
        crate::world::block_entity::clear_registry();
    }

    /// Enclume : retirer le résultat déclenche `enchanted_item` (une fois).
    #[test]
    fn anvil_result_taken_triggers_enchanted_item() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.open_anvil((0, 64, 0));
        let c = app.container.as_mut().unwrap();
        c.anvil.set_creative(true);
        c.anvil.set_left(
            crate::container::anvil::AnvilItem::new(ItemStack::new_item(
                crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
                1,
            ))
            .with_enchantment("sharpness", 2),
        );
        c.anvil.set_right(
            crate::container::anvil::AnvilItem::new(ItemStack::new_item(
                crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
                1,
            ))
            .with_enchantment("sharpness", 2),
        );
        assert!(c.anvil.result().is_some(), "résultat d'enclume présent");
        assert!(!app.advancement_done("story/enchant_item"));
        let (x, y) = slot_center(&mut app, SlotRef::AnvilResult);
        app.on_container_click_full(x, y, false, false);
        assert_eq!(
            app.container.as_ref().unwrap().cursor.count,
            1,
            "résultat déplacé sur le curseur"
        );
        assert!(
            app.advancement_done("story/enchant_item"),
            "résultat d'enclume retiré → enchanted_item"
        );
        assert!(app
            .worlds
            .java_advancements
            .iter()
            .any(|entry| entry.id == "minecraft:story/enchant_item"
                && entry.done
                && entry.criteria.contains_key("enchanted_item")));
        // Clic répété (curseur plein) : aucun nouveau critère.
        let criteria = app
            .advancement_progress()
            .criteria_done("story/enchant_item")
            .cloned()
            .unwrap_or_default();
        app.on_container_click_full(x, y, false, false);
        assert_eq!(
            app.advancement_progress()
                .criteria_done("story/enchant_item")
                .cloned()
                .unwrap_or_default(),
            criteria
        );
    }

    /// Ouverture/fermeture des cinq stations : `GameState::Furnace` générique,
    /// slots accessibles, contenu rendu au joueur à la fermeture (pas de
    /// persistance de block entity, format de sauvegarde inchangé).
    #[test]
    fn station_windows_open_and_close_without_losing_items() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let sword = || {
            ItemStack::new_item(
                crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
                1,
            )
        };

        // Stations **non persistées** : leur contenu revient au joueur.
        for kind in [
            ContainerKind::Enchanting,
            ContainerKind::Stonecutter,
            ContainerKind::Smithing,
            ContainerKind::Anvil,
        ] {
            for s in app.inventory.slots.iter_mut() {
                *s = ItemStack::EMPTY;
            }
            match kind {
                ContainerKind::Enchanting => app.open_enchanting((0, 64, 0)),
                ContainerKind::Stonecutter => app.open_stonecutter((0, 64, 0)),
                ContainerKind::Smithing => app.open_smithing((0, 64, 0)),
                ContainerKind::Anvil => app.open_anvil((0, 64, 0)),
                _ => unreachable!(),
            }
            assert_eq!(app.container.as_ref().unwrap().kind, kind);
            assert_eq!(app.game_state, GameState::Furnace);
            assert!(app.inventory.open);

            let c = app.container.as_mut().unwrap();
            match kind {
                ContainerKind::Enchanting => c.enchanting.set_item(sword()),
                ContainerKind::Stonecutter => c.stonecutter.set_input(sword()),
                ContainerKind::Smithing => c.smithing.template = sword(),
                ContainerKind::Anvil => c.anvil.set_left_stack(sword()),
                _ => unreachable!(),
            }
            app.close_container();
            assert!(!app.inventory.open);
            assert_eq!(app.game_state, GameState::Playing);
            assert!(
                app.inventory.slots.iter().any(|s| s.id == sword().id),
                "le contenu de {kind:?} revient au joueur"
            );
        }

        // **Alambic** : l'état reste dans le bloc à la fermeture ; rouvrir ne
        // rend pas les items au joueur.
        crate::container::brewing::clear_state((0, 64, 0));
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.open_brewing((0, 64, 0));
        {
            let c = app.container.as_mut().unwrap();
            c.brewing.set_ingredient(sword());
            c.brewing.set_bottle(
                1,
                Some(crate::container::brewing::BrewedPotion::new(
                    crate::container::brewing::PotionKind::Swiftness,
                )),
            );
        }
        app.close_container();
        assert!(
            !app.inventory.slots.iter().any(|s| s.id == sword().id),
            "l'ingrédient ne revient pas au joueur"
        );
        let stored =
            crate::container::brewing::state_at((0, 64, 0)).expect("état d'alambic persisté");
        assert_eq!(stored.ingredient.id, sword().id);
        assert_eq!(
            stored.bottle(1).map(|p| p.kind),
            Some(crate::container::brewing::PotionKind::Swiftness)
        );
        app.open_brewing((0, 64, 0));
        let reopened = app.container.as_ref().unwrap();
        assert_eq!(reopened.brewing.ingredient.id, sword().id);
        assert_eq!(
            reopened.brewing.bottle(1).map(|p| p.kind),
            Some(crate::container::brewing::PotionKind::Swiftness)
        );
        app.close_container();
        crate::container::brewing::clear_state((0, 64, 0));
    }

    /// Potion brassée retirée de l'alambic : le tag `Potion` suit la pile
    /// (curseur puis inventaire) et la boire applique bien son effet.
    #[test]
    fn potion_brasse_conserve_son_effet_jusqu_a_la_consommation() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::container::brewing::clear_state((0, 64, 0));
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        app.inventory.select_slot(0);
        app.open_brewing((0, 64, 0));
        {
            let c = app.container.as_mut().unwrap();
            c.brewing.set_bottle(
                0,
                Some(crate::container::brewing::BrewedPotion::new(
                    crate::container::brewing::PotionKind::Swiftness,
                )),
            );
            c.click(SlotRef::Brew(0), false, &mut app.inventory);
            assert!(c.brewing.bottle(0).is_none(), "fiole retirée de l'alambic");
            assert_eq!(
                c.cursor_meta.as_ref().and_then(|m| m.potion.as_deref()),
                Some("minecraft:swiftness"),
                "tag Potion sur le curseur"
            );
            c.click(SlotRef::Player(0), false, &mut app.inventory);
        }
        app.close_container();
        assert_eq!(
            app.inventory.meta(0).and_then(|m| m.potion.as_deref()),
            Some("minecraft:swiftness"),
            "tag Potion dans la hotbar"
        );
        assert!(app.try_use_item(), "potion buvable");
        app.finish_eating();
        let speed = app
            .worlds
            .effects
            .get("minecraft:speed")
            .expect("Vitesse appliquée");
        assert_eq!((speed.duration, speed.amplifier), (3600, 0));
        assert_eq!(app.inventory.selected_stack().id, crate::minecraft_data::item_id_by_name("glass_bottle").unwrap() as u16);
        crate::container::brewing::clear_state((0, 64, 0));
    }

    /// Balise : niveau de pyramide recalculé à l'ouverture, boutons d'effets,
    /// confirmation (consommation d'un lingot), persistance NBT et tick du
    /// faisceau.
    #[test]
    fn beacon_open_confirm_persist_and_tick() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (520, 300, 520);
        block_entity::forget(pos);
        // Pyramide de 4 niveaux (fer) + le bloc de balise lui-même.
        {
            let Ok(mut world) = app.world.lock() else { return };
            for cx in (pos.0.div_euclid(16) - 1)..=(pos.0.div_euclid(16) + 1) {
                for cz in (pos.2.div_euclid(16) - 1)..=(pos.2.div_euclid(16) + 1) {
                    world.get_or_create_chunk(cx, cz);
                }
            }
            let iron = crate::minecraft_data::id_by_name("iron_block").expect("iron_block");
            let beacon = crate::minecraft_data::id_by_name("beacon").expect("beacon");
            world.set_block_world(pos.0, pos.1, pos.2, beacon);
            for j in 1..=4 {
                for x in -j..=j {
                    for z in -j..=j {
                        world.set_block_world(pos.0 + x, pos.1 - j, pos.2 + z, iron);
                    }
                }
            }
        }
        block_entity::store(pos, BlockEntity::Beacon(BeaconState::default()));
        app.open_beacon(pos);
        {
            let c = app.container.as_ref().expect("fenêtre de balise");
            assert_eq!(c.kind, ContainerKind::Beacon);
            let beacon = c.beacon.as_ref().expect("menu balise");
            assert_eq!(beacon.levels, 4, "pyramide de 4 niveaux");
            assert!(beacon.primary.is_none());
        }
        // Bouton « Speed » (tier 0, colonne 0) puis paiement.
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        {
            let c = app.container.as_mut().unwrap();
            c.click(SlotRef::BeaconEffect(0, 0), false, &mut inv);
            let iron = crate::minecraft_data::item_id_u16("iron_ingot").expect("iron");
            c.beacon.as_mut().unwrap().payment = ItemStack::new_item(iron, 1);
        }
        app.beacon_confirm();
        assert!(app.container.is_none(), "confirmation ferme la fenêtre");
        match block_entity::get(pos) {
            Some(BlockEntity::Beacon(b)) => {
                assert_eq!(b.levels, 4);
                assert_eq!(b.primary, Some(crate::world::block_entity::beacon::MOVEMENT_SPEED));
                assert_eq!(b.secondary, None);
            }
            other => panic!("balise attendue, obtenu {other:?}"),
        }
        // NBT : `Levels`/`Primary`/`Secondary`.
        let saved = block_entity::get(pos)
            .map(|be| be.to_saved(pos))
            .expect("état sauvegardé");
        let (_, restored) = block_entity::from_saved(&saved).expect("relu");
        match restored {
            BlockEntity::Beacon(b) => {
                assert_eq!(b.levels, 4);
                assert_eq!(b.primary, Some(1));
            }
            other => panic!("balise relue attendue, obtenu {other:?}"),
        }

        // Tick : le faisceau est actif (air au-dessus), puis coupé par un bloc.
        app.tick_block_entities();
        match block_entity::get(pos) {
            Some(BlockEntity::Beacon(b)) => {
                assert_eq!(b.levels, 4);
                assert!(b.beam_active(), "faisceau actif au-dessus de la pyramide");
                assert!(b.effect_timer > 0);
            }
            other => panic!("balise attendue, obtenu {other:?}"),
        }
        if let Ok(mut world) = app.world.lock() {
            let stone = crate::minecraft_data::id_by_name("stone").unwrap();
            world.set_block_world(pos.0, pos.1 + 1, pos.2, stone);
        }
        app.tick_block_entities();
        match block_entity::get(pos) {
            Some(BlockEntity::Beacon(b)) => assert!(!b.beam_active(), "bloc opaque : pas de faisceau"),
            other => panic!("balise attendue, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }
    /// Cisailles sur mouton via le distributeur : la demande mise en file par
    /// `dispense_from` est résolue sur `App::mobs` — mouton tondu
    /// (`sheared = true`), laine de sa couleur (`1 + nextInt(3)`), son de
    /// distribution au lieu de l'échec, durabilité +1 ; un mouton déjà tondu
    /// laisse l'échec et n'use pas l'outil.
    #[test]
    fn dispenser_shears_sheep_via_app_resolution() {
        use crate::entity::registry::MobKind;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (440, 300, 420);
        let front = (440, 300, 421);
        let dispenser_id = crate::minecraft_data::id_by_name("dispenser").expect("dispenser");
        let block_state = crate::world::block::state_with(
            dispenser_id,
            &[("facing", "south"), ("triggered", "false")],
        )
        .expect("état distributeur");
        let mut dispenser = block_entity::DispenserState::new(false);
        let shears = crate::minecraft_data::item_id_u16("shears").expect("shears");
        dispenser.slots[0] = ItemStack::new_item(shears, 1);
        block_entity::store(pos, BlockEntity::Dispenser(dispenser));

        let mut sheep = {
            let mut rng = app.rng;
            let sheep = Mob::new(
                MobKind::Sheep,
                cgmath::Vector3::new(
                    front.0 as f32 + 0.5,
                    front.1 as f32,
                    front.2 as f32 + 0.5,
                ),
                &mut rng,
            );
            app.rng = rng;
            sheep
        };
        sheep.variants.sheep_color =
            Some(crate::render::entity::variants::SheepColor::Blue);
        sheep.variants.sheep_sheared = Some(false);
        app.mobs.clear();
        app.items.clear();
        app.mobs.push(sheep);

        {
            let mut world = app.world.lock().expect("monde");
            world.get_or_create_chunk(27, 26);
            world.set_state_world(pos.0, pos.1, pos.2, block_state);
            let mut dirty = Vec::new();
            assert!(block_entity::dispenser::dispense_from(
                &mut world,
                pos,
                &mut dirty
            ));
        }
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_shears(), world.take_dispenser_sounds())
        };
        assert_eq!(requests.len(), 1, "une demande de tonte");
        assert_eq!(requests[0].dispenser, pos);
        assert_eq!(requests[0].front, front);
        app.resolve_dispenser_shears(requests, &mut sounds);

        assert_eq!(
            app.mobs[0].variants.sheep_sheared,
            Some(true),
            "mouton tondu"
        );
        let blue_wool = crate::minecraft_data::item_id_u16("blue_wool").expect("blue_wool");
        let dropped = app.items.len();
        assert!(
            (1..=3).contains(&dropped),
            "1 + nextInt(3) laines ({dropped})"
        );
        assert!(app
            .items
            .iter()
            .all(|it| it.item_id == blue_wool && it.count == 1));
        assert!(app.items.iter().all(|it| {
            (it.position.x - (front.0 as f32 + 0.5)).abs() < 1e-4
                && (it.position.z - (front.2 as f32 + 0.5)).abs() < 1e-4
        }));
        assert!(
            sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"),
            "levelEvent 1000 de succès"
        );
        assert!(
            !sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"),
            "son d'échec remplacé"
        );
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 1, "1 de durabilité");
                assert_eq!(d.slots[0].count, 1, "cisailles conservées");
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Mouton désormais tondu : échec (`fail`), outil non usé, rien de neuf.
        app.items.clear();
        {
            let mut world = app.world.lock().expect("monde");
            let mut dirty = Vec::new();
            assert!(block_entity::dispenser::dispense_from(
                &mut world,
                pos,
                &mut dirty
            ));
        }
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_shears(), world.take_dispenser_sounds())
        };
        app.resolve_dispenser_shears(requests, &mut sounds);
        assert!(app.items.is_empty(), "pas de nouvelle laine");
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        assert!(!sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 1, "durabilité inchangée");
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    fn lectern_meta() -> crate::minecraft_data::ItemMeta {
        crate::minecraft_data::ItemMeta {
            book_pages: vec![
                "{\"text\":\"Une\"}".to_string(),
                "{\"text\":\"Deux\"}".to_string(),
                "{\"text\":\"Trois\"}".to_string(),
            ],
            book_title: Some("Carnet".to_string()),
            book_author: Some("Alice".to_string()),
            ..crate::minecraft_data::ItemMeta::default()
        }
    }

    fn setup_lectern_world(
        app: &mut App,
        pos: Pos,
        has_book: bool,
    ) {
        let lectern = crate::minecraft_data::id_by_name("lectern").expect("lectern");
        let state = crate::world::block::state_with(
            lectern,
            &[
                ("facing", "north"),
                ("has_book", if has_book { "true" } else { "false" }),
                ("powered", "false"),
            ],
        )
        .expect("état lectern");
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(pos.0.div_euclid(16), pos.2.div_euclid(16));
            world.set_state_world(pos.0, pos.1, pos.2, state);
        }
    }

    fn store_lectern_book(pos: Pos, app: &mut App) {
        let written = crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16;
        app.audio = None;
        block_entity::store(
            pos,
            BlockEntity::Lectern(crate::world::block_entity::LecternState::with_book(
                ItemStack::new_item(written, 1),
                Some(lectern_meta()),
            )),
        );
        setup_lectern_world(app, pos, true);
    }

    /// Écran de lecture : clic « page suivante » → page +1, `powered=true`
    /// puis retour à `false` après 2 ticks (tick de bloc planifié) ; bornes
    /// première/dernière page ; Échap/fermeture laisse le livre en place.
    #[test]
    fn bureau_de_lecture_ecran_pages_powered_et_bornes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (1000, 64, 1000);
        store_lectern_book(pos, &mut app);
        assert!(app.open_lectern(pos));
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(crate::ui::screens::lectern::is_open());
        assert_eq!(crate::ui::screens::lectern::open_pos(), Some(pos));

        let scale = menu::gui_scale(1280, 720);
        let layout = crate::ui::screens::lectern::layout(1280.0, 720.0, scale, true);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let powered = |app: &App| {
            let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
            crate::world::block::property(state, "powered") == Some("true")
        };

        // Page 0 → bouton précédent invisible.
        let (bx, by) = center(layout.back);
        app.on_container_click_full(bx, by, false, false);
        assert_eq!(
            match block_entity::get(pos) {
                Some(BlockEntity::Lectern(l)) => l.page,
                _ => panic!("lectern"),
            },
            0
        );

        // Page 0 → page 1 par clic sur « suivant ».
        let (fx, fy) = center(layout.forward);
        app.on_container_click_full(fx, fy, false, false);
        assert_eq!(
            match block_entity::get(pos) {
                Some(BlockEntity::Lectern(l)) => l.page,
                _ => panic!("lectern"),
            },
            1
        );
        assert!(powered(&app), "signalPageChange : powered=true");

        // 1 tick : impulsion encore active ; 2 ticks : retour à powered=false.
        app.tick_block_entities();
        assert!(powered(&app), "1 tick sur 2");
        app.tick_block_entities();
        assert!(!powered(&app), "2 ticks : LecternBlock.tick éteint");

        // Page 1 → page 2 (dernière) ; page suivante masquée, aucun clic.
        app.on_container_click_full(fx, fy, false, false);
        app.tick_block_entities();
        app.tick_block_entities();
        assert_eq!(
            match block_entity::get(pos) {
                Some(BlockEntity::Lectern(l)) => l.page,
                _ => panic!("lectern"),
            },
            2
        );
        app.on_container_click_full(fx, fy, false, false);
        assert!(!powered(&app), "dernière page : pas de changement");

        // Clic molette/relâchement sans effet ; fermeture Échap (close_container)
        // garde le livre dans le bloc.
        app.close_container();
        assert!(!crate::ui::screens::lectern::is_open());
        assert_eq!(app.game_state, GameState::Playing);
        match block_entity::get(pos) {
            Some(BlockEntity::Lectern(l)) => {
                assert_eq!(l.page, 2);
                assert!(l.has_book());
            }
            other => panic!("lectern attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    /// « Take Book » : livre rendu à l'inventaire avec ses métadonnées, bureau
    /// remis à vide (`has_book=false`, `page=0`, `powered=false`), écran fermé ;
    /// bouton absent et retrait refusé en aventure (`mayBuild=false`).
    #[test]
    fn bureau_de_lecture_retrait_du_livre_et_aventure() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (1004, 64, 1004);
        store_lectern_book(pos, &mut app);
        assert!(app.open_lectern(pos));
        // Page 1 pour vérifier le reset à 0.
        assert!(app.lectern_change_page(pos, 1));
        let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(crate::world::block::property(state, "has_book"), Some("true"));

        let scale = menu::gui_scale(1280, 720);
        let layout = crate::ui::screens::lectern::layout(1280.0, 720.0, scale, true);
        let take = layout.take_book.expect("bouton Take Book visible");
        app.on_container_click_full(
            take[0] + take[2] / 2.0,
            take[1] + take[3] / 2.0,
            false,
            false,
        );
        // Écran fermé, jeu repris.
        assert!(app.container.is_none());
        assert!(!crate::ui::screens::lectern::is_open());
        assert_eq!(app.game_state, GameState::Playing);
        // Livre et métadonnées dans l'inventaire.
        let slot = app
            .inventory
            .slots
            .iter()
            .position(|s| {
                s.item
                    && crate::minecraft_data::item_name_by_id(s.id as u32)
                        == Some("written_book")
            })
            .expect("written_book rendu");
        assert_eq!(app.inventory.slots[slot].count, 1);
        assert_eq!(app.inventory.meta(slot), Some(&lectern_meta()));
        // Bureau vidé : état de bloc et block entity.
        let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(crate::world::block::property(state, "has_book"), Some("false"));
        assert_eq!(crate::world::block::property(state, "powered"), Some("false"));
        match block_entity::get(pos) {
            Some(BlockEntity::Lectern(l)) => {
                assert!(l.book.is_empty());
                assert_eq!(l.page, 0);
                assert!(!l.has_book());
            }
            other => panic!("lectern attendu, obtenu {other:?}"),
        }

        // Aventure : pas de bouton Take Book (Done pleine largeur) et retrait
        // refusé (`mayBuild=false`).
        store_lectern_book(pos, &mut app);
        app.inventory.slots[slot] = ItemStack::EMPTY;
        app.inventory.set_meta(slot, None);
        app.game_mode = crate::gamerules::GameMode::Adventure;
        assert!(app.open_lectern(pos));
        let layout = crate::ui::screens::lectern::layout(1280.0, 720.0, scale, false);
        assert!(layout.take_book.is_none());
        assert!(!app.lectern_take_book(pos));
        app.close_container();
        assert!(matches!(
            block_entity::get(pos),
            Some(BlockEntity::Lectern(l)) if l.has_book()
        ));
        app.game_mode = crate::gamerules::GameMode::Survival;
        block_entity::forget(pos);
    }

    /// Persistance native : `block_entities_snapshot` / `restore_block_entities`
    /// conservent livre, pages/titre/auteur et page courante du bureau.
    #[test]
    fn bureau_de_lecture_persistance_snapshot() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        block_entity::clear_registry();
        let pos: Pos = (1008, 64, 1008);
        store_lectern_book(pos, &mut app);
        assert!(app.lectern_change_page(pos, 1));
        let snapshot = app.block_entities_snapshot();
        let saved = snapshot
            .iter()
            .find(|s| s.kind == "lectern" && s.pos == [1008, 64, 1008])
            .expect("lectern sauvegardé");
        assert_eq!(saved.metas.len(), 1);
        assert_eq!(saved.data.get("page"), Some(&1));

        // Relecture dans un registre vidé.
        block_entity::clear_registry();
        let restored = app.restore_block_entities(&snapshot);
        assert!(restored >= 1);
        match block_entity::get(pos) {
            Some(BlockEntity::Lectern(l)) => {
                assert_eq!(l.page, 1);
                assert_eq!(l.meta, Some(lectern_meta()));
                assert_eq!(l.book.count, 1);
            }
            other => panic!("lectern restauré attendu, obtenu {other:?}"),
        }
        block_entity::clear_registry();
    }

    fn dispenser_store(pos: Pos, facing: &str, item_name: &str) {
        let mut dispenser = block_entity::DispenserState::new(false);
        let item = crate::minecraft_data::item_id_u16(item_name)
            .unwrap_or_else(|| panic!("item {item_name} absent"));
        dispenser.slots[0] = ItemStack::new_item(item, 1);
        block_entity::store(pos, BlockEntity::Dispenser(dispenser));
        let _ = facing;
    }

    fn dispenser_try_dispense(app: &App, pos: Pos, facing: &str) {
        let dispenser_id = crate::minecraft_data::id_by_name("dispenser").expect("dispenser");
        let block_state = crate::world::block::state_with(
            dispenser_id,
            &[("facing", facing), ("triggered", "false")],
        )
        .expect("état distributeur");
        let mut world = app.world.lock().expect("monde");
        let (cx, cz) = (pos.0.div_euclid(16), pos.2.div_euclid(16));
        world.get_or_create_chunk(cx, cz);
        world.set_state_world(pos.0, pos.1, pos.2, block_state);
        let mut dirty = Vec::new();
        assert!(block_entity::dispenser::dispense_from(
            &mut world,
            pos,
            &mut dirty
        ));
    }

    fn dispenser_set_slot(pos: Pos, item_name: &str) {
        let item = crate::minecraft_data::item_id_u16(item_name)
            .unwrap_or_else(|| panic!("item {item_name} absent"));
        block_entity::with_entity_mut(pos, |be| {
            if let BlockEntity::Dispenser(d) = be {
                d.slots[0] = ItemStack::new_item(item, 1);
            }
        });
    }

    /// Armures/têtes via l'app : armure équipée sur un armor stand (slot tête
    /// vide), consommation + son `dispense` ; sans stand, l'armure par défaut
    /// est éjectée et consommée ; une tête optionnelle équipe un stand vide
    /// (fail remplacé par dispense) mais reste intacte sans cible.
    #[test]
    fn dispenser_armor_resolves_on_armor_stand_and_optional_failure() {
        use crate::entity::armor_stand::ArmorStand;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (440, 300, 420);
        let front = (440, 300, 421);
        let front_center =
            cgmath::Vector3::new(front.0 as f32 + 0.5, front.1 as f32, front.2 as f32 + 0.5);

        // Armure + armor stand : équipée, consommée, son dispense.
        app.worlds.armor_stands.push(ArmorStand::new(front_center, 0.0, None));
        dispenser_store(pos, "south", "diamond_helmet");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_armor(), world.take_dispenser_sounds())
        };
        assert_eq!(requests.len(), 1);
        app.resolve_dispenser_armor(requests, &mut sounds);
        let helmet = crate::minecraft_data::item_id_u16("diamond_helmet").unwrap();
        assert!(
            app.worlds.armor_stands[0].equipment.head.stack.item
                && app.worlds.armor_stands[0].equipment.head.stack.id == helmet,
            "casque équipé sur la tête du stand"
        );
        assert!(app.items.is_empty());
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty(), "casque consommé"),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Sans stand : armure ejectée et consommée, son dispense.
        app.items.clear();
        app.worlds.armor_stands.clear();
        dispenser_set_slot(pos, "diamond_helmet");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_armor(), world.take_dispenser_sounds())
        };
        assert_eq!(requests.len(), 1);
        app.resolve_dispenser_armor(requests, &mut sounds);
        assert_eq!(app.items.len(), 1, "casque éjecté");
        assert_eq!(app.items[0].item_id, helmet);
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Tête optionnelle + stand : équipée, fail remplacé par dispense.
        app.items.clear();
        app.worlds.armor_stands.push(ArmorStand::new(front_center, 0.0, None));
        dispenser_set_slot(pos, "creeper_head");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_armor(), world.take_dispenser_sounds())
        };
        assert!(
            sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"),
            "fail initial ({sounds:?})"
        );
        app.resolve_dispenser_armor(requests, &mut sounds);
        let head = crate::minecraft_data::item_id_u16("creeper_head").unwrap();
        assert!(
            app.worlds.armor_stands[0].equipment.head.stack.item
                && app.worlds.armor_stands[0].equipment.head.stack.id == head,
            "tête de creeper équipée"
        );
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        assert!(!sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        assert!(app.items.is_empty());

        // Tête optionnelle sans stand : item conservé, fail maintenu.
        app.worlds.armor_stands.clear();
        dispenser_set_slot(pos, "creeper_head");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_armor(), world.take_dispenser_sounds())
        };
        app.resolve_dispenser_armor(requests, &mut sounds);
        assert!(app.items.is_empty(), "aucune éjection optionnelle");
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].count, 1, "tête intacte")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    /// `ArmorItem.dispenseArmor` sur un mob : un pilleur (`canPickUpLoot`)
    /// devant le distributeur reçoit l'armure, avec `dropChance` 2,0,
    /// persistance, son d'équipement + `dispense` et consommation ; un panda
    /// (surcharge `canTakeItem` main principale) refuse et l'armure est
    /// éjectée.
    #[test]
    fn dispenser_armor_equips_mob_pickup_loot_and_refuses_panda() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (450, 300, 420);
        let front = (450, 300, 421);
        let center = cgmath::Vector3::new(front.0 as f32 + 0.5, front.1 as f32, front.2 as f32 + 0.5);
        let mut rng = 0x4242u32;
        let pillager = Mob::new(MobKind::Pillager, center, &mut rng);
        assert!(pillager.can_pick_up_loot);
        app.mobs.push(pillager);
        dispenser_store(pos, "south", "diamond_helmet");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_armor(), world.take_dispenser_sounds())
        };
        assert_eq!(requests.len(), 1);
        app.resolve_dispenser_armor(requests, &mut sounds);
        let helmet = crate::minecraft_data::item_id_u16("diamond_helmet").unwrap();
        let mob = &app.mobs[0];
        assert!(
            mob.equipment.head.stack.item && mob.equipment.head.stack.id == helmet,
            "casque équipé sur le pilleur"
        );
        assert_eq!(mob.equipment.head.drop_chance, 2.0);
        assert_eq!(mob.equipment.armor_drop_chances[3], 2.0);
        assert!(mob.persistence_required, "setPersistenceRequired");
        // NBT Java + sauvegarde native conservent les deux drapeaux.
        let nbt = crate::world::java_entity::new_mob_nbt([1; 4], mob);
        assert_eq!(nbt.get("PersistenceRequired").and_then(|t| t.as_i8()), Some(1));
        assert_eq!(nbt.get("CanPickUpLoot").and_then(|t| t.as_i8()), Some(1));
        let saved = crate::saves::SavedMob::from_mob(mob);
        let back = saved.to_mob(&mut rng).expect("mob relu");
        assert!(back.persistence_required);
        assert!(back.can_pick_up_loot);
        assert!(app.items.is_empty(), "aucune éjection");
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        assert!(sounds
            .iter()
            .any(|(_, n, _, _)| *n == "item.armor.equip_diamond"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty(), "casque consommé"),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Panda : `canTakeItem` refuse les armures → éjection par défaut.
        app.mobs.clear();
        app.items.clear();
        let panda = Mob::new(MobKind::Panda, center, &mut rng);
        app.mobs.push(panda);
        dispenser_set_slot(pos, "diamond_helmet");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_armor(), world.take_dispenser_sounds())
        };
        app.resolve_dispenser_armor(requests, &mut sounds);
        assert_eq!(app.items.len(), 1, "casque éjecté");
        assert_eq!(app.items[0].item_id, helmet);
        assert!(app.mobs[0].equipment.head.is_empty());
        block_entity::forget(pos);
    }

    /// Cisailles sur entités `Shearable` via l'app : champignon-vache brune →
    /// vache + 5 champignons bruns à `y + 1.4`, son dédié, durabilité ; golem
    /// de neige → citrouille retirée (`snow_golem_pumpkin = Some(false)`),
    /// `carved_pumpkin` lâchée à `y + 1.7` ; deuxième tonte impossible.
    #[test]
    fn dispenser_shears_mooshroom_and_snow_golem_via_app() {
        use crate::entity::mob::MooshroomVariant;
        use crate::entity::registry::MobKind;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (440, 300, 420);
        let front = (440, 300, 421);
        let front_center =
            cgmath::Vector3::new(front.0 as f32 + 0.5, front.1 as f32, front.2 as f32 + 0.5);

        // Champignon-vache brune.
        let mut rng = app.rng;
        let mut mooshroom = Mob::new(MobKind::Mooshroom, front_center, &mut rng);
        app.rng = rng;
        mooshroom.variants.mooshroom = Some(MooshroomVariant::Brown);
        app.mobs.clear();
        app.items.clear();
        app.mobs.push(mooshroom);
        dispenser_store(pos, "south", "shears");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_shears(), world.take_dispenser_sounds())
        };
        app.resolve_dispenser_shears(requests, &mut sounds);
        assert_eq!(app.mobs[0].kind, MobKind::Cow, "mooshroom → vache");
        assert_eq!(app.mobs[0].variants.mooshroom, None);
        let brown = crate::minecraft_data::item_id_u16("brown_mushroom").unwrap();
        assert_eq!(app.items.len(), 5, "5 champignons bruns");
        assert!(app.items.iter().all(|it| it.item_id == brown && it.count == 1));
        assert!(app.items.iter().all(|it| {
            (it.position.x - front_center.x).abs() < 1e-4
                && (it.position.y - (front_center.y + 1.4)).abs() < 1e-4
                && (it.position.z - front_center.z).abs() < 1e-4
        }));
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        assert!(!sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 1, "cisailles usées")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Golem de neige : citrouille retirée + butin à y+1.7.
        app.mobs.clear();
        app.items.clear();
        let mut rng = app.rng;
        let snow_golem = Mob::new(MobKind::SnowGolem, front_center, &mut rng);
        app.rng = rng;
        app.mobs.push(snow_golem);
        dispenser_set_slot(pos, "shears");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_shears(), world.take_dispenser_sounds())
        };
        app.resolve_dispenser_shears(requests, &mut sounds);
        assert_eq!(app.mobs[0].kind, MobKind::SnowGolem);
        assert_eq!(app.mobs[0].variants.snow_golem_pumpkin, Some(false));
        let pumpkin = crate::minecraft_data::item_id_u16("carved_pumpkin").unwrap();
        assert_eq!(app.items.len(), 1, "une citrouille sculptée");
        assert_eq!(app.items[0].item_id, pumpkin);
        assert!((app.items[0].position.y - (front_center.y + 1.7)).abs() < 1e-4);
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => assert_eq!(d.slots[0].damage, 1),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        // Deuxième tonte du golem tondu : échec, aucun butin, pas d'usure.
        app.items.clear();
        dispenser_set_slot(pos, "shears");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (world.take_dispenser_shears(), world.take_dispenser_sounds())
        };
        app.resolve_dispenser_shears(requests, &mut sounds);
        assert!(app.items.is_empty());
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.fail"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => {
                assert_eq!(d.slots[0].damage, 0, "cisailles intactes")
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    /// Équipements de monture : selle sur cheval apprivoisé, armure de cheval,
    /// tapis de lama, coffre d'âne ; échec (non apprivoisé / absent) → item
    /// éjecté et consommé, son `dispense` dans tous les cas.
    #[test]
    fn dispenser_mob_equip_resolves_on_tamed_mounts_and_ejects() {
        use crate::entity::registry::MobKind;
        use crate::render::entity::variants::{HorseArmor, LlamaDecor, SheepColor};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (440, 300, 420);
        let front = (440, 300, 421);
        let front_center =
            cgmath::Vector3::new(front.0 as f32 + 0.5, front.1 as f32, front.2 as f32 + 0.5);
        let make_mob = |kind: MobKind, rng: &mut u32| Mob::new(kind, front_center, rng);

        // Cheval apprivoisé : selle puis armure.
        let mut rng = app.rng;
        let mut horse = make_mob(MobKind::Horse, &mut rng);
        app.rng = rng;
        horse.horse_tamed = true;
        app.mobs.clear();
        app.mobs.push(horse);
        dispenser_store(pos, "south", "saddle");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (
                world.take_dispenser_mob_equip(),
                world.take_dispenser_sounds(),
            )
        };
        assert_eq!(requests.len(), 1);
        app.resolve_dispenser_mob_equip(requests, &mut sounds);
        assert!(app.mobs[0].horse_saddled, "selle équipée");
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }

        app.items.clear();
        dispenser_set_slot(pos, "golden_horse_armor");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, _) = {
            let mut world = app.world.lock().expect("monde");
            (
                world.take_dispenser_mob_equip(),
                world.take_dispenser_sounds(),
            )
        };
        app.resolve_dispenser_mob_equip(requests, &mut sounds);
        assert_eq!(app.mobs[0].variants.horse_armor, Some(HorseArmor::Gold));
        assert!(app.items.is_empty());

        // Lama apprivoisé : tapis rouge.
        app.mobs.clear();
        app.items.clear();
        let mut rng = app.rng;
        let mut llama = make_mob(MobKind::Llama, &mut rng);
        app.rng = rng;
        llama.horse_tamed = true;
        app.mobs.push(llama);
        dispenser_set_slot(pos, "red_carpet");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, _) = {
            let mut world = app.world.lock().expect("monde");
            (
                world.take_dispenser_mob_equip(),
                world.take_dispenser_sounds(),
            )
        };
        app.resolve_dispenser_mob_equip(requests, &mut sounds);
        assert_eq!(
            app.mobs[0].variants.llama_decor,
            Some(LlamaDecor::Carpet(SheepColor::Red))
        );
        assert!(app.items.is_empty());

        // Âne apprivoisé : coffre.
        app.mobs.clear();
        app.items.clear();
        let mut rng = app.rng;
        let mut donkey = make_mob(MobKind::Donkey, &mut rng);
        app.rng = rng;
        donkey.horse_tamed = true;
        app.mobs.push(donkey);
        dispenser_set_slot(pos, "chest");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, _) = {
            let mut world = app.world.lock().expect("monde");
            (
                world.take_dispenser_mob_equip(),
                world.take_dispenser_sounds(),
            )
        };
        app.resolve_dispenser_mob_equip(requests, &mut sounds);
        assert!(app.mobs[0].horse_chest, "coffre équipé");
        assert_eq!(
            app.mobs[0].horse_storage.len(),
            crate::world::vehicle::HORSE_STORAGE_SLOTS
        );
        assert!(app.items.is_empty());

        // Cheval non apprivoisé : refus → éjection et consommation.
        app.mobs.clear();
        app.items.clear();
        let mut rng = app.rng;
        let wild = make_mob(MobKind::Horse, &mut rng);
        app.rng = rng;
        assert!(!wild.horse_tamed);
        app.mobs.push(wild);
        dispenser_set_slot(pos, "saddle");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (
                world.take_dispenser_mob_equip(),
                world.take_dispenser_sounds(),
            )
        };
        app.resolve_dispenser_mob_equip(requests, &mut sounds);
        assert!(!app.mobs[0].horse_saddled, "cheval non apprivoisé");
        assert_eq!(app.items.len(), 1, "selle éjectée");
        assert_eq!(
            app.items[0].item_id,
            crate::minecraft_data::item_id_u16("saddle").unwrap()
        );
        assert!(sounds
            .iter()
            .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        match block_entity::get(pos) {
            Some(BlockEntity::Dispenser(d)) => assert!(d.is_empty()),
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        block_entity::forget(pos);
    }

    /// Selle distribuée sur toute entité `Saddleable` Vanilla : cochon,
    /// strider, chameau (et son `equipSaddle`), avec le son d'équipement
    /// `entity.pig.saddle`/`entity.strider.saddle` (volume 0,5, pitch 1,0) ;
    /// un bébé non sellable est refusé et la selle est éjectée.
    #[test]
    fn dispenser_saddle_pig_strider_camel_et_son() {
        use crate::entity::registry::MobKind;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let pos: Pos = (441, 300, 421);
        let front = (441, 300, 422);
        let front_center =
            cgmath::Vector3::new(front.0 as f32 + 0.5, front.1 as f32, front.2 as f32 + 0.5);
        for (kind, expected_sound, expected_attr) in [
            (MobKind::Pig, Some("entity.pig.saddle"), "pig"),
            (MobKind::Strider, Some("entity.strider.saddle"), "strider"),
            (MobKind::Camel, None, "camel"),
        ] {
            app.mobs.clear();
            app.items.clear();
            let mut rng = app.rng;
            let mob = Mob::new(kind, front_center, &mut rng);
            app.rng = rng;
            app.mobs.push(mob);
            dispenser_store(pos, "south", "saddle");
            dispenser_try_dispense(&app, pos, "south");
            let (requests, mut sounds) = {
                let mut world = app.world.lock().expect("monde");
                (
                    world.take_dispenser_mob_equip(),
                    world.take_dispenser_sounds(),
                )
            };
            assert_eq!(requests.len(), 1, "{expected_attr}");
            app.resolve_dispenser_mob_equip(requests, &mut sounds);
            assert!(app.mobs[0].is_saddled(), "{expected_attr} : selle équipée");
            assert!(app.items.is_empty(), "{expected_attr} : selle consommée");
            match expected_sound {
                Some(sound) => {
                    assert!(
                        sounds
                            .iter()
                            .any(|(p, n, v, pi)| *p == front
                                && *n == sound
                                && (*v - 0.5).abs() < 1e-6
                                && (*pi - 1.0).abs() < 1e-6),
                        "{expected_attr} : son {sound} attendu, obtenu {sounds:?}"
                    );
                }
                None => assert!(
                    !sounds.iter().any(|(_, n, _, _)| n.contains(".saddle")),
                    "chameau : aucun son immédiat ({sounds:?})"
                ),
            }
            assert!(sounds
                .iter()
                .any(|(p, n, _, _)| *p == pos && *n == "block.dispenser.dispense"));
        }

        // Cochon bébé : non sellable (isAlive && !isBaby), selle éjectée.
        app.mobs.clear();
        app.items.clear();
        let mut rng = app.rng;
        let mut piglet = Mob::new(MobKind::Pig, front_center, &mut rng);
        app.rng = rng;
        piglet.baby = true;
        app.mobs.push(piglet);
        dispenser_store(pos, "south", "saddle");
        dispenser_try_dispense(&app, pos, "south");
        let (requests, mut sounds) = {
            let mut world = app.world.lock().expect("monde");
            (
                world.take_dispenser_mob_equip(),
                world.take_dispenser_sounds(),
            )
        };
        app.resolve_dispenser_mob_equip(requests, &mut sounds);
        assert!(!app.mobs[0].is_saddled());
        assert_eq!(app.items.len(), 1, "selle éjectée");
        assert_eq!(
            app.items[0].item_id,
            crate::minecraft_data::item_id_u16("saddle").unwrap()
        );
        block_entity::forget(pos);
    }

    /// `apply_dispenser_spawns` (hook frame) ajoute bateaux, wagonnets,
    /// armor stands et mobs de motifs aux listes de l'app.
    #[test]
    fn dispenser_apply_spawns_extends_app_worlds() {
        use crate::entity::armor_stand::ArmorStand;
        use crate::entity::registry::MobKind;
        use crate::world::vehicle::{Boat, BoatKind, Minecart, MinecartKind};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let mut rng = app.rng;
        let golem = Mob::new(
            MobKind::SnowGolem,
            cgmath::Vector3::new(1.0, 64.0, 1.0),
            &mut rng,
        );
        app.rng = rng;
        app.apply_dispenser_spawns(
            vec![Boat::new(BoatKind::Oak, cgmath::Vector3::new(1.0, 63.0, 1.0))],
            vec![Minecart::new(
                MinecartKind::Chest,
                cgmath::Vector3::new(2.0, 63.0, 1.0),
            )],
            vec![ArmorStand::new(
                cgmath::Vector3::new(3.0, 64.0, 1.0),
                90.0,
                None,
            )],
            vec![golem],
        );
        assert_eq!(app.worlds.boats.len(), 1);
        assert_eq!(app.worlds.minecarts.len(), 1);
        assert_eq!(app.worlds.armor_stands.len(), 1);
        assert!(app.mobs.iter().any(|m| m.kind == MobKind::SnowGolem));
    }

    /// Écrans d'édition des blocs de commande et jigsaw routés par l'App :
    /// ouverture, saisie, Done applique, Cancel/fermeture n'applique pas,
    /// Generate applique puis ferme.
    #[test]
    fn editeurs_bloc_commande_et_jigsaw() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::world::block_entity::clear_registry();

        // ── Bloc de commande ──
        let pos = (2, 64, 2);
        {
            let mut world = app.world.lock().unwrap();
            world.command_blocks.register(
                pos,
                crate::world::command_block::CommandBlockData {
                    command: "say old".into(),
                    ..Default::default()
                },
            );
        }
        assert!(app.open_command_block_editor(pos));
        assert!(crate::ui::screens::command_block::editor_open());
        assert!(app.container.is_some());
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(app.on_container_text("2"));
        app.on_container_backspace();
        assert!(app.on_container_text("3"));
        // Tant que Done n'est pas validé, le registre n'est pas modifié.
        assert_eq!(
            app.world.lock().unwrap().command_blocks.get(&pos).unwrap().command,
            "say old"
        );
        app.confirm_command_block_editor();
        assert!(!crate::ui::screens::command_block::editor_open());
        assert!(app.container.is_none());
        assert_eq!(
            app.world.lock().unwrap().command_blocks.get(&pos).unwrap().command,
            "say old3"
        );

        // Cancel (fermeture sans Done) : aucune modification.
        assert!(app.open_command_block_editor(pos));
        assert!(app.on_container_text("X"));
        app.close_container();
        assert!(!crate::ui::screens::command_block::editor_open());
        assert_eq!(
            app.world.lock().unwrap().command_blocks.get(&pos).unwrap().command,
            "say old3"
        );

        // ── Bloc jigsaw ──
        let jpos = (2, 65, 2);
        let mut state = crate::world::block_entity::JigsawState::default();
        state.pool = "minecraft:a".into();
        crate::world::block_entity::store(
            jpos,
            crate::world::block_entity::BlockEntity::Jigsaw(state),
        );
        assert!(app.open_jigsaw_editor(jpos));
        assert!(crate::ui::screens::jigsaw::editor_open());
        assert!(app.on_container_text("b"));
        app.confirm_jigsaw_editor();
        assert!(!crate::ui::screens::jigsaw::editor_open());
        match crate::world::block_entity::get(jpos) {
            Some(crate::world::block_entity::BlockEntity::Jigsaw(s)) => {
                assert_eq!(s.pool, "minecraft:ab");
            }
            other => panic!("jigsaw attendu, obtenu {other:?}"),
        }
        // Cancel : l'état du registre reste intact.
        assert!(app.open_jigsaw_editor(jpos));
        assert!(app.on_container_text("c"));
        app.close_container();
        assert!(!crate::ui::screens::jigsaw::editor_open());
        match crate::world::block_entity::get(jpos) {
            Some(crate::world::block_entity::BlockEntity::Jigsaw(s)) => {
                assert_eq!(s.pool, "minecraft:ab");
            }
            other => panic!("jigsaw attendu, obtenu {other:?}"),
        }
        // Generate : `onDone` (applique) puis fermeture.
        assert!(app.open_jigsaw_editor(jpos));
        assert!(app.on_container_text("d"));
        app.handle_jigsaw_action(crate::ui::screens::jigsaw::JigsawAction::Generate(
            crate::ui::screens::jigsaw::JigsawGenerate {
                levels: 3,
                keep_jigsaws: false,
            },
        ));
        assert!(!crate::ui::screens::jigsaw::editor_open());
        assert!(app.container.is_none());
        match crate::world::block_entity::get(jpos) {
            Some(crate::world::block_entity::BlockEntity::Jigsaw(s)) => {
                assert_eq!(s.pool, "minecraft:abd");
            }
            other => panic!("jigsaw attendu, obtenu {other:?}"),
        }
        crate::world::block_entity::clear_registry();
    }

    /// Bloc jigsaw runtime : clic droit (`use_block`) ouvre l'éditeur en
    /// créatif (PASS en survie) et le bouton Generate (`JigsawAction::
    /// Generate`) exécute `JigsawPlacement.generateJigsaw` dans le monde
    /// vivant (blocs posés, `keepJigsaws` respecté, entités drainées).
    #[test]
    fn jigsaw_runtime_clic_droit_et_generate() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::world::block_entity::clear_registry();
        use std::sync::{Arc, Mutex};
        let pos = (0, 100, 0);
        let jigsaw = crate::minecraft_data::id_by_name("jigsaw").unwrap();
        let cobble = crate::minecraft_data::id_by_name("cobblestone").unwrap();
        {
            let mut world = app.world.lock().unwrap();
            for cx in -2..=2 {
                for cz in -2..=2 {
                    world.chunks.insert(
                        (cx, cz),
                        Arc::new(Mutex::new(crate::world::chunk::Chunk::new(cx, cz))),
                    );
                }
            }
            let state = crate::world::block::state_with(
                jigsaw,
                &[("orientation", "north_up")],
            )
            .unwrap_or_else(|| crate::world::block::default_state(jigsaw));
            world.set_state_world_no_update(pos.0, pos.1, pos.2, state);
        }
        let mut jstate = crate::world::block_entity::JigsawState::default();
        jstate.pool = "minecraft:village/plains/town_centers".into();
        jstate.target = "minecraft:street".into();
        jstate.name = "minecraft:street".into();
        crate::world::block_entity::store(
            pos,
            crate::world::block_entity::BlockEntity::Jigsaw(jstate),
        );
        let hit = crate::world::raycast::RaycastResult {
            block_pos: pos,
            face: crate::world::chunk::Face::North,
            hit_pos: cgmath::Point3::new(0.5, 100.5, 0.0),
            distance: 1.0,
            state: 0,
        };
        // Survie : `JigsawBlock.use` → PASS (pas d'écran).
        app.game_mode = crate::gamerules::GameMode::Survival;
        {
            let arc = app.world.clone();
            let mut w = arc.lock().unwrap();
            assert!(!app.use_block(&mut w, &hit));
        }
        assert!(!crate::ui::screens::jigsaw::editor_open());
        // Créatif : ouvre `JigsawBlockEditScreen` sans deadlock (monde déjà
        // verrouillé par `use_block`).
        app.game_mode = crate::gamerules::GameMode::Creative;
        {
            let arc = app.world.clone();
            let mut w = arc.lock().unwrap();
            assert!(app.use_block(&mut w, &hit));
        }
        assert!(crate::ui::screens::jigsaw::editor_open());
        assert_eq!(app.game_state, GameState::Furnace);
        assert!(app.container.is_some());
        // Generate : pose le town center (levels 0) avec jigsaws conservés.
        app.handle_jigsaw_action(crate::ui::screens::jigsaw::JigsawAction::Generate(
            crate::ui::screens::jigsaw::JigsawGenerate {
                levels: 0,
                keep_jigsaws: true,
            },
        ));
        assert!(!crate::ui::screens::jigsaw::editor_open());
        assert!(app.container.is_none());
        let mut cobble_count = 0;
        let mut jigsaw_count = 0;
        {
            let world = app.world.lock().unwrap();
            for arc in world.chunks.values() {
                let chunk = arc.lock().unwrap();
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
                            let id = crate::world::block::block_of_state(
                                chunk.get_state(x, y, z),
                            );
                            if id == cobble {
                                cobble_count += 1;
                            } else if id == jigsaw {
                                jigsaw_count += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(cobble_count > 0, "blocs du template posés ({cobble_count})");
        assert!(jigsaw_count > 0, "keepJigsaws=true conserve les jigsaw");
        // Le bloc jigsaw édité reste en place avec son état.
        assert!(matches!(
            crate::world::block_entity::get(pos),
            Some(crate::world::block_entity::BlockEntity::Jigsaw(_))
        ));
        crate::world::block_entity::clear_registry();
    }

    // ── Advancements étendus : émissions conteneur ──────────────────────────

    #[test]
    fn advancements_etendus_forge_et_alambic() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        let item = |name: &str| {
            let id = crate::minecraft_data::item_id_u16(name)
                .unwrap_or_else(|| panic!("item {name}"));
            ItemStack::new_item(id, 1)
        };

        // `recipe_crafted` (trim de forge) : coast sur plastron diamant + or.
        app.open_smithing((0, 64, 0));
        {
            let c = app.container.as_mut().unwrap();
            c.smithing.set_slots(
                item("coast_armor_trim_smithing_template"),
                item("diamond_chestplate"),
                item("gold_ingot"),
            );
            assert!(c.smithing.result().is_some(), "trim coast valide");
        }
        let before_level = app.worlds.experience.level;
        let before = app.container_advancement_snapshot();
        assert_eq!(
            before.smithing_template.as_deref(),
            Some("coast_armor_trim_smithing_template")
        );
        assert!(before.smithing_is_trim);
        {
            let c = app.container.as_mut().unwrap();
            c.click(SlotRef::Smithing(3), false, &mut app.inventory);
        }
        app.finish_container_action(before_level, &before, Some(SlotRef::Smithing(3)));
        assert!(
            app.advancement_done("adventure/trim_with_any_armor_pattern"),
            "recipe_crafted trim coast"
        );
        app.close_container();

        // `brewed_potion` : retrait d'une potion de l'alambic.
        let mut app = test_app();
        app.open_brewing((0, 64, 0));
        {
            let c = app.container.as_mut().unwrap();
            c.brewing.set_bottle(
                0,
                Some(crate::container::brewing::BrewedPotion::new(
                    crate::container::brewing::PotionKind::Swiftness,
                )),
            );
        }
        let before_level = app.worlds.experience.level;
        let before = app.container_advancement_snapshot();
        assert!(before.brew_bottles[0].is_some());
        {
            let c = app.container.as_mut().unwrap();
            c.click(SlotRef::Brew(0), false, &mut app.inventory);
        }
        app.finish_container_action(before_level, &before, Some(SlotRef::Brew(0)));
        assert!(
            app.advancement_done("nether/brew_potion"),
            "brewed_potion (retrait d'une potion brassée)"
        );
        app.close_container();
    }

    #[test]
    fn advancements_etendus_loot_coffre_et_balise() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();

        // `player_generates_container_loot` : coffre de bastion.
        let pos = (160, 64, 160); // chunk (10, 10)
        let chest_id = block_entity::chest::chest_block_id();
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(10, 10);
            world.set_block_world(pos.0, pos.1, pos.2, chest_id);
        }
        block_entity::set_pending_chest_loot(pos, "chests/bastion_bridge");
        app.open_chest(pos);
        assert!(
            app.advancement_done("nether/loot_bastion"),
            "player_generates_container_loot (chests/bastion_bridge)"
        );
        app.close_container();
        block_entity::forget(pos);

        // `construct_beacon` : transition 0 → 4 au tick d'une balise.
        let bpos = (600, 300, 600);
        block_entity::forget(bpos);
        {
            let Ok(mut world) = app.world.lock() else {
                return;
            };
            for cx in (bpos.0.div_euclid(16) - 1)..=(bpos.0.div_euclid(16) + 1) {
                for cz in (bpos.2.div_euclid(16) - 1)..=(bpos.2.div_euclid(16) + 1) {
                    world.get_or_create_chunk(cx, cz);
                }
            }
            let iron = crate::minecraft_data::id_by_name("iron_block").expect("iron_block");
            let beacon = crate::minecraft_data::id_by_name("beacon").expect("beacon");
            world.set_block_world(bpos.0, bpos.1, bpos.2, beacon);
            for j in 1..=4 {
                for x in -j..=j {
                    for z in -j..=j {
                        world.set_block_world(bpos.0 + x, bpos.1 - j, bpos.2 + z, iron);
                    }
                }
            }
        }
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            bpos.0 as f32 + 0.5,
            (bpos.1 + 4) as f32,
            bpos.2 as f32 + 0.5,
        )));
        block_entity::store(
            bpos,
            BlockEntity::Beacon(BeaconState::default()),
        );
        // `BeaconBlockEntity.tick` : le premier tick publie le faisceau
        // (`beamSections`), `updateBase` ne s'exécute qu'au tick
        // `gameTime % 80 == 0` (au deuxième tick ici, l'horloge du monde de
        // test restant à 0), puis `construct_beacon` part au commit.
        for _ in 0..80 {
            app.tick_block_entities();
            if app.advancement_done("nether/create_beacon") {
                break;
            }
        }
        assert!(
            app.advancement_done("nether/create_beacon"),
            "construct_beacon niveau ≥ 1"
        );
        assert!(
            app.advancement_done("nether/create_full_beacon"),
            "construct_beacon niveau 4"
        );
        block_entity::forget(bpos);
    }

    /// Échange marchand bout-en-bout : le NBT de l'offre (`sell_meta`) est
    /// appliqué au résultat (curseur, shift-clic, fermeture), et les
    /// enchantements / potions sont visibles dans le `ItemMeta`.
    #[test]
    fn villager_trade_met_meta_enchantement_et_potion() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let book_offer = crate::minecraft_data::TradeOffer::new(
            stack_of("emerald", 1),
            None,
            stack_of("enchanted_book", 1),
            12,
            5,
            0.2,
        )
        .with_enchanted_book("mending", 1);
        let mut state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Librarian,
            0x1234,
        );
        state.offers = vec![book_offer];
        state.uses = vec![0];
        state.offer_raw = vec![None];
        app.inventory.slots[9] = ItemStack {
            count: 64,
            ..stack_of("emerald", 1)
        };
        app.open_villager(state);
        {
            let c = app.container.as_mut().unwrap();
            assert!(c.select_merchant_offer(0, &mut app.inventory));
            let (x, y) = slot_center(&mut app, SlotRef::VillagerResult);
            app.on_container_click_full(x, y, false, false);
        }
        {
            let c = app.container.as_ref().unwrap();
            assert_eq!(c.cursor, stack_of("enchanted_book", 1));
            let meta = c.cursor_meta.as_ref().expect("ItemMeta du livre sur le curseur");
            assert_eq!(meta.enchantments.len(), 1);
            assert_eq!(meta.enchantments[0].id, "mending");
            assert_eq!(meta.enchantments[0].level, 1);
            assert_eq!(c.merchant.as_ref().unwrap().remaining_uses(0), 11);
        }
        // Fermeture : le curseur retourne dans l'inventaire avec son NBT.
        app.close_container();
        let found = app
            .inventory
            .slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.same_kind(stack_of("enchanted_book", 1)))
            .and_then(|(i, _)| app.inventory.meta(i).cloned())
            .expect("livre enchanté dans l'inventaire");
        assert_eq!(found.enchantments[0].id, "mending");

        // Shift-clic sur une flèche teintée : pile + potion dans l'inventaire.
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let arrow_offer = crate::minecraft_data::TradeOffer::new(
            stack_of("emerald", 2),
            Some(stack_of("arrow", 5)),
            stack_of("tipped_arrow", 5),
            12,
            30,
            0.05,
        )
        .with_tipped_arrow("poison");
        let mut state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Fletcher,
            0x5678,
        );
        state.offers = vec![arrow_offer];
        state.uses = vec![0];
        state.offer_raw = vec![None];
        app.inventory.slots[9] = ItemStack {
            count: 64,
            ..stack_of("emerald", 1)
        };
        app.inventory.slots[10] = stack_of("arrow", 64);
        app.open_villager(state);
        {
            let c = app.container.as_mut().unwrap();
            assert!(c.select_merchant_offer(0, &mut app.inventory));
            let (x, y) = slot_center(&mut app, SlotRef::VillagerResult);
            app.on_container_click_full(x, y, false, true);
        }
        assert_eq!(
            app.container
                .as_ref()
                .unwrap()
                .merchant
                .as_ref()
                .unwrap()
                .remaining_uses(0),
            11
        );
        let (slot, meta) = app
            .inventory
            .slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.same_kind(stack_of("tipped_arrow", 1)))
            .and_then(|(i, _)| app.inventory.meta(i).cloned().map(|m| (i, m)))
            .expect("flèches teintées dans l'inventaire");
        assert_eq!(app.inventory.slots[slot].count, 5);
        assert_eq!(meta.potion.as_deref(), Some("poison"));
    }

    /// Carte au trésor : la cible/structure et le `map_id` sont résolus au
    /// moment de l'échange (`app/containers.rs` → `world/map.rs`), la carte
    /// vendue porte `map_id` + décoration, et `MapItemSavedData` est créée.
    #[test]
    fn villager_trade_carte_au_tresor_resout_la_cible() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.world = std::sync::Arc::new(std::sync::Mutex::new(
            crate::world::world::World::with_seed(42),
        ));
        app.player = Some(PlayerPhysics::new(cgmath::Point3::new(
            8.5, 70.0, 8.5,
        )));
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let map_offer = crate::minecraft_data::trades_for(
            crate::minecraft_data::Profession::Cartographer,
            2,
            0x4242,
        )
        .into_iter()
        .find(|o| {
            matches!(
                o.sell_tag,
                crate::minecraft_data::TradeSellTag::TreasureMap {
                    kind: crate::minecraft_data::TreasureMapKind::OceanExplorer,
                    ..
                }
            )
        })
        .expect("offre carte au trésor du cartographe niveau 2");
        let mut state = crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Cartographer,
            0x4242,
        );
        state.offers = vec![map_offer];
        state.uses = vec![0];
        state.offer_raw = vec![None];
        app.inventory.slots[9] = ItemStack {
            count: 64,
            ..stack_of("emerald", 1)
        };
        app.inventory.slots[10] = stack_of("compass", 1);
        app.open_villager(state);
        {
            let c = app.container.as_mut().unwrap();
            assert!(c.select_merchant_offer(0, &mut app.inventory));
            let (x, y) = slot_center(&mut app, SlotRef::VillagerResult);
            app.on_container_click_full(x, y, false, false);
        }
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.cursor, stack_of("filled_map", 1));
        let meta = c.cursor_meta.as_ref().expect("ItemMeta carte");
        let map_id = meta.map_id.expect("map_id posé à l'échange");
        assert!(meta.custom_name.is_some());
        let offer = c.merchant.as_ref().unwrap().offer(0).unwrap();
        let crate::minecraft_data::TradeSellTag::TreasureMap {
            target_x: Some(tx),
            target_z: Some(tz),
            ..
        } = offer.sell_tag
        else {
            panic!("cible de carte fixée sur l'offre");
        };
        let data = crate::world::map::map_data(map_id).expect("MapItemSavedData");
        assert_eq!(data.scale, 2);
        assert!(data.tracking_position);
        assert!(data.unlimited_tracking);
        let decoration = data.decorations.get("+").expect("décoration cible +");
        assert_eq!(
            decoration.kind,
            crate::world::map::MapDecorationType::Monument
        );
        // La décoration est projetée depuis la cible BlockPos (x/z).
        let scale = 1i32 << data.scale;
        let expected_x = (((tx - data.center_x) as f32 / scale as f32 * 2.0 + 0.5) as i32) as i8;
        let expected_y = (((tz - data.center_z) as f32 / scale as f32 * 2.0 + 0.5) as i32) as i8;
        assert_eq!((decoration.x, decoration.y), (expected_x, expected_y));
        assert!(tx != 0 || tz != 0, "structure réelle trouvée pour la graine 42");
    }

    /// Livre modifiable : clic droit → `BookEditScreen`, saisie, Done
    /// (enregistre les pages), réouverture, Sign + titre + Sign and Close
    /// (`written_book` avec auteur, titre trimé et pages JSON), puis clic
    /// droit → `BookViewScreen` sur l'item avec résolution `resolved`.
    #[test]
    fn livre_modifiable_edition_signature_et_lecture_en_main() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        use crate::ui::screens::book;
        let slot = app.inventory.selected_slot();
        let writable = crate::minecraft_data::item_id_u16("writable_book").expect("writable_book");
        app.inventory.slots[slot] = ItemStack::new_item(writable, 1);
        app.inventory.set_meta(slot, None);

        // Clic droit : ouvre l'éditeur de livre, monde en pause, stat ITEM_USED.
        assert!(app.try_use_item(), "livre modifiable ouvert");
        assert!(book::editor_open());
        assert!(crate::ui::screens::lectern::is_item_open() == false);
        assert_eq!(app.game_state, GameState::Furnace);
        let scale = menu::gui_scale(1280, 720);
        let layout = book::layout(1280.0, 720.0, scale, false, false);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);

        // Saisie puis page suivante (2e page) et texte.
        assert!(app.on_container_text("Bonjour"));
        let (fx, fy) = center(layout.forward);
        app.on_container_click_full(fx, fy, false, false);
        assert!(book::with_editor(|e| e.current_page == 1).unwrap());
        assert!(app.on_container_text("Page deux"));
        assert_eq!(
            book::with_editor(|e| e.pages.clone()).unwrap(),
            vec!["Bonjour".to_string(), "Page deux".to_string()]
        );

        // Done : enregistre les pages dans l'ItemMeta et ferme l'écran.
        let (dx, dy) = center(layout.right_button);
        app.on_container_click_full(dx, dy, false, false);
        assert!(!book::editor_open());
        assert!(app.container.is_none());
        assert_eq!(app.game_state, GameState::Playing);
        assert_eq!(
            app.inventory.meta(slot).unwrap().book_pages,
            vec!["Bonjour".to_string(), "Page deux".to_string()]
        );
        assert_eq!(
            crate::minecraft_data::item_name_by_id(app.inventory.slots[slot].id as u32),
            Some("writable_book")
        );

        // Réouverture : pages relues ; Sign → titre → Sign and Close.
        assert!(app.try_use_item());
        let loaded = book::with_editor(|e| (e.pages.clone(), e.title.clone())).unwrap();
        assert_eq!(loaded.0, vec!["Bonjour", "Page deux"]);
        assert_eq!(loaded.1, "");
        let (sx, sy) = center(layout.left_button);
        app.on_container_click_full(sx, sy, false, false);
        assert!(book::with_editor(|e| e.is_signing).unwrap());
        assert!(app.on_container_text("Mon Livre"));
        // La page n'est plus éditable en signature : le texte va au titre.
        assert!(app.on_container_text("X"));
        assert_eq!(
            book::with_editor(|e| (e.title.clone(), e.pages.clone())).unwrap(),
            ("Mon LivreX".to_string(), vec!["Bonjour".to_string(), "Page deux".to_string()])
        );
        // Annuler puis refaire Sign (le titre est conservé par le champ).
        let (cx, cy) = center(layout.right_button);
        app.on_container_click_full(cx, cy, false, false);
        assert!(!book::with_editor(|e| e.is_signing).unwrap());
        app.on_container_click_full(sx, sy, false, false);
        // Finalize (titre non vide).
        app.on_container_click_full(sx, sy, false, false);
        assert!(!book::editor_open());
        assert!(app.container.is_none());
        let written_id = crate::minecraft_data::item_id_u16("written_book").unwrap();
        assert_eq!(app.inventory.slots[slot].id, written_id);
        let meta = app.inventory.meta(slot).unwrap();
        assert_eq!(meta.book_title.as_deref(), Some("Mon LivreX"));
        assert_eq!(meta.book_author.as_deref(), Some("Player"));
        assert_eq!(meta.book_generation, 0);
        assert!(!meta.book_resolved);
        assert_eq!(
            meta.book_pages,
            vec![
                book::literal_component("Bonjour"),
                book::literal_component("Page deux"),
            ]
        );

        // Clic droit sur le livre écrit : écran de lecture sur l'item + tag
        // `resolved=true` (aucune page réécrite car déjà JSON valide).
        assert!(app.try_use_item(), "livre écrit ouvert");
        assert!(crate::ui::screens::lectern::is_open());
        assert!(crate::ui::screens::lectern::is_item_open());
        assert_eq!(crate::ui::screens::lectern::open_pos(), None);
        let view = crate::ui::screens::lectern::current_view().unwrap();
        assert_eq!(view.pages, vec!["Bonjour", "Page deux"]);
        assert!(app.inventory.meta(slot).unwrap().book_resolved);
        app.close_container();
        assert!(!crate::ui::screens::lectern::is_open());
        assert_eq!(app.game_state, GameState::Playing);

        // Fermeture Échap de l'éditeur sans Done : les modifications sont
        // jetées (aucune écriture dans l'inventaire).
        let slot2 = 1usize;
        app.inventory.slots[slot2] = ItemStack::new_item(writable, 1);
        app.inventory.set_meta(
            slot2,
            Some(crate::minecraft_data::ItemMeta {
                book_pages: vec!["avant".to_string()],
                ..Default::default()
            }),
        );
        app.inventory.hotbar_selected = slot2;
        assert!(app.try_use_item());
        assert!(app.on_container_text(" modifié"));
        app.close_container();
        assert!(!book::editor_open());
        assert_eq!(
            app.inventory.meta(slot2).unwrap().book_pages,
            vec!["avant".to_string()]
        );

        // Livre écrit au tag invalide (sans auteur) : page `book.invalid.tag`
        // en rouge à l'ouverture, `resolved` posé quand même.
        let slot3 = 2usize;
        app.inventory.slots[slot3] = ItemStack::new_item(written_id, 1);
        app.inventory.set_meta(
            slot3,
            Some(crate::minecraft_data::ItemMeta {
                book_pages: vec!["brut".to_string()],
                book_title: Some("T".to_string()),
                ..Default::default()
            }),
        );
        app.inventory.hotbar_selected = slot3;
        assert!(app.try_use_item());
        let resolved = app.inventory.meta(slot3).unwrap();
        assert!(resolved.book_resolved, "resolved posé avant validation");
        assert_eq!(
            resolved.book_pages,
            vec!["brut".to_string()],
            "tag invalide : pages non réécrites"
        );
        let view = crate::ui::screens::lectern::current_view().unwrap();
        assert_eq!(view.styled_pages.len(), 1);
        assert_eq!(
            view.styled_pages[0][0].text,
            crate::ui::lang_or("book.invalid.tag", "* Invalid book tag *")
        );
        app.close_container();
    }

    /// `BaseContainerBlockEntity.getName` : le `CustomName` latéral devient le
    /// titre du menu (coffre, tonneau, fourneau, distributeur, balise,
    /// alambic) et `copy_name` le recopie sur l'item lâché à la casse.
    #[test]
    fn nom_personnalise_conteneur_titre_et_casse() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        block_entity::clear_registry();
        let pos = (821, 64, 821);
        let chest_id = crate::minecraft_data::id_by_name("chest").unwrap();
        let mut state = ChestState::single();
        state.slots[0] = ItemStack::new(BLOCK_STONE, 2);
        block_entity::store(pos, BlockEntity::Chest(state));
        block_entity::store_container_custom_name(pos, Some("Coffre de l'atelier"));

        let layout = menu::container_layout(ContainerKind::Chest, 320.0, 240.0, 1.0);
        let c = Container::new_chest(pos, ChestState::single());
        assert_eq!(menu::container_title(&c, &layout), "Coffre de l'atelier");
        let barrel_layout = menu::container_layout(ContainerKind::Chest, 320.0, 240.0, 1.0);
        let barrel_pos = (822, 64, 821);
        block_entity::store_container_custom_name(barrel_pos, Some("Tonneau secret"));
        let bc = Container::new_barrel(barrel_pos, BarrelState::single());
        assert_eq!(menu::container_title(&bc, &barrel_layout), "Tonneau secret");
        let brew_pos = (823, 64, 821);
        block_entity::store_container_custom_name(brew_pos, Some("Alambic du labo"));
        let brewc = Container::new_brewing(brew_pos);
        let brew_layout = menu::container_layout(ContainerKind::Brewing, 320.0, 240.0, 1.0);
        assert_eq!(menu::container_title(&brewc, &brew_layout), "Alambic du labo");
        block_entity::clear_container_custom_name(pos);
        let c2 = Container::new_chest(pos, ChestState::single());
        assert_eq!(menu::container_title(&c2, &layout), "Chest");

        // Casse : l'item du coffre porte le nom personnalisé (`copy_name`).
        block_entity::store_container_custom_name(pos, Some("Coffre de l'atelier"));
        let before = app.items.len();
        app.spawn_drops_state(
            chest_id,
            crate::world::block::default_state(chest_id),
            None,
            pos.0,
            pos.1,
            pos.2,
        );
        let ent = app
            .items
            .iter()
            .skip(before)
            .find(|e| e.block_id == chest_id)
            .expect("drop du coffre");
        assert_eq!(
            ent.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Coffre de l'atelier")
        );
        block_entity::forget(pos);
        block_entity::clear_container_custom_name(barrel_pos);
        block_entity::clear_container_custom_name(brew_pos);
        block_entity::clear_registry();
    }
    /// Le picker créatif attache les variantes NBT à la pile du curseur :
    /// `light:7` → `BlockStateTag.level = 7`, `painting:<variante>` →
    /// `EntityTag.variant`.
    #[test]
    fn creative_variantes_attachent_les_metadonnees_au_curseur() {
        let (mut app, _registry_guard) = test_app_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        app.open_creative_picker();
        {
            let state = app
                .container
                .as_mut()
                .and_then(|c| c.creative.as_mut())
                .expect("picker");
            state.set_tab(CreativeTab::OpBlocks);
        }
        let layout = picker_layout(&mut app);
        // `op_blocks` : 9 items opérateur, puis light:15..0 (flat 9..24) et
        // les 4 peintures (25..28). light:7 est donc la case 17.
        let light_rect = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Grid(17))
            .unwrap()
            .rect;
        click(&mut app, light_rect, false, false);
        let c = app.container.as_ref().unwrap();
        let light_id = crate::minecraft_data::item_id_by_name("light").unwrap() as u16;
        assert_eq!(
            c.cursor.id,
            crate::container::creative::creative_stack(light_id, 1).id
        );
        assert_eq!(
            c.cursor_meta.as_ref().and_then(|m| m.block_state_level),
            Some(7)
        );

        // Peinture : variante de la case 25 recopiée dans le curseur.
        let expected_variant = {
            let state = app
                .container
                .as_mut()
                .and_then(|c| c.creative.as_mut())
                .unwrap();
            state
                .slot_variant(25)
                .and_then(crate::container::creative::CreativeVariant::painting)
                .expect("variante peinture")
        };
        app.container.as_mut().unwrap().cursor = ItemStack::EMPTY;
        app.container.as_mut().unwrap().cursor_meta = None;
        let painting_rect = layout
            .slots
            .iter()
            .find(|s| s.slot == CreativeSlotRef::Grid(25))
            .unwrap()
            .rect;
        click(&mut app, painting_rect, false, false);
        let c = app.container.as_ref().unwrap();
        assert_eq!(
            c.cursor_meta
                .as_ref()
                .and_then(|m| m.painting_variant.as_deref()),
            Some(expected_variant)
        );
    }

    fn setup_anvil_world(app: &mut App, pos: Pos, block: &str, facing: &str) {
        let id = crate::minecraft_data::id_by_name(block).expect("bloc anvil");
        let state = crate::world::block::state_with(id, &[("facing", facing)]).expect("état anvil");
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(pos.0.div_euclid(16), pos.2.div_euclid(16));
            world.set_state_world(pos.0, pos.1, pos.2, state);
        }
    }

    fn prep_anvil_result(app: &mut App, pos: Pos, creative: bool) {
        app.open_anvil(pos);
        let c = app.container.as_mut().unwrap();
        c.set_station_creative(creative);
        c.levels = 100;
        c.anvil.set_left(
            crate::container::anvil::AnvilItem::new(ItemStack {
                damage: 400,
                ..ItemStack::new_item(
                    crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16,
                    1,
                )
            }),
        );
        c.anvil.set_right_stack(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16,
            1,
        ));
        assert!(c.anvil.result().is_some(), "résultat d'enclume présent");
    }

    /// `AnvilMenu.onTake` : 12 % de dégradation hors créatif, en conservant
    /// `facing`, jusqu'à la destruction ; aucun dégât en créatif.
    #[test]
    fn enclume_s_use_et_se_detruit_a_la_prise_hors_creatif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let pos: Pos = (1020, 64, 1020);
        // Graine dont le premier `rand01` est < 0,12.
        let mut seed = 1u32;
        loop {
            let mut probe = seed;
            if crate::entity::rand01(&mut probe) < crate::container::anvil::ANVIL_DEGRADE_CHANCE {
                break;
            }
            seed = seed.wrapping_add(1);
        }
        setup_anvil_world(&mut app, pos, "anvil", "east");
        prep_anvil_result(&mut app, pos, false);
        app.rng = seed;
        let (x, y) = slot_center(&mut app, SlotRef::AnvilResult);
        app.on_container_click_full(x, y, false, false);
        let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
            "chipped_anvil",
            "anvil → chipped_anvil"
        );
        assert_eq!(crate::world::block::property(state, "facing"), Some("east"));

        // chipped_anvil → damaged_anvil.
        app.inventory.slots.iter_mut().for_each(|s| *s = ItemStack::EMPTY);
        setup_anvil_world(&mut app, pos, "chipped_anvil", "south");
        prep_anvil_result(&mut app, pos, false);
        app.rng = seed;
        app.on_container_click_full(x, y, false, false);
        let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
            "damaged_anvil"
        );
        assert_eq!(crate::world::block::property(state, "facing"), Some("south"));

        // damaged_anvil → détruit (air), le résultat reste pris.
        app.inventory.slots.iter_mut().for_each(|s| *s = ItemStack::EMPTY);
        setup_anvil_world(&mut app, pos, "damaged_anvil", "north");
        prep_anvil_result(&mut app, pos, false);
        app.rng = seed;
        app.on_container_click_full(x, y, false, false);
        let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
            "air",
            "damaged_anvil détruite après usage"
        );
        assert!(!app.container.as_ref().unwrap().cursor.is_empty());

        // Créatif : même graine, aucune dégradation.
        app.inventory.slots.iter_mut().for_each(|s| *s = ItemStack::EMPTY);
        setup_anvil_world(&mut app, pos, "anvil", "west");
        prep_anvil_result(&mut app, pos, true);
        app.rng = seed;
        app.on_container_click_full(x, y, false, false);
        let state = app.world.lock().unwrap().get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
            "anvil",
            "créatif : pas d'usure"
        );
    }

    /// Chiffres 1-9 dans l'éditeur de panneau : `on_container_digit_key` les
    /// saisit dans la ligne active au lieu d'échanger la hotbar ; hors éditeur,
    /// il échange bien le slot hotbar.
    #[test]
    fn sign_editor_digit_keys_type_instead_of_hotbar_swap() {
        let (mut app, _registry_guard) = test_app_registry();
        let pos = (438, 64, 434);
        app.open_sign_editor(pos);
        app.on_container_digit_key(4, Some("5"));
        assert_eq!(
            app.container.as_ref().unwrap().sign.as_ref().unwrap().front[0],
            "5"
        );
        app.on_container_digit_key(8, Some("9"));
        assert_eq!(
            app.container.as_ref().unwrap().sign.as_ref().unwrap().front[0],
            "59"
        );
        app.close_container();
        block_entity::forget(pos);
    }

    /// Restes de recette en attente : `finish_container_action` les lâche au
    /// sol (`player.drop`) au lieu de les perdre.
    #[test]
    fn finish_container_action_drops_craft_overflow() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        app.open_container(ContainerKind::Crafting);
        let bowl = crate::minecraft_data::item_id_u16("bowl").unwrap();
        app.container
            .as_mut()
            .unwrap()
            .craft_overflow
            .push((ItemStack::new_item(bowl, 1), None));
        let before = app.container_advancement_snapshot();
        let level = app.container.as_ref().unwrap().levels;
        app.finish_container_action(level, &before, None);
        assert!(
            app.items
                .iter()
                .any(|it| it.item_id == bowl || it.block_id == bowl),
            "le reste de recette doit être jeté au sol"
        );
        assert!(app
            .container
            .as_ref()
            .unwrap()
            .craft_overflow
            .is_empty());
        app.close_container();
    }

    /// Barres sauvegardées du créatif : onglet Saved Hotbars (papier
    /// verrouillé en diagonale d'un groupe vide, non prélevable), puis
    /// sauvegarde/chargement `C+1` / `X+1` en jeu (`handleHotbarLoadOrSave`).
    #[test]
    fn saved_hotbars_onglet_puis_sauvegarde_et_chargement() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let (mut app, _registry_guard) = test_app_registry();
        crate::data::binds::reset_keys();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::container::creative_hotbars::HOTBAR_FILE);
        app.creative_hotbars.load_from(&path);
        app.game_mode = crate::gamerules::GameMode::Creative;
        app.game_state = GameState::Playing;

        // Onglet Saved Hotbars : 9 lignes, papier verrouillé en (0, 0).
        app.open_creative_picker();
        let tab_rect = {
            let layout = picker_layout(&mut app);
            layout.tab_hits[CreativeTab::Hotbar.index()]
        };
        let (tx, ty) = center(tab_rect);
        app.on_container_click_full(tx, ty, false, false);
        {
            let state = app.container.as_mut().unwrap().creative.as_mut().unwrap();
            assert_eq!(state.tab, CreativeTab::Hotbar);
            assert_eq!(state.row_count(), 9);
            assert!(state.slot_locked(0), "groupe 0 vide → papier verrouillé (0,0)");
            assert!(!state.slot_locked(1), "hors diagonale : case vide");
            let (stack, meta) = state.slot_display(0).expect("papier affiché");
            assert_eq!(
                crate::minecraft_data::item_registry_name(stack.id).map(str::to_string),
                Some("paper".to_string())
            );
            assert!(meta
                .and_then(|m| m.custom_name)
                .is_some_and(|n| n.contains("Save hotbar with")));
            assert!(state.slot_single_stack(0).is_none(), "papier non prélevable");
        }
        // Clic sur le papier verrouillé : aucun effet.
        let locked_rect = {
            let layout = picker_layout(&mut app);
            layout
                .slots
                .iter()
                .find(|s| s.slot == CreativeSlotRef::Grid(0))
                .unwrap()
                .rect
        };
        let (lx, ly) = center(locked_rect);
        app.on_container_click_full(lx, ly, false, false);
        assert!(app.container.as_ref().unwrap().cursor.is_empty());
        app.close_container();

        // Sauvegarde en jeu : C + 1 (slot hotbar 0).
        for s in app.inventory.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let stone_id = crate::minecraft_data::id_by_name("stone").unwrap();
        app.inventory.slots[0] = ItemStack::new(stone_id, 12);
        app.inventory.slots[8] = ItemStack::new(BLOCK_DIRT, 5);
        app.input_state.pressed_keys.insert(KeyCode::KeyC);
        app.on_hotbar_slot_action(0);
        assert!(path.is_file(), "hotbar.nbt écrit par C+1");
        let bar = app
            .title_display
            .actionbar
            .as_ref()
            .expect("message inventory.hotbarSaved");
        let text: String = bar.iter().map(|s| s.text.as_str()).collect();
        assert!(text.contains("saved") || text.contains("sauvegard"), "{text}");

        // Chargement : X + 1 remplace les 9 slots de la barre.
        app.input_state.pressed_keys.clear();
        app.inventory.slots[0] = ItemStack::new(BLOCK_DIRT, 3);
        app.inventory.slots[8] = ItemStack::EMPTY;
        app.input_state.pressed_keys.insert(KeyCode::KeyX);
        app.on_hotbar_slot_action(0);
        assert_eq!(app.inventory.slots[0].id, stone_id);
        assert_eq!(app.inventory.slots[0].count, 12);
        assert_eq!(app.inventory.slots[8].id, BLOCK_DIRT);
        assert_eq!(app.inventory.slots[8].count, 5);

        // Sans modificateur : la touche sélectionne simplement le slot.
        app.input_state.pressed_keys.clear();
        app.on_hotbar_slot_action(4);
        assert_eq!(app.inventory.hotbar_selected, 4);
        crate::data::binds::reset_keys();
    }
}
