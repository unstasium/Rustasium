// statistics.rs — Écran « Statistics » (portage fidèle de `StatsScreen.java` 1.20.1)
//
// Géométrie extraite de `StatsScreen` / `GeneralStatisticsList` /
// `AbstractSelectionList` (unités GUI ; ×scale pour obtenir des pixels) :
//   - titre : drawCenteredString(font, "gui.stats", width/2, 20, 0xFFFFFF)
//   - liste : GeneralStatisticsList(minecraft, width, height, 32, height − 64, 10)
//             → x0 = 0, x1 = width, y0 = 32, y1 = height − 64, pas (itemHeight) = 10
//   - ligne : getRowLeft() = width/2 − 220/2 + 2 = width/2 − 108
//             getRowTop(i)  = y0 + 4 − (int)scrollAmount + i·10
//             libellé à (rowLeft + 2, rowTop + 1)
//             valeur alignée à droite : x = rowLeft + 2 + 213 − font.width(valeur)
//             couleurs alternées : 0xFFFFFF (i pair) / 0x909090 (i impair)
//   - fond de case (renderSelection, liste non focalisée) : cadre 0xFF808080
//     puis intérieur noir, de (width − 220)/2 à (width + 220)/2,
//     rowTop − 2 … rowTop + itemHeight + 2
//   - scrollbar (getScrollbarPosition) : x = width/2 + 124, largeur 6 px,
//     piste noire + curseur 0xFF808080 / 0xFFC0C0C0 ; si la liste déborde
//   - boutons (initButtons) :
//       "stat.generalButton" : (width/2 − 120, height − 52, 80×20)
//       "stat.itemsButton"   : (width/2 −  40, height − 52, 80×20)
//       "stat.mobsButton"    : (width/2 +  40, height − 52, 80×20)
//       "gui.done"           : (width/2 − 100, height − 28, 200×20)
//
// NB : les clés `gui.stats.general` / `gui.stats.items` / `gui.stats.mobs`
// n'existent pas en 1.20.1 ; les libellés Vanilla sont `stat.generalButton`,
// `stat.itemsButton` et `stat.mobsButton` (cf. assets/minecraft/lang/en_us.json).
//
// ── Contenu des onglets (1.20.1) ────────────────────────────────────────────
//   · General : statistiques `minecraft:custom` (clé de traduction
//     `"stat." + id` avec ':' → '.', cf. `StatsScreen.getStatTranslationKey`),
//     **triées par libellé traduit** (Vanilla : « Statistics are in alphabetical
//     order now », 20w14a) et formatées par `StatFormatter` (TIME / DISTANCE /
//     DIVIDE_BY_TEN / DEFAULT) — `general_rows` (moteur natif) / `java_rows`
//     (monde Java, une ligne par stat custom, **sans en-tête de catégorie**).
//   · Items : `ItemStatisticsList` — largeur 375, pas 20, en-tête 20 px,
//     uniquement les items dont au moins un compteur est non nul, fonds de
//     slot 18×18 `stats_icons.png` (icône item à +2/+2) et six colonnes
//     Vanilla (miné, cassé, fabriqué, utilisé, ramassé, jeté) à
//     `rowLeft + 115 + 40·i`, valeurs alignées à droite — `item_rows`
//     (Picked Up + Crafted + Used natif) / `item_rows_java` (les cinq
//     catégories Java). L'ordre reste celui du registre (tri Vanilla par
//     défaut).
//   · Mobs : `MobsStatisticsList` — largeur 220, pas 36 (3 lignes), uniquement
//     les mobs non nuls ; nom blanc puis « You killed… » et « … killed you… »
//     en gris (0x909090), ou 0x606060 quand le compteur est nul — `mob_rows`
//     (`killed` natif) / `mob_rows_java` (`killed` + `killed_by` Java).
//
// Les lignes Item/Mob à compteurs nuls restent exposées par l'API (tests de
// registre / molette) mais ne sont pas dessinées, comme Vanilla.
//
// ── Compteurs ───────────────────────────────────────────────────────────────
// Les champs d'`App` vivent dans `main.rs` (hors périmètre) : les compteurs
// sont donc stockés dans [`Statistics`], protégés par un mutex global
// ([`stats`] / [`snapshot`]) et incrémentés depuis `app/gameplay.rs`
// (tick de jeu, distance, sauts, minage, ramassages, interactions, items
// utilisés) et `App::update_statistics_frame` (morts, crafts prélevés d'un
// conteneur). `minecraft:used` natif vit dans `Statistics::used_items`
// (id d'item `items.json` → u64) ; le monde Java utilise déjà `JavaStats::used`
// (import/export `stats/<uuid>.json`, colonne « Utilisé »).
//
// Câblage prévu (côté App) :
//   - molette : `App::statistics_scroll_wheel(wheel, gh)` — à appeler dans
//     `app/frame.rs` pour `GameState::Statistics` ;
//   - hooks hors périmètre (fichiers non modifiables ici) :
//       · `App::stat_mob_kill(kind)`      → `app/mobs.rs`, au `swap_remove` du mob mort ;
//       · `App::stat_damage_taken(dmg)`   → `app/frame.rs`, sur le retour d'`update_mobs` ;
//       · `App::stat_damage_dealt(dmg)`   → attaque joueur (inexistante aujourd'hui) ;
//       · `App::stat_animal_bred()`       → `entity::breeding::resolve_breeding` (appelé par `app/mobs.rs`) ;
//       · `App::stat_craft_taken(id, n)`  → `app/containers.rs` après un `SlotRef::Result`
//         (en plus de la détection automatique par frame, cf. `update_statistics_frame`).

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use crate::container::ContainerKind;
use crate::entity::registry::MobKind;
use crate::inventory::ItemStack;
use crate::menu::{block_icon, draw_button_labeled, draw_dirt_background, draw_list_area, hit};
use crate::minecraft_data::lang;
use crate::render::gui::{GuiRenderer, WHITE};
use crate::world::java_stats::JavaStats;

/// Pas des lignes de la liste générale (`GeneralStatisticsList` : itemHeight = 10).
pub const ITEM_HEIGHT: i32 = 10;
/// Largeur de ligne (`AbstractSelectionList.getRowWidth()` = 220).
pub const ROW_WIDTH: i32 = 220;
/// `ItemStatisticsList.getRowWidth()`.
pub const ITEM_ROW_WIDTH: i32 = 375;
/// `ItemStatisticsList` itemHeight.
pub const ITEM_ROW_HEIGHT: i32 = 20;
/// `MobsStatisticsList` itemHeight (`9 * 4`).
pub const MOB_ROW_HEIGHT: i32 = 36;
/// Texture des fonds de slots/icônes de colonnes (`stats_icons.png`).
pub const STATS_ICONS: &str = "minecraft_textures_gui_container_stats_icons";
/// `StatsScreen.getColumnX(i)` : 115 + 40·i (colonne Items).
pub fn column_x(i: usize) -> i32 {
    115 + 40 * i as i32
}

/// 0x909090 (couleur de texte des lignes d'index impair).
const ROW_ALT: [f32; 4] = [144.0 / 255.0, 144.0 / 255.0, 144.0 / 255.0, 1.0];
/// 0xFF808080 (cadre de sélection / curseur de scrollbar).
const GRAY: [f32; 4] = [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0];
/// 0xFFC0C0C0 (bord clair du curseur de scrollbar).
const LIGHT: [f32; 4] = [192.0 / 255.0, 192.0 / 255.0, 192.0 / 255.0, 1.0];
/// 0xFFFFAA00 : en-têtes de catégories Java (repère visuel, style « or »).
const GOLD: [f32; 4] = [1.0, 170.0 / 255.0, 0.0, 1.0];

/// Une ligne de liste : libellé à gauche, valeur formatée à droite, icône
/// optionnelle (16×16 source) à gauche du libellé.
#[derive(Debug, Clone, PartialEq)]
pub struct StatsEntryRow {
    pub label: String,
    pub value: String,
    /// Nom de région d'atlas de l'icône (bloc ou item), si connue.
    pub icon: Option<String>,
    /// Teinte de l'icône (herbe/feuilles), blanc sinon.
    pub icon_tint: [f32; 4],
    /// En-tête de catégorie (écran Java) : pas de valeur à droite.
    pub header: bool,
    /// Colonnes Vanilla de l'onglet Items (`StatsScreen.ItemRow`) : Bloc miné,
    /// Cassé, Fabriqué, Utilisé, Ramassé, Jeté. Vide pour General/Mobs.
    pub columns: Vec<String>,
    /// `true` si au moins un compteur Vanilla est non nul ; l'onglet Items ne
    /// dessine que ces lignes (`StatsScreen.ItemStatisticsList`).
    pub nonzero: bool,
}

impl StatsEntryRow {
    /// Ligne sans icône (écran General).
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            icon: None,
            icon_tint: WHITE,
            header: false,
            columns: Vec::new(),
            nonzero: true,
        }
    }

    /// En-tête de catégorie (écran Java : « Custom », « Used », …).
    pub fn header(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            icon: None,
            icon_tint: WHITE,
            header: true,
            columns: Vec::new(),
            nonzero: false,
        }
    }
}

/// Traduction avec repli (les données de langue peuvent ne pas être chargées).
fn tr(key: &str, fallback: &'static str) -> &'static str {
    let s = lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Titre de l'écran (`gui.stats` = « Statistics »).
pub fn screen_title() -> &'static str {
    tr("gui.stats", "Statistics")
}

/// Libellé du sélecteur « General » (`stat.generalButton`).
pub fn general_label() -> &'static str {
    tr("stat.generalButton", "General")
}

/// Libellé du sélecteur « Items » (`stat.itemsButton`).
pub fn items_label() -> &'static str {
    tr("stat.itemsButton", "Items")
}

/// Libellé du sélecteur « Mobs » (`stat.mobsButton`).
pub fn mobs_label() -> &'static str {
    tr("stat.mobsButton", "Mobs")
}

/// Libellé du bouton « Done » (`gui.done`).
pub fn done_label() -> &'static str {
    tr("gui.done", "Done")
}

// ─────────────────────────────── Formats Vanilla ────────────────────────────

/// `DecimalFormat("########0.00")` de `StatFormatter` (2 décimales, sans
/// séparateur de milliers) : 1.2 → « 1.20 », 0.0 → « 0.00 ».
fn two_decimals(v: f64) -> String {
    format!("{v:.2}")
}

/// `StatFormatter.DEFAULT` : `NumberFormat.getIntegerInstance(Locale.US)`
/// (séparateur de milliers `,`).
pub fn format_integer(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// `Double.toString` pour la branche « secondes » de `StatFormatter.TIME`
/// (`d0 + " s"`) : toujours un point décimal (`1.0`, pas `1`).
fn java_double(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

/// `StatFormatter.TIME` (ticks → « 1.20 h ») :
///   s/min/h/d/y, seuils **strictement** supérieurs à `0.5` (quirk Vanilla :
///   30 s exactement s'affiche encore en secondes).
pub fn format_time(ticks: u64) -> String {
    let seconds = ticks as f64 / 20.0;
    let minutes = seconds / 60.0;
    let hours = minutes / 60.0;
    let days = hours / 24.0;
    let years = days / 365.0;
    if years > 0.5 {
        format!("{} y", two_decimals(years))
    } else if days > 0.5 {
        format!("{} d", two_decimals(days))
    } else if hours > 0.5 {
        format!("{} h", two_decimals(hours))
    } else if minutes > 0.5 {
        format!("{} m", two_decimals(minutes))
    } else {
        format!("{} s", java_double(seconds))
    }
}

/// `StatFormatter.DISTANCE` (centimètres → « 1.20 km ») :
///   cm/m/km, seuils strictement supérieurs à `0.5` ; la branche centimètres
///   affiche l'entier brut sans décimale (`50 cm`).
pub fn format_distance(cm: u64) -> String {
    let meters = cm as f64 / 100.0;
    let kilometers = meters / 1000.0;
    if kilometers > 0.5 {
        format!("{} km", two_decimals(kilometers))
    } else if meters > 0.5 {
        format!("{} m", two_decimals(meters))
    } else {
        format!("{} cm", cm)
    }
}

/// `StatFormatter.DIVIDE_BY_TEN` (dixièmes de PV → « 1.50 », `########0.00`).
pub fn format_damage(tenths: u64) -> String {
    two_decimals(tenths as f64 * 0.1)
}

/// Clé de traduction d'une statistique custom (`StatsScreen.getStatTranslationKey`) :
/// `"stat." + id` avec ':' → '.' (`minecraft:play_time` → `stat.minecraft.play_time`).
pub fn stat_translation_key(id: &str) -> String {
    format!("stat.{}", id.replace(':', "."))
}

/// « play_time » → « Play Time » (repli sans `language.json`).
fn pretty_name(name: &str) -> String {
    name.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ───────────────────────────── Compteurs ────────────────────────────────────

/// Mode de déplacement d'un tick (`Player.checkMovementStatistics`, chaîne de
/// `if/else` Vanilla : nage > vol créatif > sprint > accroupi > marche).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveMode {
    Swim,
    Fly,
    Sprint,
    Crouch,
    Walk,
}

/// Interaction comptée (`Stats.INTERACT_WITH_*`, `INSPECT_*`, `OPEN_*`,
/// `TRIGGER_TRAPPED_CHEST`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    CraftingTable,
    Furnace,
    BlastFurnace,
    Smoker,
    Anvil,
    Beacon,
    BrewingStand,
    Campfire,
    CartographyTable,
    Grindstone,
    Lectern,
    Loom,
    SmithingTable,
    Stonecutter,
    InspectDropper,
    InspectHopper,
    InspectDispenser,
    OpenBarrel,
    OpenChest,
    OpenEnderChest,
    OpenShulkerBox,
    TriggerTrappedChest,
}

/// Objet lavé dans un chaudron (`CauldronInteraction`: `CLEAN_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanCauldronItem {
    Armor,
    Banner,
    ShulkerBox,
}

/// Observation d'un conteneur ouvert, pour la détection des crafts prélevés
/// (`ResultSlot.onTake`) — une observation par frame.
#[derive(Clone, Debug)]
struct CraftWatch {
    /// Discriminant de [`ContainerKind`] (invalide l'observation au changement).
    kind: u8,
    /// Résultat affiché lors de l'observation précédente.
    result: Option<ItemStack>,
    /// Total (curseur + inventaire) de l'item résultat à l'observation précédente.
    total: u64,
}

/// Compteurs de statistiques — équivalent `Stats`/`StatHandler` 1.20.1,
/// persistés pour un monde natif dans `progress.json` (`SavedStatistics`) et
/// remis aux défauts/relus au chargement d'un monde (`load_world_saved`).
#[derive(Clone, Debug)]
pub struct Statistics {
    // ── Stats.CUSTOM ──
    /// Temps de jeu en ticks (20 Hz) — `minecraft:play_time`.
    pub play_ticks: u64,
    /// Ticks écoulés depuis le dernier repos (lit) — `minecraft:time_since_rest`
    /// (`Player.tick` l'incrémente hors sommeil ; remis à zéro au coucher et à
    /// la mort, `ServerPlayer`).
    pub time_since_rest: u64,
    /// Morts du joueur — `minecraft:deaths`.
    pub deaths: u64,
    /// Mobs tués — `minecraft:mob_kills`.
    pub mob_kills: u64,
    /// Joueurs tués — `minecraft:player_kills` (pas de PvP : reste 0).
    pub player_kills: u64,
    /// Animaux reproduits — `minecraft:animals_bred`.
    pub animals_bred: u64,
    /// Poissons pêchés — `minecraft:fish_caught` (pas de pêche : reste 0).
    pub fish_caught: u64,
    /// Dégâts infligés, en dixièmes de PV — `minecraft:damage_dealt`.
    pub damage_dealt_tenths: u64,
    /// Dégâts subis, en dixièmes de PV — `minecraft:damage_taken`.
    pub damage_taken_tenths: u64,
    /// Distances en centimètres (`*_one_cm`).
    pub walk_cm: u64,
    pub crouch_cm: u64,
    pub sprint_cm: u64,
    pub swim_cm: u64,
    pub fly_cm: u64,
    /// Sauts — `minecraft:jump`.
    pub jumps: u64,
    /// Ticks accroupis — `minecraft:sneak_time`.
    pub sneak_ticks: u64,
    /// Interactions avec un établi — `minecraft:interact_with_crafting_table`.
    pub interact_with_crafting_table: u64,
    /// Interactions avec un fourneau — `minecraft:interact_with_furnace`.
    pub interact_with_furnace: u64,
    /// Interactions avec un haut-fourneau —
    /// `minecraft:interact_with_blast_furnace`.
    pub interact_with_blast_furnace: u64,
    /// Interactions avec un fumoir — `minecraft:interact_with_smoker`.
    pub interact_with_smoker: u64,
    /// Enclume — `minecraft:interact_with_anvil`.
    pub interact_with_anvil: u64,
    /// Balise — `minecraft:interact_with_beacon`.
    pub interact_with_beacon: u64,
    /// Alambic — `minecraft:interact_with_brewingstand` (id Vanilla sans `_`).
    pub interact_with_brewingstand: u64,
    /// Feu de camp — `minecraft:interact_with_campfire`.
    pub interact_with_campfire: u64,
    /// Table de cartographie — `minecraft:interact_with_cartography_table`.
    pub interact_with_cartography_table: u64,
    /// Meule — `minecraft:interact_with_grindstone`.
    pub interact_with_grindstone: u64,
    /// Pupitre — `minecraft:interact_with_lectern`.
    pub interact_with_lectern: u64,
    /// Métier à tisser — `minecraft:interact_with_loom`.
    pub interact_with_loom: u64,
    /// Table de forge — `minecraft:interact_with_smithing_table`.
    pub interact_with_smithing_table: u64,
    /// Tailleur de pierre — `minecraft:interact_with_stonecutter`.
    pub interact_with_stonecutter: u64,
    /// Goutteur inspecté — `minecraft:inspect_dropper`.
    pub inspect_dropper: u64,
    /// Entonnoir inspecté — `minecraft:inspect_hopper`.
    pub inspect_hopper: u64,
    /// Distributeur inspecté — `minecraft:inspect_dispenser`.
    pub inspect_dispenser: u64,
    /// Tonneau ouvert — `minecraft:open_barrel`.
    pub open_barrel: u64,
    /// Coffre ouvert — `minecraft:open_chest`.
    pub open_chest: u64,
    /// Coffre de l'Ender ouvert — `minecraft:open_enderchest`.
    pub open_enderchest: u64,
    /// Boîte de shulker ouverte — `minecraft:open_shulker_box`.
    pub open_shulker_box: u64,
    /// Coffre piégé déclenché — `minecraft:trigger_trapped_chest`.
    pub trigger_trapped_chest: u64,
    /// Disques joués dans un juke-box — `minecraft:play_record`.
    pub play_record: u64,
    /// Nuits passées dans un lit — `minecraft:sleep_in_bed`.
    pub sleep_in_bed: u64,
    /// Cloches sonnées — `minecraft:bell_ring`.
    pub bell_ring: u64,
    /// Cibles touchées — `minecraft:target_hit`.
    pub target_hit: u64,
    /// Parts de gâteau mangées — `minecraft:eat_cake_slice`.
    pub eat_cake_slice: u64,
    /// Chaudrons remplis — `minecraft:fill_cauldron`.
    pub fill_cauldron: u64,
    /// Utilisations de chaudron — `minecraft:use_cauldron`.
    pub use_cauldron: u64,
    /// Armures lavées au chaudron — `minecraft:clean_armor`.
    pub clean_armor: u64,
    /// Bannières lavées — `minecraft:clean_banner`.
    pub clean_banner: u64,
    /// Boîtes de shulker décolorées — `minecraft:clean_shulker_box`.
    pub clean_shulker_box: u64,
    /// Plantes placées en pot — `minecraft:pot_flower`.
    pub pot_flower: u64,
    /// Villageois avec qui le joueur a parlé — `minecraft:talked_to_villager`.
    pub talked_to_villager: u64,
    /// Échanges marchands — `minecraft:traded_with_villager`.
    pub traded_with_villager: u64,
    /// Items enchantés à la table — `minecraft:enchant_item`.
    pub enchant_item: u64,
    /// Raids déclenchés — `minecraft:raid_trigger`.
    pub raid_trigger: u64,
    /// Raids gagnés — `minecraft:raid_win`.
    pub raid_win: u64,
    /// Blocs de note accordés — `minecraft:tune_noteblock`.
    pub tune_noteblock: u64,
    /// Blocs de note joués — `minecraft:play_noteblock`.
    pub play_noteblock: u64,
    /// Items fabriqués (total, toutes recettes) — équivalent `minecraft:crafted`.
    pub items_crafted: u64,
    /// Blocs minés (total) — équivalent `minecraft:mined` (total).
    pub blocks_mined: u64,
    /// Objets ramassés (total) — équivalent `minecraft:picked_up` (total).
    pub items_picked: u64,
    /// Objets jetés par le joueur — `minecraft:drop`.
    pub items_dropped: u64,
    /// Objets ramassés par **item** (`items.json` : blocs et items purs).
    pub picked_items: BTreeMap<u16, u64>,
    /// Items fabriqués par item résultat (id de bloc, cf. `container::find_recipe`).
    pub crafted_items: BTreeMap<u16, u64>,
    /// Items **purs** fabriqués (`minecraft:crafted`), indexés par id d'item
    /// (`items.json`) — les blocs restent dans `crafted_items` (id de bloc).
    pub crafted_items_pure: BTreeMap<u16, u64>,
    /// Objets utilisés par item (`minecraft:used`, `Stats.ITEM_USED`),
    /// indexés par id d'item (`items.json`, blocs et items purs confondus
    /// comme l'onglet Items).
    pub used_items: BTreeMap<u16, u64>,
    /// Mobs tués par type (clé = `MobKind::name()`, ex. `minecraft:zombie`).
    pub mob_kills_by_kind: BTreeMap<&'static str, u64>,
    /// Dernier état `App.dead` (détection de la transition de mort).
    was_dead: bool,
    /// Observation du conteneur ouvert (détection des crafts).
    craft_watch: Option<CraftWatch>,
}

impl Statistics {
    /// Compteurs vierges (const : initialisation statique sans allocation).
    pub const fn new() -> Self {
        Self {
            play_ticks: 0,
            time_since_rest: 0,
            deaths: 0,
            mob_kills: 0,
            player_kills: 0,
            animals_bred: 0,
            fish_caught: 0,
            damage_dealt_tenths: 0,
            damage_taken_tenths: 0,
            walk_cm: 0,
            crouch_cm: 0,
            sprint_cm: 0,
            swim_cm: 0,
            fly_cm: 0,
            jumps: 0,
            sneak_ticks: 0,
            interact_with_crafting_table: 0,
            interact_with_furnace: 0,
            interact_with_blast_furnace: 0,
            interact_with_smoker: 0,
            interact_with_anvil: 0,
            interact_with_beacon: 0,
            interact_with_brewingstand: 0,
            interact_with_campfire: 0,
            interact_with_cartography_table: 0,
            interact_with_grindstone: 0,
            interact_with_lectern: 0,
            interact_with_loom: 0,
            interact_with_smithing_table: 0,
            interact_with_stonecutter: 0,
            inspect_dropper: 0,
            inspect_hopper: 0,
            inspect_dispenser: 0,
            open_barrel: 0,
            open_chest: 0,
            open_enderchest: 0,
            open_shulker_box: 0,
            trigger_trapped_chest: 0,
            play_record: 0,
            sleep_in_bed: 0,
            bell_ring: 0,
            target_hit: 0,
            eat_cake_slice: 0,
            fill_cauldron: 0,
            use_cauldron: 0,
            clean_armor: 0,
            clean_banner: 0,
            clean_shulker_box: 0,
            pot_flower: 0,
            talked_to_villager: 0,
            traded_with_villager: 0,
            enchant_item: 0,
            raid_trigger: 0,
            raid_win: 0,
            tune_noteblock: 0,
            play_noteblock: 0,
            items_crafted: 0,
            blocks_mined: 0,
            items_picked: 0,
            items_dropped: 0,
            picked_items: BTreeMap::new(),
            crafted_items: BTreeMap::new(),
            crafted_items_pure: BTreeMap::new(),
            used_items: BTreeMap::new(),
            mob_kills_by_kind: BTreeMap::new(),
            was_dead: false,
            craft_watch: None,
        }
    }

    /// Un tick de jeu (`minecraft:play_time`).
    pub fn add_play_tick(&mut self) {
        self.play_ticks += 1;
    }

    /// Un tick hors sommeil (`Player.tick` : `awardStat(TIME_SINCE_REST)`).
    pub fn add_time_since_rest_tick(&mut self) {
        self.time_since_rest = self.time_since_rest.saturating_add(1);
    }

    /// `ServerPlayer.startSleeping` / mort : remise à zéro de
    /// `minecraft:time_since_rest`.
    pub fn reset_time_since_rest(&mut self) {
        self.time_since_rest = 0;
    }

    /// Note l'état « mort » du joueur et compte la transition faux → vrai
    /// (`minecraft:deaths`). Retourne vrai si une mort vient d'être comptée.
    pub fn note_death(&mut self, dead: bool) -> bool {
        let died = dead && !self.was_dead;
        if died {
            self.deaths += 1;
            self.time_since_rest = 0;
        }
        self.was_dead = dead;
        died
    }

    /// Une mort du joueur (`minecraft:deaths`).
    pub fn add_death(&mut self) {
        self.deaths += 1;
        self.time_since_rest = 0;
    }

    /// Un mob tué (`minecraft:mob_kills` + `minecraft:killed` par type).
    pub fn add_mob_kill(&mut self, kind: MobKind) {
        self.mob_kills += 1;
        *self.mob_kills_by_kind.entry(kind.name()).or_insert(0) += 1;
    }

    /// Un animal né d'un élevage (`minecraft:animals_bred`).
    pub fn add_animal_bred(&mut self) {
        self.animals_bred += 1;
    }

    /// Dégâts infligés (`Math.round(damage × 10)` — dixièmes de PV).
    pub fn add_damage_dealt(&mut self, amount: f32) {
        self.damage_dealt_tenths += (amount as f64 * 10.0).round().max(0.0) as u64;
    }

    /// Dégâts subis (`Math.round(damage × 10)` — dixièmes de PV).
    pub fn add_damage_taken(&mut self, amount: f32) {
        self.damage_taken_tenths += (amount as f64 * 10.0).round().max(0.0) as u64;
    }

    /// Distance parcourue ce tick (centimètres) selon le mode Vanilla.
    pub fn add_distance(&mut self, cm: u64, mode: MoveMode) {
        match mode {
            MoveMode::Swim => self.swim_cm += cm,
            MoveMode::Fly => self.fly_cm += cm,
            MoveMode::Sprint => self.sprint_cm += cm,
            MoveMode::Crouch => self.crouch_cm += cm,
            MoveMode::Walk => self.walk_cm += cm,
        }
    }

    /// Un saut depuis le sol (`minecraft:jump`).
    pub fn add_jump(&mut self) {
        self.jumps += 1;
    }

    /// Un tick accroupi (`minecraft:sneak_time`).
    pub fn add_sneak_tick(&mut self) {
        self.sneak_ticks += 1;
    }

    /// Interaction avec un bloc interactif (`Stats.INTERACT_WITH_*`).
    pub fn add_interaction(&mut self, with: Interaction) {
        match with {
            Interaction::CraftingTable => self.interact_with_crafting_table += 1,
            Interaction::Furnace => self.interact_with_furnace += 1,
            Interaction::BlastFurnace => self.interact_with_blast_furnace += 1,
            Interaction::Smoker => self.interact_with_smoker += 1,
            Interaction::Anvil => self.interact_with_anvil += 1,
            Interaction::Beacon => self.interact_with_beacon += 1,
            Interaction::BrewingStand => self.interact_with_brewingstand += 1,
            Interaction::Campfire => self.interact_with_campfire += 1,
            Interaction::CartographyTable => self.interact_with_cartography_table += 1,
            Interaction::Grindstone => self.interact_with_grindstone += 1,
            Interaction::Lectern => self.interact_with_lectern += 1,
            Interaction::Loom => self.interact_with_loom += 1,
            Interaction::SmithingTable => self.interact_with_smithing_table += 1,
            Interaction::Stonecutter => self.interact_with_stonecutter += 1,
            Interaction::InspectDropper => self.inspect_dropper += 1,
            Interaction::InspectHopper => self.inspect_hopper += 1,
            Interaction::InspectDispenser => self.inspect_dispenser += 1,
            Interaction::OpenBarrel => self.open_barrel += 1,
            Interaction::OpenChest => self.open_chest += 1,
            Interaction::OpenEnderChest => self.open_enderchest += 1,
            Interaction::OpenShulkerBox => self.open_shulker_box += 1,
            Interaction::TriggerTrappedChest => self.trigger_trapped_chest += 1,
        }
    }

    /// Poisson pêché (`minecraft:fish_caught`).
    pub fn add_fish_caught(&mut self) {
        self.fish_caught += 1;
    }

    /// Disque inséré dans un juke-box (`minecraft:play_record`).
    pub fn add_play_record(&mut self) {
        self.play_record += 1;
    }

    /// Nuit commencée dans un lit (`minecraft:sleep_in_bed`).
    pub fn add_sleep_in_bed(&mut self) {
        self.sleep_in_bed += 1;
    }

    /// Cloche sonnée (`minecraft:bell_ring`).
    pub fn add_bell_ring(&mut self) {
        self.bell_ring += 1;
    }

    /// Cible touchée (`minecraft:target_hit`).
    pub fn add_target_hit(&mut self) {
        self.target_hit += 1;
    }

    /// Part de gâteau mangée (`minecraft:eat_cake_slice`).
    pub fn add_eat_cake_slice(&mut self) {
        self.eat_cake_slice += 1;
    }

    /// Chaudron rempli à l'eau (`minecraft:fill_cauldron`).
    pub fn add_fill_cauldron(&mut self) {
        self.fill_cauldron += 1;
    }

    /// Chaudron utilisé (bouteille/seau) (`minecraft:use_cauldron`).
    pub fn add_use_cauldron(&mut self) {
        self.use_cauldron += 1;
    }

    /// Nettoyage au chaudron (`clean_armor` / `clean_banner` /
    /// `clean_shulker_box`).
    pub fn add_clean_cauldron_item(&mut self, kind: CleanCauldronItem) {
        match kind {
            CleanCauldronItem::Armor => self.clean_armor += 1,
            CleanCauldronItem::Banner => self.clean_banner += 1,
            CleanCauldronItem::ShulkerBox => self.clean_shulker_box += 1,
        }
    }

    /// Plante déposée dans un pot (`minecraft:pot_flower`).
    pub fn add_pot_flower(&mut self) {
        self.pot_flower += 1;
    }

    /// Villageois ouvert en commerce (`minecraft:talked_to_villager`).
    pub fn add_talked_to_villager(&mut self) {
        self.talked_to_villager += 1;
    }

    /// Échange marchand prélevé (`minecraft:traded_with_villager`).
    pub fn add_traded_with_villager(&mut self) {
        self.traded_with_villager += 1;
    }

    /// Enchantement appliqué à la table (`minecraft:enchant_item`).
    pub fn add_enchant_item(&mut self) {
        self.enchant_item += 1;
    }

    /// Raid déclenché (`minecraft:raid_trigger`).
    pub fn add_raid_trigger(&mut self) {
        self.raid_trigger += 1;
    }

    /// Raid gagné (`minecraft:raid_win`).
    pub fn add_raid_win(&mut self) {
        self.raid_win += 1;
    }

    /// Un bloc de note accordé (`Stats.TUNE_NOTEBLOCK`).
    pub fn add_tune_noteblock(&mut self) {
        self.tune_noteblock += 1;
    }

    /// Un bloc de note joué (`Stats.PLAY_NOTEBLOCK`).
    pub fn add_play_noteblock(&mut self) {
        self.play_noteblock += 1;
    }

    /// Un bloc miné (total `minecraft:mined`).
    pub fn add_mined(&mut self) {
        self.blocks_mined += 1;
    }

    /// Un objet jeté par le joueur (`minecraft:drop`).
    pub fn add_item_dropped(&mut self) {
        self.items_dropped += 1;
    }

    /// Objets ramassés : `item_id` = identité d'item (`items.json`), indexée
    /// comme l'onglet Items (blocs et items purs confondus).
    pub fn add_pickup(&mut self, item_id: u16, count: u32) {
        if count == 0 {
            return;
        }
        self.items_picked += count as u64;
        *self.picked_items.entry(item_id).or_insert(0) += count as u64;
    }

    /// Items fabriqués (`minecraft:crafted` par item résultat).
    pub fn add_craft(&mut self, id: u16, count: u32) {
        if count == 0 {
            return;
        }
        self.items_crafted += count as u64;
        *self.crafted_items.entry(id).or_insert(0) += count as u64;
    }

    /// Items **purs** fabriqués (bâtons, lingots…) : même compteur global,
    /// table dédiée indexée par id d'item (`items.json`).
    pub fn add_craft_item(&mut self, item_id: u16, count: u32) {
        if count == 0 {
            return;
        }
        self.items_crafted += count as u64;
        *self.crafted_items_pure.entry(item_id).or_insert(0) += count as u64;
    }

    /// Un item utilisé (`Player.awardStat(Stats.ITEM_USED.get(item))`) :
    /// incrémente `minecraft:used` pour `item_id` (id d'item `items.json`).
    pub fn add_item_used(&mut self, item_id: u16) {
        *self.used_items.entry(item_id).or_insert(0) += 1;
    }

    /// Oublie l'observation du conteneur (fenêtre fermée).
    pub fn clear_craft_watch(&mut self) {
        self.craft_watch = None;
    }

    /// Observe l'état d'un conteneur ouvert (une fois par frame) et compte les
    /// **crafts réellement prélevés** (`ResultSlot.onTake`) : un prélèvement
    /// ajoute `count` exemplaires de l'item résultat au curseur ou à
    /// l'inventaire (`total_of`), sans autre source d'augmentation possible
    /// pendant qu'une fenêtre est ouverte (le monde est en pause).
    /// Retourne le nombre de crafts détectés depuis l'observation précédente.
    pub fn observe_container(
        &mut self,
        kind: ContainerKind,
        result: Option<ItemStack>,
        total_of: impl Fn(ItemStack) -> u64,
    ) -> u64 {
        let kind_id = container_kind_id(kind);
        let mut taken = 0u64;
        if let Some(prev) = self.craft_watch.clone() {
            if prev.kind == kind_id {
                if let Some(stack) = prev.result {
                    let count = stack.count as u32;
                    if count > 0 {
                        let now = total_of(stack);
                        if now >= prev.total + count as u64 {
                            taken = (now - prev.total) / count as u64;
                            let total = (taken * count as u64).min(u32::MAX as u64) as u32;
                            if stack.item {
                                self.add_craft_item(stack.id, total);
                            } else {
                                self.add_craft(stack.id, total);
                            }
                        }
                    }
                }
            }
        }
        let (result, total) = match result {
            Some(stack) => (Some(stack), total_of(stack)),
            None => (None, 0),
        };
        self.craft_watch = Some(CraftWatch {
            kind: kind_id,
            result,
            total,
        });
        taken
    }

    /// Convertit les compteurs en forme persistée (`progress.json`).
    pub fn to_saved(&self) -> crate::saves::SavedStatistics {
        crate::saves::SavedStatistics {
            play_ticks: self.play_ticks,
            time_since_rest: self.time_since_rest,
            deaths: self.deaths,
            mob_kills: self.mob_kills,
            player_kills: self.player_kills,
            animals_bred: self.animals_bred,
            fish_caught: self.fish_caught,
            damage_dealt_tenths: self.damage_dealt_tenths,
            damage_taken_tenths: self.damage_taken_tenths,
            walk_cm: self.walk_cm,
            crouch_cm: self.crouch_cm,
            sprint_cm: self.sprint_cm,
            swim_cm: self.swim_cm,
            fly_cm: self.fly_cm,
            jumps: self.jumps,
            sneak_ticks: self.sneak_ticks,
            interact_with_crafting_table: self.interact_with_crafting_table,
            interact_with_furnace: self.interact_with_furnace,
            interact_with_blast_furnace: self.interact_with_blast_furnace,
            interact_with_smoker: self.interact_with_smoker,
            interact_with_anvil: self.interact_with_anvil,
            interact_with_beacon: self.interact_with_beacon,
            interact_with_brewingstand: self.interact_with_brewingstand,
            interact_with_campfire: self.interact_with_campfire,
            interact_with_cartography_table: self.interact_with_cartography_table,
            interact_with_grindstone: self.interact_with_grindstone,
            interact_with_lectern: self.interact_with_lectern,
            interact_with_loom: self.interact_with_loom,
            interact_with_smithing_table: self.interact_with_smithing_table,
            interact_with_stonecutter: self.interact_with_stonecutter,
            inspect_dropper: self.inspect_dropper,
            inspect_hopper: self.inspect_hopper,
            inspect_dispenser: self.inspect_dispenser,
            open_barrel: self.open_barrel,
            open_chest: self.open_chest,
            open_enderchest: self.open_enderchest,
            open_shulker_box: self.open_shulker_box,
            trigger_trapped_chest: self.trigger_trapped_chest,
            play_record: self.play_record,
            sleep_in_bed: self.sleep_in_bed,
            bell_ring: self.bell_ring,
            target_hit: self.target_hit,
            eat_cake_slice: self.eat_cake_slice,
            fill_cauldron: self.fill_cauldron,
            use_cauldron: self.use_cauldron,
            clean_armor: self.clean_armor,
            clean_banner: self.clean_banner,
            clean_shulker_box: self.clean_shulker_box,
            pot_flower: self.pot_flower,
            talked_to_villager: self.talked_to_villager,
            traded_with_villager: self.traded_with_villager,
            enchant_item: self.enchant_item,
            raid_trigger: self.raid_trigger,
            raid_win: self.raid_win,
            tune_noteblock: self.tune_noteblock,
            play_noteblock: self.play_noteblock,
            items_crafted: self.items_crafted,
            blocks_mined: self.blocks_mined,
            items_picked: self.items_picked,
            items_dropped: self.items_dropped,
            picked_items: self.picked_items.clone(),
            crafted_items: self.crafted_items.clone(),
            crafted_items_pure: self.crafted_items_pure.clone(),
            used_items: self.used_items.clone(),
            mob_kills_by_kind: self
                .mob_kills_by_kind
                .iter()
                .map(|(kind, count)| ((*kind).to_string(), *count))
                .collect(),
        }
    }

    /// Reconstruit les compteurs depuis `progress.json` (les champs
    /// transitoires `was_dead`/`craft_watch` repartent à zéro).
    pub fn from_saved(saved: &crate::saves::SavedStatistics) -> Self {
        let mut stats = Self::new();
        stats.play_ticks = saved.play_ticks;
        stats.time_since_rest = saved.time_since_rest;
        stats.deaths = saved.deaths;
        stats.mob_kills = saved.mob_kills;
        stats.player_kills = saved.player_kills;
        stats.animals_bred = saved.animals_bred;
        stats.fish_caught = saved.fish_caught;
        stats.damage_dealt_tenths = saved.damage_dealt_tenths;
        stats.damage_taken_tenths = saved.damage_taken_tenths;
        stats.walk_cm = saved.walk_cm;
        stats.crouch_cm = saved.crouch_cm;
        stats.sprint_cm = saved.sprint_cm;
        stats.swim_cm = saved.swim_cm;
        stats.fly_cm = saved.fly_cm;
        stats.jumps = saved.jumps;
        stats.sneak_ticks = saved.sneak_ticks;
        stats.interact_with_crafting_table = saved.interact_with_crafting_table;
        stats.interact_with_furnace = saved.interact_with_furnace;
        stats.interact_with_blast_furnace = saved.interact_with_blast_furnace;
        stats.interact_with_smoker = saved.interact_with_smoker;
        stats.interact_with_anvil = saved.interact_with_anvil;
        stats.interact_with_beacon = saved.interact_with_beacon;
        stats.interact_with_brewingstand = saved.interact_with_brewingstand;
        stats.interact_with_campfire = saved.interact_with_campfire;
        stats.interact_with_cartography_table = saved.interact_with_cartography_table;
        stats.interact_with_grindstone = saved.interact_with_grindstone;
        stats.interact_with_lectern = saved.interact_with_lectern;
        stats.interact_with_loom = saved.interact_with_loom;
        stats.interact_with_smithing_table = saved.interact_with_smithing_table;
        stats.interact_with_stonecutter = saved.interact_with_stonecutter;
        stats.inspect_dropper = saved.inspect_dropper;
        stats.inspect_hopper = saved.inspect_hopper;
        stats.inspect_dispenser = saved.inspect_dispenser;
        stats.open_barrel = saved.open_barrel;
        stats.open_chest = saved.open_chest;
        stats.open_enderchest = saved.open_enderchest;
        stats.open_shulker_box = saved.open_shulker_box;
        stats.trigger_trapped_chest = saved.trigger_trapped_chest;
        stats.play_record = saved.play_record;
        stats.sleep_in_bed = saved.sleep_in_bed;
        stats.bell_ring = saved.bell_ring;
        stats.target_hit = saved.target_hit;
        stats.eat_cake_slice = saved.eat_cake_slice;
        stats.fill_cauldron = saved.fill_cauldron;
        stats.use_cauldron = saved.use_cauldron;
        stats.clean_armor = saved.clean_armor;
        stats.clean_banner = saved.clean_banner;
        stats.clean_shulker_box = saved.clean_shulker_box;
        stats.pot_flower = saved.pot_flower;
        stats.talked_to_villager = saved.talked_to_villager;
        stats.traded_with_villager = saved.traded_with_villager;
        stats.enchant_item = saved.enchant_item;
        stats.raid_trigger = saved.raid_trigger;
        stats.raid_win = saved.raid_win;
        stats.tune_noteblock = saved.tune_noteblock;
        stats.play_noteblock = saved.play_noteblock;
        stats.items_crafted = saved.items_crafted;
        stats.blocks_mined = saved.blocks_mined;
        stats.items_picked = saved.items_picked;
        stats.items_dropped = saved.items_dropped;
        stats.picked_items = saved.picked_items.clone();
        stats.crafted_items = saved.crafted_items.clone();
        stats.crafted_items_pure = saved.crafted_items_pure.clone();
        stats.used_items = saved.used_items.clone();
        for (name, count) in &saved.mob_kills_by_kind {
            let key = MobKind::ALL
                .iter()
                .copied()
                .find(|kind| kind.name() == name.as_str())
                .map(MobKind::name)
                .unwrap_or_else(|| Box::leak(name.clone().into_boxed_str()));
            stats.mob_kills_by_kind.insert(key, *count);
        }
        stats
    }
}

impl Default for Statistics {
    fn default() -> Self {
        Self::new()
    }
}

/// Discriminant stable de [`ContainerKind`] (stocké dans `CraftWatch`).
fn container_kind_id(kind: ContainerKind) -> u8 {
    match kind {
        ContainerKind::PlayerInventory => 1,
        ContainerKind::Crafting => 2,
        ContainerKind::Furnace => 3,
        // Fenêtres sans grille de craft (aucun résultat observé) : ids dédiés.
        ContainerKind::Chest => 4,
        ContainerKind::Hopper => 5,
        // Stations artisanales (sans grille de craft observée) : ids dédiés,
        // stables pour `CraftWatch`.
        ContainerKind::Enchanting => 6,
        ContainerKind::Brewing => 7,
        ContainerKind::Stonecutter => 8,
        ContainerKind::Smithing => 9,
        ContainerKind::Anvil => 10,
        // Commerce de villageois : pas de résultat de craft observé.
        ContainerKind::Villager => 11,
        // Meule, métier à tisser et table de cartographie : pas de grille de
        // craft observée, ids dédiés stables.
        ContainerKind::Grindstone => 12,
        ContainerKind::Loom => 13,
        ContainerKind::CartographyTable => 14,
        ContainerKind::Beacon => 15,
        // Inventaire de cheval : pas de grille de craft.
        ContainerKind::Horse => 16,
        // Distributeur/goutteur : pas de grille de craft observée.
        ContainerKind::Dispenser => 17,
        // Variantes de fourneau : mêmes fenêtres sans grille, ids dédiés
        // stables pour `CraftWatch`.
        ContainerKind::Smoker => 18,
        ContainerKind::BlastFurnace => 19,
        // Boîte de shulker : pas de grille de craft observée.
        ContainerKind::ShulkerBox => 20,
    }
}

/// Compteurs globaux de la session. `main.rs` (hors périmètre) ne peut pas
/// recevoir de nouveau champ `App` : le stockage vit donc ici, protégé par un
/// mutex, et les incréments passent par `app/gameplay.rs` / `app/session.rs`.
static STATS: Mutex<Statistics> = Mutex::new(Statistics::new());

/// Verrou sur les compteurs globaux — ne panique jamais (mutex empoisonné toléré).
pub fn stats() -> MutexGuard<'static, Statistics> {
    STATS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Copie des compteurs (instantané pour l'affichage / les tests).
pub fn snapshot() -> Statistics {
    stats().clone()
}

/// Remplace les compteurs globaux de la session par ceux d'un monde chargé
/// (`progress.json`) ou par des compteurs vierges si le sidecar est absent.
pub fn load_world_saved(saved: Option<&crate::saves::SavedStatistics>) {
    let fresh = match saved {
        Some(saved) => Statistics::from_saved(saved),
        None => Statistics::new(),
    };
    *stats() = fresh;
}

// ─────────────────────────────── Onglet General ─────────────────────────────

/// Compteur lu par une ligne de l'onglet General.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatCounter {
    PlayTicks,
    TimeSinceRest,
    Deaths,
    MobKills,
    PlayerKills,
    AnimalsBred,
    FishCaught,
    DamageDealt,
    DamageTaken,
    WalkCm,
    CrouchCm,
    SprintCm,
    SwimCm,
    FlyCm,
    Jumps,
    SneakTicks,
    CraftingTableInteractions,
    FurnaceInteractions,
    BlastFurnaceInteractions,
    SmokerInteractions,
    AnvilInteractions,
    BeaconInteractions,
    BrewingStandInteractions,
    CampfireInteractions,
    CartographyTableInteractions,
    GrindstoneInteractions,
    LecternInteractions,
    LoomInteractions,
    SmithingTableInteractions,
    StonecutterInteractions,
    InspectDropper,
    InspectHopper,
    InspectDispenser,
    OpenBarrel,
    OpenChest,
    OpenEnderChest,
    OpenShulkerBox,
    TriggerTrappedChest,
    PlayRecord,
    SleepInBed,
    BellRing,
    TargetHit,
    EatCakeSlice,
    FillCauldron,
    UseCauldron,
    CleanArmor,
    CleanBanner,
    CleanShulkerBox,
    PotFlower,
    TalkedToVillager,
    TradedWithVillager,
    EnchantItem,
    RaidTrigger,
    RaidWin,
    TuneNoteblock,
    PlayNoteblock,
    Crafted,
    ItemsDropped,
}

impl StatCounter {
    /// Valeur brute du compteur.
    fn value(self, s: &Statistics) -> u64 {
        match self {
            StatCounter::PlayTicks => s.play_ticks,
            StatCounter::TimeSinceRest => s.time_since_rest,
            StatCounter::Deaths => s.deaths,
            StatCounter::MobKills => s.mob_kills,
            StatCounter::PlayerKills => s.player_kills,
            StatCounter::AnimalsBred => s.animals_bred,
            StatCounter::FishCaught => s.fish_caught,
            StatCounter::DamageDealt => s.damage_dealt_tenths,
            StatCounter::DamageTaken => s.damage_taken_tenths,
            StatCounter::WalkCm => s.walk_cm,
            StatCounter::CrouchCm => s.crouch_cm,
            StatCounter::SprintCm => s.sprint_cm,
            StatCounter::SwimCm => s.swim_cm,
            StatCounter::FlyCm => s.fly_cm,
            StatCounter::Jumps => s.jumps,
            StatCounter::SneakTicks => s.sneak_ticks,
            StatCounter::CraftingTableInteractions => s.interact_with_crafting_table,
            StatCounter::FurnaceInteractions => s.interact_with_furnace,
            StatCounter::BlastFurnaceInteractions => s.interact_with_blast_furnace,
            StatCounter::SmokerInteractions => s.interact_with_smoker,
            StatCounter::AnvilInteractions => s.interact_with_anvil,
            StatCounter::BeaconInteractions => s.interact_with_beacon,
            StatCounter::BrewingStandInteractions => s.interact_with_brewingstand,
            StatCounter::CampfireInteractions => s.interact_with_campfire,
            StatCounter::CartographyTableInteractions => s.interact_with_cartography_table,
            StatCounter::GrindstoneInteractions => s.interact_with_grindstone,
            StatCounter::LecternInteractions => s.interact_with_lectern,
            StatCounter::LoomInteractions => s.interact_with_loom,
            StatCounter::SmithingTableInteractions => s.interact_with_smithing_table,
            StatCounter::StonecutterInteractions => s.interact_with_stonecutter,
            StatCounter::InspectDropper => s.inspect_dropper,
            StatCounter::InspectHopper => s.inspect_hopper,
            StatCounter::InspectDispenser => s.inspect_dispenser,
            StatCounter::OpenBarrel => s.open_barrel,
            StatCounter::OpenChest => s.open_chest,
            StatCounter::OpenEnderChest => s.open_enderchest,
            StatCounter::OpenShulkerBox => s.open_shulker_box,
            StatCounter::TriggerTrappedChest => s.trigger_trapped_chest,
            StatCounter::PlayRecord => s.play_record,
            StatCounter::SleepInBed => s.sleep_in_bed,
            StatCounter::BellRing => s.bell_ring,
            StatCounter::TargetHit => s.target_hit,
            StatCounter::EatCakeSlice => s.eat_cake_slice,
            StatCounter::FillCauldron => s.fill_cauldron,
            StatCounter::UseCauldron => s.use_cauldron,
            StatCounter::CleanArmor => s.clean_armor,
            StatCounter::CleanBanner => s.clean_banner,
            StatCounter::CleanShulkerBox => s.clean_shulker_box,
            StatCounter::PotFlower => s.pot_flower,
            StatCounter::TalkedToVillager => s.talked_to_villager,
            StatCounter::TradedWithVillager => s.traded_with_villager,
            StatCounter::EnchantItem => s.enchant_item,
            StatCounter::RaidTrigger => s.raid_trigger,
            StatCounter::RaidWin => s.raid_win,
            StatCounter::TuneNoteblock => s.tune_noteblock,
            StatCounter::PlayNoteblock => s.play_noteblock,
            StatCounter::Crafted => s.items_crafted,
            StatCounter::ItemsDropped => s.items_dropped,
        }
    }

    /// Formateur Vanilla associé (`StatFormatter`).
    fn format(self, value: u64) -> String {
        match self {
            StatCounter::PlayTicks | StatCounter::TimeSinceRest | StatCounter::SneakTicks => {
                format_time(value)
            }
            StatCounter::DamageDealt | StatCounter::DamageTaken => format_damage(value),
            StatCounter::WalkCm
            | StatCounter::CrouchCm
            | StatCounter::SprintCm
            | StatCounter::SwimCm
            | StatCounter::FlyCm => format_distance(value),
            _ => format_integer(value),
        }
    }
}

/// Ligne de l'onglet General : id `minecraft:<nom>`, clé de traduction
/// explicite optionnelle et compteur.
#[derive(Clone, Copy)]
struct GeneralStat {
    id: &'static str,
    label_key: Option<&'static str>,
    counter: StatCounter,
}

/// Statistiques générales affichées : sous-ensemble suivi par le moteur des
/// stats `minecraft:custom` 1.20.1 (les non suivies restent à 0). L'ordre de
/// l'écran est reconstruit par tri alphabétique dans [`general_rows`].
const GENERAL_STATS: [GeneralStat; 58] = [
    GeneralStat {
        id: "minecraft:play_time",
        label_key: None,
        counter: StatCounter::PlayTicks,
    },
    GeneralStat {
        id: "minecraft:time_since_rest",
        label_key: None,
        counter: StatCounter::TimeSinceRest,
    },
    GeneralStat {
        id: "minecraft:deaths",
        label_key: None,
        counter: StatCounter::Deaths,
    },
    GeneralStat {
        id: "minecraft:mob_kills",
        label_key: None,
        counter: StatCounter::MobKills,
    },
    GeneralStat {
        id: "minecraft:player_kills",
        label_key: None,
        counter: StatCounter::PlayerKills,
    },
    GeneralStat {
        id: "minecraft:animals_bred",
        label_key: None,
        counter: StatCounter::AnimalsBred,
    },
    GeneralStat {
        id: "minecraft:fish_caught",
        label_key: None,
        counter: StatCounter::FishCaught,
    },
    GeneralStat {
        id: "minecraft:damage_dealt",
        label_key: None,
        counter: StatCounter::DamageDealt,
    },
    GeneralStat {
        id: "minecraft:damage_taken",
        label_key: None,
        counter: StatCounter::DamageTaken,
    },
    GeneralStat {
        id: "minecraft:walk_one_cm",
        label_key: None,
        counter: StatCounter::WalkCm,
    },
    GeneralStat {
        id: "minecraft:crouch_one_cm",
        label_key: None,
        counter: StatCounter::CrouchCm,
    },
    GeneralStat {
        id: "minecraft:sprint_one_cm",
        label_key: None,
        counter: StatCounter::SprintCm,
    },
    GeneralStat {
        id: "minecraft:swim_one_cm",
        label_key: None,
        counter: StatCounter::SwimCm,
    },
    GeneralStat {
        id: "minecraft:fly_one_cm",
        label_key: None,
        counter: StatCounter::FlyCm,
    },
    GeneralStat {
        id: "minecraft:jump",
        label_key: None,
        counter: StatCounter::Jumps,
    },
    GeneralStat {
        id: "minecraft:sneak_time",
        label_key: None,
        counter: StatCounter::SneakTicks,
    },
    GeneralStat {
        id: "minecraft:interact_with_crafting_table",
        label_key: None,
        counter: StatCounter::CraftingTableInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_furnace",
        label_key: None,
        counter: StatCounter::FurnaceInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_blast_furnace",
        label_key: None,
        counter: StatCounter::BlastFurnaceInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_smoker",
        label_key: None,
        counter: StatCounter::SmokerInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_anvil",
        label_key: None,
        counter: StatCounter::AnvilInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_beacon",
        label_key: None,
        counter: StatCounter::BeaconInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_brewingstand",
        label_key: None,
        counter: StatCounter::BrewingStandInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_campfire",
        label_key: None,
        counter: StatCounter::CampfireInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_cartography_table",
        label_key: None,
        counter: StatCounter::CartographyTableInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_grindstone",
        label_key: None,
        counter: StatCounter::GrindstoneInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_lectern",
        label_key: None,
        counter: StatCounter::LecternInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_loom",
        label_key: None,
        counter: StatCounter::LoomInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_smithing_table",
        label_key: None,
        counter: StatCounter::SmithingTableInteractions,
    },
    GeneralStat {
        id: "minecraft:interact_with_stonecutter",
        label_key: None,
        counter: StatCounter::StonecutterInteractions,
    },
    GeneralStat {
        id: "minecraft:inspect_dropper",
        label_key: None,
        counter: StatCounter::InspectDropper,
    },
    GeneralStat {
        id: "minecraft:inspect_hopper",
        label_key: None,
        counter: StatCounter::InspectHopper,
    },
    GeneralStat {
        id: "minecraft:inspect_dispenser",
        label_key: None,
        counter: StatCounter::InspectDispenser,
    },
    GeneralStat {
        id: "minecraft:open_barrel",
        label_key: None,
        counter: StatCounter::OpenBarrel,
    },
    GeneralStat {
        id: "minecraft:open_chest",
        label_key: None,
        counter: StatCounter::OpenChest,
    },
    GeneralStat {
        id: "minecraft:open_enderchest",
        label_key: None,
        counter: StatCounter::OpenEnderChest,
    },
    GeneralStat {
        id: "minecraft:open_shulker_box",
        label_key: None,
        counter: StatCounter::OpenShulkerBox,
    },
    GeneralStat {
        id: "minecraft:trigger_trapped_chest",
        label_key: None,
        counter: StatCounter::TriggerTrappedChest,
    },
    GeneralStat {
        id: "minecraft:play_record",
        label_key: None,
        counter: StatCounter::PlayRecord,
    },
    GeneralStat {
        id: "minecraft:sleep_in_bed",
        label_key: None,
        counter: StatCounter::SleepInBed,
    },
    GeneralStat {
        id: "minecraft:bell_ring",
        label_key: None,
        counter: StatCounter::BellRing,
    },
    GeneralStat {
        id: "minecraft:target_hit",
        label_key: None,
        counter: StatCounter::TargetHit,
    },
    GeneralStat {
        id: "minecraft:eat_cake_slice",
        label_key: None,
        counter: StatCounter::EatCakeSlice,
    },
    GeneralStat {
        id: "minecraft:fill_cauldron",
        label_key: None,
        counter: StatCounter::FillCauldron,
    },
    GeneralStat {
        id: "minecraft:use_cauldron",
        label_key: None,
        counter: StatCounter::UseCauldron,
    },
    GeneralStat {
        id: "minecraft:clean_armor",
        label_key: None,
        counter: StatCounter::CleanArmor,
    },
    GeneralStat {
        id: "minecraft:clean_banner",
        label_key: None,
        counter: StatCounter::CleanBanner,
    },
    GeneralStat {
        id: "minecraft:clean_shulker_box",
        label_key: None,
        counter: StatCounter::CleanShulkerBox,
    },
    GeneralStat {
        id: "minecraft:pot_flower",
        label_key: None,
        counter: StatCounter::PotFlower,
    },
    GeneralStat {
        id: "minecraft:talked_to_villager",
        label_key: None,
        counter: StatCounter::TalkedToVillager,
    },
    GeneralStat {
        id: "minecraft:traded_with_villager",
        label_key: None,
        counter: StatCounter::TradedWithVillager,
    },
    GeneralStat {
        id: "minecraft:enchant_item",
        label_key: None,
        counter: StatCounter::EnchantItem,
    },
    GeneralStat {
        id: "minecraft:raid_trigger",
        label_key: None,
        counter: StatCounter::RaidTrigger,
    },
    GeneralStat {
        id: "minecraft:raid_win",
        label_key: None,
        counter: StatCounter::RaidWin,
    },
    GeneralStat {
        id: "minecraft:tune_noteblock",
        label_key: None,
        counter: StatCounter::TuneNoteblock,
    },
    GeneralStat {
        id: "minecraft:play_noteblock",
        label_key: None,
        counter: StatCounter::PlayNoteblock,
    },
    // Pas de stat custom « crafts » en 1.20.1 : le total des items fabriqués
    // est affiché sous le libellé du type d'item `minecraft:crafted`.
    GeneralStat {
        id: "minecraft:crafted",
        label_key: Some("stat_type.minecraft.crafted"),
        counter: StatCounter::Crafted,
    },
    GeneralStat {
        id: "minecraft:drop",
        label_key: None,
        counter: StatCounter::ItemsDropped,
    },
];

/// Libellé traduit d'une ligne (`getStatTranslationKey`, repli dérivé de l'id).
fn general_label_for(g: &GeneralStat) -> String {
    let key = match g.label_key {
        Some(key) => key.to_string(),
        None => stat_translation_key(g.id),
    };
    let translated = lang(&key);
    if !translated.is_empty() {
        return translated.to_string();
    }
    let path = g.id.split(':').nth(1).unwrap_or(g.id);
    pretty_name(path)
}

/// Lignes de l'onglet General : libellés `lang` et formats `StatFormatter`,
/// triées par libellé traduit (comportement Vanilla depuis 20w14a).
pub fn general_rows(stats: &Statistics) -> Vec<StatsEntryRow> {
    let mut rows: Vec<StatsEntryRow> = GENERAL_STATS
        .iter()
        .map(|g| {
            let label = general_label_for(g);
            StatsEntryRow::new(label, g.counter.format(g.counter.value(stats)))
        })
        .collect();
    rows.sort_by(|a, b| a.label.cmp(&b.label));
    rows
}

// ──────────────────────────── Onglets Items / Mobs ──────────────────────────

/// Entrée précalculée du registre d'items (nom affiché + icône d'atlas).
struct ItemEntry {
    /// Nom de registre (`cobblestone`), clé des statistiques Java
    /// (`minecraft:cobblestone`).
    name: &'static str,
    /// Id d'item (`items.json`) — index des compteurs `picked_items`.
    item_id: u16,
    /// Id de bloc (`blocks.json`) quand l'item en a un — index des compteurs
    /// `crafted_items` (`container::find_recipe` rend des ids de blocs).
    block_id: Option<u16>,
    label: String,
    icon: Option<String>,
    tint: [f32; 4],
}

/// Cache du registre d'items (noms triés) — rempli au premier appel **après**
/// `minecraft_data::init()` (reste vide tant que les données ne sont pas là).
static ITEM_CACHE: Mutex<Option<Vec<ItemEntry>>> = Mutex::new(None);

/// Exécute `f` sur le registre d'items trié (vide si les données sont absentes).
fn with_item_entries<R>(f: impl FnOnce(&[ItemEntry]) -> R) -> R {
    let mut cache = ITEM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.is_none() && crate::minecraft_data::item_count() > 0 {
        *cache = Some(build_item_entries());
    }
    match cache.as_deref() {
        Some(entries) => f(entries),
        None => f(&[]),
    }
}

/// Construit la liste des items (registre `items.json`, « air » exclu) :
/// nom d'affichage `block.minecraft.*` pour les blocs, `item.minecraft.*`
/// (repli « Iron Ingot ») pour les items purs ; icône du registre de rendu
/// pour les blocs, texture `textures/item/*.png` sinon.
fn build_item_entries() -> Vec<ItemEntry> {
    let count = crate::minecraft_data::item_count();
    let mut entries: Vec<ItemEntry> = Vec::with_capacity(count);
    for id in 0..count {
        let Some(name) = crate::minecraft_data::item_name_by_id(id as u32) else {
            continue;
        };
        if name == "air" {
            continue;
        }
        let block = crate::minecraft_data::id_by_name(name);
        let label = match block {
            Some(block_id) => crate::minecraft_data::display_name(block_id).to_string(),
            None => {
                let key = format!("item.minecraft.{name}");
                let translated = lang(&key);
                if translated.is_empty() {
                    pretty_name(name)
                } else {
                    translated.to_string()
                }
            }
        };
        let (icon, tint) = match block {
            Some(block_id) => {
                let (tex, tint) = block_icon(block_id);
                (tex.map(str::to_string), tint)
            }
            None => (Some(format!("minecraft_textures_item_{name}")), WHITE),
        };
        entries.push(ItemEntry {
            name,
            item_id: id as u16,
            block_id: block,
            label,
            icon,
            tint,
        });
    }
    entries.sort_by(|a, b| a.label.cmp(&b.label));
    entries
}

/// Compteurs d'items Java normalisés par nom de registre (sans namespace),
/// prêts pour les lignes de l'onglet Items.
struct JavaItemCounts<'a> {
    picked_up: BTreeMap<&'a str, u64>,
    crafted: BTreeMap<&'a str, u64>,
    used: BTreeMap<&'a str, u64>,
    mined: BTreeMap<&'a str, u64>,
    broken: BTreeMap<&'a str, u64>,
    dropped: BTreeMap<&'a str, u64>,
}

impl<'a> JavaItemCounts<'a> {
    fn new(java: &'a JavaStats) -> Self {
        fn normalize<'a>(map: &'a BTreeMap<String, i64>) -> BTreeMap<&'a str, u64> {
            map.iter()
                .filter(|(_, value)| **value > 0)
                .map(|(id, value)| (strip_namespace(id), *value as u64))
                .collect()
        }
        Self {
            picked_up: normalize(&java.picked_up),
            crafted: normalize(&java.crafted),
            used: normalize(&java.used),
            mined: normalize(&java.mined),
            broken: normalize(&java.broken),
            dropped: normalize(&java.dropped),
        }
    }

    fn get(map: &BTreeMap<&str, u64>, name: &str) -> u64 {
        map.get(name).copied().unwrap_or(0)
    }
}

fn item_rows_inner(stats: &Statistics, java: Option<&JavaStats>) -> Vec<StatsEntryRow> {
    let java_counts = java.map(JavaItemCounts::new);
    with_item_entries(|entries| {
        entries
            .iter()
            .map(|e| {
                let (value, columns, nonzero) = match &java_counts {
                    Some(java) => {
                        let mined = e
                            .block_id
                            .map(|b| {
                                JavaItemCounts::get(
                                    &java.mined,
                                    crate::minecraft_data::block_name(b),
                                )
                            })
                            .unwrap_or(0);
                        let broken = JavaItemCounts::get(&java.broken, e.name);
                        let crafted = JavaItemCounts::get(&java.crafted, e.name);
                        let used = JavaItemCounts::get(&java.used, e.name);
                        let picked = JavaItemCounts::get(&java.picked_up, e.name);
                        let dropped = JavaItemCounts::get(&java.dropped, e.name);
                        // La valeur unique du port (utilisée par les tests et la
                        // narration) cumule les six colonnes comme avant.
                        let value = mined + broken + crafted + used + picked + dropped;
                        (
                            value,
                            vec![mined, broken, crafted, used, picked, dropped]
                                .into_iter()
                                .map(format_integer)
                                .collect(),
                            value > 0,
                        )
                    }
                    None => {
                        let picked = stats.picked_items.get(&e.item_id).copied().unwrap_or(0);
                        let crafted = match e.block_id {
                            Some(b) => stats.crafted_items.get(&b).copied(),
                            None => stats.crafted_items_pure.get(&e.item_id).copied(),
                        }
                        .unwrap_or(0);
                        let used = stats.used_items.get(&e.item_id).copied().unwrap_or(0);
                        let value = picked + crafted + used;
                        // Le moteur ne suit pas encore les compteurs par item
                        // « broken/dropped » ni « mined » par bloc.
                        (
                            value,
                            vec![0, 0, crafted, used, picked, 0]
                                .into_iter()
                                .map(format_integer)
                                .collect(),
                            value > 0,
                        )
                    }
                };
                StatsEntryRow {
                    label: e.label.clone(),
                    value: format_integer(value),
                    icon: e.icon.clone(),
                    icon_tint: e.tint,
                    header: false,
                    columns,
                    nonzero,
                }
            })
            .collect()
    })
}

/// Lignes de l'onglet Items (monde natif) : tout le registre d'items, trié
/// alphabétiquement, compteur d'obtention à droite (Picked Up + Crafted +
/// Used ; 0 si jamais obtenu).
pub fn item_rows(stats: &Statistics) -> Vec<StatsEntryRow> {
    item_rows_inner(stats, None)
}

/// Lignes de l'onglet Items d'un monde Java : même registre/layout que
/// [`item_rows`], compteurs remplis depuis `picked_up`, `crafted`, `used`,
/// `mined` et `broken` (0 pour un item absent des stats Java).
pub fn item_rows_java(stats: &Statistics, java: &JavaStats) -> Vec<StatsEntryRow> {
    item_rows_inner(stats, Some(java))
}

/// Compteur d'une entrée Java (`minecraft:zombie`) ; négatif → 0.
fn java_mob_count(map: &BTreeMap<String, i64>, name: &str) -> u64 {
    map.get(name).copied().unwrap_or(0).max(0) as u64
}

fn mob_rows_inner(stats: &Statistics, java: Option<&JavaStats>) -> Vec<StatsEntryRow> {
    let mut rows: Vec<StatsEntryRow> = MobKind::ALL
        .iter()
        .map(|kind| {
            let (kills, killed_by) = match java {
                Some(java) => (
                    java_mob_count(&java.killed, kind.name()),
                    java_mob_count(&java.killed_by, kind.name()),
                ),
                None => (
                    stats
                        .mob_kills_by_kind
                        .get(kind.name())
                        .copied()
                        .unwrap_or(0),
                    0,
                ),
            };
            let mob = kind.display_name();
            let mut row = StatsEntryRow::new(mob.clone(), format_integer(kills + killed_by));
            row.columns = vec![format_integer(kills), format_integer(killed_by)];
            row.nonzero = kills > 0 || killed_by > 0;
            row
        })
        .collect();
    rows.sort_by(|a, b| a.label.cmp(&b.label));
    rows
}

/// Ligne `stat_type.minecraft.killed` / `killed_by` de `MobRow` : `%s` → compte
/// puis nom du mob (en_us), ou nom du mob seul pour la variante `.none`.
fn mob_stat_line(key: &str, count: u64, mob: &str, count_first: bool) -> String {
    if count == 0 {
        let none = format!("{key}.none");
        let text = lang(&none);
        if text.is_empty() {
            return String::new();
        }
        return text.replacen("%s", mob, 1);
    }
    let text = lang(key);
    if text.is_empty() {
        return String::new();
    }
    if count_first {
        text.replacen("%s", &count.to_string(), 1)
            .replacen("%s", mob, 1)
    } else {
        // `killed_by` : `%s` = mob, `%2$s` (fr) ou second `%s` = compte.
        text.replacen("%s", mob, 1)
            .replacen("%2$s", &count.to_string(), 1)
            .replacen("%s", &count.to_string(), 1)
    }
}

/// Lignes de l'onglet Mobs (monde natif) : registre des mobs (`MobKind::ALL`),
/// trié alphabétiquement, compteur de tués à droite (`minecraft:killed`).
pub fn mob_rows(stats: &Statistics) -> Vec<StatsEntryRow> {
    mob_rows_inner(stats, None)
}

/// Lignes de l'onglet Mobs d'un monde Java : même registre/layout que
/// [`mob_rows`], compteurs remplis depuis `killed` et `killed_by` (0 pour un
/// mob absent des stats Java).
pub fn mob_rows_java(stats: &Statistics, java: &JavaStats) -> Vec<StatsEntryRow> {
    mob_rows_inner(stats, Some(java))
}

/// Nombre de lignes de l'onglet `tab` (0 = General, 1 = Items, 2 = Mobs) —
/// utilisé par la molette (`getMaxScroll`) sans construire les lignes.
pub fn row_count(tab: usize) -> usize {
    match tab {
        1 => with_item_entries(|entries| entries.len()),
        2 => MobKind::ALL.len(),
        _ => GENERAL_STATS.len(),
    }
}

/// Lignes de l'onglet `tab` selon la source : stats Java quand le monde en a,
/// compteurs natifs sinon. Point d'entrée unique pour l'écran Statistics.
pub fn rows_for_tab(
    tab: usize,
    stats: &Statistics,
    java: Option<&JavaStats>,
) -> Vec<StatsEntryRow> {
    match tab {
        1 => match java {
            Some(java) => item_rows_java(stats, java),
            None => item_rows(stats),
        },
        2 => match java {
            Some(java) => mob_rows_java(stats, java),
            None => mob_rows(stats),
        },
        _ => match java {
            Some(java) => java_rows(java),
            None => general_rows(stats),
        },
    }
}

/// Nombre de lignes de l'onglet `tab` selon la source (Java ou natif), sans
/// construire les lignes — équivalent `getMaxScroll` de la molette.
pub fn row_count_for_tab(tab: usize, java: Option<&JavaStats>) -> usize {
    match (tab, java) {
        (0, Some(java)) => java_row_count(java),
        (1, _) => row_count(1),
        (2, _) => row_count(2),
        _ => row_count(tab),
    }
}

/// Nombre de lignes **affichées** d'un onglet : les listes Items/Mobs ne
/// contiennent que les entrées à compteur non nul
/// (`StatsScreen.ItemStatisticsList` / `MobsStatisticsList`).
pub fn visible_row_count_for_tab(
    tab: usize,
    stats: &Statistics,
    java: Option<&JavaStats>,
) -> usize {
    match tab {
        0 => row_count_for_tab(0, java),
        _ => rows_for_tab(tab, stats, java)
            .iter()
            .filter(|row| row.nonzero)
            .count(),
    }
}

/// Onglet sélectionnable ? Vanilla désactive Items/Mobs quand la liste
/// correspondante est vide (`StatsScreen.initButtons` :
/// `itemStatsList.children().isEmpty()` / `mobsStatsList.children().isEmpty()`).
///
/// `java` = statistiques importées d'un monde Java ; `None` = monde natif.
/// General reste toujours actif. Les compteurs nuls (ou négatifs, fichier
/// corrompu) n'activent pas un onglet, comme `getValue(...) > 0` en Java.
pub fn tab_enabled(tab: usize, stats: &Statistics, java: Option<&JavaStats>) -> bool {
    let positive_i64 = |map: &BTreeMap<String, i64>| map.values().any(|value| *value > 0);
    match (tab, java) {
        (0, _) => true,
        (1, Some(java)) => [
            &java.used,
            &java.mined,
            &java.crafted,
            &java.broken,
            &java.picked_up,
            &java.dropped,
        ]
        .iter()
        .any(|map| positive_i64(map)),
        (1, None) => {
            stats.picked_items.values().any(|value| *value > 0)
                || stats.crafted_items.values().any(|value| *value > 0)
                || stats.crafted_items_pure.values().any(|value| *value > 0)
                || stats.used_items.values().any(|value| *value > 0)
        }
        (2, Some(java)) => positive_i64(&java.killed) || positive_i64(&java.killed_by),
        (2, None) => {
            stats.mob_kills > 0 || stats.mob_kills_by_kind.values().any(|value| *value > 0)
        }
        _ => true,
    }
}

/// État des trois onglets pour [`draw_statistics_with_background`].
pub fn tabs_enabled(stats: &Statistics, java: Option<&JavaStats>) -> [bool; 3] {
    [
        true,
        tab_enabled(1, stats, java),
        tab_enabled(2, stats, java),
    ]
}

// ───────────────────── Statistiques d'un monde Java ─────────────────────────

/// Retire le préfixe `minecraft:` d'une clé de statistique Java
/// (`minecraft:jump` → `jump`) ; un namespace inconnu est conservé tel quel.
fn strip_namespace(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Libellé humain d'une clé de statistique Java (`minecraft:jump` → « Jumps »,
/// `minecraft:obsidian` → « Obsidian »), avec replis successifs :
/// clé `stat.*` Vanilla → nom de bloc → nom d'item → nom dérivé de l'id.
fn java_stat_label(id: &str) -> String {
    let key = stat_translation_key(id);
    let translated = lang(&key);
    if !translated.is_empty() {
        return translated.to_string();
    }
    let path = id.split(':').nth(1).unwrap_or(id);
    if let Some(block) = crate::minecraft_data::id_by_name(path) {
        let name = crate::minecraft_data::display_name(block);
        if !name.is_empty() {
            return name.to_string();
        }
    }
    for key in [
        format!("item.minecraft.{path}"),
        format!("block.minecraft.{path}"),
    ] {
        let translated = lang(&key);
        if !translated.is_empty() {
            return translated.to_string();
        }
    }
    pretty_name(path)
}

/// `StatFormatter` Vanilla appliqué à une statistique `minecraft:custom` :
/// temps (`play_time`, `total_world_time`, `sneak_time`…), distance
/// (`*_one_cm`), dégâts (`damage_*`, dixièmes de PV), sinon entier. Les stats
/// d'items/blocs (`used`, `mined`…) restent des entiers.
fn java_stat_text(id: &str, value: i64) -> String {
    if value < 0 {
        return value.to_string();
    }
    let v = value as u64;
    if id.ends_with("_one_cm") {
        format_distance(v)
    } else if id.starts_with("minecraft:damage_") {
        // `damage_dealt`, `damage_taken`, `damage_dealt_absorbed`,
        // `damage_dealt_resisted`, `damage_blocked_by_shield`…
        format_damage(v)
    } else if matches!(
        id,
        "minecraft:play_time"
            | "minecraft:play_one_minute"
            | "minecraft:total_world_time"
            | "minecraft:time_since_death"
            | "minecraft:time_since_rest"
            | "minecraft:sneak_time"
    ) {
        format_time(v)
    } else {
        format_integer(v)
    }
}

/// Lignes de l'onglet General d'un monde Java : **uniquement** les
/// statistiques `minecraft:custom`, une ligne par statistique, **sans en-tête
/// de catégorie** (`GeneralStatisticsList` 1.20.1). Triées par libellé traduit
/// (Vanilla : « Statistics are in alphabetical order »), valeur formatée par
/// `StatFormatter`.
pub fn java_rows(stats: &JavaStats) -> Vec<StatsEntryRow> {
    let mut entries: Vec<(&String, &i64)> = stats.custom.iter().collect();
    // `sort_by_cached_key` : un seul libellé traduit calculé par statistique.
    entries.sort_by_cached_key(|(id, _)| java_stat_label(id));
    entries
        .into_iter()
        .map(|(id, value)| StatsEntryRow::new(java_stat_label(id), java_stat_text(id, *value)))
        .collect()
}

/// Nombre de lignes de l'écran General Java (molette / `getMaxScroll`) :
/// une par statistique `minecraft:custom` (aucun en-tête).
pub fn java_row_count(stats: &JavaStats) -> usize {
    stats.custom.len()
}

// ─────────────────────────── Géométrie de la liste ───────────────────────────

/// `y0` de la liste (`GeneralStatisticsList` : 32).
pub fn list_y0() -> i32 {
    32
}

/// `y1` de la liste (`GeneralStatisticsList` : height − 64).
pub fn list_y1(gh: f32) -> i32 {
    gh as i32 - 64
}

/// `AbstractSelectionList.getRowLeft()` (x0 = 0, rowWidth = 220) :
/// width/2 − 110 + 2.
pub fn row_left(gw: f32) -> i32 {
    (gw as i32) / 2 - ROW_WIDTH / 2 + 2
}

/// `AbstractSelectionList.getRowTop(i)` (headerHeight = 0) :
/// y0 + 4 − (int)scrollAmount + i·itemHeight.
pub fn row_top(scroll: f64, i: usize) -> i32 {
    list_y0() + 4 - scroll.max(0.0) as i32 + (i as i32) * ITEM_HEIGHT
}

/// Hauteur d'une ligne de l'onglet : General = 10, Items = 20, Mobs = 36
/// (`GeneralStatisticsList`, `ItemStatisticsList`, `MobsStatisticsList`).
pub fn row_height(tab: usize) -> i32 {
    match tab {
        1 => ITEM_ROW_HEIGHT,
        2 => MOB_ROW_HEIGHT,
        _ => ITEM_HEIGHT,
    }
}

/// `AbstractSelectionList.getMaxScroll()` avec le pas de l'onglet actif :
/// fenêtre interne = (y1 − y0) − 4.
pub fn max_scroll_for(n_rows: usize, gh: f32, item_height: i32) -> f64 {
    let inner = (list_y1(gh) - list_y0()) - 4;
    ((n_rows as i32) * item_height - inner).max(0) as f64
}

/// Variante historique (General, pas 10 px).
pub fn max_scroll(n_rows: usize, gh: f32) -> f64 {
    max_scroll_for(n_rows, gh, ITEM_HEIGHT)
}

/// `AbstractSelectionList.getScrollbarPosition()` : width/2 + 124.
pub fn scrollbar_x(gw: f32) -> i32 {
    (gw as i32) / 2 + 124
}

// ─────────────────────────────── Layout ─────────────────────────────────────

/// Layout de `StatsScreen` (rects en pixels = GUI × scale).
pub struct StatsLayout {
    /// Ordonnée du titre centré (`StatsScreen.render` : y = 20).
    pub title_y: f32,
    /// Zone de liste [x, y, w, h] : x0 = 0 … x1 = width, y0 = 32, y1 = height − 64.
    pub list: [f32; 4],
    /// Sélecteur « General » (80×20) à (width/2 − 120, height − 52).
    pub general: [f32; 4],
    /// Sélecteur « Items » (80×20) à (width/2 − 40, height − 52).
    pub items: [f32; 4],
    /// Sélecteur « Mobs » (80×20) à (width/2 + 40, height − 52).
    pub mobs: [f32; 4],
    /// Bouton « Done » (200×20) à (width/2 − 100, height − 28).
    pub done: [f32; 4],
}

/// Reproduit `StatsScreen.initButtons()` + la géométrie de `GeneralStatisticsList`.
pub fn stats_layout(gw: f32, gh: f32, scale: f32) -> StatsLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    StatsLayout {
        title_y: 20.0 * scale,
        list: r(0.0, list_y0() as f32, gw, (list_y1(gh) - list_y0()) as f32),
        general: r(gw / 2.0 - 120.0, gh - 52.0, 80.0, 20.0),
        items: r(gw / 2.0 - 40.0, gh - 52.0, 80.0, 20.0),
        mobs: r(gw / 2.0 + 40.0, gh - 52.0, 80.0, 20.0),
        done: r(gw / 2.0 - 100.0, gh - 28.0, 200.0, 20.0),
    }
}

// ─────────────────────────────── Rendu ──────────────────────────────────────

/// Fond d'écran Vanilla (`Screen.renderBackground`) : dégradé translucide
/// `#C0101010 → #D0101010` quand l'écran est ouvert depuis le jeu, dirt tuilée
/// sinon (`renderTransparentBackground` / `renderDirtBackground`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenBackground {
    InGameGradient,
    Dirt,
}

impl ScreenBackground {
    /// Sélectionne le fond selon l'origine de l'écran (menu pause ou non).
    pub fn for_in_game(in_game: bool) -> Self {
        if in_game {
            Self::InGameGradient
        } else {
            Self::Dirt
        }
    }

    /// Dessine le fond sélectionné.
    pub fn draw(self, gui: &mut GuiRenderer, scale: f32) {
        match self {
            Self::InGameGradient => crate::menu::draw_ingame_gradient(gui),
            Self::Dirt => draw_dirt_background(gui, scale, 0.0),
        }
    }
}

/// Coupe un rectangle à la bande verticale visible de la liste (équivalent du
/// scissor Vanilla `enableScissor(x0, y0, x1, y1)` pour un quad).
fn clip_band(rect: [f32; 4], band: [f32; 2]) -> Option<[f32; 4]> {
    let top = rect[1].max(band[0]);
    let bottom = (rect[1] + rect[3]).min(band[1]);
    (bottom > top).then_some([rect[0], top, rect[2], bottom - top])
}

/// Un texte (haut de ligne 9 GUI) tient-il entièrement dans la bande visible ?
fn text_fits(y: f32, scale: f32, band: [f32; 2]) -> bool {
    y >= band[0] - 0.01 && y + 9.0 * scale <= band[1] + 0.01
}

/// `Mth.clamp` Vanilla (tolère min > max : min prioritaire si v < min).
fn clamp_vanilla(v: f32, min: f32, max: f32) -> f32 {
    if v < min {
        min
    } else if v > max {
        max
    } else {
        v
    }
}

/// Ligne sous la souris (`AbstractSelectionList.getEntryAtPosition`) :
/// x ∈ [width/2 − 110, width/2 + 110], x < scrollbar, y dans la liste.
fn hovered_row(
    n: usize,
    gw: f32,
    gh: f32,
    scale: f32,
    scroll: f64,
    mouse: (f32, f32),
) -> Option<usize> {
    let (mx, my) = (mouse.0 / scale, mouse.1 / scale);
    let gi = gw as i32;
    let k = (gi / 2 - ROW_WIDTH / 2) as f32;
    let j = (gi / 2 + ROW_WIDTH / 2) as f32;
    let sb = scrollbar_x(gw) as f32;
    if my < list_y0() as f32 || my > list_y1(gh) as f32 || mx < k || mx > j || mx >= sb {
        return None;
    }
    let i1 = my.floor() as i32 - list_y0() + scroll.max(0.0) as i32 - 4;
    if i1 < 0 {
        return None;
    }
    let idx = i1 / ITEM_HEIGHT;
    (idx >= 0 && (idx as usize) < n).then_some(idx as usize)
}

/// Dessine l'écran « Statistics » (fond dirt : ouverture depuis le titre).
///
/// Wrapper historique conservant les onglets tous actifs ; les appelants qui
/// connaissent l'origine de l'écran utilisent
/// [`draw_statistics_with_background`].
pub fn draw_statistics(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &StatsLayout,
    tab: usize,
    rows: &[StatsEntryRow],
    scroll: f64,
    mouse: (f32, f32),
) {
    draw_statistics_with_background(gui, scale, l, tab, rows, scroll, mouse, false, [true; 3]);
}

/// Dessine l'écran « Statistics ».
///
/// `tab` = 0 General, 1 Items, 2 Mobs (géométries Vanilla distinctes :
/// 220×10, 375×20 avec `stats_icons.png`, 220×36 sur trois lignes).
/// `rows` = lignes de la liste active, `scroll` = `getScrollAmount()`,
/// `mouse` = position souris en pixels.
/// `in_game` = écran ouvert depuis le menu pause : dégradé translucide au lieu
/// de la dirt. `tabs` = état actif des trois boutons, cf. [`tabs_enabled`] ;
/// un onglet désactivé est dessiné grisé et ne doit pas recevoir de clic.
pub fn draw_statistics_with_background(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &StatsLayout,
    tab: usize,
    rows: &[StatsEntryRow],
    scroll: f64,
    mouse: (f32, f32),
    in_game: bool,
    tabs: [bool; 3],
) {
    let (sw, sh) = gui.screen;
    let gw = sw / scale;
    let gh = sh / scale;

    // Fond (`Screen.renderBackground`) puis zone de liste (dirt 0.125 +
    // séparateurs haut/bas : `AbstractSelectionList.render`).
    ScreenBackground::for_in_game(in_game).draw(gui, scale);
    draw_list_area(gui, scale, l.list);

    let y0 = l.list[1];
    let y1 = l.list[1] + l.list[3];
    let band = [y0, y1];
    let gi = gw as i32;

    // Titre centré en (width/2, 20), après la liste (StatsScreen.render).
    let title = screen_title();

    match tab {
        1 => draw_items_tab(gui, scale, l, rows, scroll, mouse, band),
        2 => draw_mobs_tab(gui, scale, l, rows, scroll, mouse, band),
        _ => draw_general_tab(gui, scale, l, rows, scroll, mouse, band),
    }

    // Scrollbar (`AbstractSelectionList.render`) : uniquement si la liste déborde,
    // avec le pas et le nombre de lignes visibles de l'onglet actif.
    let item_height = row_height(tab);
    let visible_rows = rows.iter().filter(|row| tab == 0 || row.nonzero).count();
    let ms = max_scroll_for(visible_rows, gh, item_height);
    if ms > 0.0 {
        let sbx = scrollbar_x(gw) as f32 * scale;
        let inner = (l.list[3] / scale).max(1.0);
        let max_pos = (visible_rows as f32) * item_height as f32;
        let thumb = clamp_vanilla((inner * inner) / max_pos.max(1.0), 32.0, inner - 8.0);
        let k = (scroll.max(0.0) as f32 * (inner - thumb) / ms as f32 + y0 / scale).max(y0 / scale);
        gui.draw_rect([sbx, y0, 6.0 * scale, y1 - y0], [0.0, 0.0, 0.0, 1.0]);
        gui.draw_rect([sbx, k * scale, 6.0 * scale, thumb * scale], GRAY);
        gui.draw_rect(
            [sbx, k * scale, 5.0 * scale, (thumb - 1.0).max(1.0) * scale],
            LIGHT,
        );
    }

    let tw = gui.text_width(title, scale);
    gui.draw_text(title, (sw - tw) / 2.0, l.title_y, scale, WHITE);

    // Boutons : General / Items / Mobs (height − 52) puis Done (height − 28).
    draw_button_labeled(
        gui,
        l.general,
        general_label(),
        hit(l.general, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.items,
        items_label(),
        hit(l.items, mouse.0, mouse.1),
        !tabs[1],
        scale,
    );
    draw_button_labeled(
        gui,
        l.mobs,
        mobs_label(),
        hit(l.mobs, mouse.0, mouse.1),
        !tabs[2],
        scale,
    );
    draw_button_labeled(
        gui,
        l.done,
        done_label(),
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
}

/// Bande de sélection (`AbstractSelectionList.renderSelection`).
fn draw_row_selection(
    gui: &mut GuiRenderer,
    scale: f32,
    band: [f32; 2],
    x0: f32,
    x1: f32,
    top: f32,
    h: f32,
) {
    let outer = [x0, top - 2.0 * scale, x1 - x0, (h + 4.0) * scale];
    if let Some(sprite) = clip_band(outer, band) {
        gui.draw_rect(sprite, GRAY);
    }
    let inner = [
        x0 + scale,
        top - scale,
        (x1 - x0) - 2.0 * scale,
        (h + 2.0) * scale,
    ];
    if let Some(sprite) = clip_band(inner, band) {
        gui.draw_rect(sprite, [0.0, 0.0, 0.0, 1.0]);
    }
}

/// Onglet General (`GeneralStatisticsList` : 220 px, pas 10, deux colonnes de texte).
fn draw_general_tab(
    gui: &mut GuiRenderer,
    scale: f32,
    _l: &StatsLayout,
    rows: &[StatsEntryRow],
    scroll: f64,
    mouse: (f32, f32),
    band: [f32; 2],
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;
    let gi = gw as i32;
    let hovered = hovered_row(rows.len(), gw, band[1] / scale, scale, scroll, mouse);
    let row_l = row_left(gw);
    for (i, row) in rows.iter().enumerate() {
        let top = row_top(scroll, i) as f32 * scale;
        let bottom = top + ITEM_HEIGHT as f32 * scale;
        if bottom < band[0] || top > band[1] {
            continue;
        }
        if hovered == Some(i) {
            let sx0 = ((gi - ROW_WIDTH) / 2) as f32 * scale;
            let sx1 = ((gi + ROW_WIDTH) / 2) as f32 * scale;
            draw_row_selection(gui, scale, band, sx0, sx1, top, ITEM_HEIGHT as f32);
        }
        let ty = top + scale;
        if !text_fits(ty, scale, band) {
            continue;
        }
        let mut col = if i % 2 == 0 { WHITE } else { ROW_ALT };
        if row.header {
            col = GOLD;
        }
        gui.draw_text(&row.label, (row_l + 2) as f32 * scale, ty, scale, col);
        if !row.header {
            let vw = gui.text_width(&row.value, scale);
            gui.draw_text(
                &row.value,
                (row_l + 2 + 213) as f32 * scale - vw,
                ty,
                scale,
                col,
            );
        }
    }
}

/// Onglet Items (`ItemStatisticsList` : 375 px, pas 20, en-tête 20).
fn draw_items_tab(
    gui: &mut GuiRenderer,
    scale: f32,
    _l: &StatsLayout,
    rows: &[StatsEntryRow],
    scroll: f64,
    mouse: (f32, f32),
    band: [f32; 2],
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;
    let gi = gw as i32;
    // Seules les lignes à compteur non nul existent dans la liste Vanilla.
    let visible: Vec<&StatsEntryRow> = rows.iter().filter(|r| r.nonzero).collect();
    let hovered = hovered_rows(
        &visible,
        ITEM_ROW_WIDTH,
        ITEM_ROW_HEIGHT,
        gw,
        band[1] / scale,
        scale,
        scroll,
        mouse,
        20.0,
    );
    let row_l = ((gi - ITEM_ROW_WIDTH) / 2 + 2) as f32;
    let header_y = band[0];

    // `renderHeader` : icônes de colonnes 18×18 (`stats_icons.png`) à
    // `rowLeft + getColumnX(k) − 18`, y + 1.
    for k in 0..6 {
        let x = row_l + (column_x(k) - 18) as f32;
        gui.draw_region(
            STATS_ICONS,
            [x * scale, header_y + scale, 18.0 * scale, 18.0 * scale],
            [18.0 * k as f32, 18.0, 18.0, 18.0],
            WHITE,
        );
    }

    for (i, row) in visible.iter().enumerate() {
        let top = band[0]
            + (4.0 + 20.0 - scroll.max(0.0) as f32 + i as f32 * ITEM_ROW_HEIGHT as f32) * scale;
        let bottom = top + ITEM_ROW_HEIGHT as f32 * scale;
        if bottom < band[0] || top > band[1] {
            continue;
        }
        if hovered == Some(i) {
            let sx0 = ((gi - ITEM_ROW_WIDTH) / 2) as f32 * scale;
            let sx1 = ((gi + ITEM_ROW_WIDTH) / 2) as f32 * scale;
            draw_row_selection(gui, scale, band, sx0, sx1, top, ITEM_ROW_HEIGHT as f32);
        }
        // `ItemRow.render` : fond de slot 18×18 à `rowLeft + 40`, item à +2/+2.
        let sx = (row_l + 40.0) * scale;
        gui.draw_region(
            STATS_ICONS,
            [sx, top, 18.0 * scale, 18.0 * scale],
            [0.0, 0.0, 18.0, 18.0],
            WHITE,
        );
        if let Some(tex) = &row.icon {
            gui.draw_region(
                tex,
                [
                    sx + 2.0 * scale,
                    top + 2.0 * scale,
                    16.0 * scale,
                    16.0 * scale,
                ],
                [0.0, 0.0, 16.0, 16.0],
                row.icon_tint,
            );
        }
        let col = if i % 2 == 0 { WHITE } else { ROW_ALT };
        for (p, value) in row.columns.iter().enumerate() {
            let vw = gui.text_width(value, scale);
            gui.draw_text(
                value,
                (row_l + column_x(p) as f32) * scale - vw,
                top + 5.0 * scale,
                scale,
                col,
            );
        }
    }
}

/// Onglet Mobs (`MobsStatisticsList` : 220 px, pas 36, trois lignes).
fn draw_mobs_tab(
    gui: &mut GuiRenderer,
    scale: f32,
    _l: &StatsLayout,
    rows: &[StatsEntryRow],
    scroll: f64,
    mouse: (f32, f32),
    band: [f32; 2],
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;
    let gi = gw as i32;
    let visible: Vec<&StatsEntryRow> = rows.iter().filter(|r| r.nonzero).collect();
    let hovered = hovered_rows(
        &visible,
        ROW_WIDTH,
        MOB_ROW_HEIGHT,
        gw,
        band[1] / scale,
        scale,
        scroll,
        mouse,
        0.0,
    );
    let row_l = ((gi - ROW_WIDTH) / 2 + 2) as f32;
    for (i, row) in visible.iter().enumerate() {
        let top =
            band[0] + (4.0 - scroll.max(0.0) as f32 + i as f32 * MOB_ROW_HEIGHT as f32) * scale;
        let bottom = top + MOB_ROW_HEIGHT as f32 * scale;
        if bottom < band[0] || top > band[1] {
            continue;
        }
        if hovered == Some(i) {
            let sx0 = ((gi - ROW_WIDTH) / 2) as f32 * scale;
            let sx1 = ((gi + ROW_WIDTH) / 2) as f32 * scale;
            draw_row_selection(gui, scale, band, sx0, sx1, top, MOB_ROW_HEIGHT as f32);
        }
        let kills = row
            .columns
            .first()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let killed_by = row
            .columns
            .get(1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        gui.draw_text(&row.label, (row_l + 2.0) * scale, top + scale, scale, WHITE);
        let l1 = mob_stat_line("stat_type.minecraft.killed", kills, &row.label, true);
        gui.draw_text(
            &l1,
            (row_l + 12.0) * scale,
            top + 10.0 * scale,
            scale,
            if kills > 0 {
                ROW_ALT
            } else {
                [96.0 / 255.0, 96.0 / 255.0, 96.0 / 255.0, 1.0]
            },
        );
        let l2 = mob_stat_line(
            "stat_type.minecraft.killed_by",
            killed_by,
            &row.label,
            false,
        );
        gui.draw_text(
            &l2,
            (row_l + 12.0) * scale,
            top + 19.0 * scale,
            scale,
            if killed_by > 0 {
                ROW_ALT
            } else {
                [96.0 / 255.0, 96.0 / 255.0, 96.0 / 255.0, 1.0]
            },
        );
    }
}

/// `AbstractSelectionList.getEntryAtPosition` pour une liste de largeur/hauteur
/// données, avec un décalage d'en-tête facultatif.
#[allow(clippy::too_many_arguments)]
fn hovered_rows(
    rows: &[&StatsEntryRow],
    row_width: i32,
    item_height: i32,
    gw: f32,
    gh: f32,
    scale: f32,
    scroll: f64,
    mouse: (f32, f32),
    header: f32,
) -> Option<usize> {
    let (mx, my) = (mouse.0 / scale, mouse.1 / scale);
    let gi = gw as i32;
    let k = (gi / 2 - row_width / 2) as f32;
    let j = (gi / 2 + row_width / 2) as f32;
    let sb = scrollbar_x(gw) as f32;
    if my < list_y0() as f32 || my > list_y1(gh) as f32 || mx < k || mx > j || mx >= sb {
        return None;
    }
    let i1 = my.floor() as i32 - list_y0() - 4 - header as i32 + scroll.max(0.0) as i32;
    if i1 < 0 {
        return None;
    }
    let idx = i1 / item_height;
    (idx >= 0 && (idx as usize) < rows.len()).then_some(idx as usize)
}

// ─────────────────────────────── Tests ──────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// Items/Mobs ne défilent que sur les lignes à compteur non nul.
    #[test]
    fn lignes_visibles_ignorent_les_compteurs_nuls() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stats = Statistics::new();
        let mut java = JavaStats::default();
        assert_eq!(visible_row_count_for_tab(1, &stats, Some(&java)), 0);
        assert_eq!(visible_row_count_for_tab(2, &stats, Some(&java)), 0);
        java.picked_up
            .insert("minecraft:stone".to_string(), 3);
        java.killed.insert("minecraft:zombie".to_string(), 1);
        assert_eq!(
            visible_row_count_for_tab(1, &stats, Some(&java)),
            1,
            "une seule ligne d'item non nulle"
        );
        assert_eq!(
            visible_row_count_for_tab(2, &stats, Some(&java)),
            1,
            "une seule ligne de mob non nulle"
        );
    }

    #[test]
    fn stats_layout_positions_320x240() {
        // Titre : drawCenteredString(..., width/2, 20).
        let l = stats_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 20.0);
        // Liste : y0 = 32, y1 = 240 − 64 = 176 → [0, 32, 320, 144].
        assert_eq!(l.list, [0.0, 32.0, 320.0, 144.0]);
        // Sélecteurs (80×20) à height − 52 : General/Items/Mobs.
        assert_eq!(l.general, [40.0, 188.0, 80.0, 20.0]);
        assert_eq!(l.items, [120.0, 188.0, 80.0, 20.0]);
        assert_eq!(l.mobs, [200.0, 188.0, 80.0, 20.0]);
        // Done (200×20) à height − 28.
        assert_eq!(l.done, [60.0, 212.0, 200.0, 20.0]);

        // Lignes : rowLeft = 320/2 − 108 = 52 ; rowTop(0) = 32 + 4 = 36 ; pas 10.
        assert_eq!(row_left(320.0), 52);
        assert_eq!(row_top(0.0, 0), 36);
        assert_eq!(row_top(0.0, 1), 46);
        assert_eq!(row_top(10.0, 1), 36);
        // Valeur alignée à droite sur rowLeft + 2 + 213 = 267.
        assert_eq!(row_left(320.0) + 215, 267);
        // y1 = 176 ; fenêtre interne = (176 − 32) − 4 = 140.
        assert_eq!(list_y1(240.0), 176);
        assert_eq!(max_scroll(20, 240.0), 60.0); // 20·10 − 140
        assert_eq!(max_scroll(5, 240.0), 0.0); // pas de débordement
        // Pas des onglets : Items 20 px, Mobs 36 px (`getMaxScroll` du Java).
        assert_eq!(max_scroll_for(20, 240.0, ITEM_ROW_HEIGHT), 260.0);
        assert_eq!(max_scroll_for(4, 240.0, MOB_ROW_HEIGHT), 4.0);
        assert_eq!(row_height(0), ITEM_HEIGHT);
        assert_eq!(row_height(1), ITEM_ROW_HEIGHT);
        assert_eq!(row_height(2), MOB_ROW_HEIGHT);
                                               // Scrollbar : width/2 + 124.
        assert_eq!(scrollbar_x(320.0), 284);

        // Échelle 2 : tous les rects doublent.
        let s2 = stats_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 40.0);
        assert_eq!(s2.list, [0.0, 64.0, 640.0, 288.0]);
        assert_eq!(s2.general, [80.0, 376.0, 160.0, 40.0]);
        assert_eq!(s2.done, [120.0, 424.0, 400.0, 40.0]);
    }

    /// Fond de l'écran : dégradé translucide depuis le jeu, dirt sinon.
    #[test]
    fn screen_background_selection() {
        assert_eq!(
            ScreenBackground::for_in_game(true),
            ScreenBackground::InGameGradient
        );
        assert_eq!(ScreenBackground::for_in_game(false), ScreenBackground::Dirt);
    }

    /// Items/Mobs sont désactivés quand leur source de stats est vide
    /// (`StatsScreen.initButtons`), sans changer la géométrie Vanilla.
    #[test]
    fn tab_enabled_tracks_java_and_native_data() {
        let mut native = Statistics::new();
        assert!(tab_enabled(0, &native, None), "General toujours actif");
        assert!(!tab_enabled(1, &native, None), "aucun item natif");
        assert!(!tab_enabled(2, &native, None), "aucun mob natif");
        assert_eq!(tabs_enabled(&native, None), [true, false, false]);

        native.add_pickup(1, 1);
        native.add_mob_kill(MobKind::Cow);
        assert!(tab_enabled(1, &native, None));
        assert!(tab_enabled(2, &native, None));

        // Monde Java : la source importée prime sur les compteurs natifs.
        let empty = JavaStats::default();
        assert!(tab_enabled(0, &native, Some(&empty)));
        assert!(!tab_enabled(1, &native, Some(&empty)));
        assert!(!tab_enabled(2, &native, Some(&empty)));

        let mut java = JavaStats::default();
        java.used.insert("minecraft:obsidian".to_string(), 19);
        assert!(tab_enabled(1, &native, Some(&java)));
        assert!(!tab_enabled(2, &native, Some(&java)));
        java.killed.insert("minecraft:zombie".to_string(), 2);
        assert!(tab_enabled(2, &native, Some(&java)));
        assert_eq!(tabs_enabled(&native, Some(&java)), [true, true, true]);

        // Compteurs nuls/négatifs : onglet désactivé (seuil `> 0` Vanilla).
        let mut zero = JavaStats::default();
        zero.used.insert("minecraft:obsidian".to_string(), 0);
        zero.killed.insert("minecraft:zombie".to_string(), -1);
        assert!(!tab_enabled(1, &native, Some(&zero)));
        assert!(!tab_enabled(2, &native, Some(&zero)));
    }

    /// `StatFormatter.TIME` : unités s/min/h/d/y, 2 décimales, seuils stricts.
    #[test]
    fn format_time_vanilla() {
        assert_eq!(format_time(0), "0.0 s");
        assert_eq!(format_time(20), "1.0 s");
        // 30 s exactement : seuil « > 0.5 min » non atteint → secondes.
        assert_eq!(format_time(20 * 30), "30.0 s");
        // 31 s → 0.52 min.
        assert_eq!(format_time(20 * 31), "0.52 m");
        // 60 s → 1.00 min (le seuil est 0.5, pas 1.0).
        assert_eq!(format_time(20 * 60), "1.00 m");
        assert_eq!(format_time(20 * 61), "1.02 m");
        // 1.2 h = 4320 s = 86400 ticks → « 1.20 h ».
        assert_eq!(format_time(20 * 4320), "1.20 h");
        // 1.5 j = 36 h = 129600 s → « 1.50 d ».
        assert_eq!(format_time(20 * 129_600), "1.50 d");
        // 2 ans = 730 j = 17520 h = 63 072 000 s → « 2.00 y ».
        assert_eq!(format_time(20 * 63_072_000), "2.00 y");
    }

    /// `StatFormatter.DISTANCE` : cm/m/km, seuils `> 0.5`, centimètres entiers.
    #[test]
    fn format_distance_vanilla() {
        assert_eq!(format_distance(0), "0 cm");
        assert_eq!(format_distance(50), "50 cm");
        // 51 cm → 0.51 m (seuil « > 0.5 m »).
        assert_eq!(format_distance(51), "0.51 m");
        assert_eq!(format_distance(100), "1.00 m");
        assert_eq!(format_distance(120), "1.20 m");
        // 1 km exactement → 1.00 km (seuil « > 0.5 km »).
        assert_eq!(format_distance(100_000), "1.00 km");
        assert_eq!(format_distance(120_000), "1.20 km");
    }

    /// `StatFormatter.DIVIDE_BY_TEN` (2 décimales) et `DEFAULT` (milliers).
    #[test]
    fn format_damage_and_integer() {
        assert_eq!(format_damage(0), "0.00");
        assert_eq!(format_damage(15), "1.50");
        assert_eq!(format_damage(1234), "123.40");
        assert_eq!(format_integer(0), "0");
        assert_eq!(format_integer(42), "42");
        assert_eq!(format_integer(1234), "1,234");
        assert_eq!(format_integer(1_234_567), "1,234,567");
        assert_eq!(
            stat_translation_key("minecraft:play_time"),
            "stat.minecraft.play_time"
        );
    }

    /// Onglet General : ~18 lignes `lang` (aucune clé brute), triées par libellé
    /// traduit (Vanilla 20w14a+), valeurs formatées.
    #[test]
    fn general_rows_labels_sorted_and_formatted() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut stats = Statistics::new();
        stats.play_ticks = 20 * 4320; // 1.20 h
        stats.walk_cm = 120_000; // 1.20 km
        stats.damage_dealt_tenths = 15; // 1.5
        stats.jumps = 7;

        let rows = general_rows(&stats);
        assert_eq!(rows.len(), GENERAL_STATS.len());

        // Libellés = traduction `lang` (les clés existent toutes dans en_us.json).
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert!(labels.contains(&"Time Played"), "{labels:?}");
        assert!(labels.contains(&"Number of Deaths"), "{labels:?}");
        assert!(labels.contains(&"Mob Kills"), "{labels:?}");
        assert!(labels.contains(&"Jumps"), "{labels:?}");
        assert!(labels.contains(&"Distance Walked"), "{labels:?}");
        assert!(labels.contains(&"Damage Dealt"), "{labels:?}");
        assert!(labels.contains(&"Times Crafted"), "{labels:?}");
        assert!(
            !labels.iter().any(|l| l.starts_with("stat.")),
            "clé brute affichée"
        );

        // Ordre alphabétique (tri Vanilla).
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        assert_eq!(labels, sorted);

        // Valeurs formatées Vanilla.
        let value = |label: &str| {
            rows.iter()
                .find(|r| r.label == label)
                .map(|r| r.value.clone())
                .unwrap()
        };
        assert_eq!(value("Time Played"), "1.20 h");
        assert_eq!(value("Distance Walked"), "1.20 km");
        assert_eq!(value("Damage Dealt"), "1.50");
        assert_eq!(value("Jumps"), "7");
        assert_eq!(value("Number of Deaths"), "0");

        // Toutes les lignes ont une clé de traduction réelle (hors « Times
        // Crafted », qui vient de `stat_type.minecraft.crafted`).
        for g in GENERAL_STATS.iter() {
            let key = g
                .label_key
                .map(str::to_string)
                .unwrap_or_else(|| stat_translation_key(g.id));
            assert!(lang(&key).len() > 0, "clé absente : {key}");
        }
    }

    /// Onglet Items : taille = registre (air exclu), tri alphabétique, compteurs
    /// par item (ramassage item pur / bloc, craft).
    #[test]
    fn item_rows_cover_registry_sorted_and_counted() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut stats = Statistics::new();
        // Charbon (item pur, id 762) ramassé 3 fois ; cobblestone (item/block)
        // 5 fois — les compteurs `picked_up` sont indexés par id d'item
        // (`items.json`), comme l'onglet Items.
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        assert!(
            crate::minecraft_data::id_by_name("coal").is_none(),
            "coal est un item pur"
        );
        stats.add_pickup(coal, 3);
        let cobble_item = crate::minecraft_data::item_id_by_name("cobblestone").unwrap() as u16;
        stats.add_pickup(cobble_item, 5);
        stats.add_craft(crate::world::chunk::BLOCK_CRAFTING_TABLE, 1);

        let rows = item_rows(&stats);
        assert_eq!(
            rows.len(),
            crate::minecraft_data::item_count() - 1,
            "air exclu"
        );
        assert!(!rows.iter().any(|r| r.label == "Air"));

        // Tri alphabétique.
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        let sorted = {
            let mut s = labels.clone();
            s.sort_unstable();
            s
        };
        assert_eq!(labels, sorted);

        let find = |label: &str| rows.iter().find(|r| r.label == label).unwrap();
        assert_eq!(find("Coal").value, "3");
        assert_eq!(find("Cobblestone").value, "5");
        assert_eq!(find("Crafting Table").value, "1");
        assert_eq!(find("Stone").value, "0", "0 si jamais obtenu");
        // Icône : bloc → registre de rendu (vide en test) ou item ; item pur → texture d'item.
        assert!(find("Coal")
            .icon
            .as_deref()
            .unwrap()
            .starts_with("minecraft_textures_item_"));
        // `ItemStatisticsList` ne dessine que les compteurs non nuls.
        assert!(find("Coal").nonzero);
        assert!(find("Cobblestone").nonzero);
        assert!(!find("Stone").nonzero, "0 → absent de la liste dessinée");
        assert_eq!(find("Coal").columns.len(), 6, "six colonnes Vanilla");
    }

    /// `Stats.ITEM_USED` natif : compteur par item, colonne « Utilisé »
    /// (index 3), valeur cumulée et onglet Items activé même par `used` seul.
    #[test]
    fn item_used_native_counter_and_column() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut stats = Statistics::new();
        let bow = crate::minecraft_data::item_id_by_name("bow").unwrap() as u16;
        stats.add_item_used(bow);
        stats.add_item_used(bow);
        assert_eq!(stats.used_items.get(&bow), Some(&2));
        assert!(tab_enabled(1, &stats, None), "used seul active Items");
        assert_eq!(visible_row_count_for_tab(1, &stats, None), 1);

        let rows = item_rows(&stats);
        let row = rows.iter().find(|r| r.label == "Bow").unwrap();
        assert_eq!(row.columns.len(), 6);
        assert_eq!(row.columns[3], "2", "colonne Utilisé");
        assert_eq!(row.value, "2", "valeur cumulée = picked + crafted + used");
        assert!(row.nonzero);

        // Cumul avec ramassage/craft et item de bloc (id d'item `items.json`).
        let stone = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        stats.add_item_used(stone);
        let rows = item_rows(&stats);
        let stone_row = rows.iter().find(|r| r.label == "Stone").unwrap();
        assert_eq!(stone_row.columns[3], "1");
        assert_eq!(stone_row.value, "1");
    }

    /// `minecraft:used` Java : aller-retour via l'écriture/lecture du JSON
    /// `stats/<uuid>.json` (`JavaStats`) et affichage dans la colonne Utilisé.
    #[test]
    fn java_used_serialisation_aller_retour() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mcrs_stats_used_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("dossier temporaire");
        let mut java = JavaStats::default();
        java.used.insert("minecraft:bow".to_string(), 4);
        java.used.insert("minecraft:flint_and_steel".to_string(), 1);
        let uuid = [1, 2, 3, 4];
        let written =
            crate::world::java_stats::write_stats(&dir, Some(uuid), &java).expect("write_stats");
        assert!(written.is_file(), "fichier stats écrit");
        let read = crate::world::java_stats::load_stats(&dir, Some(uuid)).expect("load_stats");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read, java);

        let rows = item_rows_java(&Statistics::new(), &read);
        let bow = rows.iter().find(|r| r.label == "Bow").unwrap();
        assert_eq!(bow.columns[3], "4", "colonne Utilisé Java");
        assert_eq!(bow.value, "4");
        let flint = rows
            .iter()
            .find(|r| r.label == "Flint and Steel")
            .unwrap();
        assert_eq!(flint.columns[3], "1");
    }

    /// `MobsStatisticsList` : seules les lignes non nulles sont dessinées ;
    /// deux compteurs Vanilla (killed / killed_by) sont exposés.
    #[test]
    fn mob_rows_flag_only_nonzero_as_vanilla() {
        let mut stats = Statistics::new();
        stats.mob_kills_by_kind.insert("minecraft:zombie", 2);
        let rows = mob_rows(&stats);
        let zombie = rows.iter().find(|r| r.label == "Zombie").unwrap();
        assert!(zombie.nonzero);
        assert_eq!(zombie.value, "2");
        assert_eq!(zombie.columns, vec!["2".to_string(), "0".to_string()]);
        let pig = rows.iter().find(|r| r.label == "Pig").unwrap();
        assert!(!pig.nonzero);
        assert_eq!(pig.columns, vec!["0".to_string(), "0".to_string()]);
    }

    /// Onglet Mobs : taille = registre, tri alphabétique, compteur de tués.
    #[test]
    fn mob_rows_sorted_and_counted() {
        let mut stats = Statistics::new();
        stats.add_mob_kill(MobKind::Zombie);
        stats.add_mob_kill(MobKind::Zombie);
        stats.add_mob_kill(MobKind::Cow);

        let rows = mob_rows(&stats);
        assert_eq!(rows.len(), MobKind::ALL.len());
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        let sorted = {
            let mut s = labels.clone();
            s.sort_unstable();
            s
        };
        assert_eq!(labels, sorted);
        // Registre complet 1.20.1 : premier/dernier noms anglais (`language.json`).
        assert_eq!(rows[0].label, "Allay");
        assert_eq!(rows.last().unwrap().label, "Zombified Piglin");
        let find = |label: &str| rows.iter().find(|r| r.label == label).unwrap();
        assert_eq!(find("Zombie").value, "2");
        assert_eq!(find("Cow").value, "1");
        assert_eq!(find("Pig").value, "0");
    }

    /// Compteurs : incréments unitaires (dégâts arrondis, distance par mode).
    #[test]
    fn counters_increment_and_round() {
        let mut s = Statistics::new();
        s.add_play_tick();
        s.add_play_tick();
        assert_eq!(s.play_ticks, 2);
        s.add_death();
        assert_eq!(s.deaths, 1);
        s.add_jump();
        assert_eq!(s.jumps, 1);
        s.add_sneak_tick();
        assert_eq!(s.sneak_ticks, 1);
        s.add_animal_bred();
        assert_eq!(s.animals_bred, 1);
        s.add_damage_dealt(2.34); // Math.round(23.4) = 23
        assert_eq!(s.damage_dealt_tenths, 23);
        s.add_damage_taken(0.75); // 7.5 → 8 (arrondi au plus proche, f32 exact)
        assert_eq!(s.damage_taken_tenths, 8);
        s.add_distance(150, MoveMode::Walk);
        s.add_distance(50, MoveMode::Sprint);
        s.add_distance(25, MoveMode::Swim);
        s.add_distance(75, MoveMode::Fly);
        s.add_distance(10, MoveMode::Crouch);
        assert_eq!(
            (s.walk_cm, s.sprint_cm, s.swim_cm, s.fly_cm, s.crouch_cm),
            (150, 50, 25, 75, 10)
        );
        s.add_interaction(Interaction::CraftingTable);
        s.add_interaction(Interaction::Furnace);
        s.add_interaction(Interaction::BlastFurnace);
        s.add_interaction(Interaction::Smoker);
        assert_eq!(
            (
                s.interact_with_crafting_table,
                s.interact_with_furnace,
                s.interact_with_blast_furnace,
                s.interact_with_smoker
            ),
            (1, 1, 1, 1)
        );
        s.add_mined();
        s.add_item_dropped();
        assert_eq!((s.blocks_mined, s.items_dropped), (1, 1));
    }

    /// Morts : seule la transition faux → vrai est comptée (`note_death`).
    #[test]
    fn death_note_transition() {
        let mut s = Statistics::new();
        assert!(!s.note_death(false));
        assert!(s.note_death(true));
        assert_eq!(s.deaths, 1);
        assert!(!s.note_death(true), "état stable : pas de recomptage");
        assert!(!s.note_death(false), "respawn");
        assert!(s.note_death(true), "2e mort");
        assert_eq!(s.deaths, 2);
    }

    /// Détection des crafts : le total (curseur + inventaire) de l'item résultat
    /// augmente de la quantité du résultat quand le slot est prélevé.
    #[test]
    fn craft_detector_counts_taken_results() {
        let table = crate::minecraft_data::id_by_name("crafting_table").unwrap_or(182);
        let mut s = Statistics::new();
        let mut inv_total = 0u64;
        let mut result: Option<ItemStack> = Some(ItemStack::new(table, 1));
        // Grille 2×2 de planches → table de craft.
        assert_eq!(
            s.observe_container(ContainerKind::Crafting, result, |_| inv_total),
            0
        );
        assert_eq!(s.items_crafted, 0, "résultat affiché ≠ craft");
        // Prélèvement : l'inventaire gagne 1 table.
        inv_total += 1;
        assert_eq!(
            s.observe_container(ContainerKind::Crafting, result, |_| inv_total),
            1
        );
        assert_eq!(s.items_crafted, 1);
        assert_eq!(s.crafted_items.get(&table).copied(), Some(1));
        // Deux prélèvements dans la même frame (résultat recalculé identique).
        inv_total += 2;
        assert_eq!(
            s.observe_container(ContainerKind::Crafting, result, |_| inv_total),
            2
        );
        assert_eq!(s.items_crafted, 3);
        // Résultat disparu (ingrédients épuisés) : plus de détection.
        result = None;
        assert_eq!(
            s.observe_container(ContainerKind::Crafting, result, |_| inv_total),
            0
        );
        // Changement de conteneur : l'observation précédente est invalidée.
        inv_total += 1;
        assert_eq!(
            s.observe_container(
                ContainerKind::PlayerInventory,
                Some(ItemStack::new(table, 1)),
                |_| inv_total
            ),
            0
        );

        // Item **pur** (bâton) : compté par id d'item dans la table dédiée.
        let stick = crate::minecraft_data::item_id_by_name("stick").unwrap_or(0) as u16;
        let stick_stack = ItemStack::new_item(stick, 4);
        let mut total = 0u64;
        assert_eq!(
            s.observe_container(ContainerKind::Crafting, Some(stick_stack), |_| total),
            0
        );
        total += 4;
        assert_eq!(
            s.observe_container(ContainerKind::Crafting, Some(stick_stack), |_| total),
            1
        );
        assert_eq!(s.crafted_items_pure.get(&stick).copied(), Some(4));
    }

    /// Onglet General Java : **uniquement** `minecraft:custom`, une ligne par
    /// statistique, sans en-tête de catégorie, triées par libellé traduit.
    #[test]
    fn java_general_rows_only_custom_sorted_without_headers() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stats = crate::world::java_stats::parse_stats(
            r#"{"stats":{
                "minecraft:custom":{
                    "minecraft:jump":14,
                    "minecraft:play_time":1803,
                    "minecraft:sprint_one_cm":3893
                },
                "minecraft:used":{"minecraft:obsidian":19,"minecraft:flint_and_steel":1},
                "minecraft:mined":{"minecraft:stone":3},
                "minecraft:crafted":{"minecraft:crafting_table":1},
                "minecraft:killed":{"minecraft:zombie":2}
            }}"#,
        )
        .expect("JSON valide");

        let rows = java_rows(&stats);
        // Une ligne par stat custom, aucun en-tête (ni « Custom » ni autre).
        assert_eq!(rows.len(), stats.custom.len());
        assert_eq!(java_row_count(&stats), stats.custom.len());
        assert!(rows.iter().all(|r| !r.header));
        assert!(!rows
            .iter()
            .any(|r| r.label == "Custom" || r.label == "Used"));

        let value = |label: &str| {
            rows.iter()
                .find(|r| r.label == label)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(value("Jumps"), "14");
        assert_eq!(value("Time Played"), "1.50 m");
        assert_eq!(value("Distance Sprinted"), "38.93 m");

        // Les catégories items/mobs ne fuitent plus dans General.
        for label in [
            "Obsidian",
            "Flint and Steel",
            "Stone",
            "Crafting Table",
            "Zombie",
        ] {
            assert!(
                !rows.iter().any(|r| r.label == label),
                "{label} dans General"
            );
        }

        // Ordre alphabétique Vanilla.
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        assert_eq!(labels, sorted);
        assert!(rows.iter().all(|r| !r.label.starts_with("stat.")));
    }

    /// Corpus Java réel : General ne contient que les stats custom, sans
    /// en-tête, avec `minecraft:jump = 14`.
    #[test]
    fn java_corpus_general_is_custom_only() {
        let dir = std::path::PathBuf::from("test_worlds/Minecraft_Rust");
        if !dir.join("stats").is_dir() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let uuid = [-88737165, -2120333825, -1281145790, 1309643132];
        let java = crate::world::java_stats::load_stats(&dir, Some(uuid)).expect("stats lisibles");
        let rows = java_rows(&java);
        assert_eq!(rows.len(), java.custom.len());
        assert_eq!(java_row_count(&java), java.custom.len());
        assert!(rows.iter().all(|r| !r.header));
        assert_eq!(
            rows.iter().find(|r| r.label == "Jumps").unwrap().value,
            "14"
        );
        // `used`/`picked_up` ne remontent plus dans General.
        assert!(!rows.iter().any(|r| r.label == "Obsidian"));
        assert!(!rows.iter().any(|r| r.label == "Flint and Steel"));
    }

    /// Onglet Items Java : compteurs issus de `picked_up`, `crafted`, `used`,
    /// `mined`, `broken` (ligne unique du port), 0 si absent.
    #[test]
    fn java_item_rows_fill_from_java_categories() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let java = crate::world::java_stats::parse_stats(
            r#"{"stats":{
                "minecraft:picked_up":{"minecraft:cobblestone":5},
                "minecraft:crafted":{"minecraft:crafting_table":1},
                "minecraft:used":{"minecraft:obsidian":19},
                "minecraft:mined":{"minecraft:cobblestone":2,"minecraft:stone":3},
                "minecraft:broken":{"minecraft:diamond_pickaxe":2}
            }}"#,
        )
        .expect("JSON valide");

        // Les compteurs natifs sont ignorés dès que Java est présent.
        let mut native = Statistics::new();
        let cobble = crate::minecraft_data::item_id_by_name("cobblestone").unwrap() as u16;
        native.add_pickup(cobble, 99);

        let rows = item_rows_java(&native, &java);
        assert_eq!(
            rows.len(),
            crate::minecraft_data::item_count() - 1,
            "air exclu"
        );
        assert!(!rows.iter().any(|r| r.label == "Air"));

        let value = |label: &str| {
            rows.iter()
                .find(|r| r.label == label)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(value("Cobblestone"), "7", "picked_up 5 + mined 2");
        assert_eq!(value("Crafting Table"), "1");
        assert_eq!(value("Obsidian"), "19");
        assert_eq!(value("Stone"), "3");
        assert_eq!(value("Diamond Pickaxe"), "2");
        assert_eq!(value("Dirt"), "0", "absent des stats Java");

        // Registre/tri inchangés par rapport à l'onglet natif.
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        assert_eq!(labels, sorted);

        // Stats Java vides : tout à 0 (pas de repli sur les compteurs natifs).
        let empty = item_rows_java(&native, &JavaStats::default());
        assert_eq!(
            empty
                .iter()
                .find(|r| r.label == "Cobblestone")
                .unwrap()
                .value,
            "0"
        );
    }

    /// Onglet Mobs Java : compteurs `killed` + `killed_by` (ligne unique du
    /// port), registre/tri inchangés, 0 si absent.
    #[test]
    fn java_mob_rows_fill_from_killed_categories() {
        let java = crate::world::java_stats::parse_stats(
            r#"{"stats":{
                "minecraft:killed":{"minecraft:zombie":2,"minecraft:cow":1},
                "minecraft:killed_by":{"minecraft:zombie":1,"minecraft:creeper":2}
            }}"#,
        )
        .expect("JSON valide");

        let rows = mob_rows_java(&Statistics::new(), &java);
        assert_eq!(rows.len(), MobKind::ALL.len());
        let value = |label: &str| {
            rows.iter()
                .find(|r| r.label == label)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(value("Zombie"), "3", "killed 2 + killed_by 1");
        assert_eq!(value("Cow"), "1");
        assert_eq!(value("Creeper"), "2");
        assert_eq!(value("Pig"), "0");

        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        assert_eq!(labels, sorted);
    }

    /// Sélection de la source (`rows_for_tab` / `row_count_for_tab`) : Java
    /// quand présent, compteurs natifs sinon.
    #[test]
    fn rows_for_tab_selects_java_or_native() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let java = crate::world::java_stats::parse_stats(
            r#"{"stats":{
                "minecraft:custom":{"minecraft:jump":14},
                "minecraft:used":{"minecraft:obsidian":19},
                "minecraft:killed":{"minecraft:zombie":2}
            }}"#,
        )
        .expect("JSON valide");
        let mut native = Statistics::new();
        native.jumps = 1;
        native.add_mob_kill(MobKind::Cow);

        // Java : les trois onglets lisent le fichier Java.
        assert_eq!(rows_for_tab(0, &native, Some(&java)), java_rows(&java));
        assert_eq!(
            rows_for_tab(1, &native, Some(&java)),
            item_rows_java(&native, &java)
        );
        assert_eq!(
            rows_for_tab(2, &native, Some(&java)),
            mob_rows_java(&native, &java)
        );
        assert_eq!(row_count_for_tab(0, Some(&java)), java.custom.len());
        assert_eq!(row_count_for_tab(1, Some(&java)), row_count(1));
        assert_eq!(row_count_for_tab(2, Some(&java)), row_count(2));

        // Natif : chemins historiques inchangés.
        assert_eq!(rows_for_tab(0, &native, None), general_rows(&native));
        assert_eq!(rows_for_tab(1, &native, None), item_rows(&native));
        assert_eq!(rows_for_tab(2, &native, None), mob_rows(&native));
        assert_eq!(row_count_for_tab(0, None), row_count(0));
        assert_eq!(
            rows_for_tab(0, &native, None)
                .iter()
                .find(|r| r.label == "Jumps")
                .unwrap()
                .value,
            "1"
        );
    }

    /// `StatFormatter` Vanilla appliqué aux stats Java (temps, distance,
    /// dégâts), avec le quirk des seuils strictement supérieurs à 0.5.
    #[test]
    fn java_stats_formatted_like_vanilla() {
        assert_eq!(java_stat_text("minecraft:play_time", 72020), "1.00 h");
        // 1 h pile : « 1.00 h » (seuil `hours > 0.5`).
        assert_eq!(java_stat_text("minecraft:play_time", 72000), "1.00 h");
        assert_eq!(
            java_stat_text("minecraft:total_world_time", 72020),
            "1.00 h"
        );
        assert_eq!(java_stat_text("minecraft:sneak_time", 20), "1.0 s");
        assert_eq!(java_stat_text("minecraft:walk_one_cm", 12345), "123.45 m");
        assert_eq!(java_stat_text("minecraft:damage_dealt", 15), "1.50");
        assert_eq!(java_stat_text("minecraft:damage_dealt_absorbed", 15), "1.50");
        assert_eq!(java_stat_text("minecraft:jump", 14), "14");
        // Valeur négative (fichier corrompu) : affichée telle quelle.
        assert_eq!(java_stat_text("minecraft:jump", -1), "-1");
    }

    /// Persistance native : `to_saved` / `from_saved` conservent tous les
    /// compteurs, les tables par item et par mob (y compris un nom inconnu).
    #[test]
    fn saved_statistics_roundtrip() {
        let mut stats = Statistics::new();
        stats.play_ticks = 4321;
        stats.deaths = 2;
        stats.mob_kills = 5;
        stats.player_kills = 1;
        stats.animals_bred = 3;
        stats.fish_caught = 4;
        stats.damage_dealt_tenths = 123;
        stats.damage_taken_tenths = 45;
        stats.tune_noteblock = 17;
        stats.play_noteblock = 31;
        stats.walk_cm = 1000;
        stats.crouch_cm = 20;
        stats.sprint_cm = 300;
        stats.swim_cm = 40;
        stats.fly_cm = 500;
        stats.jumps = 9;
        stats.sneak_ticks = 77;
        stats.interact_with_crafting_table = 6;
        stats.interact_with_furnace = 7;
        stats.interact_with_blast_furnace = 8;
        stats.interact_with_smoker = 9;
        stats.items_crafted = 10;
        stats.blocks_mined = 11;
        stats.items_picked = 12;
        stats.items_dropped = 13;
        stats.add_pickup(1, 7);
        stats.add_craft(2, 3);
        stats.add_craft_item(42, 4);
        stats.add_item_used(5);
        stats.add_mob_kill(MobKind::Zombie);
        stats
            .mob_kills_by_kind
            .insert("minecraft:future_mob", 6);

        let saved = stats.to_saved();
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedStatistics = serde_json::from_str(&json).unwrap();
        assert_eq!(back, saved);
        let restored = Statistics::from_saved(&back);
        assert_eq!(restored.to_saved(), saved);
        assert_eq!(
            restored.mob_kills_by_kind.get("minecraft:future_mob"),
            Some(&6)
        );
    }

    /// Statistiques d'interaction et d'action complétées (1.20.1) :
    /// incréments, lignes General associées et persistance `SavedStatistics`.
    #[test]
    fn statistiques_interactions_et_actions_completes() {
        let mut s = Statistics::new();
        for i in [
            Interaction::Anvil,
            Interaction::Beacon,
            Interaction::BrewingStand,
            Interaction::Campfire,
            Interaction::CartographyTable,
            Interaction::Grindstone,
            Interaction::Lectern,
            Interaction::Loom,
            Interaction::SmithingTable,
            Interaction::Stonecutter,
            Interaction::InspectDropper,
            Interaction::InspectHopper,
            Interaction::InspectDispenser,
            Interaction::OpenBarrel,
            Interaction::OpenChest,
            Interaction::OpenEnderChest,
            Interaction::OpenShulkerBox,
            Interaction::TriggerTrappedChest,
        ] {
            s.add_interaction(i);
        }
        assert_eq!(s.interact_with_anvil, 1);
        assert_eq!(s.interact_with_beacon, 1);
        assert_eq!(s.interact_with_brewingstand, 1);
        assert_eq!(s.interact_with_campfire, 1);
        assert_eq!(s.interact_with_cartography_table, 1);
        assert_eq!(s.interact_with_grindstone, 1);
        assert_eq!(s.interact_with_lectern, 1);
        assert_eq!(s.interact_with_loom, 1);
        assert_eq!(s.interact_with_smithing_table, 1);
        assert_eq!(s.interact_with_stonecutter, 1);
        assert_eq!(s.inspect_dropper, 1);
        assert_eq!(s.inspect_hopper, 1);
        assert_eq!(s.inspect_dispenser, 1);
        assert_eq!(s.open_barrel, 1);
        assert_eq!(s.open_chest, 1);
        assert_eq!(s.open_enderchest, 1);
        assert_eq!(s.open_shulker_box, 1);
        assert_eq!(s.trigger_trapped_chest, 1);
        s.add_fish_caught();
        s.add_play_record();
        s.add_sleep_in_bed();
        s.add_bell_ring();
        s.add_target_hit();
        s.add_eat_cake_slice();
        s.add_fill_cauldron();
        s.add_use_cauldron();
        s.add_clean_cauldron_item(CleanCauldronItem::Armor);
        s.add_clean_cauldron_item(CleanCauldronItem::Banner);
        s.add_clean_cauldron_item(CleanCauldronItem::ShulkerBox);
        s.add_pot_flower();
        s.add_talked_to_villager();
        s.add_traded_with_villager();
        s.add_enchant_item();
        s.add_raid_trigger();
        s.add_raid_win();
        assert_eq!(s.fish_caught, 1);
        assert_eq!(s.play_record, 1);
        assert_eq!(s.sleep_in_bed, 1);
        assert_eq!(s.bell_ring, 1);
        assert_eq!(s.target_hit, 1);
        assert_eq!(s.eat_cake_slice, 1);
        assert_eq!(s.fill_cauldron, 1);
        assert_eq!(s.use_cauldron, 1);
        assert_eq!((s.clean_armor, s.clean_banner, s.clean_shulker_box), (1, 1, 1));
        assert_eq!(s.pot_flower, 1);
        assert_eq!(s.talked_to_villager, 1);
        assert_eq!(s.traded_with_villager, 1);
        assert_eq!(s.enchant_item, 1);
        assert_eq!((s.raid_trigger, s.raid_win), (1, 1));
        let saved = s.to_saved();
        let back: crate::saves::SavedStatistics =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
        let restored = Statistics::from_saved(&back);
        assert_eq!(restored.to_saved(), saved);
    }
}
