// advancements.rs — Écran « Advancements » (portage 1.20.1 de
// `client/gui/screens/advancements/AdvancementsScreen.java`) avec les **vrais
// arbres d'advancements** chargés depuis `minecraft_data_json/advancements/**`
// (client.jar, cf. `minecraft_data::advancements`).
//
// Géométrie extraite du Java (unités GUI ; les rects renvoyés sont en pixels = GUI × scale) :
//   AdvancementsScreen.WINDOW_WIDTH  = 252
//   AdvancementsScreen.WINDOW_HEIGHT = 140
//   render(...)      : i = (width − 252) / 2 ; j = (height − 140) / 2   [divisions entières]
//                      → AUCUN « −30 » en 1.20.1 (vérifié : le décalage venait d'une supposition).
//   renderInside(...) : zone interne (i + 9, j + 18) de 234×113 remplie en noir (−16777216)
//                       quand aucun onglet n'est sélectionné, avec :
//                         `advancements.empty`      centré en (i + 9 + 117, j + 18 + 56 − 9/2)
//                         `advancements.sad_label`  centré en (i + 9 + 117, j + 18 + 113 − 9)
//                       (9/2 = 4 en division entière → y = j + 70 ; sad → j + 122).
//   renderWindow(...) : blit de `textures/gui/advancements/window.png` (252×140) en (i, j) ;
//                       titre `gui.advancements` en (i + 8, j + 6), couleur 4210752 (0x404040) ;
//                       les onglets ne sont dessinés que si `tabs.size() > 1`.
//   mouseClicked(...) : clic gauche → `AdvancementTabType.isMouseOver` (strictement intérieur).
//   keyPressed(...)   : touche `keyAdvancements` → fermeture (`setScreen(null)` + grab souris).
//
// Arbres (Vanilla 1.20.1) :
//   * `minecraft_data::advancements` parse les 1271 JSON et expose les 5 racines
//     d'onglets (story, adventure, husbandry, nether, end) — `recipes/root`
//     n'a pas de `display` et ne crée pas d'onglet ;
//   * `advancements/tree.rs` porte `TreeNodePosition` (Walker/Reingold–Tilford)
//     → `display.x` = profondeur, `display.y` = position flottante, puis
//     `AdvancementWidget` : pixel = (floor(x·28), floor(y·27)) ;
//   * rendu fidèle : fond d'onglet tuilé 16×16 (17×10 tuiles à partir de
//     `scroll % 16 − 16`, comme `drawContents`), liens parent→enfant noirs
//     (3 px) puis blancs (1 px) comme `AdvancementWidget.drawConnectivity`,
//     cadres `widgets.png` (u = frame 0/26/52, v = 128 obtenu / 154 non
//     obtenu), icônes 16×16 de l'atlas ;
//   * survol (`AdvancementWidget.drawHover`) : voile noir (alpha → 0.3),
//     boîte de description `blitNineSliced` (widgets.png, 200×26 à v = 52,
//     bord 10), barre de progression coupée obtenu (v = 0) / non obtenu
//     (v = 26) selon `floor(percent·largeur)`, cadre redessiné, texte de
//     progression `« j/i »` (requirements > 1) aligné à droite, titre tronqué
//     à 163 px (blanc, ombré), description découpée selon
//     `findOptimalLines` et colorée par `FrameType.getChatColor()` (vert
//     `0x55FF55` task/goal, violet `0xAA00AA` challenge), sans ombre ;
//     assets 1.20.1 vérifiés : il n'existe **pas** de `arrows.png` ni de
//     `frames.png` — les liaisons sont des `fill` (pas de sprite) et les cadres
//     sont dans `widgets.png` (cadres à v = 128 obtenu / 154 non obtenu,
//     barres de progression à v = 0 obtenu / 26 non obtenu, boîte de
//     description à v = 52). `tabs.png` n'est pas utilisé
//     (barre d'onglets moteur, inchangée).
//   * **état obtenu/non obtenu** : les cadres viennent des `java_advancements`
//     du joueur (`done` → `v = 128`, sinon `v = 154`) ; sans donnée Java, tous
//     les advancements sont « non obtenus » (cadres gris, barres bleues). Les
//     advancements `hidden` restent invisibles tant qu'ils ne sont pas obtenus
//     (Vanilla : `!hidden || progress.isDone()`), et occupent leur place dans le
//     layout — comme dans le jeu. Les identifiants Java absents du registre
//     Vanilla sont ignorés ; un advancement Vanilla absent vaut « non obtenu ».
//     L'état est global (tous onglets), comme la progression Vanilla.
//   * `recipes/*` (1161 advancements sans display) ne sont pas dessinés.
//
// Défilement (`AdvancementTab.scroll` / `AdvancementsScreen.mouseDragged`) :
//   * état par onglet (`scroll_x`, `scroll_y` centré initialement sur
//     `117 − (max_x + min_x)/2`, `56 − (max_y + min_y)/2`), bornes
//     `[−(max − 234), 0]` et `[−(max − 113), 0]`, seulement si le contenu
//     dépasse la fenêtre (porté dans `TabTree::scroll`) ;
//   * API : [`scroll_tab`] (glisser + molette, mêmes bornes), [`tab_scroll`],
//     [`reset_tab_view`]. Vanilla ne câble que le glisser
//     (`mouseDragged` → `AdvancementTab.scroll`) ; la molette est un ajout
//     moteur (mêmes bornes) demandé pour ce portage.
//
// Écarts assumés / ajouts du moteur (le reste est fidèle) :
//   * `advancements.screen.title` N'EXISTE PAS en 1.20.1 : le titre Vanilla est
//     `gui.advancements` = « Advancements » (vérifié dans assets/minecraft/lang/en_us.json).
//     Le moteur centre ce titre en (width/2, title_y = 8) quand la barre d'onglets est absente
//     (cas « aucun arbre ») ; avec ≥ 2 onglets, le titre est dessiné à la position Vanilla
//     (i + 8, j + 6) en gris, pour ne pas recouvrir les onglets qui occupent y = 0…24.
//   * Vanilla n'a PAS de bouton « Done » (fermeture par Échap / touche
//     Advancements) : `AdvancementsLayout.done` est un rect nul, conservé pour
//     l'API de clic (`click_misc/advancements.rs`).
//   * Onglets `AdvancementTabType` dessinés autour de la fenêtre 252×140
//     (`tabs.png`, sprites gauche/milieu/droite + icône de racine), pas de
//     barre `TabNavigationBar` moteur.
//   * Pas de scissor dans `GuiRenderer` : le contenu (fond, liens, nœuds) est
//     **découpé manuellement** au rect interne 234×113 (les tooltips, comme
//     Vanilla, ne sont pas coupés).
//   * Le paramètre `empty` de [`draw_advancements`] reste accepté (API app
//     inchangée) : il ne force le placeholder que si **aucune** donnée n'a été
//     chargée. Dès que `minecraft_data_json/advancements` est chargé, les
//     arbres s'affichent même avec `adv_empty = true` (le câblage app actuel
//     passe toujours `true` : le placeholder disparaît donc « tout seul »).
//   * La boîte de description du survol n'est pas vide : `widgets.png`
//     1.20.1 contient un cadre sombre de 200×26 à `v = 52` (pixels opaques
//     aux lignes 55…74), découpé en neuf par `blitNineSliced(…, 10, 200, 26,
//     0, 52)`. Elle est dessinée sous la barre de progression et le cadre,
//     comme `AdvancementWidget.drawHover`.
//   * `findOptimalLines` est approximé par un repli glouton aux espaces (un
//     mot plus large que la ligne n'est pas césuré) ; `TextComponent` ne porte
//     que le texte, pas les styles JSON (couleur/italique/gras) — la couleur
//     du frame est appliquée à toute la description, comme le style fusionné.
//   * Ordre des enfants trié par id (Vanilla : ordre de `HashMap` non
//     spécifié) ; défilement borné identique.
//
// Câblage (côté app) :
//   * `default_tabs()` → `advancements_layout(gw, gh, scale, &tabs)` à l'ouverture / resize ;
//   * état : `adv_tab: usize` (onglet actif), `adv_prev: GameState` (écran précédent),
//     `adv_empty: bool` (accepté mais sans effet quand les données sont chargées) ;
//   * clic gauche : `advancements::tab_at(&l, mx, my)` → `adv_tab = k` (sinon `hit(l.done)` →
//     `game_state = adv_prev`) ; Échap / touche Advancements → même retour ;
//   * glisser : `AdvancementsScreen.mouseDragged` (1er événement ignoré via
//     `isScrolling`) → `begin_drag` / `drag_by` / `end_drag` dans `app/events.rs`,
//     appelant `scroll_tab(root, dx, dy)` ; molette (ajout) →
//     `scroll_tab(root, 0, delta · 12.0)`.

mod tree;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::menu::draw_dirt_background;
use crate::minecraft_data::lang;
use crate::minecraft_data::{advancement_registry, texture_atlas_name};
use crate::render::gui::{GuiRenderer, WHITE};
use crate::world::java_stats::JavaAdvancement;

pub use tree::{pixel_x, pixel_y, Link, TabTree, WidgetNode};

// ─────────────────────────── Constantes Vanilla ──────────────────────────────

/// `AdvancementsScreen.WINDOW_WIDTH`.
pub const WINDOW_WIDTH: i32 = 252;
/// `AdvancementsScreen.WINDOW_HEIGHT`.
pub const WINDOW_HEIGHT: i32 = 140;
/// `AdvancementsScreen.WINDOW_INSIDE_X`.
pub const WINDOW_INSIDE_X: i32 = 9;
/// `AdvancementsScreen.WINDOW_INSIDE_Y`.
pub const WINDOW_INSIDE_Y: i32 = 18;
/// `AdvancementsScreen.WINDOW_INSIDE_WIDTH`.
pub const WINDOW_INSIDE_WIDTH: i32 = 234;
/// `AdvancementsScreen.WINDOW_INSIDE_HEIGHT`.
pub const WINDOW_INSIDE_HEIGHT: i32 = 113;
/// `TabNavigationBar.MAX_WIDTH`.
pub const TAB_MAX_WIDTH: i32 = 400;
/// `TabNavigationBar.MARGIN` (la barre vaut donc `min(400, width) − 2·MARGIN`).
pub const TAB_MARGIN: i32 = 14;
/// `TabNavigationBar.HEIGHT` / hauteur du sprite `TabButton`.
pub const TAB_HEIGHT: i32 = 24;
/// `TabButton.SELECTED_OFFSET` (décalage vertical du texte d'un onglet non sélectionné).
pub const TAB_SELECTED_OFFSET: f32 = 3.0;
/// Largeur du bouton « Done » ajouté par le moteur (150×20 comme les boutons Vanilla).
pub const DONE_WIDTH: i32 = 150;
/// Hauteur d'un bouton Vanilla.
pub const BUTTON_HEIGHT: i32 = 20;

/// `AdvancementWidget.BOX_WIDTH/HEIGHT` : cadre + icône d'un nœud.
pub const WIDGET_SIZE: f32 = 26.0;
/// Texture des widgets d'avancements (cadres, barres de progression).
pub const WIDGETS_ATLAS: &str = "minecraft_textures_gui_advancements_widgets";
/// `AdvancementWidgetType.UNOBTAINED` : `v = 128 + 1·26` (sans progression).
pub const FRAME_UNOBTAINED_V: f32 = 154.0;
/// `AdvancementWidgetType.OBTAINED` : `v = 128` (advancement obtenu).
pub const FRAME_OBTAINED_V: f32 = 128.0;
/// Barre de progression « non obtenue » (`widgets.png`, v = 26, 200×26).
pub const PROGRESS_BAR_V: f32 = 26.0;
/// Barre de progression « obtenue » (`widgets.png`, v = 0, 200×26).
pub const PROGRESS_BAR_DONE_V: f32 = 0.0;
/// Boîte de description du survol (`drawHover` : `blitNineSliced` 200×26 à
/// `v = 52`, bord 10) — `widgets.png` 1.20.1.
pub const DESC_BOX_V: f32 = 52.0;
pub const DESC_BOX_WIDTH: f32 = 200.0;
pub const DESC_BOX_HEIGHT: f32 = 26.0;
pub const DESC_BOX_SLICE: i32 = 10;
/// `AdvancementWidget.TITLE_MAX_WIDTH` : largeur de repli des descriptions.
pub const TITLE_MAX_WIDTH: f32 = 163.0;
/// Alpha maximal du voile de survol (`AdvancementTab.drawTooltips` : 0.3).
pub const FADE_MAX: f32 = 0.3;
/// Incrément/décrément du fondu par frame (`drawTooltips`).
pub const FADE_IN: f32 = 0.02;
pub const FADE_OUT: f32 = 0.04;

/// 0xFF000000 (remplissage intérieur / fond de la barre d'onglets).
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// 0xFFC6C6C6 : bordure claire de la fenêtre (`window.png`).
const FRAME: [f32; 4] = [198.0 / 255.0, 198.0 / 255.0, 198.0 / 255.0, 1.0];
/// 0xFF555555 : ombre intérieure de la fenêtre (`window.png`).
const FRAME_DARK: [f32; 4] = [85.0 / 255.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];
/// 4210752 = 0x404040 : couleur du titre Vanilla (`renderWindow`).
const TITLE_GRAY: [f32; 4] = [64.0 / 255.0, 64.0 / 255.0, 64.0 / 255.0, 1.0];
/// 0xFFAAAAAA (`-5592406`) : couleur passée à `drawString` pour la description
/// (`drawHover`) ; le style fusionné par le constructeur impose en réalité la
/// couleur du `FrameType` (voir [`frame_chat_color`]). Conservée pour les tests.
#[cfg(test)]
const TOOLTIP_DESC: [f32; 4] = [170.0 / 255.0, 170.0 / 255.0, 170.0 / 255.0, 1.0];
/// `ChatFormatting.GREEN` (`0x55FF55`) : `FrameType.TASK` / `GOAL`.
pub const FRAME_TASK_COLOR: [f32; 4] = [0x55 as f32 / 255.0, 0xFF as f32 / 255.0, 0x55 as f32 / 255.0, 1.0];
/// `ChatFormatting.DARK_PURPLE` (`0xAA00AA`) : `FrameType.CHALLENGE`.
pub const FRAME_CHALLENGE_COLOR: [f32; 4] = [0xAA as f32 / 255.0, 0x00 as f32 / 255.0, 0xAA as f32 / 255.0, 1.0];
/// Fond de repli quand la racine n'a pas de `background` : Vanilla blitte
/// `INTENTIONAL_MISSING_TEXTURE` ; le moteur utilise ce damier s'il est dans
/// l'atlas, sinon noir (jamais de panic).
const MISSING_TEXTURE_ATLAS: &str = "minecraft_textures_misc_unknown_server";

// ─────────────────────────────── Libellés ───────────────────────────────────

/// `FrameType.getChatColor()` appliqué à la description par
/// `ComponentUtils.mergeStyles(description, Style.EMPTY.withColor(...))`
/// (`AdvancementWidget` constructeur) : vert pour `task`/`goal`, violet foncé
/// pour `challenge`. `ChatFormatting` ne porte que le RVB ; l'alpha du texte
/// vient de la couleur de dessin.
pub fn frame_chat_color(frame: crate::minecraft_data::Frame) -> [f32; 4] {
    match frame {
        crate::minecraft_data::Frame::Challenge => FRAME_CHALLENGE_COLOR,
        _ => FRAME_TASK_COLOR,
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

/// Titre de l'écran : `gui.advancements` = « Advancements »
/// (`advancements.screen.title` n'existe pas en 1.20.1).
pub fn screen_title() -> &'static str {
    tr("gui.advancements", "Advancements")
}

/// Message « aucun arbre » : `advancements.empty`.
pub fn empty_label() -> &'static str {
    tr(
        "advancements.empty",
        "There doesn't seem to be anything here...",
    )
}

/// Message triste sous le précédent : `advancements.sad_label` = « :( ».
pub fn sad_label() -> &'static str {
    tr("advancements.sad_label", ":(")
}

/// Libellé du bouton « Done » (`gui.done`).
pub fn done_label() -> &'static str {
    tr("gui.done", "Done")
}

/// Repli anglais d'un titre de racine (si la langue n'est pas chargée).
fn root_fallback_label(root: &str) -> &'static str {
    match root {
        "story/root" => "Minecraft",
        "adventure/root" => "Adventure",
        "husbandry/root" => "Husbandry",
        "nether/root" => "Nether",
        "end/root" => "The End",
        _ => "Advancements",
    }
}

/// Onglets Vanilla, dans l'ordre d'affichage attendu. Chaque entrée est le
/// **titre de l'advancement racine** (résolu via `language.json` : « Minecraft »,
/// « Adventure », « Husbandry », « Nether », « The End » en 1.20.1).
///
/// Dès que les données du client.jar sont chargées, les libellés viennent des
/// vrais titres des racines (même ordre canonique) ; sinon repli anglais figé.
pub fn default_tabs() -> Vec<&'static str> {
    static LABELS: OnceLock<Vec<&'static str>> = OnceLock::new();
    LABELS
        .get_or_init(|| {
            let reg = advancement_registry();
            if reg.tabs().is_empty() {
                vec![
                    root_fallback_label("story/root"),
                    root_fallback_label("adventure/root"),
                    root_fallback_label("husbandry/root"),
                    root_fallback_label("nether/root"),
                    root_fallback_label("end/root"),
                ]
            } else {
                reg.tabs()
                    .iter()
                    .map(|root| {
                        let display = reg.get(root).and_then(|d| d.display.as_ref());
                        let label = match display {
                            // Titre traduisible : la langue peut ne pas être
                            // chargée → repli anglais (jamais la clé brute).
                            Some(d) => match d.title.key() {
                                Some(key) => {
                                    let t = lang(key);
                                    if t.is_empty() {
                                        root_fallback_label(root).to_string()
                                    } else {
                                        t.to_string()
                                    }
                                }
                                None => {
                                    let t = d.title.resolve();
                                    if t.is_empty() {
                                        root_fallback_label(root).to_string()
                                    } else {
                                        t
                                    }
                                }
                            },
                            None => root_fallback_label(root).to_string(),
                        };
                        &*Box::leak(label.into_boxed_str())
                    })
                    .collect()
            }
        })
        .clone()
}

/// Libellé affiché d'un onglet : la clé passée est traduite si possible, sinon prise
/// telle quelle (permet de passer directement « Minecraft », …).
fn tab_label(name: &str) -> String {
    let t = lang(name);
    if t.is_empty() {
        name.to_string()
    } else {
        t.to_string()
    }
}

// ─────────────────── État « obtenu » d'un monde Java ────────────────────────

/// Identifiant Vanilla d'un advancement Java : le registre local est indexé
/// sans namespace (`story/form_obsidian`), le fichier Java utilise
/// `minecraft:story/form_obsidian`.
fn vanilla_id(java_id: &str) -> &str {
    java_id.strip_prefix("minecraft:").unwrap_or(java_id)
}

/// État « obtenu » des advancements d'un joueur Java, indexé par identifiant
/// Vanilla (sans namespace). Les entrées inconnues du registre sont conservées
/// ici mais ignorées au rendu (l'écran ne connaît que les advancements
/// Vanilla) ; les advancements Vanilla absents valent « non obtenu ».
pub fn java_done_set(java: &[JavaAdvancement]) -> HashMap<String, bool> {
    java.iter()
        .map(|advancement| (vanilla_id(&advancement.id).to_string(), advancement.done))
        .collect()
}

/// `true` si l'advancement Vanilla est marqué `done` par le joueur Java.
fn java_done(done: &HashMap<String, bool>, id: &str) -> bool {
    done.get(id).copied().unwrap_or(false)
}

// ─────────────────── Progression runtime (critères / déclencheurs) ───────────
//
// Modèle : pour chaque advancement Vanilla (id sans namespace), les **noms de
// critères déjà validés**. Les `conditions` sont relues telles quelles dans les
// JSON du registre et évaluées par [`condition_matches`] ; le nom du critère
// n'est jamais utilisé comme heuristique.
//
// Déclencheurs **portés** (données 1.20.1) :
//   * `inventory_changed` : `ItemPredicate` complet (`items`/`tag`, `count`,
//     `durability`, `nbt`, `potion`, `enchantments`, `stored_enchantments`
//     pour les livres enchantés du moteur), `slots`
//     (`occupied`/`full`/`empty`) ; multi-items avec l'inventaire complet ;
//   * `consume_item` : `item` (pile complète quand `finish_eating` la fournit) ;
//   * `player_killed_entity` / `entity_killed_player` : `entity`
//     (`ContextAwarePredicate`) et `killing_blow` (`DamageSourcePredicate` :
//     `tags`, `direct_entity`, `source_entity`) ; `EntityPredicate` complet
//     quand l'instantané (`EntitySnapshot`/`EntitySnapshotFull`) et la source
//     de dégâts (`DamageSourceSnapshot`) les portent ; l'appel app actuel
//     n'envoie que le nom du type pour les créatures tuées ;
//   * `placed_block` : `block_state_property` (bloc + `properties`) et
//     `any_of`/`all_of`/`location_check` (voisinage immédiat fourni par
//     `BlockContext`, NBT de block entity du bloc posé et des voisins via
//     `block_nbt_in`) ;
//   * `enter_block` : `block` + `state` (`StatePropertiesPredicate`) ;
//   * `location` : `player[].predicate` (`position`, `dimension`, `biome`,
//     `structure`, `light`, `block` dont `state` et `nbt` de block entity,
//     `fluid` dont tags, `smokey`, `stepping_on`, `equipment`, `flags`, …)
//     via l'instantané de joueur du tick (`PlayerLocated`) ou étendu
//     (`PlayerLocatedFull` : `effects`, `type_specific`, `vehicle`,
//     `passenger`, `targeted_entity`, `team`) ;
//   * `effects_changed` : `effects` (`MobEffectsPredicate`) et `source`
//     (`EntityPredicate`), déclenché par `App::add/remove/clear_player_effect`
//     (`ServerPlayer.onEffectAdded/onEffectRemoved`) avec `source` absent
//     (les effets de commande/nourriture n'ont pas d'entité source) ;
//   * `changed_dimension` : `to` et `from` (le `from` seulement si l'événement
//     porte la dimension d'origine ; le voyage de portail actuel ne la fournit
//     pas encore) ;
//   * `villager_trade` : `item` et `player` (aucun advancement Vanilla 1.20.1
//     n'utilise `player`) ;
//   * `recipe_unlocked` : `recipe`, alimenté par `App::sync_recipe_unlocked_advancements`
//     depuis le livre de recettes ;
//   * `tick` : chaque tick joueur ;
//   * `impossible` : ne se déclenche jamais (commande uniquement) ;
//   * plus les déclencheurs déjà branchés : `enchanted_item`,
//     `hero_of_the_village` (conditions vides).
//
// Prédicats portés (référence `advancements/critereon/` 1.20.1) :
//   * `EntityPredicate` : `type` (ids + tags d'entité de
//     `EntityTypeTagsProvider` : `#minecraft:raiders`, `#minecraft:arrows`…),
//     `distance`, `location`, `stepping_on`, `effects` (`MobEffectsPredicate` :
//     `amplifier`/`duration`/`ambient`/`visible`), `nbt`, `flags` (les cinq
//     drapeaux 1.20.1 : `is_on_fire`, `is_sneaking`, `is_sprinting`,
//     `is_swimming`, `is_baby` ; `is_on_ground`/`is_flying` n'existent pas
//     dans cette version), `equipment`, `type_specific` (`LighthingBoltPredicate`,
//     `FishingHookPredicate`, `PlayerPredicate` complet — `level`, `gamemode`,
//     `stats`, `recipes`, `advancements`, `looking_at` —, `SlimePredicate` et
//     les variantes `cat`/`frog`/`axolotl`/`boat`/`fox`/`mooshroom`/
//     `painting`/`rabbit`/`horse`/`llama`/`villager`/`parrot`/`tropical_fish`),
//     `vehicle`, `passenger`, `targeted_entity`, `team` ;
//   * `BlockPredicate` (`blocks`, `tag`, `state`, `nbt` comparé au NBT de block
//     entity fourni par `LocationSnapshot.block_nbt`), `FluidPredicate`
//     (`fluid`, tags `water`/`lava` de `FluidTagsProvider`, `state`),
//     `LocationPredicate` (`position`, `dimension`, `biome`, `structure`,
//     `light`, `block`, `fluid`, `smokey`), `ItemPredicate` (`items`/`tag`,
//     `count`, `durability`, `nbt`, `potion`, `enchantments`,
//     `stored_enchantments`), `DamageSourcePredicate` (`tags` via
//     `DamageTypeTagsProvider`, `direct_entity`, `source_entity`).
//
// Écarts / limites (aucun faux positif ; un prédicat dont la donnée requise
// est `None` rend faux) :
//   * `EntitySnapshot` reste l'instantané historique (littéraux externes de
//     `app/gameplay.rs`, `app/mobs.rs`) ; les champs étendus sont portés par
//     `EntitySnapshotFull` et les variantes `AdvancementTrigger::PlayerLocatedFull`
//     / `EntityKilledFull`, câblées par `app/gameplay.rs` (tick du joueur et
//     coup mortel par le joueur ; `PlayerLocated`/`EntityKilled(String)`
//     restent appelés pour les déclencheurs simples depuis `app/mobs.rs` ;
//     `ItemConsumedSnapshot` est appelé par la consommation) ;
//   * `LocationSnapshot.block_nbt` est rempli au tick par `app/gameplay.rs`
//     (`block_nbt_in` = `saveWithFullMetadata`), mais un block entity non
//     stocké par le moteur (ex. block entity non instancié) reste absent ;
//   * les variantes historiques `PlayerLocated`/`EntityKilled` ne portent pas
//     `effects`/`type_specific`/`vehicle`/`passenger`/`targeted_entity`/`team`
//     (ces champs passent par les variantes `*Full`) ;
//   * `LocationPredicate.structure` 1.20.1 est une `ResourceKey<Structure>`
//     exacte : `LocationPredicate.fromJson` n'accepte pas de tag `#…` (ni de
//     tag de biome) dans cette version — vérifié dans la source Java ; les
//     structures/biomes Vanilla sont résolus par `structure_key_at` /
//     `biome_key_at` ;
//   * les tables de tags (`EntityTypeTags`, `FluidTags`, `DamageTypeTags`)
//     sont recopiées localement des générateurs de données 1.20.1
//     (`EntityTypeTagsProvider`, `FluidTagsProvider`, `DamageTypeTagsProvider`) ;
//   * `ItemMeta.enchantments` ne distingue pas `StoredEnchantments` : pour
//     `enchanted_book`, la liste est exposée à `enchantments` et
//     `stored_enchantments` ; les autres items ne voient `stored_enchantments`
//     que s'il est vide/null ;
//   * `PlayerPredicate.advancements` vérifie l'existence de l'advancement et
//     des critères dans le registre Vanilla local ; `looking_at` suppose le
//     raycast 100 blocs + ligne de vue déjà résolus par l'appelant ;
//   * les autres `CriterionTrigger` hors liste (`tame_animal`, `bred_animals`,
//     `using_item`, `lightning_strike`…) ne sont pas déclenchés.
//
// L'état « done » est recalculé avec les `requirements` Vanilla : chaque
// groupe est un OU, tous les groupes sont requis. Un `done` importé de Java
// reste vrai même si ses critères ne sont pas tous listés (fichiers Java
// anciens/partiels). Quand un advancement devient `done`, sa chaîne de parents
// est marquée obtenue (les enfants Vanilla ne s'affichent qu'avec leur parent).

/// Une pile d'inventaire complète pour `ItemPredicate` (équivalent
/// `ItemStack.matches(ItemPredicate)` : identité, compteur, durabilité, tag).
/// `item` est sans namespace (`apple`, `minecraft` retiré).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemSnapshot {
    pub item: String,
    pub count: u32,
    pub damage: u16,
    /// `ItemStack.getMaxDamage()` (0 pour un item non endommageable).
    pub max_damage: u16,
    /// `ItemStack.getTag()` : métadonnées connues du moteur (`ItemMeta`).
    pub meta: Option<crate::minecraft_data::ItemMeta>,
}

/// Instantané d'inventaire pour `inventory_changed` (portage de
/// `InventoryChangeTrigger.trigger(ServerPlayer, Inventory, ItemStack)`) :
/// noms d'items uniques, piles complètes, plus les compteurs
/// `occupied/full/empty` lus par les prédicats `slots`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InventorySnapshot {
    /// Noms d'items sans namespace présents dans l'inventaire (dédupliqués).
    pub items: Vec<String>,
    /// Piles complètes (une par emplacement non vide), pour `count`,
    /// `durability`, `nbt`, `potion` et les enchantements.
    pub stacks: Vec<ItemSnapshot>,
    /// Emplacements non vides.
    pub occupied: u32,
    /// Emplacements dont la pile atteint `getMaxStackSize()`.
    pub full: u32,
    /// Emplacements vides.
    pub empty: u32,
}

/// Déclencheur de progression, indépendant de l'UI. Chaque variante correspond
/// exactement à un `CriterionTrigger` Vanilla et transporte les données dont
/// ses prédicats ont besoin.
#[derive(Debug, Clone, PartialEq)]
pub enum AdvancementTrigger {
    /// `minecraft:inventory_changed` : pile qui vient d'entrer (ramassage,
    /// craft, cuisson…). Sert aux critères à **un seul** `ItemPredicate`.
    InventoryChanged(String),
    /// `minecraft:inventory_changed` avec l'inventaire complet : nécessaire aux
    /// critères multi-items (`froglights`, `netherite_armor`) et `slots`.
    InventorySnapshot(InventorySnapshot),
    /// `minecraft:placed_block` (bloc posé : plant_seed…).
    BlockPlaced(String),
    /// `minecraft:placed_block` avec l'état exact du bloc posé (propriétés
    /// `block_state_property.properties`).
    BlockPlacedState { block: String, state: u16 },
    /// `minecraft:placed_block` avec le voisinage immédiat (conditions
    /// `any_of`/`all_of`/`location_check` à décalage).
    BlockPlacedContext(Box<BlockContext>),
    /// `minecraft:enter_block` (bloc dans lequel le joueur se trouve).
    EnterBlock(String),
    /// `minecraft:enter_block` avec l'état exact (propriétés `state`).
    EnterBlockState { block: String, state: u16 },
    /// `minecraft:player_killed_entity` (nom d'entité sans namespace).
    EntityKilled(String),
    /// `minecraft:player_killed_entity` avec les données disponibles de
    /// l'entité tuée (prédicats `distance`/`location`/`equipment`/`flags`…).
    EntityKilledSnapshot(Box<EntitySnapshot>),
    /// `minecraft:player_killed_entity` avec l'entité tuée complète
    /// (`effects`/`type_specific`/`vehicle`/`passenger`/`targeted_entity`/
    /// `team`) et la source des dégâts du coup fatal (`killing_blow`).
    EntityKilledFull {
        entity: Box<EntitySnapshotFull>,
        damage_source: Option<Box<DamageSourceSnapshot>>,
    },
    /// `minecraft:entity_killed_player` (mort du joueur).
    PlayerDied,
    /// `minecraft:changed_dimension` (`minecraft:the_nether`, …).
    DimensionChanged(String),
    /// `minecraft:changed_dimension` avec la dimension d'origine (prédicat
    /// `from`).
    DimensionChangedFrom { from: String, to: String },
    /// `minecraft:consume_item` (nourriture / lait).
    ItemConsumed(String),
    /// `minecraft:consume_item` avec la pile complète consommée.
    ItemConsumedSnapshot(ItemSnapshot),
    /// `minecraft:location` (position et dimension exactes).
    Location {
        x: f64,
        y: f64,
        z: f64,
        dimension: String,
    },
    /// `minecraft:location` avec l'instantané complet du joueur (biome,
    /// structure, lumière, bloc, fluide, équipement, drapeaux).
    PlayerLocated(Box<EntitySnapshot>),
    /// `minecraft:location` avec l'instantané complet étendu du joueur
    /// (`effects`/`type_specific`/`vehicle`/`passenger`/`targeted_entity`/
    /// `team` en plus de [`PlayerLocated`]).
    PlayerLocatedFull(Box<EntitySnapshotFull>),
    /// `minecraft:effects_changed` : effets actifs du joueur et entité source
    /// (`source`, ex. l'axolotl qui soigne le joueur).
    EffectsChanged {
        effects: Vec<ActiveEffectSnapshot>,
        source: Option<Box<EntitySnapshotFull>>,
    },
    /// `minecraft:tick` (`PlayerTrigger`, déclenché chaque tick joueur).
    Tick,
    /// `minecraft:enchanted_item` (table d'enchantement, enclume).
    ItemEnchanted(String),
    /// `minecraft:villager_trade`.
    VillagerTraded(String),
    /// `minecraft:villager_trade` avec le joueur et la pile échangée.
    VillagerTradedSnapshot {
        player: Box<EntitySnapshot>,
        item: ItemSnapshot,
    },
    /// `minecraft:recipe_unlocked` (`ServerRecipeBook`).
    RecipeUnlocked(String),
    /// Victoire de raid (`hero_of_the_village`).
    RaidVictory,
    /// `minecraft:item_used_on_block` (`ItemUsedOnLocationTrigger`, conditions
    /// `location` : `location_check`, `match_tool`…).
    ItemUsedOnBlock {
        location: Box<LocationSnapshot>,
        item: ItemSnapshot,
        /// Voisinage optionnel (décalages de `location_check`).
        context: Option<Box<BlockContext>>,
    },
    /// `minecraft:allay_drop_item_on_block` (même prédicat `location`).
    AllayDropItemOnBlock {
        location: Box<LocationSnapshot>,
        item: ItemSnapshot,
    },
    /// `minecraft:filled_bucket` (`BucketItem`/`Bucketable`).
    FilledBucket(ItemSnapshot),
    /// `minecraft:player_interacted_with_entity`.
    PlayerInteractedWithEntity {
        item: ItemSnapshot,
        entity: Box<EntitySnapshotFull>,
        player: Box<EntitySnapshotFull>,
    },
    /// `minecraft:using_item` (`ServerPlayer.updateUsingItem`).
    UsingItem {
        item: ItemSnapshot,
        player: Box<EntitySnapshotFull>,
    },
    /// `minecraft:tame_animal`.
    TameAnimal(Box<EntitySnapshotFull>),
    /// `minecraft:bred_animals` (`parent`/`partner` échangeables, `child`).
    BredAnimals {
        parent: Box<EntitySnapshotFull>,
        partner: Box<EntitySnapshotFull>,
        child: Option<Box<EntitySnapshotFull>>,
    },
    /// `minecraft:recipe_crafted` (`recipe_id` + `ingredients`).
    RecipeCrafted {
        recipe: String,
        ingredients: Vec<ItemSnapshot>,
    },
    /// `minecraft:player_generates_container_loot` (`loot_table`).
    ContainerLoot(String),
    /// `minecraft:fishing_rod_hooked` (`rod`, `entity`, `item`).
    FishingRodHooked {
        rod: ItemSnapshot,
        entity: Box<EntitySnapshotFull>,
        hooked_item: Option<ItemSnapshot>,
        loot: Vec<ItemSnapshot>,
    },
    /// `minecraft:shot_crossbow`.
    ShotCrossbow(ItemSnapshot),
    /// `minecraft:killed_by_crossbow` (`victims`, `unique_entity_types`).
    KilledByCrossbow(Vec<EntitySnapshotFull>),
    /// `minecraft:channeled_lightning` (`victims`).
    ChanneledLightning(Vec<EntitySnapshotFull>),
    /// `minecraft:target_hit` (`projectile`, `signal_strength`).
    TargetHit {
        projectile: Box<EntitySnapshotFull>,
        signal_strength: i32,
    },
    /// `minecraft:used_totem`.
    UsedTotem(ItemSnapshot),
    /// `minecraft:cured_zombie_villager`.
    CuredZombieVillager {
        zombie: Box<EntitySnapshotFull>,
        villager: Box<EntitySnapshotFull>,
    },
    /// `minecraft:brewed_potion` (`potion` optionnel).
    BrewedPotion { potion: Option<String> },
    /// `minecraft:item_durability_changed` (`item`, `durability`, `delta`).
    ItemDurabilityChanged {
        item: ItemSnapshot,
        /// `ItemStack.getDamageValue()` avant l'usure.
        old_damage: u16,
        /// `newDamage` passé à `ItemDurabilityTrigger.trigger`.
        new_damage: u16,
        player: Option<Box<EntitySnapshotFull>>,
    },
    /// `minecraft:started_riding` (`player`).
    StartRiding { player: Box<EntitySnapshotFull> },
    /// `minecraft:bee_nest_destroyed`.
    BeeNestDestroyed {
        block: String,
        item: ItemSnapshot,
        num_bees_inside: i32,
    },
    /// `minecraft:summoned_entity`.
    SummonedEntity(Box<EntitySnapshotFull>),
    /// `minecraft:player_hurt_entity` (`damage`, `entity`).
    PlayerHurtEntity {
        entity: Box<EntitySnapshotFull>,
        damage_source: Box<DamageSourceSnapshot>,
        dealt: f32,
        taken: f32,
        blocked: bool,
    },
    /// `minecraft:entity_hurt_player` (`damage`).
    EntityHurtPlayer {
        damage_source: Box<DamageSourceSnapshot>,
        dealt: f32,
        taken: f32,
        blocked: bool,
    },
    /// `minecraft:construct_beacon` (`level`).
    ConstructBeacon(i32),
    /// `minecraft:nether_travel` (`start_position`, `distance`).
    NetherTravel {
        start: Box<LocationSnapshot>,
        end: Box<LocationSnapshot>,
    },
    /// `minecraft:fall_from_height` (`distance`, `start_position`, `player`).
    FallFromHeight {
        start: Box<LocationSnapshot>,
        player: Box<EntitySnapshotFull>,
    },
    /// `minecraft:levitation` (`distance`, `duration`).
    Levitation {
        start: (f64, f64, f64),
        end: (f64, f64, f64),
        duration: i32,
    },
    /// `minecraft:lightning_strike` (`lightning`, `bystander`).
    LightningStrike {
        lightning: Box<EntitySnapshotFull>,
        bystanders: Vec<EntitySnapshotFull>,
    },
    /// `minecraft:thrown_item_picked_up_by_player` : `item` + entité contexte
    /// (`entity`, lanceur/allay) ; le joueur ramasseur sert de prédicat
    /// générique `player`.
    ThrownItemPickedUpByPlayer {
        item: ItemSnapshot,
        thrower: Option<Box<EntitySnapshotFull>>,
        player: Option<Box<EntitySnapshotFull>>,
    },
    /// `minecraft:thrown_item_picked_up_by_entity` : le `player` est le lanceur
    /// (générique), `entity` l'entité qui ramasse.
    ThrownItemPickedUpByEntity {
        item: ItemSnapshot,
        entity: Box<EntitySnapshotFull>,
        player: Option<Box<EntitySnapshotFull>>,
    },
    /// `minecraft:kill_mob_near_sculk_catalyst` (`KilledTrigger`).
    KillMobNearSculkCatalyst {
        entity: Option<Box<EntitySnapshotFull>>,
        damage_source: Option<Box<DamageSourceSnapshot>>,
    },
    /// `minecraft:avoid_vibration` (`PlayerTrigger`).
    AvoidVibration,
    /// `minecraft:slept_in_bed` (`PlayerTrigger`).
    SleptInBed,
    /// `minecraft:slide_down_block`.
    SlideDownBlock { block: String, state: u16 },
    /// `minecraft:used_ender_eye` (`distance`, comparé au carré Vanilla).
    UsedEnderEye { distance_sqr: f64 },
    /// `minecraft:ride_entity_in_lava` (`distance`, `player`).
    RideEntityInLava {
        start: Box<LocationSnapshot>,
        player: Box<EntitySnapshotFull>,
    },
    /// `minecraft:impossible` : ne se déclenche jamais par le gameplay (seule
    /// la commande `/advancement grant` peut le valider), comme Vanilla.
    Impossible,
}

/// Instantané d'une position pour `LocationPredicate` (le moteur ne modélise
/// que les champs disponibles, les autres restent `None`).
#[derive(Debug, Clone, PartialEq)]
pub struct LocationSnapshot {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub dimension: String,
    /// `Biome` à la position (`minecraft:plains`), si connu.
    pub biome: Option<String>,
    /// `Structure` à la position (`bastion_remnant`, `fortress`…), si connue.
    pub structure: Option<String>,
    /// `getMaxLocalRawBrightness` : max lumière ciel/bloc. L'assombrissement
    /// du ciel (heure/météo) n'est pas modélisé par le moteur.
    pub light: Option<i32>,
    /// Bloc à la position (`stone`, …).
    pub block: Option<String>,
    /// État de bloc à la position (propriétés `state`).
    pub block_state: Option<u16>,
    /// Fluide à la position (`water`/`lava`), waterlogging compris.
    pub fluid: Option<String>,
    /// État de bloc portant le fluide (les `FluidState` Vanilla n'ont pas de
    /// représentation propre dans le moteur) ; sert aux propriétés `state`.
    pub fluid_state: Option<u16>,
    /// `CampfireBlock.isSmokeyPos`.
    pub smokey: Option<bool>,
    /// `BlockEntity.saveWithFullMetadata()` : NBT de la block entity à la
    /// position, pour `BlockPredicate.nbt` (`None` ⇒ tout `nbt` non nul faux).
    pub block_nbt: Option<mc_anvil::nbt::Tag>,
}

impl Default for LocationSnapshot {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            dimension: "minecraft:overworld".to_string(),
            biome: None,
            structure: None,
            light: None,
            block: None,
            block_state: None,
            fluid: None,
            fluid_state: None,
            smokey: None,
            block_nbt: None,
        }
    }
}

/// Bloc posé + voisinage immédiat (décalages relatifs en blocs) et NBT de
/// block entity (`BlockInWorld.getEntity().saveWithFullMetadata()`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockContext {
    pub block: String,
    pub state: u16,
    /// `(dx, dy, dz, bloc, état)` pour les voisins disponibles.
    pub neighbors: Vec<(i32, i32, i32, String, u16)>,
    /// NBT (`saveWithFullMetadata`) du block entity du bloc central, si présent.
    pub nbt: Option<mc_anvil::nbt::Tag>,
    /// NBT des voisins : `(dx, dy, dz, nbt)` pour ceux qui ont un block entity.
    pub neighbor_nbt: Vec<(i32, i32, i32, mc_anvil::nbt::Tag)>,
}

impl BlockContext {
    /// Bloc/état à un décalage relatif (`offsetX/Y/Z` de `location_check`).
    pub fn at(&self, dx: i32, dy: i32, dz: i32) -> Option<(&str, u16)> {
        if dx == 0 && dy == 0 && dz == 0 {
            return Some((&self.block, self.state));
        }
        self.neighbors
            .iter()
            .find(|(x, y, z, _, _)| *x == dx && *y == dy && *z == dz)
            .map(|(_, _, _, block, state)| (block.as_str(), *state))
    }

    /// NBT de block entity au décalage relatif (`None` si absent).
    pub fn nbt_at(&self, dx: i32, dy: i32, dz: i32) -> Option<&mc_anvil::nbt::Tag> {
        if dx == 0 && dy == 0 && dz == 0 {
            return self.nbt.as_ref();
        }
        self.neighbor_nbt
            .iter()
            .find(|(x, y, z, _)| *x == dx && *y == dy && *z == dz)
            .map(|(_, _, _, tag)| tag)
    }
}

/// Équipement d'une entité (`EntityEquipmentPredicate` : six slots).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EquipmentSnapshot {
    pub head: Option<ItemSnapshot>,
    pub chest: Option<ItemSnapshot>,
    pub legs: Option<ItemSnapshot>,
    pub feet: Option<ItemSnapshot>,
    pub mainhand: Option<ItemSnapshot>,
    pub offhand: Option<ItemSnapshot>,
}

/// `EntityFlagsPredicate` : les cinq drapeaux de 1.20.1
/// (`is_on_fire`, `is_sneaking`, `is_sprinting`, `is_swimming`, `is_baby`) ;
/// `is_on_ground`/`is_flying` n'existent pas dans cette version (vérifié dans
/// `EntityFlagsPredicate.java`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityFlagsSnapshot {
    pub on_fire: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub swimming: bool,
    pub baby: bool,
}

/// Instantané d'entité pour `EntityPredicate`. Les champs non renseignés
/// (`None`) rendent faux les prédicats correspondants (jamais de faux positif).
///
/// Les littéraux externes (`src/app/gameplay.rs`) construisent cette structure
/// champ par champ : les champs supplémentaires de `EntityPredicate`
/// (`effects`, `type_specific`, `vehicle`, `passenger`, `targeted_entity`,
/// `team`) sont portés par [`EntitySnapshotFull`], sans casser cette API.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntitySnapshot {
    /// Type d'entité sans namespace (`zombie`, `player`…).
    pub kind: String,
    pub location: Option<LocationSnapshot>,
    pub stepping_on: Option<LocationSnapshot>,
    pub equipment: Option<EquipmentSnapshot>,
    pub flags: Option<EntityFlagsSnapshot>,
    /// Position de référence pour `DistancePredicate` (position du joueur) ;
    /// `None` rend faux tout prédicat `distance`.
    pub reference: Option<(f64, f64, f64)>,
    /// Tag NBT de l'entité (`NbtPredicate`), si disponible.
    pub nbt: Option<mc_anvil::nbt::Tag>,
}

/// `MobEffectInstance` actif (1.20.1) pour `MobEffectsPredicate` : entrée de
/// `LivingEntity.getActiveEffectsMap()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveEffectSnapshot {
    /// Identifiant d'effet (`speed`, `minecraft:speed` accepté).
    pub effect: String,
    /// `MobEffectInstance.getAmplifier()` (0 = niveau I).
    pub amplifier: i32,
    /// `MobEffectInstance.getDuration()`.
    pub duration: i32,
    /// `MobEffectInstance.isAmbient()`.
    pub ambient: bool,
    /// `MobEffectInstance.isVisible()`.
    pub visible: bool,
}

/// `LightningBolt` pour `LighthingBoltPredicate` : `getBlocksSetOnFire()` et
/// entités foudroyées (`getHitEntities()`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LightningBoltSnapshot {
    pub blocks_set_on_fire: i32,
    pub entity_struck: Vec<EntitySnapshotFull>,
}

/// Valeur d'une statistique joueur (`StatsCounter.getValue(Stat)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerStatSnapshot {
    /// Type de stat (`minecraft:custom`, `minecraft:mined`…).
    pub stat_type: String,
    /// Valeur (`minecraft:jump`, `minecraft:stone`…).
    pub stat: String,
    pub value: i32,
}

/// Progression d'un advancement pour `PlayerPredicate.advancements` :
/// équivalent de `AdvancementProgress` (`isDone()` + `getCriterion(name)`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdvancementProgressSnapshot {
    pub done: bool,
    /// Critères validés (`CriterionProgress.isDone() == true`).
    pub done_criteria: BTreeSet<String>,
}

/// Instantané de joueur pour `PlayerPredicate` (`type_specific.type = player`).
/// Les champs `None` (données non fournies) rendent faux les prédicats
/// correspondants (jamais de faux positif).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerPredicateSnapshot {
    /// `ServerPlayer.experienceLevel`.
    pub level: Option<i32>,
    /// `GameType.getName()` (`survival`, `creative`, `adventure`, `spectator`).
    pub game_mode: Option<String>,
    /// `StatsCounter` : `Some(liste)` fournit les stats connues ; une stat
    /// absente de la liste vaut `0` (comme `StatsCounter.getValue`).
    pub stats: Option<Vec<PlayerStatSnapshot>>,
    /// Recettes connues (`RecipeBook.contains`). `Some(empty)` = livre vide.
    pub recipes: Option<BTreeSet<String>>,
    /// Progression des advancements connus ; une advancement absent de la table
    /// a la progression par défaut (non obtenue, aucun critère validé), comme
    /// `PlayerAdvancements.getOrStartProgress`.
    pub advancements: Option<BTreeMap<String, AdvancementProgressSnapshot>>,
    /// Entité visée par le regard (raycast 100 blocs + ligne de vue vérifiés
    /// par l'appelant), déjà résolue.
    pub looking_at: Option<Box<EntitySnapshotFull>>,
}

/// `EntitySubPredicate` (`type_specific`) : chaque variante correspond au type
/// du registre `EntitySubPredicate.Types` (1.20.1) et porte la donnée lue par
/// le sous-prédicat Java.
#[derive(Debug, Clone, PartialEq)]
pub enum EntitySubPredicateSnapshot {
    /// `LighthingBoltPredicate`.
    Lightning(LightningBoltSnapshot),
    /// `FishingHookPredicate` (`FishingHook.isOpenWaterFishing()`).
    FishingHook { in_open_water: bool },
    /// `PlayerPredicate` (`ServerPlayer`).
    Player(Box<PlayerPredicateSnapshot>),
    /// `SlimePredicate` (`Slime.getSize()`, y compris magma cube).
    Slime { size: i32 },
    /// `EntityVariantPredicate` : variantes des entités à variante.
    Cat { variant: String },
    Frog { variant: String },
    Axolotl { variant: String },
    Boat { variant: String },
    Fox { variant: String },
    Mooshroom { variant: String },
    Painting { variant: String },
    Rabbit { variant: String },
    Horse { variant: String },
    Llama { variant: String },
    Villager { variant: String },
    Parrot { variant: String },
    TropicalFish { variant: String },
}

/// `EntitySnapshot` complet pour `EntityPredicate` : ajoute les champs absents
/// de [`EntitySnapshot`] (`effects`, `type_specific`, `vehicle`, `passenger`,
/// `targeted_entity`, `team`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntitySnapshotFull {
    pub base: EntitySnapshot,
    /// `LivingEntity.getActiveEffectsMap()` (effets actifs).
    pub effects: Option<Vec<ActiveEffectSnapshot>>,
    /// Sous-prédicat `type_specific`.
    pub sub_predicate: Option<EntitySubPredicateSnapshot>,
    /// `Entity.getVehicle()` (entité montée).
    pub vehicle: Option<Box<EntitySnapshotFull>>,
    /// `Entity.getPassengers()`.
    pub passengers: Vec<Box<EntitySnapshotFull>>,
    /// `Mob.getTarget()` (cible d'un mob).
    pub targeted_entity: Option<Box<EntitySnapshotFull>>,
    /// `Entity.getTeam().getName()`.
    pub team: Option<String>,
}

impl EntitySnapshotFull {
    /// Enveloppe un [`EntitySnapshot`] sans données étendues.
    pub fn new(base: EntitySnapshot) -> Self {
        Self {
            base,
            ..Self::default()
        }
    }
}

impl From<EntitySnapshot> for EntitySnapshotFull {
    fn from(base: EntitySnapshot) -> Self {
        Self::new(base)
    }
}

/// Source de dégâts pour `DamageSourcePredicate` (`killing_blow`, `damage.type`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DamageSourceSnapshot {
    /// Identifiant de `DamageType` (`arrow`, `minecraft:player_attack`…),
    /// résolu par la table locale `DamageTypeTagsProvider` 1.20.1. `None` ⇒
    /// tout prédicat `tags` faux.
    pub damage_type: Option<String>,
    /// `DamageSource.getDirectEntity()` (flèche, trident…).
    pub direct_entity: Option<Box<EntitySnapshotFull>>,
    /// `DamageSource.getEntity()` (entité causative).
    pub source_entity: Option<Box<EntitySnapshotFull>>,
}

/// Un critère Vanilla tel que sérialisé dans les JSON : son advancement, son
/// nom, son `trigger` et son objet `conditions` **complet**. C'est la source
/// des prédicats (le registre ne conserve que les noms de critères).
#[derive(Debug, Clone)]
struct CriterionDef {
    advancement: String,
    criterion: String,
    trigger: String,
    conditions: serde_json::Value,
}

/// Index `trigger → critères`, chargé une fois depuis les JSON du registre.
/// Aucun prédicat n'est réinventé : `conditions` est celui du fichier Vanilla.
fn criteria_by_trigger() -> &'static HashMap<String, Vec<CriterionDef>> {
    static INDEX: OnceLock<HashMap<String, Vec<CriterionDef>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let registry = advancement_registry();
        let mut out: HashMap<String, Vec<CriterionDef>> = HashMap::new();
        for def in registry.iter() {
            let path = std::path::Path::new(crate::minecraft_data::ADVANCEMENTS_DIR)
                .join(format!("{}.json", def.id));
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            let Some(criteria) = json.get("criteria").and_then(|v| v.as_object()) else {
                continue;
            };
            for (name, value) in criteria {
                let Some(trigger) = value.get("trigger").and_then(|v| v.as_str()) else {
                    continue;
                };
                let trigger = trigger.strip_prefix("minecraft:").unwrap_or(trigger);
                out.entry(trigger.to_string()).or_default().push(CriterionDef {
                    advancement: def.id.clone(),
                    criterion: name.clone(),
                    trigger: trigger.to_string(),
                    conditions: value
                        .get("conditions")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null),
                });
            }
        }
        out
    })
}

/// Identifiant d'advancement Vanilla (sans namespace) accepté par l'API.
fn canonical_id(id: &str) -> &str {
    vanilla_id(id)
}

/// Date au format Vanilla (`"2026-10-20 19:13:54 +0200"`), en UTC.
fn vanilla_timestamp_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} +0000",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Conversion jours depuis l'époque → (année, mois, jour), algorithme de
/// Howard Hinnant (proleptique grégorien, identique à `chrono` en UTC).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Progression runtime d'un joueur : `done` + critères validés par advancement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdvancementProgress {
    done: BTreeSet<String>,
    criteria: BTreeMap<String, BTreeSet<String>>,
}

impl AdvancementProgress {
    /// Charge l'état initial depuis les advancements Java (ids `minecraft:…`).
    /// Les ids inconnus du registre Vanilla sont ignorés (comme à l'écran).
    pub fn from_java(java: &[JavaAdvancement]) -> Self {
        let registry = advancement_registry();
        let mut progress = Self::default();
        for advancement in java {
            let id = canonical_id(&advancement.id);
            if registry.get(id).is_none() {
                continue;
            }
            if advancement.done {
                progress.done.insert(id.to_string());
            }
            if !advancement.criteria.is_empty() {
                progress
                    .criteria
                    .entry(id.to_string())
                    .or_default()
                    .extend(advancement.criteria.keys().cloned());
            }
        }
        progress
    }

    /// `true` si l'advancement est obtenu (id avec ou sans `minecraft:`).
    pub fn is_done(&self, id: &str) -> bool {
        self.done.contains(canonical_id(id))
    }

    /// Critères validés d'un advancement (vide si aucun).
    pub fn criteria_done(&self, id: &str) -> Option<&BTreeSet<String>> {
        self.criteria.get(canonical_id(id))
    }

    /// `Advancement.getMaxCriteraRequired()` : nombre de groupes
    /// `requirements` (1 dans le cas AND, N pour un advancement à plusieurs
    /// étapes). C'est la réserve de largeur du texte `« j/i »`.
    pub fn max_criteria_required(&self, id: &str) -> usize {
        advancement_registry()
            .get(canonical_id(id))
            .map(|def| def.requirements.len())
            .unwrap_or(0)
    }

    /// Nombre de groupes `requirements` satisfaits (un groupe est un OU).
    fn completed_requirements(&self, id: &str) -> usize {
        let Some(def) = advancement_registry().get(canonical_id(id)) else {
            return 0;
        };
        let empty = BTreeSet::new();
        let done = self.criteria.get(canonical_id(id)).unwrap_or(&empty);
        def.requirements
            .iter()
            .filter(|group| group.iter().any(|criterion| done.contains(criterion)))
            .count()
    }

    /// `AdvancementProgress.getPercent()` : groupes satisfaits / groupes
    /// requis. Un `done` importé de Java vaut 1.0 même si ses critères sont
    /// partiels (fichiers anciens), pour rester cohérent avec le cadre
    /// « obtenu » (`FRAME_OBTAINED_V`).
    pub fn percent(&self, id: &str) -> f32 {
        if self.is_done(id) {
            return 1.0;
        }
        let total = self.max_criteria_required(id);
        if total == 0 {
            0.0
        } else {
            self.completed_requirements(id) as f32 / total as f32
        }
    }

    /// `AdvancementProgress.getProgressText()` : `« j/i »` si l'advancement
    /// exige plus d'un groupe, `None` sinon (y compris pour un advancement
    /// sans critère).
    pub fn progress_text(&self, id: &str) -> Option<String> {
        let def = advancement_registry().get(canonical_id(id))?;
        if def.criteria.is_empty() || def.requirements.len() <= 1 {
            return None;
        }
        // Un `done` importé sans tous ses critères (fichiers anciens/partiels)
        // affiche `i/i`, cohérent avec le cadre « obtenu ».
        let completed = if self.is_done(id) {
            def.requirements.len()
        } else {
            self.completed_requirements(id)
        };
        Some(format!("{}/{}", completed, def.requirements.len()))
    }

    /// Nombre d'advancements obtenus.
    pub fn done_count(&self) -> usize {
        self.done.len()
    }

    /// Ids Vanilla obtenus, triés.
    pub fn done_ids(&self) -> impl Iterator<Item = &str> {
        self.done.iter().map(String::as_str)
    }

    /// `PlayerAdvancements.award` : évalue **les prédicats Vanilla** des
    /// critères du même `trigger`, valide ceux qui correspondent, recalcule
    /// `done` avec `requirements` et marque les parents (implicites). Renvoie
    /// `true` si un critère ou un `done` a changé (idempotent).
    pub fn apply(&mut self, trigger: &AdvancementTrigger) -> bool {
        let (trigger_type, event) = trigger.event();
        let Some(defs) = criteria_by_trigger().get(trigger_type) else {
            return false;
        };
        let mut changed = false;
        for def in defs {
            if condition_matches(&def.trigger, &def.conditions, &event) {
                changed |= self.grant_criterion(&def.advancement, &def.criterion);
            }
        }
        changed
    }

    fn grant_criterion(&mut self, advancement: &str, criterion: &str) -> bool {
        let inserted = self
            .criteria
            .entry(advancement.to_string())
            .or_default()
            .insert(criterion.to_string());
        let mut changed = inserted;
        if !self.done.contains(advancement) {
            let met = advancement_registry()
                .get(advancement)
                .map(|def| requirements_met(def, &self.criteria[advancement]))
                .unwrap_or(false);
            if met {
                self.done.insert(advancement.to_string());
                // Vanilla affiche un enfant seulement si son parent est obtenu :
                // la chaîne de parents est donc implicitement obtenue.
                self.mark_ancestors(advancement);
                changed = true;
            }
        }
        changed
    }

    /// Marque `done` toute la chaîne `parent` (implicite).
    fn mark_ancestors(&mut self, id: &str) {
        let mut parent = advancement_registry()
            .get(id)
            .and_then(|def| def.parent.clone());
        while let Some(current) = parent {
            self.done.insert(current.clone());
            parent = advancement_registry()
                .get(&current)
                .and_then(|def| def.parent.clone());
        }
    }

    /// Recopie l'état runtime dans la liste Java (`worlds.java_advancements`) :
    /// `done` mis à jour, critères ajoutés (dates Java existantes conservées),
    /// nouveaux advancements insérés, liste triée par id.
    pub fn sync_to_java(&self, java: &mut Vec<JavaAdvancement>) {
        let now = vanilla_timestamp_now();
        let mut ids: BTreeSet<&str> = self.criteria.keys().map(String::as_str).collect();
        ids.extend(self.done.iter().map(String::as_str));
        for id in ids {
            let position = java.iter().position(|entry| canonical_id(&entry.id) == id);
            let index = match position {
                Some(index) => index,
                None => {
                    java.push(JavaAdvancement {
                        id: format!("minecraft:{id}"),
                        done: false,
                        criteria: BTreeMap::new(),
                    });
                    java.len() - 1
                }
            };
            let entry = &mut java[index];
            if self.done.contains(id) {
                entry.done = true;
            }
            if let Some(criteria) = self.criteria.get(id) {
                for criterion in criteria {
                    entry
                        .criteria
                        .entry(criterion.clone())
                        .or_insert_with(|| now.clone());
                }
            }
        }
        java.sort_by(|a, b| a.id.cmp(&b.id));
    }
}

/// `requirements` Vanilla : chaque groupe est un OU, tous requis. Sans
/// `requirements`, chaque critère est son propre groupe (AND).
fn requirements_met(def: &crate::minecraft_data::AdvancementDef, done: &BTreeSet<String>) -> bool {
    if def.requirements.is_empty() {
        !def.criteria.is_empty()
            && def
                .criteria
                .iter()
                .all(|criterion| done.contains(criterion))
    } else {
        def.requirements
            .iter()
            .all(|group| group.iter().any(|criterion| done.contains(criterion)))
    }
}

impl AdvancementTrigger {
    /// Type de déclencheur Vanilla + données d'événement pour les prédicats.
    fn event(&self) -> (&'static str, EventData<'_>) {
        let mut event = EventData::default();
        let trigger = match self {
            AdvancementTrigger::InventoryChanged(item) => {
                event.item = Some(item);
                "inventory_changed"
            }
            AdvancementTrigger::InventorySnapshot(inventory) => {
                event.inventory = Some(inventory);
                "inventory_changed"
            }
            AdvancementTrigger::BlockPlaced(block) => {
                event.block = Some(block);
                "placed_block"
            }
            AdvancementTrigger::BlockPlacedState { block, state } => {
                event.block = Some(block);
                event.block_state = Some(*state);
                "placed_block"
            }
            AdvancementTrigger::BlockPlacedContext(context) => {
                event.block = Some(context.block.as_str());
                event.block_state = Some(context.state);
                event.block_context = Some(context);
                "placed_block"
            }
            AdvancementTrigger::EnterBlock(block) => {
                event.block = Some(block);
                "enter_block"
            }
            AdvancementTrigger::EnterBlockState { block, state } => {
                event.block = Some(block);
                event.block_state = Some(*state);
                "enter_block"
            }
            AdvancementTrigger::EntityKilled(entity) => {
                event.entity = Some(entity);
                "player_killed_entity"
            }
            AdvancementTrigger::EntityKilledSnapshot(snapshot) => {
                event.entity = Some(snapshot.kind.as_str());
                event.entity_snapshot = Some(snapshot);
                "player_killed_entity"
            }
            AdvancementTrigger::EntityKilledFull {
                entity,
                damage_source,
            } => {
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.damage_source = damage_source.as_deref();
                "player_killed_entity"
            }
            AdvancementTrigger::PlayerDied => "entity_killed_player",
            AdvancementTrigger::DimensionChanged(dimension) => {
                event.dimension = Some(dimension);
                "changed_dimension"
            }
            AdvancementTrigger::DimensionChangedFrom { from, to } => {
                event.from_dimension = Some(from);
                event.dimension = Some(to);
                "changed_dimension"
            }
            AdvancementTrigger::ItemConsumed(item) => {
                event.item = Some(item);
                "consume_item"
            }
            AdvancementTrigger::ItemConsumedSnapshot(item) => {
                event.item = Some(item.item.as_str());
                event.item_snapshot = Some(item);
                "consume_item"
            }
            AdvancementTrigger::Location {
                x,
                y,
                z,
                dimension,
            } => {
                event.location = Some((*x, *y, *z));
                event.dimension = Some(dimension);
                "location"
            }
            AdvancementTrigger::PlayerLocated(snapshot) => {
                event.entity = Some(snapshot.kind.as_str());
                event.entity_snapshot = Some(snapshot);
                if let Some(location) = &snapshot.location {
                    event.location = Some((location.x, location.y, location.z));
                    event.dimension = Some(location.dimension.as_str());
                    event.location_snapshot = Some(location);
                }
                "location"
            }
            AdvancementTrigger::PlayerLocatedFull(snapshot) => {
                event.entity = Some(snapshot.base.kind.as_str());
                event.entity_snapshot = Some(&snapshot.base);
                event.full_entity_snapshot = Some(snapshot.as_ref());
                event.player_snapshot = Some(snapshot.as_ref());
                if let Some(location) = &snapshot.base.location {
                    event.location = Some((location.x, location.y, location.z));
                    event.dimension = Some(location.dimension.as_str());
                    event.location_snapshot = Some(location);
                }
                "location"
            }
            AdvancementTrigger::EffectsChanged { effects, source } => {
                event.effects = Some(effects.as_slice());
                event.source_snapshot = source.as_deref();
                "effects_changed"
            }
            AdvancementTrigger::Tick => "tick",
            AdvancementTrigger::ItemEnchanted(_) => "enchanted_item",
            AdvancementTrigger::VillagerTraded(_) => "villager_trade",
            AdvancementTrigger::VillagerTradedSnapshot { player, item } => {
                event.item = Some(item.item.as_str());
                event.item_snapshot = Some(item);
                event.entity_snapshot = Some(player);
                "villager_trade"
            }
            AdvancementTrigger::RecipeUnlocked(recipe) => {
                event.recipe = Some(recipe);
                "recipe_unlocked"
            }
            AdvancementTrigger::RaidVictory => "hero_of_the_village",
            AdvancementTrigger::ItemUsedOnBlock {
                location,
                item,
                context,
            } => {
                event.item_snapshot = Some(item);
                event.location_snapshot = Some(location);
                event.payload = TriggerPayload::ItemUsedOnLocation {
                    location,
                    item,
                    context: context.as_deref(),
                };
                "item_used_on_block"
            }
            AdvancementTrigger::AllayDropItemOnBlock { location, item } => {
                event.item_snapshot = Some(item);
                event.location_snapshot = Some(location);
                event.payload = TriggerPayload::ItemUsedOnLocation {
                    location,
                    item,
                    context: None,
                };
                "allay_drop_item_on_block"
            }
            AdvancementTrigger::FilledBucket(item) => {
                event.item_snapshot = Some(item);
                event.payload = TriggerPayload::Item(item);
                "filled_bucket"
            }
            AdvancementTrigger::PlayerInteractedWithEntity {
                item,
                entity,
                player,
            } => {
                event.item_snapshot = Some(item);
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.player_snapshot = Some(player.as_ref());
                event.payload = TriggerPayload::PlayerInteractedWithEntity { item, entity };
                "player_interacted_with_entity"
            }
            AdvancementTrigger::UsingItem { item, player } => {
                event.item_snapshot = Some(item);
                event.player_snapshot = Some(player.as_ref());
                event.payload = TriggerPayload::UsingItem { item, player };
                "using_item"
            }
            AdvancementTrigger::TameAnimal(entity) => {
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.payload = TriggerPayload::TameAnimal(entity);
                "tame_animal"
            }
            AdvancementTrigger::BredAnimals {
                parent,
                partner,
                child,
            } => {
                event.payload = TriggerPayload::BredAnimals {
                    parent,
                    partner,
                    child: child.as_deref(),
                };
                "bred_animals"
            }
            AdvancementTrigger::RecipeCrafted { recipe, ingredients } => {
                event.recipe = Some(recipe);
                event.payload = TriggerPayload::RecipeCrafted {
                    recipe,
                    ingredients,
                };
                "recipe_crafted"
            }
            AdvancementTrigger::ContainerLoot(loot_table) => {
                event.payload = TriggerPayload::ContainerLoot(loot_table);
                "player_generates_container_loot"
            }
            AdvancementTrigger::FishingRodHooked {
                rod,
                entity,
                hooked_item,
                loot,
            } => {
                event.item_snapshot = Some(rod);
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.payload = TriggerPayload::FishingRodHooked {
                    rod,
                    entity,
                    hooked_item: hooked_item.as_ref(),
                    loot,
                };
                "fishing_rod_hooked"
            }
            AdvancementTrigger::ShotCrossbow(item) => {
                event.item_snapshot = Some(item);
                event.payload = TriggerPayload::Item(item);
                "shot_crossbow"
            }
            AdvancementTrigger::KilledByCrossbow(victims) => {
                event.payload = TriggerPayload::KilledByCrossbow(victims);
                "killed_by_crossbow"
            }
            AdvancementTrigger::ChanneledLightning(victims) => {
                event.payload = TriggerPayload::Entities(victims);
                "channeled_lightning"
            }
            AdvancementTrigger::TargetHit {
                projectile,
                signal_strength,
            } => {
                event.entity = Some(projectile.base.kind.as_str());
                event.entity_snapshot = Some(&projectile.base);
                event.full_entity_snapshot = Some(projectile.as_ref());
                event.payload = TriggerPayload::TargetHit {
                    projectile,
                    signal_strength: *signal_strength,
                };
                "target_hit"
            }
            AdvancementTrigger::UsedTotem(item) => {
                event.item_snapshot = Some(item);
                event.payload = TriggerPayload::Item(item);
                "used_totem"
            }
            AdvancementTrigger::CuredZombieVillager { zombie, villager } => {
                event.payload = TriggerPayload::CuredZombieVillager { zombie, villager };
                "cured_zombie_villager"
            }
            AdvancementTrigger::BrewedPotion { potion } => {
                event.payload = TriggerPayload::BrewedPotion(potion.as_deref());
                "brewed_potion"
            }
            AdvancementTrigger::ItemDurabilityChanged {
                item,
                old_damage,
                new_damage,
                player,
            } => {
                event.item_snapshot = Some(item);
                event.player_snapshot = player.as_deref();
                event.payload = TriggerPayload::ItemDurabilityChanged {
                    item,
                    old_damage: *old_damage,
                    new_damage: *new_damage,
                };
                "item_durability_changed"
            }
            AdvancementTrigger::StartRiding { player } => {
                event.player_snapshot = Some(player.as_ref());
                event.payload = TriggerPayload::PlayerTrigger;
                "started_riding"
            }
            AdvancementTrigger::BeeNestDestroyed {
                block,
                item,
                num_bees_inside,
            } => {
                event.block = Some(block);
                event.item_snapshot = Some(item);
                event.payload = TriggerPayload::BeeNestDestroyed {
                    block,
                    item,
                    num_bees_inside: *num_bees_inside,
                };
                "bee_nest_destroyed"
            }
            AdvancementTrigger::SummonedEntity(entity) => {
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.payload = TriggerPayload::Entity(entity);
                "summoned_entity"
            }
            AdvancementTrigger::PlayerHurtEntity {
                entity,
                damage_source,
                dealt,
                taken,
                blocked,
            } => {
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.damage_source = Some(damage_source);
                event.payload = TriggerPayload::PlayerHurtEntity {
                    entity,
                    damage_source,
                    dealt: *dealt,
                    taken: *taken,
                    blocked: *blocked,
                };
                "player_hurt_entity"
            }
            AdvancementTrigger::EntityHurtPlayer {
                damage_source,
                dealt,
                taken,
                blocked,
            } => {
                event.damage_source = Some(damage_source);
                event.payload = TriggerPayload::EntityHurtPlayer {
                    damage_source,
                    dealt: *dealt,
                    taken: *taken,
                    blocked: *blocked,
                };
                "entity_hurt_player"
            }
            AdvancementTrigger::ConstructBeacon(level) => {
                event.payload = TriggerPayload::ConstructBeacon(*level);
                "construct_beacon"
            }
            AdvancementTrigger::NetherTravel { start, end } => {
                event.payload = TriggerPayload::NetherTravel { start, end };
                "nether_travel"
            }
            AdvancementTrigger::FallFromHeight { start, player } => {
                event.player_snapshot = Some(player.as_ref());
                event.full_entity_snapshot = Some(player.as_ref());
                event.entity = Some(player.base.kind.as_str());
                event.entity_snapshot = Some(&player.base);
                event.payload = TriggerPayload::FallFromHeight { start, player };
                "fall_from_height"
            }
            AdvancementTrigger::Levitation {
                start,
                end,
                duration,
            } => {
                event.payload = TriggerPayload::Levitation {
                    start: *start,
                    end: *end,
                    duration: *duration,
                };
                "levitation"
            }
            AdvancementTrigger::LightningStrike {
                lightning,
                bystanders,
            } => {
                event.payload = TriggerPayload::LightningStrike {
                    lightning,
                    bystanders,
                };
                "lightning_strike"
            }
            AdvancementTrigger::ThrownItemPickedUpByPlayer {
                item,
                thrower,
                player,
            } => {
                event.item_snapshot = Some(item);
                event.player_snapshot = player.as_deref();
                event.payload = TriggerPayload::PickedUpByPlayer {
                    item,
                    thrower: thrower.as_deref(),
                };
                "thrown_item_picked_up_by_player"
            }
            AdvancementTrigger::ThrownItemPickedUpByEntity {
                item,
                entity,
                player,
            } => {
                event.item_snapshot = Some(item);
                event.player_snapshot = player.as_deref();
                event.entity = Some(entity.base.kind.as_str());
                event.entity_snapshot = Some(&entity.base);
                event.full_entity_snapshot = Some(entity.as_ref());
                event.payload = TriggerPayload::PickedUpByEntity { item, entity };
                "thrown_item_picked_up_by_entity"
            }
            AdvancementTrigger::KillMobNearSculkCatalyst {
                entity,
                damage_source,
            } => {
                event.damage_source = damage_source.as_deref();
                event.payload = TriggerPayload::KillMobNearSculkCatalyst {
                    entity: entity.as_deref(),
                    damage_source: damage_source.as_deref(),
                };
                "kill_mob_near_sculk_catalyst"
            }
            AdvancementTrigger::AvoidVibration => {
                event.payload = TriggerPayload::PlayerTrigger;
                "avoid_vibration"
            }
            AdvancementTrigger::SleptInBed => {
                event.payload = TriggerPayload::PlayerTrigger;
                "slept_in_bed"
            }
            AdvancementTrigger::SlideDownBlock { block, state } => {
                event.block = Some(block);
                event.block_state = Some(*state);
                event.payload = TriggerPayload::SlideDownBlock {
                    block,
                    state: *state,
                };
                "slide_down_block"
            }
            AdvancementTrigger::UsedEnderEye { distance_sqr } => {
                event.payload = TriggerPayload::UsedEnderEye {
                    distance_sqr: *distance_sqr,
                };
                "used_ender_eye"
            }
            AdvancementTrigger::RideEntityInLava { start, player } => {
                event.player_snapshot = Some(player.as_ref());
                event.full_entity_snapshot = Some(player.as_ref());
                event.entity = Some(player.base.kind.as_str());
                event.entity_snapshot = Some(&player.base);
                event.payload = TriggerPayload::RideEntityInLava { start, player };
                "ride_entity_in_lava"
            }
            AdvancementTrigger::Impossible => "impossible",
        };
        (trigger, event)
    }

    /// Variante de test : garde le déclencheur vivant (`Box::leak`) pour que
    /// l'`EventData` emprunté reste valide dans une assertion.
    #[cfg(test)]
    fn event_leaked(self) -> (&'static str, EventData<'static>) {
        let leaked: &'static AdvancementTrigger = Box::leak(Box::new(self));
        leaked.event()
    }
}

/// Charge utile typée d'un événement pour les déclencheurs récents : évite
/// de multiplier les champs optionnels dans [`EventData`].
#[derive(Clone, Copy)]
enum TriggerPayload<'a> {
    None,
    Item(&'a ItemSnapshot),
    Entity(&'a EntitySnapshotFull),
    Entities(&'a [EntitySnapshotFull]),
    ItemUsedOnLocation {
        location: &'a LocationSnapshot,
        item: &'a ItemSnapshot,
        context: Option<&'a BlockContext>,
    },
    PlayerInteractedWithEntity {
        item: &'a ItemSnapshot,
        entity: &'a EntitySnapshotFull,
    },
    UsingItem {
        item: &'a ItemSnapshot,
        player: &'a EntitySnapshotFull,
    },
    TameAnimal(&'a EntitySnapshotFull),
    BredAnimals {
        parent: &'a EntitySnapshotFull,
        partner: &'a EntitySnapshotFull,
        child: Option<&'a EntitySnapshotFull>,
    },
    RecipeCrafted {
        recipe: &'a str,
        ingredients: &'a [ItemSnapshot],
    },
    ContainerLoot(&'a str),
    FishingRodHooked {
        rod: &'a ItemSnapshot,
        entity: &'a EntitySnapshotFull,
        hooked_item: Option<&'a ItemSnapshot>,
        loot: &'a [ItemSnapshot],
    },
    KilledByCrossbow(&'a [EntitySnapshotFull]),
    TargetHit {
        projectile: &'a EntitySnapshotFull,
        signal_strength: i32,
    },
    CuredZombieVillager {
        zombie: &'a EntitySnapshotFull,
        villager: &'a EntitySnapshotFull,
    },
    BrewedPotion(Option<&'a str>),
    ItemDurabilityChanged {
        item: &'a ItemSnapshot,
        old_damage: u16,
        new_damage: u16,
    },
    BeeNestDestroyed {
        block: &'a str,
        item: &'a ItemSnapshot,
        num_bees_inside: i32,
    },
    PlayerHurtEntity {
        entity: &'a EntitySnapshotFull,
        damage_source: &'a DamageSourceSnapshot,
        dealt: f32,
        taken: f32,
        blocked: bool,
    },
    EntityHurtPlayer {
        damage_source: &'a DamageSourceSnapshot,
        dealt: f32,
        taken: f32,
        blocked: bool,
    },
    ConstructBeacon(i32),
    NetherTravel {
        start: &'a LocationSnapshot,
        end: &'a LocationSnapshot,
    },
    FallFromHeight {
        start: &'a LocationSnapshot,
        player: &'a EntitySnapshotFull,
    },
    Levitation {
        start: (f64, f64, f64),
        end: (f64, f64, f64),
        duration: i32,
    },
    LightningStrike {
        lightning: &'a EntitySnapshotFull,
        bystanders: &'a [EntitySnapshotFull],
    },
    PickedUpByPlayer {
        item: &'a ItemSnapshot,
        thrower: Option<&'a EntitySnapshotFull>,
    },
    PickedUpByEntity {
        item: &'a ItemSnapshot,
        entity: &'a EntitySnapshotFull,
    },
    KillMobNearSculkCatalyst {
        entity: Option<&'a EntitySnapshotFull>,
        damage_source: Option<&'a DamageSourceSnapshot>,
    },
    PlayerTrigger,
    SlideDownBlock {
        block: &'a str,
        state: u16,
    },
    UsedEnderEye {
        distance_sqr: f64,
    },
    RideEntityInLava {
        start: &'a LocationSnapshot,
        player: &'a EntitySnapshotFull,
    },
}

impl Default for TriggerPayload<'_> {
    fn default() -> Self {
        Self::None
    }
}

/// Données d'un événement gameplay, lues par les prédicats Vanilla.
#[derive(Default)]
struct EventData<'a> {
    item: Option<&'a str>,
    item_snapshot: Option<&'a ItemSnapshot>,
    inventory: Option<&'a InventorySnapshot>,
    entity: Option<&'a str>,
    entity_snapshot: Option<&'a EntitySnapshot>,
    /// Instantané étendu (variantes `*Full`) : fournit `effects`,
    /// `type_specific`, `vehicle`, `passenger`, `targeted_entity`, `team`.
    full_entity_snapshot: Option<&'a EntitySnapshotFull>,
    /// Instantané complet du joueur (prédicat générique `player` de
    /// `SimpleCriterionTrigger`, `using_item`, `started_riding`…).
    player_snapshot: Option<&'a EntitySnapshotFull>,
    /// Source des dégâts de l'événement (`killing_blow` de `KilledTrigger`).
    damage_source: Option<&'a DamageSourceSnapshot>,
    /// Effets actifs du joueur (`effects_changed`).
    effects: Option<&'a [ActiveEffectSnapshot]>,
    /// Entité source (`source` de `effects_changed`).
    source_snapshot: Option<&'a EntitySnapshotFull>,
    block: Option<&'a str>,
    block_state: Option<u16>,
    block_context: Option<&'a BlockContext>,
    location: Option<(f64, f64, f64)>,
    location_snapshot: Option<&'a LocationSnapshot>,
    dimension: Option<&'a str>,
    from_dimension: Option<&'a str>,
    recipe: Option<&'a str>,
    payload: TriggerPayload<'a>,
}

impl EventData<'_> {
    /// Origine du contexte d'entité (position du joueur) : `reference` de
    /// l'instantané d'entité de l'événement, utilisée par `DistancePredicate`
    /// et les `EntityPredicate` imbriqués (`vehicle`/`passenger`/…).
    fn entity_origin(&self) -> Option<(f64, f64, f64)> {
        self.entity_snapshot.and_then(|snapshot| snapshot.reference)
    }
}

/// Évalue les `conditions` **du JSON Vanilla** pour le type de déclencheur.
/// Toute clé/prédicat non porté renvoie `false` (jamais de faux positif).
fn condition_matches(trigger: &str, conditions: &serde_json::Value, ev: &EventData) -> bool {
    if conditions.is_null() {
        return trigger != "impossible";
    }
    let Some(obj) = conditions.as_object() else {
        return false;
    };
    // `SimpleCriterionTrigger.createInstance` lit toujours le prédicat
    // générique `player` (`EntityPredicate.fromJson(objet, "player")`) avant
    // les champs propres au déclencheur.
    if let Some(player) = obj.get("player") {
        if !player_context_matches(player, ev) {
            return false;
        }
    }
    match trigger {
        "inventory_changed" => inventory_changed_matches(obj, ev),
        "consume_item" => match obj.get("item") {
            Some(item) => ev
                .item_snapshot
                .map(|snapshot| item_predicate_matches_snapshot(item, snapshot))
                .unwrap_or_else(|| {
                    ev.item
                        .is_some_and(|name| item_predicate_matches(item, name))
                }),
            None => obj.is_empty(),
        },
        "player_killed_entity" => entity_predicates_match(obj, ev),
        // `KilledTrigger` : mêmes champs `entity`/`killing_blow` que
        // `player_killed_entity` (conditions vides dans les données Vanilla ;
        // un `killing_blow: null` = ANY réussit aussi sans source de dégâts).
        "entity_killed_player" => entity_predicates_match(obj, ev),
        "placed_block" => placed_location_matches(obj, ev),
        "enter_block" => enter_block_matches(obj, ev),
        "location" => player_location_matches(obj, ev),
        "changed_dimension" => changed_dimension_matches(obj, ev),
        "effects_changed" => effects_changed_matches(obj, ev),
        "tick" => condition_keys_allowed(obj, &[]),
        "enchanted_item" | "hero_of_the_village" => condition_keys_allowed(obj, &[]),
        "villager_trade" => villager_trade_matches(obj, ev),
        "recipe_unlocked" => match obj.get("recipe") {
            Some(recipe) => ev
                .recipe
                .is_some_and(|actual| recipe.as_str().is_some_and(|id| same_id(id, actual))),
            None => obj.is_empty(),
        },
        "item_used_on_block" => item_used_on_block_matches(obj, ev),
        "allay_drop_item_on_block" => item_used_on_block_matches(obj, ev),
        "filled_bucket" => match &ev.payload {
            TriggerPayload::Item(item) => item_only_trigger_matches(obj, item),
            _ => false,
        },
        "player_interacted_with_entity" => match &ev.payload {
            TriggerPayload::PlayerInteractedWithEntity { item, entity } => {
                if !condition_keys_allowed(obj, &["item", "entity"]) {
                    return false;
                }
                let ok_item = match obj.get("item") {
                    None => true,
                    Some(v) => item_predicate_matches_snapshot(v, item),
                };
                let origin = player_origin(ev);
                if !ok_item {
                    return false;
                }
                match obj.get("entity") {
                    None => true,
                    Some(v) => context_condition_matches(v, Some(entity), origin),
                }
            }
            _ => false,
        },
        "using_item" => match &ev.payload {
            TriggerPayload::UsingItem { item, .. } => {
                if !condition_keys_allowed(obj, &["item"]) {
                    return false;
                }
                match obj.get("item") {
                    None => true,
                    Some(v) => item_predicate_matches_snapshot(v, item),
                }
            }
            _ => false,
        },
        "tame_animal" => match &ev.payload {
            TriggerPayload::TameAnimal(entity) => {
                if !condition_keys_allowed(obj, &["entity"]) {
                    return false;
                }
                match obj.get("entity") {
                    None => true,
                    Some(v) => context_condition_matches(
                        v,
                        Some(entity),
                        entity.base.reference,
                    ),
                }
            }
            _ => false,
        },
        "bred_animals" => match &ev.payload {
            TriggerPayload::BredAnimals {
                parent,
                partner,
                child,
            } => bred_animals_matches(obj, parent, partner, *child),
            _ => false,
        },
        "recipe_crafted" => match &ev.payload {
            TriggerPayload::RecipeCrafted {
                recipe,
                ingredients,
            } => recipe_crafted_matches(obj, recipe, ingredients),
            _ => false,
        },
        "player_generates_container_loot" => match &ev.payload {
            TriggerPayload::ContainerLoot(loot_table) => {
                if !condition_keys_allowed(obj, &["loot_table"]) {
                    return false;
                }
                let Some(expected) = obj.get("loot_table").and_then(|v| v.as_str()) else {
                    return false;
                };
                same_id(expected, loot_table)
            }
            _ => false,
        },
        "fishing_rod_hooked" => match &ev.payload {
            TriggerPayload::FishingRodHooked {
                rod,
                entity,
                hooked_item,
                loot,
            } => {
                if !condition_keys_allowed(obj, &["rod", "entity", "item"]) {
                    return false;
                }
                if let Some(v) = obj.get("rod") {
                    if !v.is_null() && !item_predicate_matches_snapshot(v, rod) {
                        return false;
                    }
                }
                if let Some(v) = obj.get("entity") {
                    if !context_condition_matches(v, Some(entity), entity.base.reference) {
                        return false;
                    }
                }
                if let Some(v) = obj.get("item") {
                    if !v.is_null() {
                        let ok = (*hooked_item).is_some_and(|stack| {
                            item_predicate_matches_snapshot(v, stack)
                        }) || (*loot)
                            .iter()
                            .any(|stack| item_predicate_matches_snapshot(v, stack));
                        if !ok {
                            return false;
                        }
                    }
                }
                true
            }
            _ => false,
        },
        "shot_crossbow" => match &ev.payload {
            TriggerPayload::Item(item) => item_only_trigger_matches(obj, item),
            _ => false,
        },
        "killed_by_crossbow" => match &ev.payload {
            TriggerPayload::KilledByCrossbow(victims) => {
                killed_by_crossbow_matches(obj, victims)
            }
            _ => false,
        },
        "channeled_lightning" => match &ev.payload {
            TriggerPayload::Entities(victims) => channeled_lightning_matches(obj, victims),
            _ => false,
        },
        "target_hit" => match &ev.payload {
            TriggerPayload::TargetHit {
                projectile,
                signal_strength,
            } => {
                if !condition_keys_allowed(obj, &["projectile", "signal_strength"]) {
                    return false;
                }
                if let Some(bounds) = obj.get("signal_strength") {
                    if !bounds.is_null() && !bounds_match(*signal_strength as f64, bounds) {
                        return false;
                    }
                }
                match obj.get("projectile") {
                    None => true,
                    Some(v) => context_condition_matches(
                        v,
                        Some(projectile),
                        player_origin(ev).or(projectile.base.reference),
                    ),
                }
            }
            _ => false,
        },
        "used_totem" => match &ev.payload {
            TriggerPayload::Item(item) => item_only_trigger_matches(obj, item),
            _ => false,
        },
        "cured_zombie_villager" => match &ev.payload {
            TriggerPayload::CuredZombieVillager { zombie, villager } => {
                if !condition_keys_allowed(obj, &["zombie", "villager"]) {
                    return false;
                }
                if let Some(v) = obj.get("zombie") {
                    if !context_condition_matches(v, Some(zombie), zombie.base.reference) {
                        return false;
                    }
                }
                if let Some(v) = obj.get("villager") {
                    if !context_condition_matches(v, Some(villager), villager.base.reference) {
                        return false;
                    }
                }
                true
            }
            _ => false,
        },
        "brewed_potion" => match &ev.payload {
            TriggerPayload::BrewedPotion(actual) => {
                if !condition_keys_allowed(obj, &["potion"]) {
                    return false;
                }
                match obj.get("potion") {
                    None => true,
                    Some(v) if v.is_null() => true,
                    Some(v) => match (v.as_str(), actual) {
                        (Some(expected), Some(actual)) => same_id(expected, actual),
                        _ => false,
                    },
                }
            }
            _ => false,
        },
        "item_durability_changed" => match &ev.payload {
            TriggerPayload::ItemDurabilityChanged {
                item,
                old_damage,
                new_damage,
            } => {
                if !condition_keys_allowed(obj, &["item", "durability", "delta"]) {
                    return false;
                }
                if let Some(v) = obj.get("item") {
                    if !v.is_null() && !item_predicate_matches_snapshot(v, item) {
                        return false;
                    }
                }
                if let Some(bounds) = obj.get("durability") {
                    if !bounds.is_null()
                        && !bounds_match(
                            item.max_damage as f64 - *new_damage as f64,
                            bounds,
                        )
                    {
                        return false;
                    }
                }
                if let Some(bounds) = obj.get("delta") {
                    if !bounds.is_null()
                        && !bounds_match(
                            *old_damage as f64 - *new_damage as f64,
                            bounds,
                        )
                    {
                        return false;
                    }
                }
                true
            }
            _ => false,
        },
        "started_riding" => matches!(ev.payload, TriggerPayload::PlayerTrigger)
            && condition_keys_allowed(obj, &[]),
        "bee_nest_destroyed" => match &ev.payload {
            TriggerPayload::BeeNestDestroyed {
                block,
                item,
                num_bees_inside,
            } => {
                if !condition_keys_allowed(obj, &["block", "item", "num_bees_inside"]) {
                    return false;
                }
                if let Some(v) = obj.get("block") {
                    let Some(expected) = v.as_str() else {
                        return false;
                    };
                    if !same_id(expected, block) {
                        return false;
                    }
                }
                if let Some(v) = obj.get("item") {
                    if !v.is_null() && !item_predicate_matches_snapshot(v, item) {
                        return false;
                    }
                }
                if let Some(bounds) = obj.get("num_bees_inside") {
                    if !bounds.is_null()
                        && !bounds_match(*num_bees_inside as f64, bounds)
                    {
                        return false;
                    }
                }
                true
            }
            _ => false,
        },
        "summoned_entity" => match &ev.payload {
            TriggerPayload::Entity(entity) => {
                if !condition_keys_allowed(obj, &["entity"]) {
                    return false;
                }
                match obj.get("entity") {
                    None => true,
                    Some(v) => context_condition_matches(v, Some(entity), entity.base.reference),
                }
            }
            _ => false,
        },
        "player_hurt_entity" => match &ev.payload {
            TriggerPayload::PlayerHurtEntity {
                entity,
                damage_source,
                dealt,
                taken,
                blocked,
            } => {
                if !condition_keys_allowed(obj, &["damage", "entity"]) {
                    return false;
                }
                let origin = player_origin(ev).or(entity.base.reference);
                if let Some(v) = obj.get("damage") {
                    if !damage_predicate_matches(
                        v,
                        damage_source,
                        *dealt,
                        *taken,
                        *blocked,
                        origin,
                    ) {
                        return false;
                    }
                }
                match obj.get("entity") {
                    None => true,
                    Some(v) => context_condition_matches(v, Some(entity), origin),
                }
            }
            _ => false,
        },
        "entity_hurt_player" => match &ev.payload {
            TriggerPayload::EntityHurtPlayer {
                damage_source,
                dealt,
                taken,
                blocked,
            } => {
                if !condition_keys_allowed(obj, &["damage"]) {
                    return false;
                }
                match obj.get("damage") {
                    None => true,
                    Some(v) => damage_predicate_matches(
                        v,
                        damage_source,
                        *dealt,
                        *taken,
                        *blocked,
                        player_origin(ev),
                    ),
                }
            }
            _ => false,
        },
        "construct_beacon" => match &ev.payload {
            TriggerPayload::ConstructBeacon(level) => {
                if !condition_keys_allowed(obj, &["level"]) {
                    return false;
                }
                match obj.get("level") {
                    None => true,
                    Some(bounds) => {
                        bounds.is_null() || bounds_match(*level as f64, bounds)
                    }
                }
            }
            _ => false,
        },
        "nether_travel" => match &ev.payload {
            TriggerPayload::NetherTravel { start, end } => {
                if !condition_keys_allowed(obj, &["start_position", "distance"]) {
                    return false;
                }
                if let Some(v) = obj.get("start_position") {
                    if !location_predicate_matches_value(v, Some(start)) {
                        return false;
                    }
                }
                match obj.get("distance") {
                    None => true,
                    Some(v) => distance_predicate_matches(
                        v,
                        (start.x, start.y, start.z),
                        (end.x, end.y, end.z),
                    ),
                }
            }
            _ => false,
        },
        "fall_from_height" => match &ev.payload {
            TriggerPayload::FallFromHeight { start, player } => {
                if !condition_keys_allowed(obj, &["distance", "start_position"]) {
                    return false;
                }
                if let Some(v) = obj.get("start_position") {
                    if !location_predicate_matches_value(v, Some(start)) {
                        return false;
                    }
                }
                let Some(location) = player.base.location.as_ref() else {
                    return false;
                };
                match obj.get("distance") {
                    None => true,
                    Some(v) => distance_predicate_matches(
                        v,
                        (start.x, start.y, start.z),
                        (location.x, location.y, location.z),
                    ),
                }
            }
            _ => false,
        },
        "levitation" => match &ev.payload {
            TriggerPayload::Levitation {
                start,
                end,
                duration,
            } => {
                if !condition_keys_allowed(obj, &["distance", "duration"]) {
                    return false;
                }
                if let Some(v) = obj.get("distance") {
                    if !v.is_null() && !distance_predicate_matches(v, *start, *end) {
                        return false;
                    }
                }
                match obj.get("duration") {
                    None => true,
                    Some(bounds) => {
                        bounds.is_null() || bounds_match(*duration as f64, bounds)
                    }
                }
            }
            _ => false,
        },
        "lightning_strike" => match &ev.payload {
            TriggerPayload::LightningStrike {
                lightning,
                bystanders,
            } => {
                if !condition_keys_allowed(obj, &["lightning", "bystander"]) {
                    return false;
                }
                let origin = player_origin(ev).or(lightning.base.reference);
                if let Some(v) = obj.get("lightning") {
                    if !context_condition_matches(v, Some(lightning), origin) {
                        return false;
                    }
                }
                match obj.get("bystander") {
                    None => true,
                    Some(v) if context_condition_is_any(v) => true,
                    Some(v) => bystanders.iter().any(|b| {
                        context_condition_matches(v, Some(b), origin.or(b.base.reference))
                    }),
                }
            }
            _ => false,
        },
        "thrown_item_picked_up_by_player" => match &ev.payload {
            TriggerPayload::PickedUpByPlayer { item, thrower } => {
                if !condition_keys_allowed(obj, &["item", "entity"]) {
                    return false;
                }
                if let Some(v) = obj.get("item") {
                    if !v.is_null() && !item_predicate_matches_snapshot(v, item) {
                        return false;
                    }
                }
                match obj.get("entity") {
                    None => true,
                    Some(v) if context_condition_is_any(v) => true,
                    Some(v) => match thrower {
                        Some(e) => context_condition_matches(v, Some(e), e.base.reference),
                        None => false,
                    },
                }
            }
            _ => false,
        },
        "thrown_item_picked_up_by_entity" => match &ev.payload {
            TriggerPayload::PickedUpByEntity { item, entity } => {
                if !condition_keys_allowed(obj, &["item", "entity"]) {
                    return false;
                }
                if let Some(v) = obj.get("item") {
                    if !v.is_null() && !item_predicate_matches_snapshot(v, item) {
                        return false;
                    }
                }
                match obj.get("entity") {
                    None => true,
                    Some(v) => context_condition_matches(
                        v,
                        Some(entity),
                        player_origin(ev).or(entity.base.reference),
                    ),
                }
            }
            _ => false,
        },
        "kill_mob_near_sculk_catalyst" => match &ev.payload {
            TriggerPayload::KillMobNearSculkCatalyst {
                entity,
                damage_source,
            } => {
                if !condition_keys_allowed(obj, &["entity", "killing_blow"]) {
                    return false;
                }
                if let Some(v) = obj.get("entity") {
                    if !context_condition_is_any(v) {
                        let Some(entity) = entity else {
                            return false;
                        };
                        if !context_condition_matches(v, Some(entity), entity.base.reference) {
                            return false;
                        }
                    }
                }
                if let Some(v) = obj.get("killing_blow") {
                    if !v.is_null() {
                        let Some(source) = damage_source else {
                            return false;
                        };
                        if !damage_source_predicate_matches(v, source, None) {
                            return false;
                        }
                    }
                }
                true
            }
            _ => false,
        },
        "avoid_vibration" | "slept_in_bed" => {
            matches!(ev.payload, TriggerPayload::PlayerTrigger)
                && condition_keys_allowed(obj, &[])
        }
        "slide_down_block" => match &ev.payload {
            TriggerPayload::SlideDownBlock { block, state } => {
                if !condition_keys_allowed(obj, &["block", "state"]) {
                    return false;
                }
                if let Some(v) = obj.get("block") {
                    let Some(expected) = v.as_str() else {
                        return false;
                    };
                    if !same_id(expected, block) {
                        return false;
                    }
                }
                match obj.get("state") {
                    None => true,
                    Some(v) => v.is_null() || state_properties_match(v, *state),
                }
            }
            _ => false,
        },
        "used_ender_eye" => match &ev.payload {
            TriggerPayload::UsedEnderEye { distance_sqr } => {
                if !condition_keys_allowed(obj, &["distance"]) {
                    return false;
                }
                match obj.get("distance") {
                    None => true,
                    Some(bounds) => {
                        bounds.is_null() || bounds_match_sqr(*distance_sqr, bounds)
                    }
                }
            }
            _ => false,
        },
        "ride_entity_in_lava" => match &ev.payload {
            TriggerPayload::RideEntityInLava { start, player } => {
                if !condition_keys_allowed(obj, &["distance", "start_position"]) {
                    return false;
                }
                if let Some(v) = obj.get("start_position") {
                    if !location_predicate_matches_value(v, Some(start)) {
                        return false;
                    }
                }
                let Some(location) = player.base.location.as_ref() else {
                    return false;
                };
                match obj.get("distance") {
                    None => true,
                    Some(v) => distance_predicate_matches(
                        v,
                        (start.x, start.y, start.z),
                        (location.x, location.y, location.z),
                    ),
                }
            }
            _ => false,
        },
        // `ImpossibleTrigger` ne se déclenche jamais par le gameplay.
        _ => false,
    }
}

/// `true` si toutes les clés de `obj` appartiennent à `allowed` (les clés hors
/// liste rendent le prédicat faux, jamais de faux positif silencieux).
fn condition_keys_allowed(
    obj: &serde_json::Map<String, serde_json::Value>,
    allowed: &[&str],
) -> bool {
    obj.keys().all(|key| key == "player" || allowed.contains(&key.as_str()))
}

/// Position du joueur du contexte (`ORIGIN` de `EntityPredicate.createContext`).
fn player_origin(ev: &EventData) -> Option<(f64, f64, f64)> {
    if let Some(player) = ev.player_snapshot {
        if let Some(loc) = &player.base.location {
            return Some((loc.x, loc.y, loc.z));
        }
        if let Some(reference) = player.base.reference {
            return Some(reference);
        }
    }
    if let Some(base) = ev.entity_snapshot {
        if base.kind == "player" {
            if let Some(loc) = &base.location {
                return Some((loc.x, loc.y, loc.z));
            }
            return base.reference;
        }
    }
    ev.full_entity_snapshot
        .filter(|full| full.base.kind == "player")
        .and_then(|full| {
            full.base
                .location
                .as_ref()
                .map(|loc| (loc.x, loc.y, loc.z))
                .or(full.base.reference)
        })
}

/// `ContextAwarePredicate` (`EntityPredicate.fromJson(objet, "player")`).
fn player_context_matches(value: &serde_json::Value, ev: &EventData) -> bool {
    if value.is_null() {
        return true;
    }
    let origin = player_origin(ev);
    if let Some(full) = ev.player_snapshot {
        return context_condition_matches_parts(
            value,
            Some(&full.base),
            Some(full),
            origin,
        );
    }
    if let Some(full) = ev
        .full_entity_snapshot
        .filter(|full| full.base.kind == "player")
    {
        return context_condition_matches_parts(
            value,
            Some(&full.base),
            Some(full),
            origin,
        );
    }
    if let Some(base) = ev.entity_snapshot.filter(|base| base.kind == "player") {
        return context_condition_matches_parts(
            value,
            Some(base),
            ev.full_entity_snapshot,
            origin,
        );
    }
    // Événement historique `Location { x, y, z, dimension }` (sans instantané
    // d'entité) : constitue un joueur minimal pour le prédicat générique.
    if let Some((x, y, z)) = ev.location {
        let base = EntitySnapshot {
            kind: "player".to_string(),
            location: Some(LocationSnapshot {
                x,
                y,
                z,
                dimension: ev.dimension.unwrap_or("minecraft:overworld").to_string(),
                ..LocationSnapshot::default()
            }),
            reference: Some((x, y, z)),
            ..EntitySnapshot::default()
        };
        return context_condition_matches_parts(
            value,
            Some(&base),
            None,
            Some((x, y, z)),
        );
    }
    context_condition_is_any(value)
}

/// `ContextAwarePredicate` sérialisé en tableau de conditions de butin.
fn context_condition_is_any(value: &serde_json::Value) -> bool {
    value.is_null() || value.as_array().is_some_and(|array| array.is_empty())
}

fn context_condition_matches(
    value: &serde_json::Value,
    snapshot: Option<&EntitySnapshotFull>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    match snapshot {
        Some(snapshot) => context_condition_matches_parts(
            value,
            Some(&snapshot.base),
            Some(snapshot),
            origin.or(snapshot.base.reference),
        ),
        None => {
            if context_condition_is_any(value) {
                true
            } else {
                false
            }
        }
    }
}

fn context_condition_matches_parts(
    value: &serde_json::Value,
    base: Option<&EntitySnapshot>,
    extra: Option<&EntitySnapshotFull>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    if value.is_null() {
        return true;
    }
    if let Some(array) = value.as_array() {
        return array
            .iter()
            .all(|cond| context_loot_condition_matches(cond, base, extra, origin));
    }
    if let Some(obj) = value.as_object() {
        if obj.contains_key("condition") {
            return context_loot_condition_matches(value, base, extra, origin);
        }
        let Some(base) = base.or_else(|| extra.map(|e| &e.base)) else {
            return false;
        };
        return entity_predicate_view_matches(obj, &base.kind, Some(base), extra, origin);
    }
    false
}

fn context_loot_condition_matches(
    cond: &serde_json::Value,
    base: Option<&EntitySnapshot>,
    extra: Option<&EntitySnapshotFull>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    let Some(obj) = cond.as_object() else {
        return false;
    };
    let condition = obj.get("condition").and_then(|v| v.as_str());
    match condition {
        Some("minecraft:entity_properties") => {
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "entity" | "predicate"))
            {
                return false;
            }
            match obj.get("predicate") {
                None => true,
                Some(predicate) if predicate.is_null() => true,
                Some(predicate) => {
                    let Some(predicate_obj) = predicate.as_object() else {
                        return false;
                    };
                    let Some(base) = base.or_else(|| extra.map(|e| &e.base)) else {
                        return false;
                    };
                    entity_predicate_view_matches(
                        predicate_obj,
                        &base.kind,
                        Some(base),
                        extra,
                        origin,
                    )
                }
            }
        }
        Some("minecraft:inverted") => {
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "term"))
            {
                return false;
            }
            let Some(term) = obj.get("term") else {
                return false;
            };
            !context_loot_condition_matches(term, base, extra, origin)
        }
        Some("minecraft:any_of") | Some("minecraft:all_of") => {
            let all = condition == Some("minecraft:all_of");
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "terms"))
            {
                return false;
            }
            let Some(terms) = obj.get("terms").and_then(|v| v.as_array()) else {
                return false;
            };
            if all {
                terms
                    .iter()
                    .all(|term| context_loot_condition_matches(term, base, extra, origin))
            } else {
                terms
                    .iter()
                    .any(|term| context_loot_condition_matches(term, base, extra, origin))
            }
        }
        _ => false,
    }
}

/// Déclencheurs à prédicat `item` unique : `filled_bucket`, `shot_crossbow`,
/// `used_totem` (et `consume_item` via l'instantané).
fn item_only_trigger_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    snapshot: &ItemSnapshot,
) -> bool {
    if !condition_keys_allowed(obj, &["item"]) {
        return false;
    }
    match obj.get("item") {
        None => true,
        Some(value) => value.is_null() || item_predicate_matches_snapshot(value, snapshot),
    }
}

/// `ItemUsedOnLocationTrigger` (`item_used_on_block` et
/// `allay_drop_item_on_block`) : conditions de butin `location` évaluées dans
/// le param set `ADVANCEMENT_LOCATION` (bloc + outil + joueur).
fn item_used_on_block_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    ev: &EventData,
) -> bool {
    if !condition_keys_allowed(obj, &["location"]) {
        return false;
    }
    let TriggerPayload::ItemUsedOnLocation {
        location,
        item,
        context,
    } = &ev.payload
    else {
        return false;
    };
    let Some(predicates) = obj.get("location") else {
        return false;
    };
    let Some(array) = predicates.as_array() else {
        return false;
    };
    array
        .iter()
        .all(|cond| advancement_location_condition_matches(cond, location, item, *context, ev))
}

fn location_at_offset(
    location: &LocationSnapshot,
    context: Option<&BlockContext>,
    dx: i32,
    dy: i32,
    dz: i32,
) -> Option<LocationSnapshot> {
    if dx == 0 && dy == 0 && dz == 0 {
        return Some(location.clone());
    }
    let context = context?;
    let (block, state) = context.at(dx, dy, dz)?;
    Some(LocationSnapshot {
        block: Some(block.to_string()),
        block_state: Some(state),
        block_nbt: context.nbt_at(dx, dy, dz).cloned(),
        ..LocationSnapshot::default()
    })
}

fn advancement_location_condition_matches(
    cond: &serde_json::Value,
    location: &LocationSnapshot,
    tool: &ItemSnapshot,
    context: Option<&BlockContext>,
    ev: &EventData,
) -> bool {
    let Some(obj) = cond.as_object() else {
        return false;
    };
    match obj.get("condition").and_then(|v| v.as_str()) {
        Some("minecraft:location_check") => {
            if obj.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "condition" | "predicate" | "offsetX" | "offsetY" | "offsetZ"
                )
            }) {
                return false;
            }
            let dx = offset(obj.get("offsetX"));
            let dy = offset(obj.get("offsetY"));
            let dz = offset(obj.get("offsetZ"));
            let snapshot = location_at_offset(location, context, dx, dy, dz);
            match obj.get("predicate") {
                None => true,
                Some(predicate) => {
                    location_predicate_matches_value(predicate, snapshot.as_ref())
                }
            }
        }
        Some("minecraft:match_tool") => {
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "predicate"))
            {
                return false;
            }
            match obj.get("predicate") {
                None => true,
                Some(predicate) if predicate.is_null() => true,
                Some(predicate) => item_predicate_matches_snapshot(predicate, tool),
            }
        }
        Some("minecraft:block_state_property") => {
            if obj.keys().any(|key| {
                !matches!(key.as_str(), "condition" | "block" | "properties")
            }) {
                return false;
            }
            let Some(expected) = obj.get("block").and_then(|v| v.as_str()) else {
                return false;
            };
            let Some(actual) = location.block.as_deref() else {
                return false;
            };
            if !same_id(expected, actual) {
                return false;
            }
            match obj.get("properties") {
                None => true,
                Some(properties) => match location.block_state {
                    Some(state) => state_properties_match(properties, state),
                    None => properties.is_null(),
                },
            }
        }
        Some("minecraft:entity_properties") => {
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "entity" | "predicate"))
            {
                return false;
            }
            let Some(predicate) = obj.get("predicate") else {
                return true;
            };
            if predicate.is_null() {
                return true;
            }
            let Some(predicate_obj) = predicate.as_object() else {
                return false;
            };
            let origin = Some((location.x, location.y, location.z));
            if let Some(player) = ev.player_snapshot {
                return entity_predicate_view_matches(
                    predicate_obj,
                    &player.base.kind,
                    Some(&player.base),
                    Some(player),
                    origin,
                );
            }
            if let Some(base) = ev.entity_snapshot.filter(|base| base.kind == "player") {
                return entity_predicate_view_matches(
                    predicate_obj,
                    &base.kind,
                    Some(base),
                    ev.full_entity_snapshot,
                    origin,
                );
            }
            false
        }
        Some("minecraft:inverted") => {
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "term"))
            {
                return false;
            }
            let Some(term) = obj.get("term") else {
                return false;
            };
            !advancement_location_condition_matches(term, location, tool, context, ev)
        }
        Some("minecraft:any_of") | Some("minecraft:all_of") => {
            let all =
                obj.get("condition").and_then(|v| v.as_str()) == Some("minecraft:all_of");
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "condition" | "terms"))
            {
                return false;
            }
            let Some(terms) = obj.get("terms").and_then(|v| v.as_array()) else {
                return false;
            };
            if all {
                terms
                    .iter()
                    .all(|term| advancement_location_condition_matches(
                        term, location, tool, context, ev,
                    ))
            } else {
                terms
                    .iter()
                    .any(|term| advancement_location_condition_matches(
                        term, location, tool, context, ev,
                    ))
            }
        }
        _ => false,
    }
}

fn bred_animals_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    parent: &EntitySnapshotFull,
    partner: &EntitySnapshotFull,
    child: Option<&EntitySnapshotFull>,
) -> bool {
    if !condition_keys_allowed(obj, &["parent", "partner", "child"]) {
        return false;
    }
    if let Some(predicate) = obj.get("child") {
        if !context_condition_is_any(predicate) {
            let Some(child) = child else {
                return false;
            };
            if !context_condition_matches(
                predicate,
                Some(child),
                child.base.reference,
            ) {
                return false;
            }
        }
    }
    let parent_pred = obj.get("parent");
    let partner_pred = obj.get("partner");
    let check = |pred: Option<&serde_json::Value>, entity: &EntitySnapshotFull| {
        match pred {
            None => true,
            Some(value) => {
                context_condition_is_any(value)
                    || context_condition_matches(value, Some(entity), entity.base.reference)
            }
        }
    };
    (check(parent_pred, parent) && check(partner_pred, partner))
        || (check(parent_pred, partner) && check(partner_pred, parent))
}

fn recipe_crafted_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    recipe: &str,
    ingredients: &[ItemSnapshot],
) -> bool {
    if !condition_keys_allowed(obj, &["recipe_id", "ingredients"]) {
        return false;
    }
    let Some(expected) = obj.get("recipe_id").and_then(|v| v.as_str()) else {
        return false;
    };
    if !same_id(expected, recipe) {
        return false;
    }
    let Some(predicates) = obj.get("ingredients") else {
        return true;
    };
    if predicates.is_null() {
        return true;
    }
    let Some(array) = predicates.as_array() else {
        return false;
    };
    let mut remaining: Vec<&ItemSnapshot> = ingredients.iter().collect();
    for predicate in array {
        let Some(position) = remaining
            .iter()
            .position(|stack| item_predicate_matches_snapshot(predicate, stack))
        else {
            return false;
        };
        remaining.remove(position);
    }
    true
}

fn killed_by_crossbow_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    victims: &[EntitySnapshotFull],
) -> bool {
    if !condition_keys_allowed(obj, &["victims", "unique_entity_types"]) {
        return false;
    }
    if let Some(bounds) = obj.get("unique_entity_types") {
        if !bounds.is_null() {
            let unique: BTreeSet<&str> = victims
                .iter()
                .map(|victim| victim.base.kind.as_str())
                .collect();
            if !bounds_match(unique.len() as f64, bounds) {
                return false;
            }
        }
    }
    let Some(predicates) = obj.get("victims") else {
        return true;
    };
    if predicates.is_null() {
        return true;
    }
    let Some(array) = predicates.as_array() else {
        return false;
    };
    let mut remaining: Vec<&EntitySnapshotFull> = victims.iter().collect();
    for predicate in array {
        let Some(position) = remaining.iter().position(|victim| {
            context_condition_is_any(predicate)
                || context_condition_matches(predicate, Some(victim), victim.base.reference)
        }) else {
            return false;
        };
        remaining.remove(position);
    }
    true
}

fn channeled_lightning_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    victims: &[EntitySnapshotFull],
) -> bool {
    if !condition_keys_allowed(obj, &["victims"]) {
        return false;
    }
    let Some(predicates) = obj.get("victims") else {
        return true;
    };
    if predicates.is_null() {
        return true;
    }
    let Some(array) = predicates.as_array() else {
        return false;
    };
    array.iter().all(|predicate| {
        context_condition_is_any(predicate)
            || victims.iter().any(|victim| {
                context_condition_matches(predicate, Some(victim), victim.base.reference)
            })
    })
}

/// `DamagePredicate` (`PlayerHurtEntityTrigger`, `EntityHurtPlayerTrigger`) :
/// `dealt`, `taken`, `source_entity`, `blocked`, `type`.
fn damage_predicate_matches(
    value: &serde_json::Value,
    source: &DamageSourceSnapshot,
    dealt: f32,
    taken: f32,
    blocked: bool,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj.keys().any(|key| {
        !matches!(
            key.as_str(),
            "dealt" | "taken" | "source_entity" | "blocked" | "type"
        )
    }) {
        return false;
    }
    if let Some(bounds) = obj.get("dealt") {
        if !bounds.is_null() && !bounds_match(dealt as f64, bounds) {
            return false;
        }
    }
    if let Some(bounds) = obj.get("taken") {
        if !bounds.is_null() && !bounds_match(taken as f64, bounds) {
            return false;
        }
    }
    if let Some(expected) = obj.get("blocked") {
        if !expected.is_null() {
            let Some(expected) = expected.as_bool() else {
                return false;
            };
            if expected != blocked {
                return false;
            }
        }
    }
    if let Some(predicate) = obj.get("source_entity") {
        if !predicate.is_null() {
            let Some(actual) = source.source_entity.as_deref() else {
                return false;
            };
            let Some(predicate_obj) = predicate.as_object() else {
                return false;
            };
            if !entity_snapshot_full_matches(predicate_obj, actual, origin) {
                return false;
            }
        }
    }
    if let Some(kind) = obj.get("type") {
        if !kind.is_null() && !damage_source_predicate_matches(kind, source, origin) {
            return false;
        }
    }
    true
}

/// `VillagerTradeTrigger` : `item` (`ItemPredicate`) et `player`
/// (`EntityPredicate`). Aucun advancement Vanilla 1.20.1 ne porte `player`
/// (les deux fichiers n'ont que `conditions: {}`), mais le prédicat est évalué
/// dès que l'instantané du joueur est fourni.
fn villager_trade_matches(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "item" && key != "player") {
        return false;
    }
    if let Some(item) = obj.get("item") {
        let ok = ev
            .item_snapshot
            .map(|snapshot| item_predicate_matches_snapshot(item, snapshot))
            .unwrap_or_else(|| {
                ev.item
                    .is_some_and(|name| item_predicate_matches(item, name))
            });
        if !ok {
            return false;
        }
    }
    if let Some(player) = obj.get("player") {
        if !player.is_null() {
            let Some(snapshot) = ev.entity_snapshot else {
                return false;
            };
            if !entity_condition_value_matches(
                player,
                &snapshot.kind,
                Some(snapshot),
                ev.full_entity_snapshot,
                ev.entity_origin(),
            ) {
                return false;
            }
        }
    }
    true
}

fn inventory_changed_matches(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "items" && key != "slots") {
        return false;
    }
    if let Some(slots) = obj.get("slots") {
        if !slots.is_null() {
            let Some(inventory) = ev.inventory else {
                return false;
            };
            if !slots_match(slots, inventory) {
                return false;
            }
        }
    }
    let Some(items) = obj.get("items") else {
        return true;
    };
    let Some(predicates) = items.as_array() else {
        return false;
    };
    if predicates.is_empty() {
        return true;
    }
    if let Some(inventory) = ev.inventory {
        // `InventoryChangeTrigger.TriggerInstance.matches` : chaque prédicat
        // doit correspondre à une pile distincte de l'inventaire.
        let mut remaining: Vec<&serde_json::Value> = predicates.iter().collect();
        if !inventory.stacks.is_empty() {
            for stack in &inventory.stacks {
                if remaining.is_empty() {
                    break;
                }
                remaining.retain(|predicate| !item_predicate_matches_snapshot(predicate, stack));
            }
        } else {
            // Instantané réduit aux noms (tests/compatibilité) : les prédicats
            // qui exigent une pile complète restent non satisfaits.
            for item in &inventory.items {
                if remaining.is_empty() {
                    break;
                }
                remaining.retain(|predicate| !item_predicate_matches(predicate, item));
            }
        }
        remaining.is_empty()
    } else if let Some(stack) = ev.item_snapshot {
        predicates.len() == 1 && item_predicate_matches_snapshot(&predicates[0], stack)
    } else {
        // Pile déclencheuse seule : seuls les critères à un prédicat unique
        // peuvent être évalués honnêtement.
        predicates.len() == 1
            && ev
                .item
                .is_some_and(|item| item_predicate_matches(&predicates[0], item))
    }
}

/// `slots` (`MinMaxBounds.Ints` sur occupied/full/empty).
fn slots_match(slots: &serde_json::Value, inventory: &InventorySnapshot) -> bool {
    let Some(obj) = slots.as_object() else {
        return false;
    };
    for (key, bounds) in obj {
        let value = match key.as_str() {
            "occupied" => inventory.occupied as f64,
            "full" => inventory.full as f64,
            "empty" => inventory.empty as f64,
            _ => return false,
        };
        if !bounds_match(value, bounds) {
            return false;
        }
    }
    true
}

/// `ItemPredicate.matches` avec la seule **identité** de l'item (`items`/`tag`).
/// Les prédicats qui exigent une pile complète (`count`, `durability`, `nbt`,
/// `potion`, enchantements) restent non satisfaits faute d'instantané : jamais
/// de faux positif.
fn item_predicate_matches(predicate: &serde_json::Value, item: &str) -> bool {
    if predicate.is_null() {
        return true;
    }
    let Some(obj) = predicate.as_object() else {
        return false;
    };
    if obj.keys().any(|key| {
        !matches!(
            key.as_str(),
            "items" | "tag" | "count" | "durability" | "nbt" | "potion" | "enchantments"
                | "stored_enchantments"
        )
    }) {
        return false;
    }
    // Les champs `null` de `count`/`durability`/`nbt`/`enchantments`/
    // `stored_enchantments` valent `ANY`/`NONE` dans `ItemPredicate.fromJson`
    // (un tableau d'enchantements vide aussi) ; `potion` n'a pas de valeur
    // nulle valide (throw Java) et reste refusé.
    if obj.contains_key("potion")
        || obj.iter().any(|(key, value)| {
            if value.is_null() {
                return false;
            }
            match key.as_str() {
                "count" | "durability" | "nbt" => true,
                "enchantments" | "stored_enchantments" => match value {
                    serde_json::Value::Array(items) => !items.is_empty(),
                    _ => true,
                },
                _ => false,
            }
        })
    {
        return false;
    }
    item_identity_matches(obj, item)
}

/// `ItemPredicate.matches(ItemStack)` complet pour les champs portés par le
/// moteur. Toute clé inconnue rend le prédicat faux (sous-ensemble honnête).
fn item_predicate_matches_snapshot(predicate: &serde_json::Value, stack: &ItemSnapshot) -> bool {
    if predicate.is_null() {
        return true;
    }
    let Some(obj) = predicate.as_object() else {
        return false;
    };
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "items" | "tag" | "count" | "durability" | "nbt" | "potion" | "enchantments"
                | "stored_enchantments"
        ) {
            return false;
        }
    }
    if !item_identity_matches(obj, &stack.item) {
        return false;
    }
    if let Some(count) = obj.get("count") {
        if !bounds_match(stack.count as f64, count) {
            return false;
        }
    }
    if let Some(durability) = obj.get("durability") {
        if !bounds_is_any(durability) {
            if stack.max_damage == 0 {
                return false;
            }
            let remaining = stack.max_damage.saturating_sub(stack.damage) as f64;
            if !bounds_match(remaining, durability) {
                return false;
            }
        }
    }
    if let Some(nbt) = obj.get("nbt") {
        if !nbt.is_null() {
            let actual = stack.meta.as_ref().map(|meta| meta.to_nbt());
            if !nbt_predicate_matches(nbt, actual.as_ref()) {
                return false;
            }
        }
    }
    if let Some(potion) = obj.get("potion") {
        let Some(expected) = potion.as_str() else {
            return false;
        };
        let actual = stack
            .meta
            .as_ref()
            .and_then(|meta| meta.potion.as_deref())
            .unwrap_or("empty");
        if !same_id(expected, actual) {
            return false;
        }
    }
    let enchantments = stack
        .meta
        .as_ref()
        .map(|meta| meta.enchantments.as_slice())
        .unwrap_or(&[]);
    if let Some(predicates) = obj.get("enchantments") {
        if !predicates.is_null() && !enchantment_predicates_match(predicates, enchantments) {
            return false;
        }
    }
    if let Some(predicates) = obj.get("stored_enchantments") {
        if !predicates.is_null() {
            let Some(array) = predicates.as_array() else {
                return false;
            };
            if !array.is_empty() {
                // Le moteur range les enchantements d'un livre enchanté dans
                // `ItemMeta.enchantments` (`StoredEnchantments` n'est pas
                // modélisé) : on ne les expose que pour `enchanted_book`,
                // jamais pour un autre item. Un tableau vide (`NONE`) ne
                // contraint rien, comme `ItemPredicate.matches`.
                if stack.item != "enchanted_book"
                    || !enchantment_predicates_match(predicates, enchantments)
                {
                    return false;
                }
            }
        }
    }
    true
}

/// `items` (liste d'ids) et `tag` (tag d'items Vanilla).
fn item_identity_matches(obj: &serde_json::Map<String, serde_json::Value>, item: &str) -> bool {
    if let Some(items) = obj.get("items") {
        let Some(array) = items.as_array() else {
            return false;
        };
        if !array
            .iter()
            .filter_map(|value| value.as_str())
            .any(|id| same_id(id, item))
        {
            return false;
        }
    }
    if let Some(tag) = obj.get("tag") {
        let Some(tag) = tag.as_str() else {
            return false;
        };
        let short_tag = tag.strip_prefix("minecraft:").unwrap_or(tag);
        let Some(item_id) = crate::minecraft_data::item_id_by_name(
            item.strip_prefix("minecraft:").unwrap_or(item),
        ) else {
            return false;
        };
        let Some(ids) = crate::minecraft_data::tag_items(short_tag) else {
            return false;
        };
        if !ids.contains(&item_id) {
            return false;
        }
    }
    true
}

/// `EnchantmentPredicate[]` contre les enchantements d'une pile.
fn enchantment_predicates_match(
    predicates: &serde_json::Value,
    enchantments: &[crate::minecraft_data::EnchantmentInstance],
) -> bool {
    let Some(array) = predicates.as_array() else {
        return false;
    };
    for predicate in array {
        if predicate.is_null() {
            continue;
        }
        let Some(obj) = predicate.as_object() else {
            return false;
        };
        if obj.keys().any(|key| key != "enchantment" && key != "levels") {
            return false;
        }
        let wanted = obj.get("enchantment").and_then(|v| v.as_str());
        let levels = obj.get("levels");
        let bounds = levels.map(bounds_is_any).unwrap_or(true);
        match wanted {
            Some(id) => {
                let Some(found) = enchantments.iter().find(|e| same_id(id, &e.id)) else {
                    return false;
                };
                if !bounds && !bounds_match(found.level as f64, levels.unwrap()) {
                    return false;
                }
            }
            None => {
                // `EnchantmentPredicate` sans enchantement : un niveau de la
                // pile doit satisfaire les bornes.
                if bounds {
                    continue;
                }
                if !enchantments
                    .iter()
                    .any(|e| bounds_match(e.level as f64, levels.unwrap()))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// `KilledTrigger` (`player_killed_entity`/`entity_killed_player`) : champs
/// `entity` (`ContextAwarePredicate`) et `killing_blow` (`DamageSourcePredicate`).
/// `type` est toujours évalué ; `distance`/`location`/`stepping_on`/
/// `equipment`/`flags`/`nbt`/`effects`/`type_specific`/`vehicle`/`passenger`/
/// `targeted_entity`/`team` le sont quand l'instantané les porte (`None` ⇒
/// faux, jamais de faux positif). `killing_blow` absent ou `null` vaut `ANY` ;
/// sinon la source de dégâts de l'événement est requise.
fn entity_predicates_match(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "entity" && key != "killing_blow") {
        return false;
    }
    if let Some(entity) = obj.get("entity") {
        if !entity.is_null() {
            let Some(kind) = ev.entity else {
                return false;
            };
            if !entity_condition_value_matches(
                entity,
                kind,
                ev.entity_snapshot,
                ev.full_entity_snapshot,
                ev.entity_origin(),
            ) {
                return false;
            }
        }
    }
    if let Some(killing_blow) = obj.get("killing_blow") {
        if !killing_blow.is_null() {
            let Some(damage_source) = ev.damage_source else {
                return false;
            };
            if !damage_source_predicate_matches(
                killing_blow,
                damage_source,
                ev.entity_origin(),
            ) {
                return false;
            }
        }
    }
    true
}

/// Champ `ContextAwarePredicate` sérialisé (`EntityPredicate.fromJson(objet,
/// champ, ctx)`) : `null` = `ANY`, tableau de conditions de butin
/// (`minecraft:entity_properties`), ou objet unique = `EntityPredicate` nu
/// (repli `wrap(fromJson(...))` de Java).
fn entity_condition_value_matches(
    value: &serde_json::Value,
    kind: &str,
    base: Option<&EntitySnapshot>,
    extra: Option<&EntitySnapshotFull>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    if value.is_null() {
        return true;
    }
    if let Some(array) = value.as_array() {
        return array
            .iter()
            .all(|element| entity_context_matches_ext(element, kind, base, extra, origin));
    }
    if let Some(object) = value.as_object() {
        return entity_predicate_view_matches(object, kind, base, extra, origin);
    }
    false
}

/// Enveloppe `ContextAwarePredicate` (`condition`/`entity`/`predicate`) avec
/// instantané étendu et origine (`reference` du joueur).
fn entity_context_matches_ext(
    predicate: &serde_json::Value,
    kind: &str,
    base: Option<&EntitySnapshot>,
    extra: Option<&EntitySnapshotFull>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    let Some(obj) = predicate.as_object() else {
        return false;
    };
    if obj
        .keys()
        .any(|key| key != "condition" && key != "entity" && key != "predicate")
    {
        return false;
    }
    if obj.get("condition").and_then(|v| v.as_str()) != Some("minecraft:entity_properties") {
        return false;
    }
    match obj.get("predicate") {
        None => true,
        Some(predicate) if predicate.is_null() => true,
        Some(predicate) => {
            let Some(predicate) = predicate.as_object() else {
                return false;
            };
            entity_predicate_view_matches(predicate, kind, base, extra, origin)
        }
    }
}

/// `EntityPredicate.matches` sur les champs disponibles du moteur (entrée
/// historique : instantané de base seul).
fn entity_predicate_obj_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    kind: &str,
    snapshot: Option<&EntitySnapshot>,
) -> bool {
    entity_predicate_view_matches(
        obj,
        kind,
        snapshot,
        None,
        snapshot.and_then(|s| s.reference),
    )
}

/// `EntityPredicate.matches` : champs de base (`EntitySnapshot`) + champs
/// étendus (`EntitySnapshotFull`). `origin` est la position du joueur du
/// contexte (`p_36609_` Java), partagée par les prédicats imbriqués.
fn entity_predicate_view_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    kind: &str,
    base: Option<&EntitySnapshot>,
    extra: Option<&EntitySnapshotFull>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    for (key, value) in obj {
        match key.as_str() {
            "type" => {
                if value.is_null() {
                    continue;
                }
                if !entity_type_matches(value, kind) {
                    return false;
                }
            }
            "distance" => {
                if value.is_null() {
                    continue;
                }
                let Some(base) = base else {
                    return false;
                };
                let Some(location) = base.location.as_ref() else {
                    return false;
                };
                let Some((px, py, pz)) = origin.or(base.reference) else {
                    return false;
                };
                if !distance_predicate_matches(
                    value,
                    (px, py, pz),
                    (location.x, location.y, location.z),
                ) {
                    return false;
                }
            }
            "location" => {
                let snapshot = base.and_then(|base| base.location.as_ref());
                if !location_predicate_matches_value(value, snapshot) {
                    return false;
                }
            }
            "stepping_on" => {
                let snapshot = base.and_then(|base| base.stepping_on.as_ref());
                if !location_predicate_matches_value(value, snapshot) {
                    return false;
                }
            }
            "equipment" => {
                let equipment = base.and_then(|base| base.equipment.as_ref());
                if !equipment_predicate_matches(value, equipment) {
                    return false;
                }
            }
            "flags" => {
                let flags = base.and_then(|base| base.flags.as_ref());
                if !flags_predicate_matches(value, flags) {
                    return false;
                }
            }
            "nbt" => {
                if value.is_null() {
                    continue;
                }
                let actual = base.and_then(|base| base.nbt.as_ref());
                if !nbt_predicate_matches(value, actual) {
                    return false;
                }
            }
            "effects" => {
                if value.is_null() {
                    continue;
                }
                let actual = extra.and_then(|extra| extra.effects.as_deref());
                if !effects_predicate_matches(value, actual) {
                    return false;
                }
            }
            "type_specific" => {
                if value.is_null() {
                    continue;
                }
                let subtype = extra.and_then(|extra| extra.sub_predicate.as_ref());
                if !entity_sub_predicate_matches(value, subtype, base, origin) {
                    return false;
                }
            }
            "vehicle" => {
                if value.is_null() {
                    continue;
                }
                let Some(vehicle) = extra.and_then(|extra| extra.vehicle.as_deref()) else {
                    return false;
                };
                if !nested_entity_predicate_matches(value, vehicle, origin) {
                    return false;
                }
            }
            "passenger" => {
                if value.is_null() {
                    continue;
                }
                let Some(extra) = extra else {
                    return false;
                };
                if !extra.passengers.iter().any(|passenger| {
                    nested_entity_predicate_matches(value, passenger, origin)
                }) {
                    return false;
                }
            }
            "targeted_entity" => {
                if value.is_null() {
                    continue;
                }
                let Some(target) = extra.and_then(|extra| extra.targeted_entity.as_deref()) else {
                    return false;
                };
                if !nested_entity_predicate_matches(value, target, origin) {
                    return false;
                }
            }
            "team" => {
                if value.is_null() {
                    continue;
                }
                let Some(expected) = value.as_str() else {
                    return false;
                };
                let Some(actual) = extra.and_then(|extra| extra.team.as_deref()) else {
                    return false;
                };
                if actual != expected {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// `EntityPredicate` imbriqué (`vehicle`/`passenger`/`targeted_entity`) : même
/// origine que le parent ; les champs de base viennent de `snapshot.base`, les
/// champs étendus de `snapshot` lui-même.
fn nested_entity_predicate_matches(
    value: &serde_json::Value,
    snapshot: &EntitySnapshotFull,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    entity_predicate_view_matches(
        obj,
        &snapshot.base.kind,
        Some(&snapshot.base),
        Some(snapshot),
        origin.or(snapshot.base.reference),
    )
}

/// `EntityPredicate.matches` pour un instantané complet.
fn entity_snapshot_full_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    snapshot: &EntitySnapshotFull,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    entity_predicate_view_matches(
        obj,
        &snapshot.base.kind,
        Some(&snapshot.base),
        Some(snapshot),
        origin.or(snapshot.base.reference),
    )
}

/// `MobEffectsPredicate.matches` : chaque effet attendu doit être actif avec
/// `amplifier`/`duration` dans les bornes et `ambient`/`visible` conformes.
/// `None` (effets inconnus) ⇒ faux (aucun faux positif).
fn effects_predicate_matches(
    value: &serde_json::Value,
    effects: Option<&[ActiveEffectSnapshot]>,
) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    let Some(effects) = effects else {
        return false;
    };
    for (id, spec) in obj {
        let Some(spec) = spec.as_object() else {
            return false;
        };
        if spec.keys().any(|key| {
            !matches!(key.as_str(), "amplifier" | "duration" | "ambient" | "visible")
        }) {
            return false;
        }
        let Some(actual) = effects.iter().find(|effect| same_id(&effect.effect, id)) else {
            return false;
        };
        if let Some(amplifier) = spec.get("amplifier") {
            if !amplifier.is_null()
                && !bounds_match(actual.amplifier as f64, amplifier)
            {
                return false;
            }
        }
        if let Some(duration) = spec.get("duration") {
            if !duration.is_null() && !bounds_match(actual.duration as f64, duration) {
                return false;
            }
        }
        if let Some(ambient) = spec.get("ambient") {
            if !ambient.is_null() {
                let Some(ambient) = ambient.as_bool() else {
                    return false;
                };
                if actual.ambient != ambient {
                    return false;
                }
            }
        }
        if let Some(visible) = spec.get("visible") {
            if !visible.is_null() {
                let Some(visible) = visible.as_bool() else {
                    return false;
                };
                if actual.visible != visible {
                    return false;
                }
            }
        }
    }
    true
}

/// `EffectsChangedTrigger` : `effects` (`MobEffectsPredicate`) et `source`
/// (`ContextAwarePredicate` d'entité source). Aucun champ Vanilla hors ces
/// deux clés.
fn effects_changed_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    ev: &EventData,
) -> bool {
    if obj.keys().any(|key| key != "effects" && key != "source") {
        return false;
    }
    if let Some(effects) = obj.get("effects") {
        if !effects.is_null() && !effects_predicate_matches(effects, ev.effects) {
            return false;
        }
    }
    if let Some(source) = obj.get("source") {
        if !source.is_null() {
            let Some(snapshot) = ev.source_snapshot else {
                return false;
            };
            let origin = snapshot.base.reference;
            if !entity_condition_value_matches(
                source,
                &snapshot.base.kind,
                Some(&snapshot.base),
                Some(snapshot),
                origin,
            ) {
                return false;
            }
        }
    }
    true
}

/// `DamageSourcePredicate.matches` (champs 1.20.1 : `tags`, `direct_entity`,
/// `source_entity`). `origin` = position du joueur (référence des
/// `EntityPredicate` imbriqués). `tags` utilise la table locale des tags de
/// `DamageType` (`DamageTypeTagsProvider` 1.20.1) ; une source sans
/// `damage_type` rend tout prédicat `tags` faux.
fn damage_source_predicate_matches(
    value: &serde_json::Value,
    snapshot: &DamageSourceSnapshot,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj
        .keys()
        .any(|key| !matches!(key.as_str(), "tags" | "direct_entity" | "source_entity"))
    {
        return false;
    }
    if let Some(tags) = obj.get("tags") {
        if !tags.is_null() {
            let Some(array) = tags.as_array() else {
                return false;
            };
            for tag in array {
                // Un tableau vide ne contraint rien (comme la boucle Java) ;
                // un tag non résolu faute de `damage_type` connu rend faux.
                let Some(damage_type) = snapshot.damage_type.as_deref() else {
                    return false;
                };
                let Some(tag_obj) = tag.as_object() else {
                    return false;
                };
                if tag_obj.keys().any(|key| key != "id" && key != "expected") {
                    return false;
                }
                let Some(id) = tag_obj.get("id").and_then(|v| v.as_str()) else {
                    return false;
                };
                let Some(expected) = tag_obj.get("expected").and_then(|v| v.as_bool()) else {
                    return false;
                };
                if damage_type_in_tag(id, damage_type) != expected {
                    return false;
                }
            }
        }
    }
    let checks = [
        ("direct_entity", snapshot.direct_entity.as_deref()),
        ("source_entity", snapshot.source_entity.as_deref()),
    ];
    for (field, entity) in checks {
        let Some(predicate) = obj.get(field) else {
            continue;
        };
        if predicate.is_null() {
            continue;
        }
        let Some(entity) = entity else {
            return false;
        };
        let Some(predicate_obj) = predicate.as_object() else {
            return false;
        };
        if !entity_snapshot_full_matches(predicate_obj, entity, origin) {
            return false;
        }
    }
    true
}

/// `EntitySubPredicate.matches` (`type_specific`). Un objet sans `"type"` ou
/// `"type": "any"` vaut `ANY` (comme `EntitySubPredicate.fromJson`).
fn entity_sub_predicate_matches(
    value: &serde_json::Value,
    subtype: Option<&EntitySubPredicateSnapshot>,
    base: Option<&EntitySnapshot>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    let Some(type_value) = obj.get("type") else {
        return true;
    };
    if type_value.is_null() {
        return true;
    }
    let Some(kind) = type_value.as_str() else {
        return false;
    };
    let short = kind.strip_prefix("minecraft:").unwrap_or(kind);
    if short == "any" {
        return true;
    }
    match short {
        "lightning" => {
            if obj.keys().any(|key| {
                !matches!(key.as_str(), "type" | "blocks_set_on_fire" | "entity_struck")
            }) {
                return false;
            }
            let Some(EntitySubPredicateSnapshot::Lightning(lightning)) = subtype else {
                return false;
            };
            if let Some(bounds) = obj.get("blocks_set_on_fire") {
                if !bounds.is_null()
                    && !bounds_match(lightning.blocks_set_on_fire as f64, bounds)
                {
                    return false;
                }
            }
            if let Some(struck) = obj.get("entity_struck") {
                if !struck.is_null()
                    && !lightning
                        .entity_struck
                        .iter()
                        .any(|entity| nested_entity_predicate_matches(struck, entity, origin))
                {
                    return false;
                }
            }
            true
        }
        "fishing_hook" => {
            if obj.keys().any(|key| {
                !matches!(key.as_str(), "type" | "in_open_water")
            }) {
                return false;
            }
            // `FishingHookPredicate.fromJson` sans `in_open_water` renvoie
            // `ANY`, qui matche toute entité sans test de type.
            let Some(value) = obj.get("in_open_water") else {
                return true;
            };
            if value.is_null() {
                return true;
            }
            let (Some(EntitySubPredicateSnapshot::FishingHook { in_open_water }), Some(expected)) =
                (subtype, value.as_bool())
            else {
                return false;
            };
            *in_open_water == expected
        }
        "player" => {
            if obj.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "type"
                        | "level"
                        | "gamemode"
                        | "stats"
                        | "recipes"
                        | "advancements"
                        | "looking_at"
                )
            }) {
                return false;
            }
            let Some(EntitySubPredicateSnapshot::Player(player)) = subtype else {
                return false;
            };
            player_sub_predicate_matches(obj, player, base, origin)
        }
        "slime" => {
            if obj.keys().any(|key| !matches!(key.as_str(), "type" | "size")) {
                return false;
            }
            let Some(EntitySubPredicateSnapshot::Slime { size }) = subtype else {
                return false;
            };
            match obj.get("size") {
                None => true,
                Some(value) if value.is_null() => true,
                Some(value) => bounds_match(*size as f64, value),
            }
        }
        "cat" | "frog" | "axolotl" | "boat" | "fox" | "mooshroom" | "painting" | "rabbit"
        | "horse" | "llama" | "villager" | "parrot" | "tropical_fish" => {
            if obj
                .keys()
                .any(|key| !matches!(key.as_str(), "type" | "variant"))
            {
                return false;
            }
            let Some(expected) = obj.get("variant").and_then(|value| value.as_str()) else {
                return false;
            };
            let actual = match (short, subtype) {
                ("cat", Some(EntitySubPredicateSnapshot::Cat { variant })) => variant,
                ("frog", Some(EntitySubPredicateSnapshot::Frog { variant })) => variant,
                ("axolotl", Some(EntitySubPredicateSnapshot::Axolotl { variant })) => variant,
                ("boat", Some(EntitySubPredicateSnapshot::Boat { variant })) => variant,
                ("fox", Some(EntitySubPredicateSnapshot::Fox { variant })) => variant,
                ("mooshroom", Some(EntitySubPredicateSnapshot::Mooshroom { variant })) => variant,
                ("painting", Some(EntitySubPredicateSnapshot::Painting { variant })) => variant,
                ("rabbit", Some(EntitySubPredicateSnapshot::Rabbit { variant })) => variant,
                ("horse", Some(EntitySubPredicateSnapshot::Horse { variant })) => variant,
                ("llama", Some(EntitySubPredicateSnapshot::Llama { variant })) => variant,
                ("villager", Some(EntitySubPredicateSnapshot::Villager { variant })) => variant,
                ("parrot", Some(EntitySubPredicateSnapshot::Parrot { variant })) => variant,
                (
                    "tropical_fish",
                    Some(EntitySubPredicateSnapshot::TropicalFish { variant }),
                ) => variant,
                _ => return false,
            };
            same_id(expected, actual)
        }
        _ => false,
    }
}

/// `PlayerPredicate.matches` sur un [`PlayerPredicateSnapshot`] : `level`,
/// `gamemode`, `stats`, `recipes`, `advancements` et `looking_at`.
fn player_sub_predicate_matches(
    obj: &serde_json::Map<String, serde_json::Value>,
    player: &PlayerPredicateSnapshot,
    base: Option<&EntitySnapshot>,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    if let Some(level) = obj.get("level") {
        if !level.is_null() && !bounds_is_any(level) {
            let Some(actual) = player.level else {
                return false;
            };
            if !bounds_match(actual as f64, level) {
                return false;
            }
        }
    }
    if let Some(gamemode) = obj.get("gamemode") {
        if !gamemode.is_null() {
            let Some(name) = gamemode.as_str() else {
                return false;
            };
            // `GameType.byName(s, null)` : "" ou nom inconnu ⇒ null (ANY).
            if matches!(name, "survival" | "creative" | "adventure" | "spectator") {
                let Some(actual) = player.game_mode.as_deref() else {
                    return false;
                };
                if actual != name {
                    return false;
                }
            }
        }
    }
    if let Some(stats) = obj.get("stats") {
        if !stats.is_null() {
            let Some(array) = stats.as_array() else {
                return false;
            };
            if !array.is_empty() {
                let Some(actual_stats) = player.stats.as_deref() else {
                    return false;
                };
                for entry in array {
                    let Some(entry_obj) = entry.as_object() else {
                        return false;
                    };
                    if entry_obj
                        .keys()
                        .any(|key| !matches!(key.as_str(), "type" | "stat" | "value"))
                    {
                        return false;
                    }
                    let (Some(stat_type), Some(stat)) = (
                        entry_obj.get("type").and_then(|v| v.as_str()),
                        entry_obj.get("stat").and_then(|v| v.as_str()),
                    ) else {
                        return false;
                    };
                    // `StatsCounter.getValue` : stat absente = 0.
                    let value = actual_stats
                        .iter()
                        .find(|s| {
                            same_id(&s.stat_type, stat_type) && same_id(&s.stat, stat)
                        })
                        .map_or(0, |s| s.value);
                    if let Some(bounds) = entry_obj.get("value") {
                        if !bounds.is_null() && !bounds_match(value as f64, bounds) {
                            return false;
                        }
                    }
                }
            }
        }
    }
    if let Some(recipes) = obj.get("recipes") {
        if !recipes.is_null() {
            let Some(map) = recipes.as_object() else {
                return false;
            };
            if !map.is_empty() {
                let Some(known) = player.recipes.as_ref() else {
                    return false;
                };
                for (id, expected) in map {
                    let Some(expected) = expected.as_bool() else {
                        return false;
                    };
                    let actual = known.iter().any(|known_id| same_id(known_id, id));
                    if actual != expected {
                        return false;
                    }
                }
            }
        }
    }
    if let Some(advancements) = obj.get("advancements") {
        if !advancements.is_null() {
            let Some(map) = advancements.as_object() else {
                return false;
            };
            if !map.is_empty() {
                let Some(known) = player.advancements.as_ref() else {
                    return false;
                };
                for (adv_id, spec) in map {
                    let Some(def) = advancement_registry().get(canonical_id(adv_id)) else {
                        return false;
                    };
                    let progress = known
                        .iter()
                        .find(|(key, _)| same_id(key, adv_id))
                        .map(|(_, progress)| progress);
                    if let Some(expected_done) = spec.as_bool() {
                        let actual_done = progress.is_some_and(|p| p.done);
                        if actual_done != expected_done {
                            return false;
                        }
                    } else if let Some(criteria_spec) = spec.as_object() {
                        for (criterion, expected) in criteria_spec {
                            let Some(expected) = expected.as_bool() else {
                                return false;
                            };
                            if !def.criteria.iter().any(|name| name == criterion) {
                                return false;
                            }
                            let actual = progress
                                .is_some_and(|p| p.done_criteria.contains(criterion));
                            if actual != expected {
                                return false;
                            }
                        }
                    } else {
                        return false;
                    }
                }
            }
        }
    }
    if let Some(looking_at) = obj.get("looking_at") {
        if !looking_at.is_null() {
            let Some(target) = player.looking_at.as_deref() else {
                return false;
            };
            // `lookingAt.matches(serverplayer, entity)` : origine = position
            // du joueur (et non celle de l'entité visée).
            let player_pos = origin.or_else(|| {
                base.and_then(|base| base.location.as_ref())
                    .map(|location| (location.x, location.y, location.z))
            });
            if !nested_entity_predicate_matches(looking_at, target, player_pos) {
                return false;
            }
        }
    }
    true
}

/// `EntityTypePredicate` : id exact ou tag d'entité (`#minecraft:raiders`).
/// Les tags sont résolus par la table locale [`entity_type_in_tag`]
/// (`EntityTypeTagsProvider` 1.20.1).
fn entity_type_matches(value: &serde_json::Value, kind: &str) -> bool {
    if let Some(id) = value.as_str() {
        if let Some(tag) = id.strip_prefix('#') {
            return entity_type_in_tag(tag, kind);
        }
        return same_id(id, kind);
    }
    let Some(array) = value.as_array() else {
        return false;
    };
    array.iter().filter_map(|v| v.as_str()).any(|id| {
        if let Some(tag) = id.strip_prefix('#') {
            entity_type_in_tag(tag, kind)
        } else {
            same_id(id, kind)
        }
    })
}

/// Tags de types d'entité Vanilla 1.20.1 (`EntityTypeTagsProvider`, générateur
/// de données du client.jar) : `impact_projectiles` inclut `arrows`.
fn entity_type_in_tag(tag: &str, kind: &str) -> bool {
    let short = tag.strip_prefix('#').unwrap_or(tag);
    let short = short.strip_prefix("minecraft:").unwrap_or(short);
    let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
    match short {
        "skeletons" => matches!(kind, "skeleton" | "stray" | "wither_skeleton"),
        "raiders" => matches!(
            kind,
            "evoker" | "pillager" | "ravager" | "vindicator" | "illusioner" | "witch"
        ),
        "beehive_inhabitors" => kind == "bee",
        "arrows" => matches!(kind, "arrow" | "spectral_arrow"),
        "impact_projectiles" => matches!(
            kind,
            "arrow"
                | "spectral_arrow"
                | "snowball"
                | "fireball"
                | "small_fireball"
                | "egg"
                | "trident"
                | "dragon_fireball"
                | "wither_skull"
        ),
        "powder_snow_walkable_mobs" => {
            matches!(kind, "rabbit" | "endermite" | "silverfish" | "fox")
        }
        "axolotl_hunt_targets" => matches!(
            kind,
            "tropical_fish" | "pufferfish" | "salmon" | "cod" | "squid" | "glow_squid" | "tadpole"
        ),
        "axolotl_always_hostiles" => matches!(kind, "drowned" | "guardian" | "elder_guardian"),
        "freeze_immune_entity_types" => {
            matches!(kind, "stray" | "polar_bear" | "snow_golem" | "wither")
        }
        "freeze_hurts_extra_types" => matches!(kind, "strider" | "blaze" | "magma_cube"),
        "frog_food" => matches!(kind, "slime" | "magma_cube"),
        "fall_damage_immune" => matches!(
            kind,
            "iron_golem"
                | "snow_golem"
                | "shulker"
                | "allay"
                | "bat"
                | "bee"
                | "blaze"
                | "cat"
                | "chicken"
                | "ghast"
                | "phantom"
                | "magma_cube"
                | "ocelot"
                | "parrot"
                | "wither"
        ),
        "dismounts_underwater" => matches!(
            kind,
            "camel"
                | "chicken"
                | "donkey"
                | "horse"
                | "llama"
                | "mule"
                | "pig"
                | "ravager"
                | "spider"
                | "strider"
                | "trader_llama"
                | "zombie_horse"
        ),
        _ => false,
    }
}

/// Tags de `DamageType` Vanilla 1.20.1 (`DamageTypeTagsProvider`) : les tags
/// composites (`bypasses_shield`, `avoids_guardian_thorns`,
/// `always_hurts_ender_dragons`) incluent leurs tags parents. Les clés sont
/// celles du registre `DamageTypes` (`out_of_world`, `falling_anvil`…).
fn damage_type_in_tag(tag: &str, damage_type: &str) -> bool {
    let short = tag.strip_prefix('#').unwrap_or(tag);
    let short = short.strip_prefix("minecraft:").unwrap_or(short);
    let damage_type = damage_type
        .strip_prefix("minecraft:")
        .unwrap_or(damage_type);
    match short {
        "damages_helmet" => matches!(
            damage_type,
            "falling_anvil" | "falling_block" | "falling_stalactite"
        ),
        "bypasses_armor" => matches!(
            damage_type,
            "on_fire"
                | "in_wall"
                | "cramming"
                | "drown"
                | "fly_into_wall"
                | "generic"
                | "wither"
                | "dragon_breath"
                | "starve"
                | "fall"
                | "freeze"
                | "stalagmite"
                | "magic"
                | "indirect_magic"
                | "out_of_world"
                | "generic_kill"
                | "sonic_boom"
                | "outside_border"
        ),
        "bypasses_shield" => {
            matches!(
                damage_type,
                "on_fire"
                    | "in_wall"
                    | "cramming"
                    | "drown"
                    | "fly_into_wall"
                    | "generic"
                    | "wither"
                    | "dragon_breath"
                    | "starve"
                    | "fall"
                    | "freeze"
                    | "stalagmite"
                    | "magic"
                    | "indirect_magic"
                    | "out_of_world"
                    | "generic_kill"
                    | "sonic_boom"
                    | "outside_border"
                    | "falling_anvil"
                    | "falling_stalactite"
            )
        }
        "bypasses_invulnerability" => matches!(damage_type, "out_of_world" | "generic_kill"),
        "bypasses_effects" => damage_type == "starve",
        "bypasses_resistance" => matches!(damage_type, "out_of_world" | "generic_kill"),
        "bypasses_enchantments" => damage_type == "sonic_boom",
        "is_fire" => matches!(
            damage_type,
            "in_fire"
                | "on_fire"
                | "lava"
                | "hot_floor"
                | "unattributed_fireball"
                | "fireball"
        ),
        "is_projectile" => matches!(
            damage_type,
            "arrow"
                | "trident"
                | "mob_projectile"
                | "unattributed_fireball"
                | "fireball"
                | "wither_skull"
                | "thrown"
        ),
        "witch_resistant_to" => matches!(
            damage_type,
            "magic" | "indirect_magic" | "sonic_boom" | "thorns"
        ),
        "is_explosion" => matches!(
            damage_type,
            "fireworks" | "explosion" | "player_explosion" | "bad_respawn_point"
        ),
        "is_fall" => matches!(damage_type, "fall" | "stalagmite"),
        "is_drowning" => damage_type == "drown",
        "is_freezing" => damage_type == "freeze",
        "is_lightning" => damage_type == "lightning_bolt",
        "no_anger" => damage_type == "mob_attack_no_aggro",
        "no_impact" => damage_type == "drown",
        "always_most_significant_fall" => damage_type == "out_of_world",
        "wither_immune_to" => damage_type == "drown",
        "ignites_armor_stands" => damage_type == "in_fire",
        "burns_armor_stands" => damage_type == "on_fire",
        "avoids_guardian_thorns" => {
            matches!(
                damage_type,
                "magic"
                    | "thorns"
                    | "fireworks"
                    | "explosion"
                    | "player_explosion"
                    | "bad_respawn_point"
            )
        }
        "always_triggers_silverfish" => damage_type == "magic",
        "always_hurts_ender_dragons" => matches!(
            damage_type,
            "fireworks" | "explosion" | "player_explosion" | "bad_respawn_point"
        ),
        _ => false,
    }
}

/// `DistancePredicate` : `x/y/z` en valeur absolue, `horizontal`/`absolute` en
/// carrés (`matchesSqr`), avec les `float` de Vanilla.
fn distance_predicate_matches(
    value: &serde_json::Value,
    from: (f64, f64, f64),
    to: (f64, f64, f64),
) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    let f = (from.0 - to.0) as f32;
    let f1 = (from.1 - to.1) as f32;
    let f2 = (from.2 - to.2) as f32;
    for (key, bound) in obj {
        match key.as_str() {
            "x" => {
                if !bounds_match(f.abs() as f64, bound) {
                    return false;
                }
            }
            "y" => {
                if !bounds_match(f1.abs() as f64, bound) {
                    return false;
                }
            }
            "z" => {
                if !bounds_match(f2.abs() as f64, bound) {
                    return false;
                }
            }
            "horizontal" => {
                if !bounds_match_sqr((f * f + f2 * f2) as f64, bound) {
                    return false;
                }
            }
            "absolute" => {
                if !bounds_match_sqr((f * f + f1 * f1 + f2 * f2) as f64, bound) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// `placed_block` : `conditions.location` est un tableau de conditions de
/// butin. `block_state_property` (bloc + `StatePropertiesPredicate`) est porté,
/// ainsi que `any_of`/`all_of`/`location_check` (décalages relatifs lus dans le
/// voisinage fourni par [`BlockContext`]).
fn placed_location_matches(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "location") {
        return false;
    }
    let Some(block) = ev.block else {
        return false;
    };
    let Some(predicates) = obj.get("location") else {
        return true;
    };
    let Some(array) = predicates.as_array() else {
        return false;
    };
    let context = ev.block_context.cloned().unwrap_or_else(|| BlockContext {
        block: block.to_string(),
        state: ev.block_state.unwrap_or(0),
        ..BlockContext::default()
    });
    array
        .iter()
        .all(|predicate| placed_condition_matches(predicate, &context))
}

/// Condition de butin d'un `placed_block` à un décalage relatif.
fn placed_condition_matches(predicate: &serde_json::Value, context: &BlockContext) -> bool {
    let Some(obj) = predicate.as_object() else {
        return false;
    };
    match obj.get("condition").and_then(|v| v.as_str()) {
        Some("minecraft:block_state_property") => {
            if obj
                .keys()
                .any(|key| key != "condition" && key != "block" && key != "properties")
            {
                return false;
            }
            let Some(expected) = obj.get("block").and_then(|v| v.as_str()) else {
                return false;
            };
            if !same_id(expected, &context.block) {
                return false;
            }
            match obj.get("properties") {
                None => true,
                Some(properties) => state_properties_match(properties, context.state),
            }
        }
        Some("minecraft:any_of") | Some("minecraft:all_of") => {
            let all = obj.get("condition").and_then(|v| v.as_str())
                == Some("minecraft:all_of");
            let Some(terms) = obj.get("terms").and_then(|v| v.as_array()) else {
                return false;
            };
            if all {
                terms.iter().all(|term| placed_condition_matches(term, context))
            } else {
                terms.iter().any(|term| placed_condition_matches(term, context))
            }
        }
        Some("minecraft:location_check") => {
            let Some(location) = obj.get("predicate") else {
                return false;
            };
            let dx = offset(obj.get("offsetX"));
            let dy = offset(obj.get("offsetY"));
            let dz = offset(obj.get("offsetZ"));
            let Some((block, state)) = context.at(dx, dy, dz) else {
                return false;
            };
            let snapshot = LocationSnapshot {
                block: Some(block.to_string()),
                block_state: Some(state),
                block_nbt: context.nbt_at(dx, dy, dz).cloned(),
                ..LocationSnapshot::default()
            };
            location_predicate_matches_value(location, Some(&snapshot))
        }
        _ => false,
    }
}

/// Décalage entier (`offsetX/Y/Z`) d'une condition `location_check`.
fn offset(value: Option<&serde_json::Value>) -> i32 {
    value.and_then(|v| v.as_i64()).unwrap_or(0) as i32
}

/// `EnterBlockTrigger` : `block` exact + `state` (`StatePropertiesPredicate`).
fn enter_block_matches(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "block" && key != "state") {
        return false;
    }
    let Some(block) = ev.block else {
        return false;
    };
    let Some(expected) = obj.get("block").and_then(|v| v.as_str()) else {
        return false;
    };
    if !same_id(expected, block) {
        return false;
    }
    match obj.get("state") {
        None => true,
        Some(state) => {
            let Some(state_id) = ev.block_state else {
                return false;
            };
            state_properties_match(state, state_id)
        }
    }
}

/// `LocationTrigger` : `conditions.player` est un `ContextAwarePredicate`
/// (`EntityPredicate.fromJson(objet, "player", ctx)`), évalué sur l'instantané
/// du joueur (`PlayerLocated` ou `PlayerLocatedFull`). L'événement historique
/// `Location { x, y, z, dimension }` sans instantané garde le repli
/// position/dimension.
fn player_location_matches(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "player") {
        return false;
    }
    let Some(player) = obj.get("player") else {
        return true;
    };
    if player.is_null() {
        return true;
    }
    if let Some(snapshot) = ev.entity_snapshot {
        return entity_condition_value_matches(
            player,
            &snapshot.kind,
            Some(snapshot),
            ev.full_entity_snapshot,
            ev.entity_origin().or(snapshot.reference),
        );
    }
    let Some((x, y, z)) = ev.location else {
        // Aucune donnée de joueur : seul un tableau vide (`ANY`) matche.
        return player.as_array().is_some_and(|array| array.is_empty());
    };
    // Événement historique : seuls la position et la dimension sont connues
    // (les autres champs restent faux).
    let location = LocationSnapshot {
        x,
        y,
        z,
        dimension: ev.dimension.unwrap_or("minecraft:overworld").to_string(),
        ..LocationSnapshot::default()
    };
    let snapshot = EntitySnapshot {
        kind: "player".to_string(),
        location: Some(location),
        reference: ev.location,
        ..EntitySnapshot::default()
    };
    entity_condition_value_matches(player, "player", Some(&snapshot), None, ev.location)
}

/// `LocationPredicate.matches` sur un instantané de position.
fn location_predicate_matches_value(
    location: &serde_json::Value,
    snapshot: Option<&LocationSnapshot>,
) -> bool {
    if location.is_null() {
        return true;
    }
    let Some(obj) = location.as_object() else {
        return false;
    };
    if obj.is_empty() {
        // `LocationPredicate.fromJson({})` : tous les champs ANY ⇒ matche tout.
        return true;
    }
    let Some(snapshot) = snapshot else {
        return false;
    };
    for (key, value) in obj {
        match key.as_str() {
            "position" => {
                let Some(position) = value.as_object() else {
                    return false;
                };
                for (axis, bound) in position {
                    let coordinate = match axis.as_str() {
                        "x" => snapshot.x,
                        "y" => snapshot.y,
                        "z" => snapshot.z,
                        _ => return false,
                    };
                    if !bounds_match(coordinate, bound) {
                        return false;
                    }
                }
            }
            "dimension" => {
                let Some(expected) = value.as_str() else {
                    return false;
                };
                if !same_dimension(expected, &snapshot.dimension) {
                    return false;
                }
            }
            "biome" => {
                let Some(expected) = value.as_str() else {
                    return false;
                };
                let Some(actual) = snapshot.biome.as_deref() else {
                    return false;
                };
                if !same_id(expected, actual) {
                    return false;
                }
            }
            "structure" => {
                // `LocationPredicate.fromJson` 1.20.1 : `ResourceKey<Structure>`
                // exact (pas de tag `#…` dans cette version).
                let Some(expected) = value.as_str() else {
                    return false;
                };
                let Some(actual) = snapshot.structure.as_deref() else {
                    return false;
                };
                if !same_id(expected, actual) {
                    return false;
                }
            }
            "light" => {
                let Some(light) = snapshot.light else {
                    return false;
                };
                let Some(bounds) = value.get("light") else {
                    return false;
                };
                if !bounds_match(light as f64, bounds) {
                    return false;
                }
            }
            "block" => {
                if !block_predicate_matches(value, snapshot) {
                    return false;
                }
            }
            "fluid" => {
                if !fluid_predicate_matches(value, snapshot) {
                    return false;
                }
            }
            "smokey" => {
                let Some(expected) = value.as_bool() else {
                    return false;
                };
                let Some(actual) = snapshot.smokey else {
                    return false;
                };
                if expected != actual {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Évaluation d'un `EntityPredicate` JSON (API publique pour `/execute if
/// predicate` et les tests). `origin` est l'origine du contexte (`ORIGIN` de
/// `LootContext`) ; `None` rend faux les prédicats `distance`.
pub fn entity_predicate_matches_json(
    predicate: &serde_json::Value,
    snapshot: &EntitySnapshotFull,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    entity_snapshot_full_matches_json(predicate, snapshot, origin)
}

fn entity_snapshot_full_matches_json(
    predicate: &serde_json::Value,
    snapshot: &EntitySnapshotFull,
    origin: Option<(f64, f64, f64)>,
) -> bool {
    if predicate.is_null() {
        return true;
    }
    let Some(obj) = predicate.as_object() else {
        return false;
    };
    entity_predicate_view_matches(
        obj,
        &snapshot.base.kind,
        Some(&snapshot.base),
        Some(snapshot),
        origin,
    )
}

/// Évaluation d'un `LocationPredicate` JSON sur un instantané de position.
pub fn location_predicate_matches_json(
    predicate: &serde_json::Value,
    snapshot: Option<&LocationSnapshot>,
) -> bool {
    location_predicate_matches_value(predicate, snapshot)
}

/// Évalue une condition de butin (`predicates/*.json`, `LootItemCondition` de
/// 1.20.1) dans le contexte d'une commande (`LootContextParamSets.COMMAND` :
/// `ORIGIN` = `origin`, `THIS_ENTITY` = `entity`).
///
/// Conditions portées : `all_of`, `any_of`, `inverted`, `location_check`
/// (`LocationPredicate`, offsets compris), `entity_properties` cible `this`
/// (`EntityPredicate`), `block_state_property`. Les conditions dont le paramètre
/// est absent du contexte `COMMAND` (`match_tool`, `killed_by_player`,
/// `damage_source_properties`, `entity_scores`, `weather_check`, `time_check`,
/// `value_check`, `reference`, `random_chance*`, `table_bonus`,
/// `survives_explosion`) échouent (aucun faux positif). Les champs inconnus
/// d'un prédicat rendent également faux.
///
/// `location_at` résout un instantané de position décalé (offsets
/// `offsetX/Y/Z` de `location_check`) ; `None` ⇒ décalage non résolu = faux.
pub fn loot_condition_matches_json(
    condition: &serde_json::Value,
    origin: &LocationSnapshot,
    entity: Option<&EntitySnapshotFull>,
    location_at: &dyn Fn(f64, f64, f64) -> Option<LocationSnapshot>,
) -> bool {
    match condition {
        serde_json::Value::Array(items) => items.iter().all(|item| {
            loot_condition_matches_json(item, origin, entity, location_at)
        }),
        serde_json::Value::Object(obj) => {
            let Some(kind) = obj.get("condition").and_then(|v| v.as_str()) else {
                return false;
            };
            match kind {
                "minecraft:location_check" => {
                    if obj.keys().any(|key| {
                        !matches!(
                            key.as_str(),
                            "condition" | "predicate" | "offsetX" | "offsetY" | "offsetZ"
                        )
                    }) {
                        return false;
                    }
                    let offset = |key: &str| {
                        match obj.get(key) {
                            None => Some(0.0),
                            Some(v) => v.as_f64(),
                        }
                    };
                    let (Some(dx), Some(dy), Some(dz)) =
                        (offset("offsetX"), offset("offsetY"), offset("offsetZ"))
                    else {
                        return false;
                    };
                    let shifted;
                    let snapshot = if dx == 0.0 && dy == 0.0 && dz == 0.0 {
                        Some(origin)
                    } else {
                        shifted = location_at(origin.x + dx, origin.y + dy, origin.z + dz);
                        shifted.as_ref()
                    };
                    match obj.get("predicate") {
                        None => true,
                        Some(predicate) => {
                            location_predicate_matches_value(predicate, snapshot)
                        }
                    }
                }
                "minecraft:entity_properties" => {
                    if obj.keys().any(|key| {
                        !matches!(key.as_str(), "condition" | "entity" | "predicate")
                    }) {
                        return false;
                    }
                    let target = obj
                        .get("entity")
                        .and_then(|v| v.as_str())
                        .unwrap_or("this");
                    match obj.get("predicate") {
                        None => true,
                        Some(predicate) if predicate.is_null() => true,
                        Some(predicate) => {
                            if target != "this" {
                                // `killer`/`direct_killer`/`killer_player` ne
                                // sont pas fournis par le param set `COMMAND`.
                                return false;
                            }
                            let Some(entity) = entity else {
                                return false;
                            };
                            let Some(pred_obj) = predicate.as_object() else {
                                return false;
                            };
                            entity_predicate_view_matches(
                                pred_obj,
                                &entity.base.kind,
                                Some(&entity.base),
                                Some(entity),
                                Some((origin.x, origin.y, origin.z)),
                            )
                        }
                    }
                }
                "minecraft:inverted" => {
                    if obj
                        .keys()
                        .any(|key| !matches!(key.as_str(), "condition" | "term"))
                    {
                        return false;
                    }
                    let Some(term) = obj.get("term") else {
                        return false;
                    };
                    !loot_condition_matches_json(term, origin, entity, location_at)
                }
                "minecraft:any_of" | "minecraft:all_of" => {
                    let all = kind == "minecraft:all_of";
                    if obj
                        .keys()
                        .any(|key| !matches!(key.as_str(), "condition" | "terms"))
                    {
                        return false;
                    }
                    let Some(terms) = obj.get("terms").and_then(|v| v.as_array()) else {
                        return false;
                    };
                    if all {
                        terms.iter().all(|term| {
                            loot_condition_matches_json(term, origin, entity, location_at)
                        })
                    } else {
                        terms.iter().any(|term| {
                            loot_condition_matches_json(term, origin, entity, location_at)
                        })
                    }
                }
                "minecraft:block_state_property" => {
                    if obj.keys().any(|key| {
                        !matches!(key.as_str(), "condition" | "block" | "properties")
                    }) {
                        return false;
                    }
                    let Some(expected) = obj.get("block").and_then(|v| v.as_str()) else {
                        return false;
                    };
                    let Some(actual) = origin.block.as_deref() else {
                        return false;
                    };
                    if !same_id(expected, actual) {
                        return false;
                    }
                    match obj.get("properties") {
                        None => true,
                        Some(properties) => match origin.block_state {
                            Some(state) => state_properties_match(properties, state),
                            None => properties.is_null(),
                        },
                    }
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// `ChangeDimensionTrigger` : `from` et `to` (le `from` n'est évalué que si
/// l'événement transporte la dimension d'origine).
fn changed_dimension_matches(obj: &serde_json::Map<String, serde_json::Value>, ev: &EventData) -> bool {
    if obj.keys().any(|key| key != "to" && key != "from") {
        return false;
    }
    let Some(dimension) = ev.dimension else {
        return false;
    };
    if let Some(from) = obj.get("from") {
        let Some(actual) = ev.from_dimension else {
            return false;
        };
        let Some(expected) = from.as_str() else {
            return false;
        };
        if !same_dimension(expected, actual) {
            return false;
        }
    }
    match obj.get("to") {
        None => true,
        Some(to) => to
            .as_str()
            .is_some_and(|expected| same_dimension(expected, dimension)),
    }
}

/// Tags de blocs référencés par les prédicats d'advancements 1.20.1. La table
/// locale de worldgen (`world::gen::tags`) ne contient que les tags de
/// génération : on complète ici `beehives` et `all_signs` (tags officiels du
/// client.jar, `BlockTags.getNearbyBlocks`).
fn advancement_block_tag_matches(tag: &str, block_name: &str, block_id: u16) -> bool {
    let short = tag
        .trim_start_matches('#')
        .strip_prefix("minecraft:")
        .unwrap_or_else(|| tag.trim_start_matches('#'));
    let name = block_name.strip_prefix("minecraft:").unwrap_or(block_name);
    match short {
        "beehives" => matches!(name, "beehive" | "bee_nest"),
        "all_signs" => name == "sign" || name.ends_with("_sign"),
        _ => crate::world::gen::tags::is_in_tag(tag, block_id),
    }
}

/// `BlockPredicate.matches` (`blocks`, `tag`, `state`, `nbt`).
/// `nbt` compare `BlockEntity.saveWithFullMetadata()` au NBT fourni par
/// `LocationSnapshot.block_nbt` (`None` ⇒ tout `nbt` non nul faux, jamais de
/// faux positif).
fn block_predicate_matches(value: &serde_json::Value, snapshot: &LocationSnapshot) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    let block_id = snapshot
        .block_state
        .map(crate::world::block::block_of_state)
        .or_else(|| {
            snapshot
                .block
                .as_deref()
                .and_then(|name| crate::minecraft_data::id_by_name(name))
        });
    for (key, expected) in obj {
        match key.as_str() {
            "blocks" => {
                let Some(block) = snapshot.block.as_deref() else {
                    return false;
                };
                let Some(array) = expected.as_array() else {
                    return false;
                };
                if !array
                    .iter()
                    .filter_map(|v| v.as_str())
                    .any(|id| same_id(id, block))
                {
                    return false;
                }
            }
            "tag" => {
                let Some(tag) = expected.as_str() else {
                    return false;
                };
                let Some(block) = block_id else {
                    return false;
                };
                if !advancement_block_tag_matches(tag, snapshot.block.as_deref().unwrap_or(""), block) {
                    return false;
                }
            }
            "state" => {
                if expected.is_null() {
                    continue;
                }
                let Some(state) = snapshot.block_state else {
                    return false;
                };
                if !state_properties_match(expected, state) {
                    return false;
                }
            }
            "nbt" => {
                if expected.is_null() {
                    continue;
                }
                if !nbt_predicate_matches(expected, snapshot.block_nbt.as_ref()) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// `FluidPredicate.matches` (`fluid`, `tag`, `state`). `tag` est résolu par la
/// table locale [`fluid_in_tag`] (`FluidTagsProvider` 1.20.1 : `water`,
/// `lava`).
fn fluid_predicate_matches(value: &serde_json::Value, snapshot: &LocationSnapshot) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    for (key, expected) in obj {
        match key.as_str() {
            "fluid" => {
                let Some(actual) = snapshot.fluid.as_deref() else {
                    return false;
                };
                let Some(id) = expected.as_str() else {
                    return false;
                };
                if !same_id(id, actual) {
                    return false;
                }
            }
            "tag" => {
                let Some(tag) = expected.as_str() else {
                    return false;
                };
                let Some(actual) = snapshot.fluid.as_deref() else {
                    return false;
                };
                if !fluid_in_tag(tag, actual) {
                    return false;
                }
            }
            "state" => {
                if expected.is_null() {
                    continue;
                }
                let Some(state) = snapshot.fluid_state else {
                    return false;
                };
                if !state_properties_match(expected, state) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Tags de fluides Vanilla 1.20.1 (`FluidTagsProvider`) : `minecraft:water`
/// contient `water`/`flowing_water`, `minecraft:lava` contient
/// `lava`/`flowing_lava`. Le moteur ne distingue que `water`/`lava`.
fn fluid_in_tag(tag: &str, fluid: &str) -> bool {
    let short = tag.strip_prefix('#').unwrap_or(tag);
    let short = short.strip_prefix("minecraft:").unwrap_or(short);
    let fluid = fluid.strip_prefix("minecraft:").unwrap_or(fluid);
    match short {
        "water" => matches!(fluid, "water" | "flowing_water"),
        "lava" => matches!(fluid, "lava" | "flowing_lava"),
        _ => false,
    }
}

/// `StatePropertiesPredicate.matches` : valeur exacte ou `{min}`/`{max}`.
/// Les propriétés sont comparées typées (entiers, booléens) ; une valeur
/// d'énumération ne se compare qu'à l'identique.
fn state_properties_match(properties: &serde_json::Value, state: u16) -> bool {
    if properties.is_null() {
        return true;
    }
    let Some(obj) = properties.as_object() else {
        return false;
    };
    for (name, spec) in obj {
        let Some(actual) = crate::world::block::property(state, name) else {
            return false;
        };
        if let Some(expected) = spec.as_str() {
            if actual != expected {
                return false;
            }
            continue;
        }
        let Some(bounds) = spec.as_object() else {
            return false;
        };
        if bounds.keys().any(|key| key != "min" && key != "max") {
            return false;
        }
        if let Some(min) = bounds.get("min") {
            let Some(min) = min.as_str() else {
                return false;
            };
            if !property_le(min, actual) {
                return false;
            }
        }
        if let Some(max) = bounds.get("max") {
            let Some(max) = max.as_str() else {
                return false;
            };
            if !property_le(actual, max) {
                return false;
            }
        }
    }
    true
}

/// `a <= b` dans l'ordre de la propriété (entier, booléen) ; faux si le type
/// n'est pas comparable.
fn property_le(a: &str, b: &str) -> bool {
    if let (Ok(a), Ok(b)) = (a.parse::<i64>(), b.parse::<i64>()) {
        return a <= b;
    }
    if let (Ok(a), Ok(b)) = (a.parse::<bool>(), b.parse::<bool>()) {
        return !a || b;
    }
    false
}

/// `EntityEquipmentPredicate.matches` (six slots).
fn equipment_predicate_matches(
    value: &serde_json::Value,
    equipment: Option<&EquipmentSnapshot>,
) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    let Some(equipment) = equipment else {
        return false;
    };
    for (slot, predicate) in obj {
        let stack = match slot.as_str() {
            "head" => equipment.head.as_ref(),
            "chest" => equipment.chest.as_ref(),
            "legs" => equipment.legs.as_ref(),
            "feet" => equipment.feet.as_ref(),
            "mainhand" => equipment.mainhand.as_ref(),
            "offhand" => equipment.offhand.as_ref(),
            _ => return false,
        };
        if predicate.is_null() {
            continue;
        }
        let Some(stack) = stack else {
            return false;
        };
        if !item_predicate_matches_snapshot(predicate, stack) {
            return false;
        }
    }
    true
}

/// `EntityFlagsPredicate.matches`.
fn flags_predicate_matches(
    value: &serde_json::Value,
    flags: Option<&EntityFlagsSnapshot>,
) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    let Some(flags) = flags else {
        return false;
    };
    for (key, expected) in obj {
        let Some(expected) = expected.as_bool() else {
            return false;
        };
        let actual = match key.as_str() {
            "is_on_fire" => flags.on_fire,
            "is_sneaking" => flags.sneaking,
            "is_sprinting" => flags.sprinting,
            "is_swimming" => flags.swimming,
            "is_baby" => flags.baby,
            _ => return false,
        };
        if actual != expected {
            return false;
        }
    }
    true
}

/// `NbtPredicate.matches` : sous-ensemble `NbtUtils.compareNbt(expected,
/// actual, true)`. Le JSON Vanilla porte une chaîne SNBT.
fn nbt_predicate_matches(predicate: &serde_json::Value, actual: Option<&mc_anvil::nbt::Tag>) -> bool {
    if predicate.is_null() {
        return true;
    }
    let Some(text) = predicate.as_str() else {
        return false;
    };
    let Some(expected) = parse_snbt(text) else {
        return false;
    };
    let Some(actual) = actual else {
        return false;
    };
    compare_nbt(&expected, actual, true)
}

/// `NbtUtils.compareNbt` (compounds : sous-ensemble ; listes : chaque élément
/// attendu doit correspondre à un élément, dans l'ordre indifférent).
fn compare_nbt(expected: &mc_anvil::nbt::Tag, actual: &mc_anvil::nbt::Tag, partial: bool) -> bool {
    if expected.type_id() != actual.type_id() {
        return false;
    }
    match (expected, actual) {
        (mc_anvil::nbt::Tag::Compound(expected), mc_anvil::nbt::Tag::Compound(actual)) => expected
            .iter()
            .all(|(key, value)| {
                actual
                    .iter()
                    .find(|(name, _)| name == key)
                    .is_some_and(|(_, actual)| compare_nbt(value, actual, partial))
            }),
        (
            mc_anvil::nbt::Tag::List { items: expected, .. },
            mc_anvil::nbt::Tag::List { items: actual, .. },
        ) if partial => {
            if expected.is_empty() {
                return actual.is_empty();
            }
            expected
                .iter()
                .all(|value| actual.iter().any(|other| compare_nbt(value, other, partial)))
        }
        _ => expected == actual,
    }
}

/// `TagParser` réduit pour une chaîne SNBT (compounds, listes, tableaux,
/// chaînes, nombres suffixés, booléens). `None` si la syntaxe est invalide.
fn parse_snbt(text: &str) -> Option<mc_anvil::nbt::Tag> {
    let mut parser = SnbtParser { text, pos: 0 };
    parser.skip_ws();
    let tag = parser.parse_value()?;
    parser.skip_ws();
    (parser.pos == text.len()).then_some(tag)
}

struct SnbtParser<'a> {
    text: &'a str,
    pos: usize,
}

impl SnbtParser<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.bump();
        }
    }

    fn parse_value(&mut self) -> Option<mc_anvil::nbt::Tag> {
        self.skip_ws();
        use mc_anvil::nbt::Tag;
        match self.peek()? {
            '{' => self.parse_compound(),
            '[' => self.parse_list(),
            '"' | '\'' => Some(Tag::String(self.parse_quoted()?)),
            _ => self.parse_bare(),
        }
    }

    fn parse_quoted(&mut self) -> Option<String> {
        let quote = self.bump()?;
        let mut out = String::new();
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    let escaped = self.bump()?;
                    out.push(match escaped {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        other => other,
                    });
                }
                c if c == quote => return Some(out),
                c => out.push(c),
            }
        }
        None
    }

    fn parse_key(&mut self) -> Option<String> {
        self.skip_ws();
        if matches!(self.peek(), Some('"') | Some('\'')) {
            return self.parse_quoted();
        }
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == ':' || c.is_whitespace() || matches!(c, '{' | '}' | '[' | ']' | ',' | '=') {
                break;
            }
            self.bump();
        }
        (self.pos > start).then(|| self.text[start..self.pos].to_string())
    }

    fn parse_compound(&mut self) -> Option<mc_anvil::nbt::Tag> {
        use mc_anvil::nbt::Tag;
        if self.bump()? != '{' {
            return None;
        }
        let mut entries: Vec<(String, Tag)> = Vec::new();
        self.skip_ws();
        if self.peek()? == '}' {
            self.bump();
            return Some(Tag::Compound(entries));
        }
        loop {
            let key = self.parse_key()?;
            self.skip_ws();
            match self.bump()? {
                ':' | '=' => {}
                _ => return None,
            }
            let value = self.parse_value()?;
            if let Some((_, slot)) = entries.iter_mut().find(|(name, _)| name == &key) {
                *slot = value;
            } else {
                entries.push((key, value));
            }
            self.skip_ws();
            match self.bump()? {
                ',' => {
                    self.skip_ws();
                    if self.peek()? == '}' {
                        self.bump();
                        return Some(Tag::Compound(entries));
                    }
                }
                '}' => return Some(Tag::Compound(entries)),
                _ => return None,
            }
        }
    }

    fn parse_list(&mut self) -> Option<mc_anvil::nbt::Tag> {
        use mc_anvil::nbt::Tag;
        if self.bump()? != '[' {
            return None;
        }
        self.skip_ws();
        if let Some(kind) = self.peek() {
            if matches!(kind, 'B' | 'I' | 'L') {
                let save = self.pos;
                self.bump();
                if self.peek() == Some(';') {
                    self.bump();
                    return self.parse_array(kind);
                }
                self.pos = save;
            }
        }
        let mut items = Vec::new();
        let mut elem_type = 0u8;
        self.skip_ws();
        if self.peek()? == ']' {
            self.bump();
            return Some(Tag::List { elem_type, items });
        }
        loop {
            let value = self.parse_value()?;
            let ty = value.type_id();
            if elem_type == 0 {
                elem_type = ty;
            } else if elem_type != ty {
                return None;
            }
            items.push(value);
            self.skip_ws();
            match self.bump()? {
                ',' => {
                    self.skip_ws();
                    if self.peek()? == ']' {
                        self.bump();
                        return Some(Tag::List { elem_type, items });
                    }
                }
                ']' => return Some(Tag::List { elem_type, items }),
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self, kind: char) -> Option<mc_anvil::nbt::Tag> {
        use mc_anvil::nbt::Tag;
        let mut bytes = Vec::new();
        let mut ints = Vec::new();
        let mut longs = Vec::new();
        self.skip_ws();
        if self.peek()? == ']' {
            self.bump();
        } else {
            loop {
                self.skip_ws();
                let token = self.read_bare_token();
                if token.is_empty() {
                    return None;
                }
                let clean = token.trim_end_matches(['b', 'B', 's', 'S', 'l', 'L']);
                let number: i64 = clean.parse().ok()?;
                match kind {
                    'B' => bytes.push(number as i8 as u8),
                    'I' => ints.push(number as i32),
                    _ => longs.push(number),
                }
                self.skip_ws();
                match self.bump()? {
                    ',' => {}
                    ']' => break,
                    _ => return None,
                }
            }
        }
        Some(match kind {
            'B' => Tag::ByteArray(bytes),
            'I' => Tag::IntArray(ints),
            _ => Tag::LongArray(longs),
        })
    }

    fn read_bare_token(&mut self) -> String {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_whitespace() || matches!(c, ',' | ']' | '}' | '{' | '[') {
                break;
            }
            self.bump();
        }
        self.text[start..self.pos].to_string()
    }

    fn parse_bare(&mut self) -> Option<mc_anvil::nbt::Tag> {
        use mc_anvil::nbt::Tag;
        let token = self.read_bare_token();
        if token.is_empty() {
            return None;
        }
        if token.eq_ignore_ascii_case("true") {
            return Some(Tag::Byte(1));
        }
        if token.eq_ignore_ascii_case("false") {
            return Some(Tag::Byte(0));
        }
        let (body, kind) = match token.chars().last()? {
            'b' | 'B' => (&token[..token.len() - 1], Some('b')),
            's' | 'S' => (&token[..token.len() - 1], Some('s')),
            'l' | 'L' => (&token[..token.len() - 1], Some('l')),
            'f' | 'F' => (&token[..token.len() - 1], Some('f')),
            'd' | 'D' => (&token[..token.len() - 1], Some('d')),
            _ => (token.as_str(), None),
        };
        let parsed = match kind {
            Some('b') => body.parse::<i8>().ok().map(Tag::Byte),
            Some('s') => body.parse::<i16>().ok().map(Tag::Short),
            Some('l') => body.parse::<i64>().ok().map(Tag::Long),
            Some('f') => body.parse::<f32>().ok().map(Tag::Float),
            Some('d') => body.parse::<f64>().ok().map(Tag::Double),
            _ => {
                if token.contains('.') || token.contains('e') || token.contains('E') {
                    token.parse::<f64>().ok().map(Tag::Double)
                } else if let Ok(v) = token.parse::<i32>() {
                    Some(Tag::Int(v))
                } else {
                    token.parse::<i64>().ok().map(Tag::Long)
                }
            }
        };
        Some(parsed.unwrap_or(Tag::String(token)))
    }
}

/// `true` si les bornes ne contraignent rien (`ANY`).
fn bounds_is_any(bounds: &serde_json::Value) -> bool {
    if bounds.is_null() {
        return true;
    }
    if bounds.as_f64().is_some() {
        return false;
    }
    bounds
        .as_object()
        .is_some_and(|obj| !obj.contains_key("min") && !obj.contains_key("max"))
}

/// `MinMaxBounds.matchesSqr` : bornes élevées au carré.
fn bounds_match_sqr(value_sqr: f64, bounds: &serde_json::Value) -> bool {
    if bounds.is_null() {
        return true;
    }
    if let Some(number) = bounds.as_f64() {
        return value_sqr == number * number;
    }
    let Some(obj) = bounds.as_object() else {
        return false;
    };
    if obj.keys().any(|key| key != "min" && key != "max") {
        return false;
    }
    if let Some(min) = obj.get("min") {
        let Some(min) = min.as_f64() else {
            return false;
        };
        if value_sqr < min * min {
            return false;
        }
    }
    if let Some(max) = obj.get("max") {
        let Some(max) = max.as_f64() else {
            return false;
        };
        if value_sqr > max * max {
            return false;
        }
    }
    true
}

/// `MinMaxBounds.Doubles/Ints` : nombre exact, `{min}`/`{max}` inclusifs.
fn bounds_match(value: f64, bounds: &serde_json::Value) -> bool {
    if bounds.is_null() {
        return true;
    }
    if let Some(number) = bounds.as_f64() {
        return value == number;
    }
    let Some(obj) = bounds.as_object() else {
        return false;
    };
    if obj.keys().any(|key| key != "min" && key != "max") {
        return false;
    }
    if let Some(min) = obj.get("min") {
        let Some(min) = min.as_f64() else {
            return false;
        };
        if value < min {
            return false;
        }
    }
    if let Some(max) = obj.get("max") {
        let Some(max) = max.as_f64() else {
            return false;
        };
        if value > max {
            return false;
        }
    }
    true
}

/// Compare deux identifiants en ignorant le namespace `minecraft:`.
fn same_id(a: &str, b: &str) -> bool {
    a.strip_prefix("minecraft:").unwrap_or(a) == b.strip_prefix("minecraft:").unwrap_or(b)
}

/// Compare deux dimensions en acceptant les noms courts du moteur
/// (`nether`/`end` = `the_nether`/`the_end`, comme `dir_name()`).
fn same_dimension(a: &str, b: &str) -> bool {
    fn canonical(value: &str) -> &str {
        match value.strip_prefix("minecraft:").unwrap_or(value) {
            "nether" => "the_nether",
            "end" => "the_end",
            other => other,
        }
    }
    canonical(a) == canonical(b)
}

/// Biome Vanilla à une position (`OverworldGenerator::biome_key_at`), si les
/// données worldgen de la dimension sont disponibles.
pub fn biome_key_at(
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
    x: i32,
    y: i32,
    z: i32,
) -> Option<String> {
    crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
        gen.biome_key_at(x, y, z).to_string()
    })
}

/// Structure Vanilla dont une pièce contient la position
/// (`StructureManager.getStructureWithPieceAt`), si les données worldgen sont
/// disponibles. Renvoie le nom court (`bastion_remnant`, `fortress`…).
pub fn structure_key_at(
    seed: i64,
    dimension: crate::world::gen::dimension::Dimension,
    x: i32,
    y: i32,
    z: i32,
) -> Option<String> {
    crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        for start in gen.structure_starts_for_chunk(cx, cz) {
            let def = &gen.structures.structures[start.structure];
            // `StructureManager.getStructureWithPieceAt` : bounding box d'une
            // **pièce** (pas la boîte ajustée du start).
            if start
                .pieces
                .iter()
                .any(|piece| piece.base().bounding_box.is_inside(x, y, z))
            {
                return Some(def.short.to_string());
            }
        }
        None
    })
    .flatten()
}

/// Ordonnée (`v`) du cadre dans `widgets.png` : obtenu → 128, non obtenu → 154
/// (`AdvancementWidgetType.OBTAINED/UNOBTAINED`).
fn frame_v(progress: &AdvancementProgress, id: &str) -> f32 {
    if progress.is_done(id) {
        FRAME_OBTAINED_V
    } else {
        FRAME_UNOBTAINED_V
    }
}

/// Un nœud est visible si `!hidden || progress.isDone()` (Vanilla). Sans
/// donnée Java, un `hidden` reste invisible ; obtenu en Java, il apparaît.
fn widget_visible(hidden: bool, progress: &AdvancementProgress, id: &str) -> bool {
    !hidden || progress.is_done(id)
}

// ─────────────────────────────── Géométrie ──────────────────────────────────

/// `Mth.roundToward(v, d)` : plus grand multiple de `d` ≤ `v`.
pub fn rtoward(v: i32, d: i32) -> i32 {
    if d <= 0 {
        v
    } else {
        v - v.rem_euclid(d)
    }
}

/// Coin haut-gauche de la fenêtre (`AdvancementsScreen.render`, divisions entières) :
/// `((width − 252) / 2, (height − 140) / 2)`.
pub fn window_origin(gw: f32, gh: f32) -> (i32, i32) {
    (
        (gw as i32 - WINDOW_WIDTH) / 2,
        (gh as i32 - WINDOW_HEIGHT) / 2,
    )
}

/// Zone interne noire de la fenêtre : (i + 9, j + 18, 234×113) en pixels.
pub fn inside_rect(scale: f32, window: [f32; 4]) -> [f32; 4] {
    [
        window[0] + WINDOW_INSIDE_X as f32 * scale,
        window[1] + WINDOW_INSIDE_Y as f32 * scale,
        WINDOW_INSIDE_WIDTH as f32 * scale,
        WINDOW_INSIDE_HEIGHT as f32 * scale,
    ]
}

/// Ordonnée du message « aucun arbre » (`renderInside` : `j + 18 + 56 − 9/2`), en pixels.
pub fn empty_y(gh: f32, scale: f32) -> f32 {
    let (_, j) = window_origin(0.0, gh);
    (j + WINDOW_INSIDE_Y + 56 - 9 / 2) as f32 * scale
}

/// Ordonnée du `advancements.sad_label` (`renderInside` : `j + 18 + 113 − 9`), en pixels.
pub fn sad_y(gh: f32, scale: f32) -> f32 {
    let (_, j) = window_origin(0.0, gh);
    (j + WINDOW_INSIDE_Y + WINDOW_INSIDE_HEIGHT - 9) as f32 * scale
}

/// Layout de la barre d'onglets (`TabNavigationBar.arrangeElements`) :
/// renvoie (x du premier onglet, largeur d'un onglet, largeur utile `i`).
pub fn tab_bar_metrics(gw: f32, nb_tabs: usize) -> (i32, i32, i32) {
    let w = gw as i32;
    let n = (nb_tabs.max(1)) as i32;
    let i = (TAB_MAX_WIDTH.min(w) - 2 * TAB_MARGIN).max(1);
    let tab_width = rtoward(i / n, 2).max(2);
    let x = rtoward((w - i) / 2, 2);
    (x, tab_width, i)
}

// ─────────────────────────────── Layout ─────────────────────────────────────

/// `AdvancementTabType` Vanilla : position et taille de chaque onglet autour
/// de la fenêtre 252×140.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabType {
    Above,
    Below,
    Left,
    Right,
}

impl TabType {
    pub const ALL: [TabType; 4] = [
        TabType::Above,
        TabType::Below,
        TabType::Left,
        TabType::Right,
    ];

    /// `textureX`, `textureY`, largeur, hauteur, maximum (`AdvancementTabType`).
    pub fn metrics(self) -> (i32, i32, i32, i32, i32) {
        match self {
            TabType::Above => (0, 0, 28, 32, 8),
            TabType::Below => (84, 0, 28, 32, 8),
            TabType::Left => (0, 64, 32, 28, 5),
            TabType::Right => (96, 64, 32, 28, 5),
        }
    }

    /// `getX(i)`.
    pub fn x(self, i: i32) -> i32 {
        let (_, _, w, _, _) = self.metrics();
        match self {
            TabType::Above | TabType::Below => (w + 4) * i,
            TabType::Left => -w + 4,
            TabType::Right => 248,
        }
    }

    /// `getY(i)`.
    pub fn y(self, i: i32) -> i32 {
        let (_, _, _, h, _) = self.metrics();
        match self {
            TabType::Above => -h + 4,
            TabType::Below => 136,
            TabType::Left | TabType::Right => h * i,
        }
    }

    /// Décalage de l'icône de racine dans l'onglet (`AdvancementTabType.drawIcon`,
    /// offsets de `blit` 16×16 pour chaque type).
    pub fn icon_offset(self) -> (f32, f32) {
        match self {
            TabType::Above => (6.0, 9.0),
            TabType::Below => (6.0, 6.0),
            TabType::Left => (10.0, 5.0),
            TabType::Right => (6.0, 5.0),
        }
    }

    /// `AdvancementTab.create` : affecte un onglet à un type selon son index.
    pub fn for_index(mut index: i32) -> Option<(TabType, i32)> {
        for t in Self::ALL {
            let max = t.metrics().4;
            if index < max {
                return Some((t, index));
            }
            index -= max;
        }
        None
    }
}

/// Rectangle d'un onglet Vanilla (pixels) : origine fenêtre + `getX/getY`.
pub fn tab_rect(window: [f32; 4], scale: f32, index: usize) -> [f32; 4] {
    let Some((t, i)) = TabType::for_index(index as i32) else {
        return [0.0; 4];
    };
    let (_, _, w, h, _) = t.metrics();
    [
        window[0] + t.x(i) as f32 * scale,
        window[1] + t.y(i) as f32 * scale,
        w as f32 * scale,
        h as f32 * scale,
    ]
}

/// Layout de `AdvancementsScreen` (rects en pixels = GUI × `scale`).
pub struct AdvancementsLayout {
    /// Ordonnée du titre centré (`title_y = 8 · scale`, style moteur ; en Vanilla le titre
    /// est en (i + 8, j + 6) — voir `draw_advancements`).
    pub title_y: f32,
    /// Les onglets : `[(rect, libellé)]`, rects `[x, y, w, h]` en pixels, `y = 0`, `h = 24`.
    pub tabs: Vec<([f32; 4], String)>,
    /// Fenêtre 252×140 : `[(w − 252)/2, (h − 140)/2, 252, 140]` (× scale).
    pub window: [f32; 4],
    /// Bouton « Done » du moteur : `(w/2 + 4, h − 30, 150×20)` (× scale).
    pub done: [f32; 4],
    /// Ordonnée du message `advancements.empty` (centré horizontalement dans la fenêtre).
    pub empty_y: f32,
}

/// Reproduit la géométrie de `AdvancementsScreen` + `TabNavigationBar`.
/// `tab_names` : libellés ou clés de langue des onglets (cf. [`default_tabs`]).
pub fn advancements_layout(gw: f32, gh: f32, scale: f32, tab_names: &[&str]) -> AdvancementsLayout {
    let r = |x: f32, y: f32, rw: f32, rh: f32| [x * scale, y * scale, rw * scale, rh * scale];

    // Fenêtre : `AdvancementsScreen.render` (i, j) — vérifié, pas de « −30 ».
    let (wx, wy) = window_origin(gw, gh);
    let window = r(
        wx as f32,
        wy as f32,
        WINDOW_WIDTH as f32,
        WINDOW_HEIGHT as f32,
    );

    // Onglets `AdvancementTabType` autour de la fenêtre (pas de barre moteur).
    let tabs: Vec<([f32; 4], String)> = tab_names
        .iter()
        .enumerate()
        .map(|(k, name)| (tab_rect(window, scale, k), tab_label(name)))
        .collect();

    AdvancementsLayout {
        title_y: 8.0 * scale,
        tabs,
        window,
        // Vanilla 1.20.1 n'a pas de bouton Done : rect nul (fermeture Esc /
        // touche Advancements). Le champ reste pour l'API de clic.
        done: [0.0, 0.0, 0.0, 0.0],
        empty_y: empty_y(gh, scale),
    }
}

// ─────────────────────────── Arbres & onglets ───────────────────────────────

/// Identifiants des racines d'onglets (ordre canonique). Repli sur les 5
/// racines Vanilla si les données n'ont pas été chargées.
pub fn tab_roots() -> Vec<String> {
    let reg = advancement_registry();
    if reg.tabs().is_empty() {
        [
            "story/root",
            "adventure/root",
            "husbandry/root",
            "nether/root",
            "end/root",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    } else {
        reg.tabs().to_vec()
    }
}

/// Arbre (positions calculées) d'une racine, mis en cache (données statiques).
pub fn tab_tree(root: &str) -> Option<&'static TabTree> {
    static TREES: OnceLock<HashMap<String, TabTree>> = OnceLock::new();
    let trees = TREES.get_or_init(|| {
        let reg = advancement_registry();
        reg.tabs()
            .iter()
            .map(|id| (id.clone(), TabTree::build(reg, id)))
            .collect()
    });
    trees.get(root)
}

/// `DisplayInfo` d'une racine d'onglet (fond, titre…).
fn root_display(root: &str) -> Option<&'static crate::minecraft_data::DisplayInfo> {
    advancement_registry()
        .get(root)
        .and_then(|d| d.display.as_ref())
}

// ────────────────────────── État de défilement ──────────────────────────────

/// État de vue d'un onglet (`AdvancementTab.scrollX/scrollY/fade/centered`).
#[derive(Debug, Clone, Copy)]
pub struct TabView {
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub centered: bool,
    pub fade: f32,
}

impl Default for TabView {
    fn default() -> Self {
        TabView {
            scroll_x: 0.0,
            scroll_y: 0.0,
            centered: false,
            fade: 0.0,
        }
    }
}

static VIEWS: OnceLock<Mutex<HashMap<String, TabView>>> = OnceLock::new();

fn with_view<T>(root: &str, f: impl FnOnce(&mut TabView) -> T) -> T {
    let views = VIEWS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = views.lock().unwrap_or_else(|e| e.into_inner());
    let view = guard.entry(root.to_string()).or_default();
    f(view)
}

/// Défilement d'un onglet (glisser `mouseDragged` et molette) : bornes
/// `AdvancementTab.scroll` portées par [`TabTree::scroll`].
pub fn scroll_tab(root: &str, dx: f64, dy: f64) {
    let Some(tree) = tab_tree(root) else {
        return;
    };
    with_view(root, |view| {
        let (sx, sy) = tree.scroll(view.scroll_x, view.scroll_y, dx, dy);
        view.scroll_x = sx;
        view.scroll_y = sy;
        // Un défilement explicite fige la vue (Vanilla ne recentre qu'au 1er dessin).
        view.centered = true;
    });
}

/// Défilement courant `(scroll_x, scroll_y)` d'un onglet.
pub fn tab_scroll(root: &str) -> (f64, f64) {
    with_view(root, |view| (view.scroll_x, view.scroll_y))
}

/// Remet à zéro l'état de vue d'un onglet (tests / réouverture d'écran).
pub fn reset_tab_view(root: &str) {
    with_view(root, |view| *view = TabView::default());
}

/// Fondu courant d'un onglet (tests).
pub fn tab_fade(root: &str) -> f32 {
    with_view(root, |view| view.fade)
}

// ─────────────────────────── Glisser (`mouseDragged`) ───────────────────────

/// État du glissement de l'arbre. Vanilla (`AdvancementsScreen`) mémorise le
/// clic dans la fenêtre (`isScrolling`) puis **ignore le premier**
/// `mouseDragged` avant de faire défiler l'onglet actif.
struct DragState {
    active: bool,
    pending: bool,
    root: String,
}

static DRAG: Mutex<DragState> = Mutex::new(DragState {
    active: false,
    pending: false,
    root: String::new(),
});

fn drag_state() -> std::sync::MutexGuard<'static, DragState> {
    DRAG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Début du glissement : clic gauche dans la fenêtre 252×140
/// (`AdvancementsScreen.mouseClicked` → `isScrolling = true`).
pub fn begin_drag(root: &str) {
    let mut drag = drag_state();
    drag.active = true;
    drag.pending = true;
    drag.root.clear();
    drag.root.push_str(root);
}

/// Mouvement souris pendant le glissement, en unités GUI (le premier événement
/// est ignoré, comme `isScrolling`). Sans glissement actif : sans effet.
pub fn drag_by(dx: f64, dy: f64) {
    let root = {
        let mut drag = drag_state();
        if !drag.active {
            return;
        }
        if drag.pending {
            drag.pending = false;
            return;
        }
        drag.root.clone()
    };
    scroll_tab(&root, dx, dy);
}

/// Fin du glissement (`mouseReleased`).
pub fn end_drag() {
    let mut drag = drag_state();
    drag.active = false;
    drag.pending = false;
}

/// Un glissement est-il en cours ? (tests / diagnostic)
pub fn is_dragging() -> bool {
    drag_state().active
}

// ─────────────────────────────── Rendu ──────────────────────────────────────

/// Index de l'onglet sous le curseur (`AdvancementTabType.isMouseOver` : strictement
/// intérieur au rect). `mouse` en pixels.
pub fn tab_at(l: &AdvancementsLayout, x: f32, y: f32) -> Option<usize> {
    l.tabs.iter().position(|(rect, _)| {
        x > rect[0] && x < rect[0] + rect[2] && y > rect[1] && y < rect[1] + rect[3]
    })
}

/// Intersection d'un rect avec le rect interne (pas de scissor dans `GuiRenderer`).
fn clipped(rect: [f32; 4], clip: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = rect[0].max(clip[0]);
    let y0 = rect[1].max(clip[1]);
    let x1 = (rect[0] + rect[2]).min(clip[0] + clip[2]);
    let y1 = (rect[1] + rect[3]).min(clip[1] + clip[3]);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some([x0, y0, x1 - x0, y1 - y0])
    }
}

/// Rect découpé au rect interne puis dessiné (lignes de connectivité, voile).
fn draw_clipped_rect(gui: &mut GuiRenderer, clip: [f32; 4], rect: [f32; 4], color: [f32; 4]) {
    if let Some(r) = clipped(rect, clip) {
        gui.draw_rect(r, color);
    }
}

/// Région découpée au rect interne : la source est ajustée à la portion visible.
fn draw_clipped_region(
    gui: &mut GuiRenderer,
    clip: [f32; 4],
    name: &str,
    dst: [f32; 4],
    src: [f32; 4],
    color: [f32; 4],
) {
    let Some(r) = clipped(dst, clip) else {
        return;
    };
    let u0 = src[0] + (r[0] - dst[0]) / dst[2].max(1.0) * src[2];
    let v0 = src[1] + (r[1] - dst[1]) / dst[3].max(1.0) * src[3];
    let uw = r[2] / dst[2].max(1.0) * src[2];
    let vh = r[3] / dst[3].max(1.0) * src[3];
    gui.draw_region(name, r, [u0, v0, uw, vh], color);
}

/// `GuiGraphics.hLine` (échange x1/x2 si nécessaire), en pixels, découpé.
fn hline(
    gui: &mut GuiRenderer,
    clip: [f32; 4],
    scale: f32,
    x1: i32,
    x2: i32,
    y: i32,
    color: [f32; 4],
) {
    let (a, b) = if x2 < x1 { (x2, x1) } else { (x1, x2) };
    draw_clipped_rect(
        gui,
        clip,
        [
            a as f32 * scale,
            y as f32 * scale,
            (b - a + 1) as f32 * scale,
            scale,
        ],
        color,
    );
}

/// `GuiGraphics.vLine` (échange y1/y2 si nécessaire), en pixels, découpé.
fn vline(
    gui: &mut GuiRenderer,
    clip: [f32; 4],
    scale: f32,
    x: i32,
    y1: i32,
    y2: i32,
    color: [f32; 4],
) {
    let (a, b) = if y2 < y1 { (y2, y1) } else { (y1, y2) };
    draw_clipped_rect(
        gui,
        clip,
        [
            x as f32 * scale,
            a as f32 * scale,
            scale,
            (b - a + 1) as f32 * scale,
        ],
        color,
    );
}

/// Cadre de la fenêtre : bordure (1 px GUI, claire à gauche/haut, sombre à
/// droite/bas) puis la texture Vanilla `window.png` par-dessus si l'atlas la
/// contient. **Ne remplit pas** la fenêtre en noir : le centre de `window.png`
/// est transparent (comme Vanilla) et le fond noir est posé avant le contenu
/// par [`draw_advancements`] (sinon il recouvrirait l'arbre).
fn draw_window_frame(gui: &mut GuiRenderer, scale: f32, window: [f32; 4]) {
    let [x, y, w, h] = window;
    let b = scale;
    gui.draw_rect([x, y, w, b], FRAME);
    gui.draw_rect([x, y + h - b, w, b], FRAME_DARK);
    gui.draw_rect([x, y + b, b, h - 2.0 * b], FRAME);
    gui.draw_rect([x + w - b, y + b, b, h - 2.0 * b], FRAME_DARK);
    // `renderWindow` : `blit(WINDOW_LOCATION, i, j, 0, 0, 252, 140)`.
    gui.draw_region(
        "minecraft_textures_gui_advancements_window",
        window,
        [0.0, 0.0, WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32],
        WHITE,
    );
}

/// Dessine les onglets Vanilla (`AdvancementTabType.draw` + `drawIcon`) autour
/// de la fenêtre, avec les trois variantes de sprite (`tabs.png`).
fn draw_tabs(gui: &mut GuiRenderer, scale: f32, l: &AdvancementsLayout, active_tab: usize) {
    let roots = tab_roots();
    for (k, (rect, _label)) in l.tabs.iter().enumerate() {
        let Some((t, i)) = TabType::for_index(k as i32) else {
            continue;
        };
        let (tx, ty, w, h, max) = t.metrics();
        let selected = k == active_tab;
        // `AdvancementTabType.draw` : sprite gauche/milieu/droite.
        let mut u = tx;
        if i > 0 {
            u += w;
        }
        if i == max - 1 {
            u += w;
        }
        let v = if selected { ty + h } else { ty };
        gui.draw_region(
            "minecraft_textures_gui_advancements_tabs",
            *rect,
            [u as f32, v as f32, w as f32, h as f32],
            WHITE,
        );
        // `drawIcon` : icône 16×16 de la racine (offsets par type).
        let (dx, dy) = t.icon_offset();
        if let Some(root) = roots.get(k) {
            if let Some(display) = root_display(root) {
                if let Some(texture) = display.icon_texture.as_deref() {
                    gui.draw_region(
                        &texture_atlas_name(texture),
                        [
                            rect[0] + dx * scale,
                            rect[1] + dy * scale,
                            16.0 * scale,
                            16.0 * scale,
                        ],
                        [0.0, 0.0, 16.0, 16.0],
                        WHITE,
                    );
                }
            }
        }
    }
}

/// Fond de l'onglet (`AdvancementTab.drawContents`) : texture de fond 16×16
/// tuilée, décalée du défilement (`floor(scroll) % 16`), ou damier
/// `unknown_server` si la racine n'a pas de `background`. Un noir de repli est
/// dessiné dessous (si la texture n'est pas dans l'atlas, pas de trou visuel).
///
/// Vanilla blitte 17×10 tuiles (mêmes origines, `scroll % 16 + 16·n`), chacune
/// découpée au rect interne (pas de scissor dans `GuiRenderer`).
fn draw_tab_background(
    gui: &mut GuiRenderer,
    scale: f32,
    inside: [f32; 4],
    root: &str,
    sx: i32,
    sy: i32,
) {
    let background = root_display(root).and_then(|d| d.background.as_deref());
    let region = match background {
        Some(bg) => texture_atlas_name(bg),
        None => MISSING_TEXTURE_ATLAS.to_string(),
    };
    gui.draw_rect(inside, BLACK);
    for (ox, oy) in background_tile_origins(sx, sy) {
        let dst = [
            inside[0] + ox as f32 * scale,
            inside[1] + oy as f32 * scale,
            16.0 * scale,
            16.0 * scale,
        ];
        draw_clipped_region(gui, inside, &region, dst, [0.0, 0.0, 16.0, 16.0], WHITE);
    }
}

/// Origines des tuiles de fond (`AdvancementTab.drawContents`) :
/// `k = floor(scroll) % 16` (reste **signé**, comme Java), puis
/// `k + 16·n` pour `n = −1…15` et `−1…8` (17×10 tuiles). Les tuiles négatives
/// couvrent la bande gauche/haute qu'un `rem_euclid` laisserait en noir.
pub fn background_tile_origins(scroll_x: i32, scroll_y: i32) -> Vec<(i32, i32)> {
    let kx = scroll_x % 16;
    let ky = scroll_y % 16;
    let mut out = Vec::with_capacity(17 * 10);
    for ty in -1..=8 {
        for tx in -1..=15 {
            out.push((kx + 16 * tx, ky + 16 * ty));
        }
    }
    out
}

/// Couleur d'un segment de connectivité : contour noir (−16777216) ou cœur
/// blanc (−1) — `AdvancementWidget.drawConnectivity` n'utilise que ces deux
/// couleurs en 1.20.1 (pas de couleur « réussite/échec »).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineColor {
    Black,
    White,
}

/// Segment horizontal ou vertical, extrémités normalisées (incluses).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    pub color: LineColor,
}

/// Segments d'un lien parent → enfant, dans l'ordre de `drawConnectivity` :
/// 8 lignes noires (contour 3 px) puis 3 lignes blanches (cœur 1 px).
pub fn connectivity_segments(tree: &TabTree, link: &Link, sx: i32, sy: i32) -> Vec<Segment> {
    let (p, c) = link_coords(tree, link, sx, sy);
    let h = |y: i32, xa: i32, xb: i32, color: LineColor| Segment {
        x1: xa.min(xb),
        y1: y,
        x2: xa.max(xb),
        y2: y,
        color,
    };
    let v = |x: i32, ya: i32, yb: i32, color: LineColor| Segment {
        x1: x,
        y1: ya.min(yb),
        x2: x,
        y2: ya.max(yb),
        color,
    };
    vec![
        // `drawInside = true` : contour noir.
        h(p.1 - 1, p.2, p.0, LineColor::Black),
        h(p.1, p.2 + 1, p.0, LineColor::Black),
        h(p.1 + 1, p.2, p.0, LineColor::Black),
        h(c.1 - 1, c.0, p.2 - 1, LineColor::Black),
        h(c.1, c.0, p.2 - 1, LineColor::Black),
        h(c.1 + 1, c.0, p.2 - 1, LineColor::Black),
        v(p.2 - 1, c.1, p.1, LineColor::Black),
        v(p.2 + 1, c.1, p.1, LineColor::Black),
        // `drawInside = false` : cœur blanc.
        h(p.1, p.2, p.0, LineColor::White),
        h(c.1, c.0, p.2, LineColor::White),
        v(p.2, c.1, p.1, LineColor::White),
    ]
}

/// Liens parent → enfant (`AdvancementWidget.drawConnectivity`) : passe noire
/// (contour 3 px) puis passe blanche (cœur 1 px), découpées au rect interne.
/// Deux passes globales (comme Vanilla : tous les noirs, puis tous les blancs).
fn draw_connectivity(
    gui: &mut GuiRenderer,
    scale: f32,
    inside: [f32; 4],
    tree: &TabTree,
    sx: i32,
    sy: i32,
) {
    for link in tree.links() {
        for seg in connectivity_segments(tree, &link, sx, sy) {
            let color = match seg.color {
                LineColor::Black => BLACK,
                LineColor::White => WHITE,
            };
            if seg.y1 == seg.y2 {
                hline(gui, inside, scale, seg.x1, seg.x2, seg.y1, color);
            } else {
                vline(gui, inside, scale, seg.x1, seg.y1, seg.y2, color);
            }
        }
    }
}

/// Coordonnées d'un lien : `(p_center_x, p_center_y, p_right_x)` et
/// `(c_center_x, c_center_y)` — mêmes formules que `drawConnectivity`.
fn link_coords(tree: &TabTree, link: &Link, sx: i32, sy: i32) -> ((i32, i32, i32), (i32, i32)) {
    let parent = &tree.nodes[link.parent];
    let child = &tree.nodes[link.child];
    (
        (
            sx + parent.px() + 13,
            sy + parent.py() + 13,
            sx + parent.px() + 30,
        ),
        (sx + child.px() + 13, sy + child.py() + 13),
    )
}

/// Nœuds visibles (`AdvancementWidget.draw`) : cadre `widgets.png` puis icône.
/// Le cadre est « obtenu » (v = 128, couleur du frame) quand le joueur Java a
/// l'advancement, sinon « non obtenu » (v = 154, gris). Les `hidden` restent
/// invisibles tant qu'ils ne sont pas obtenus (Vanilla).
fn draw_widgets(
    gui: &mut GuiRenderer,
    scale: f32,
    inside: [f32; 4],
    tree: &TabTree,
    sx: i32,
    sy: i32,
    progress: &AdvancementProgress,
) {
    let reg = advancement_registry();
    for node in &tree.nodes {
        let Some(display) = reg.get(&node.id).and_then(|d| d.display.as_ref()) else {
            continue;
        };
        if !widget_visible(display.hidden, progress, &node.id) {
            continue; // `!hidden || progress.isDone()`.
        }
        let wx = (sx + node.px()) as f32;
        let wy = (sy + node.py()) as f32;
        // `draw` : cadre à (x + 3, y), 26×26, u = frame, v = 128 obtenu / 154 non obtenu.
        draw_clipped_region(
            gui,
            inside,
            WIDGETS_ATLAS,
            [
                inside[0] + (wx + 3.0) * scale,
                inside[1] + wy * scale,
                WIDGET_SIZE * scale,
                WIDGET_SIZE * scale,
            ],
            [
                display.frame.texture_u(),
                frame_v(progress, &node.id),
                26.0,
                26.0,
            ],
            WHITE,
        );
        // Icône 16×16 à (x + 8, y + 5).
        if let Some(tex) = &display.icon_texture {
            draw_clipped_region(
                gui,
                inside,
                &texture_atlas_name(tex),
                [
                    inside[0] + (wx + 8.0) * scale,
                    inside[1] + (wy + 5.0) * scale,
                    16.0 * scale,
                    16.0 * scale,
                ],
                [0.0, 0.0, 16.0, 16.0],
                WHITE,
            );
        }
    }
}

/// Replie des mots sur `max` (largeurs via `width_of`), greedy — repli
/// documenté de `StringSplitter.splitLines`.
fn wrap_words(words: &[&str], width_of: impl Fn(&str) -> f32, max: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in words {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if current.is_empty() || width_of(&candidate) <= max {
            current = candidate;
        } else {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Largeur `Font.width` en unités GUI (`Mth.ceil` de la largeur du splitter).
fn text_gui_width(gui: &GuiRenderer, text: &str, scale: f32) -> f32 {
    (gui.text_width(text, scale) / scale).ceil()
}

/// `StringSplitter.headByWidth` : plus long préfixe dont la largeur cumulée
/// tient dans `max_width` (coupe au caractère). Même sémantique que
/// `draw/render/gui/text::head_by_width`, sans accès aux largeurs internes.
fn head_by_width(text: &str, max_width: f32, width_of: impl Fn(&str) -> f32) -> String {
    let mut used = 0.0;
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        let mut buf = [0u8; 4];
        let advance = width_of(ch.encode_utf8(&mut buf));
        used += advance;
        if used > max_width {
            break;
        }
        end = index + ch.len_utf8();
    }
    text[..end].to_string()
}

/// `AdvancementWidget.findOptimalLines` : essaie les largeurs
/// `l − {0, 10, −10, 25, −25}`, garde la première à ±10 px de `l`, sinon la
/// plus proche. `splitLines` est approximé par [`wrap_words`] (mots entiers).
fn find_optimal_lines(
    text: &str,
    max_width: f32,
    width_of: impl Fn(&str) -> f32,
) -> Vec<String> {
    let words: Vec<&str> = text.split(' ').collect();
    let mut best: Option<(f32, Vec<String>)> = None;
    for offset in [0.0, 10.0, -10.0, 25.0, -25.0] {
        let lines = wrap_words(&words, &width_of, max_width - offset);
        let max_line = lines.iter().map(|l| width_of(l)).fold(0.0, f32::max);
        let diff = (max_line - max_width).abs();
        if diff <= 10.0 {
            return lines;
        }
        if best.as_ref().is_none_or(|(best_diff, _)| diff < *best_diff) {
            best = Some((diff, lines));
        }
    }
    best.map(|(_, lines)| lines)
        .unwrap_or_else(|| vec![String::new()])
}

/// Contenu mesuré du survol (`AdvancementWidget` constructeur + `drawHover`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct TooltipContent {
    /// Titre tronqué à `TITLE_MAX_WIDTH` (163 px, `substrByWidth`).
    title: String,
    /// Description repliée par `findOptimalLines` (autant de lignes de 9 px).
    description: Vec<String>,
    /// `this.width` : `max(29 + titre + réserve « j/i », lignes) + 3 + 5`.
    width: i32,
}

/// Reproduit le constructeur d'`AdvancementWidget` : troncature du titre,
/// réserve de largeur du texte de progression, repli de la description, puis
/// `width = l + TITLE_PADDING_LEFT + TITLE_PADDING_RIGHT` (3 + 5).
fn tooltip_content(
    title: &str,
    description: &str,
    max_criteria: usize,
    width_of: impl Fn(&str) -> f32,
) -> TooltipContent {
    let title = head_by_width(title, TITLE_MAX_WIDTH, &width_of);
    let digits = max_criteria.to_string().len() as f32;
    let suffix = if max_criteria > 1 {
        // `font.width("  ") + font.width("0") * digits * 2 + font.width("/")`.
        width_of("  ") + width_of("0") * digits * 2.0 + width_of("/")
    } else {
        0.0
    };
    let mut line_width = 29.0 + width_of(&title) + suffix;
    let description = if description.is_empty() {
        Vec::new()
    } else {
        find_optimal_lines(description, line_width, &width_of)
    };
    for line in &description {
        line_width = line_width.max(width_of(line));
    }
    TooltipContent {
        title,
        description,
        width: (line_width + 3.0 + 5.0) as i32,
    }
}

/// `AdvancementWidget.drawHover` : `flag` place le tooltip à gauche du nœud si
/// `windowX + scrollX + widgetX + width + 26 >= screen.width` (l'axe X de la
/// souris n'intervient pas), et `i1` est le coin gauche.
pub fn hover_tooltip_x(
    window_x: i32,
    scroll_x: i32,
    widget_x: i32,
    width: i32,
    screen_width: i32,
) -> (bool, i32) {
    let left = window_x + scroll_x + widget_x + width + 26 >= screen_width;
    let x = if left {
        scroll_x + widget_x - width + 26 + 6
    } else {
        scroll_x + widget_x
    };
    (left, x)
}

/// `flag1` : description dessinée au-dessus quand
/// `113 − scrollY − widgetY − 26 <= 6 + lignes·9`.
pub fn hover_description_above(scroll_y: i32, widget_y: i32, lines: usize) -> bool {
    113 - scroll_y - widget_y - 26 <= 6 + lines as i32 * 9
}

/// `AdvancementWidgetType` (1.20.1) : index de texture `v = 0` obtenu /
/// `v = 26` non obtenu pour la barre, `128 + index·26` pour le cadre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvancementWidgetType {
    Obtained,
    Unobtained,
}

impl AdvancementWidgetType {
    pub fn index(self) -> i32 {
        match self {
            Self::Obtained => 0,
            Self::Unobtained => 1,
        }
    }

    /// `v` de la barre de progression dans `widgets.png`.
    pub fn bar_v(self) -> f32 {
        match self {
            Self::Obtained => PROGRESS_BAR_DONE_V,
            Self::Unobtained => PROGRESS_BAR_V,
        }
    }
}

/// `drawHover` : découpe de la barre de progression.
/// Renvoie `(j, type_gauche, type_droite)` — `j = floor(percent·width)` puis
/// les cas particuliers Vanilla (`>= 1`, `< 2`, `> width − 2`).
pub fn hover_progress_bar(
    width: i32,
    percent: f32,
) -> (i32, AdvancementWidgetType, AdvancementWidgetType) {
    let mut j = (percent * width as f32).floor() as i32;
    if percent >= 1.0 {
        (width / 2, AdvancementWidgetType::Obtained, AdvancementWidgetType::Obtained)
    } else if j < 2 {
        j = width / 2;
        (
            j,
            AdvancementWidgetType::Unobtained,
            AdvancementWidgetType::Unobtained,
        )
    } else if j > width - 2 {
        (
            width / 2,
            AdvancementWidgetType::Obtained,
            AdvancementWidgetType::Obtained,
        )
    } else {
        (
            j,
            AdvancementWidgetType::Obtained,
            AdvancementWidgetType::Unobtained,
        )
    }
}

/// Rectangles `(dst, src)` des deux blits de la barre de progression du survol
/// (`drawHover`) : `dst` relatif au contenu, `src` en pixels de `widgets.png`.
/// La barre commence à `i1` (le coin du tooltip), pas au nœud : quand le
/// tooltip bascule à gauche, elle s'étend à gauche du cadre.
pub fn hover_progress_bar_parts(
    tooltip_x: i32,
    y: i32,
    width: i32,
    percent: f32,
) -> Vec<([f32; 4], [f32; 4])> {
    let (j, left, right) = hover_progress_bar(width, percent);
    let k = width - j;
    let mut out = Vec::with_capacity(2);
    if j > 0 {
        out.push((
            [tooltip_x as f32, y as f32, j as f32, 26.0],
            [0.0, left.bar_v(), j as f32, 26.0],
        ));
    }
    if k > 0 {
        out.push((
            [(tooltip_x + j) as f32, y as f32, k as f32, 26.0],
            [200.0 - k as f32, right.bar_v(), k as f32, 26.0],
        ));
    }
    out
}

/// Rectangles `(dst, src)` de
/// `blitNineSliced(widgets.png, x, y, width, height, 10, 200, 26, 0, 52)`.
/// Coordonnées de destination relatives au coin de la boîte ; source en pixels
/// de `widgets.png`. Les trois bandes centrales sont étirées (le contenu
/// 180×6 de `widgets.png` est uni, identique à `blitRepeating`).
pub fn description_box_parts(width: i32, height: i32) -> Vec<([f32; 4], [f32; 4])> {
    let sx = DESC_BOX_SLICE.min(width / 2).max(0) as f32;
    let sy = DESC_BOX_SLICE.min(height / 2).max(0) as f32;
    let w = width as f32;
    let h = height as f32;
    let (sw, sh, v) = (DESC_BOX_WIDTH, DESC_BOX_HEIGHT, DESC_BOX_V);
    let mut out = Vec::with_capacity(9);
    let mut part = |dx: f32, dy: f32, dw: f32, dh: f32, u: f32, vv: f32, uw: f32, uh: f32| {
        if dw > 0.0 && dh > 0.0 {
            out.push(([dx, dy, dw, dh], [u, vv, uw, uh]));
        }
    };
    // Haut.
    part(0.0, 0.0, sx, sy, 0.0, v, sx, sy);
    part(sx, 0.0, w - 2.0 * sx, sy, sx, v, sw - 2.0 * sx, sy);
    part(w - sx, 0.0, sx, sy, sw - sx, v, sx, sy);
    // Milieu.
    part(0.0, sy, sx, h - 2.0 * sy, 0.0, v + sy, sx, sh - 2.0 * sy);
    part(
        sx,
        sy,
        w - 2.0 * sx,
        h - 2.0 * sy,
        sx,
        v + sy,
        sw - 2.0 * sx,
        sh - 2.0 * sy,
    );
    part(
        w - sx,
        sy,
        sx,
        h - 2.0 * sy,
        sw - sx,
        v + sy,
        sx,
        sh - 2.0 * sy,
    );
    // Bas.
    part(0.0, h - sy, sx, sy, 0.0, v + sh - sy, sx, sy);
    part(sx, h - sy, w - 2.0 * sx, sy, sx, v + sh - sy, sw - 2.0 * sx, sy);
    part(w - sx, h - sy, sx, sy, sw - sx, v + sh - sy, sx, sy);
    out
}

/// Tooltip du nœud survolé (`AdvancementWidget.drawHover`) : boîte nine-sliced
/// de description, barre de progression obtenue/non obtenue, cadre redessiné,
/// titre blanc (ombré, tronqué à 163 px), texte de progression `« j/i »`,
/// description colorée par le frame (sans ombre), icône redessinée au-dessus.
fn draw_widget_tooltip(
    gui: &mut GuiRenderer,
    scale: f32,
    inside: [f32; 4],
    tree: &TabTree,
    index: usize,
    sx: i32,
    sy: i32,
    window_x: i32,
    screen_w: i32,
    progress: &AdvancementProgress,
) {
    let node = &tree.nodes[index];
    let Some(display) = advancement_registry()
        .get(&node.id)
        .and_then(|d| d.display.as_ref())
    else {
        return;
    };
    let max_criteria = advancement_registry()
        .get(&node.id)
        .map(|d| d.requirements.len())
        .unwrap_or(0);
    let content = tooltip_content(
        &display.title.resolve(),
        &display.description.resolve(),
        max_criteria,
        |text| text_gui_width(gui, text, scale),
    );
    let width = content.width;
    let lines = content.description.len();
    let wx = sx + node.px();
    let wy = sy + node.py();

    // `drawHover` : `flag` compare la **fenêtre** (et non la souris) au bord
    // droit de l'écran ; `flag1` dépend du scroll, pas de la souris.
    let (above, tooltip_x) = hover_tooltip_x(window_x, sx, node.px(), width, screen_w);
    let desc_above = hover_description_above(sy, node.py(), lines);
    let box_h = 32 + lines as i32 * 9;

    // `blitNineSliced(WIDGETS_LOCATION, i1, l[+26−j1], width, j1, 10, 200, 26, 0, 52)`.
    if !content.description.is_empty() {
        let box_y = if desc_above { wy + 26 - box_h } else { wy };
        for (dst, src) in description_box_parts(width, box_h) {
            gui.draw_region(
                WIDGETS_ATLAS,
                [
                    inside[0] + (tooltip_x as f32 + dst[0]) * scale,
                    inside[1] + (box_y as f32 + dst[1]) * scale,
                    dst[2] * scale,
                    dst[3] * scale,
                ],
                src,
                WHITE,
            );
        }
    }

    // Barre de progression : partie gauche `u = 0`, partie droite
    // `u = 200 − reste`, `v = 0` obtenu / `26` non obtenu (drawHover).
    let percent = progress.percent(&node.id);
    for (dst, src) in hover_progress_bar_parts(tooltip_x, wy, width, percent) {
        gui.draw_region(
            WIDGETS_ATLAS,
            [
                inside[0] + dst[0] * scale,
                inside[1] + dst[1] * scale,
                dst[2] * scale,
                dst[3] * scale,
            ],
            src,
            WHITE,
        );
    }

    // `drawHover` redessine le cadre par-dessus la barre (ligne 224 du Java) :
    // `v = 128 + type.index·26`, type obtenu seulement si `percent >= 1`.
    gui.draw_region(
        WIDGETS_ATLAS,
        [
            inside[0] + (wx + 3) as f32 * scale,
            inside[1] + wy as f32 * scale,
            WIDGET_SIZE * scale,
            WIDGET_SIZE * scale,
        ],
        [
            display.frame.texture_u(),
            frame_v(progress, &node.id),
            26.0,
            26.0,
        ],
        WHITE,
    );

    // Titre (`drawString` avec ombre, blanc −1).
    let (tx, ty) = if above {
        (tooltip_x + 5, wy + 9)
    } else {
        (wx + 32, wy + 9)
    };
    gui.draw_text(
        &content.title,
        inside[0] + tx as f32 * scale,
        inside[1] + ty as f32 * scale,
        scale,
        WHITE,
    );

    // Texte de progression (`progress.getProgressText()`, blanc, aligné à
    // droite) — réservé dans la largeur même quand `requirements <= 1` n'en
    // affiche aucun.
    if let Some(text) = progress.progress_text(&node.id) {
        let text_w = text_gui_width(gui, &text, scale) as i32;
        let px = if above {
            wx - text_w
        } else {
            wx + width - text_w - 5
        };
        gui.draw_text(
            &text,
            inside[0] + px as f32 * scale,
            inside[1] + (wy + 9) as f32 * scale,
            scale,
            WHITE,
        );
    }

    // Description : couleur du frame, `shadow = false` (`drawString(..., false)`).
    let desc_color = frame_chat_color(display.frame);
    for (i, line) in content.description.iter().enumerate() {
        let dy = if desc_above {
            wy + 26 - box_h + 7 + i as i32 * 9
        } else {
            wy + 9 + 17 + i as i32 * 9
        };
        gui.draw_text_no_shadow(
            line,
            inside[0] + (tooltip_x + 5) as f32 * scale,
            inside[1] + dy as f32 * scale,
            scale,
            desc_color,
        );
    }

    // Icône redessinée au-dessus du voile (`drawHover` termine par `renderItem`).
    if let Some(tex) = &display.icon_texture {
        gui.draw_region(
            &texture_atlas_name(tex),
            [
                inside[0] + (wx + 8) as f32 * scale,
                inside[1] + (wy + 5) as f32 * scale,
                16.0 * scale,
                16.0 * scale,
            ],
            [0.0, 0.0, 16.0, 16.0],
            WHITE,
        );
    }
}

/// Voile + tooltip (`AdvancementTab.drawTooltips`) : fondu 0 → 0.3 quand un
/// nœud est survolé, sinon 0 ; le contenu est assombri (`fill(0, 0, 234, 113,
/// fade·255 << 24)`), puis le tooltip du nœud survolé est dessiné. Le fondu est
/// mis à jour **après** le dessin, comme Vanilla.
fn draw_tooltips(
    gui: &mut GuiRenderer,
    scale: f32,
    inside: [f32; 4],
    tree: &TabTree,
    mouse: (f32, f32),
    window_x: i32,
    screen_w: i32,
    progress: &AdvancementProgress,
) {
    let (sx, sy) = {
        let (sx, sy) = tab_scroll(&tree.root);
        (sx.floor() as i32, sy.floor() as i32)
    };
    // Souris relative au contenu, en unités GUI (Vanilla : `renderTooltips`).
    let mx = ((mouse.0 - inside[0]) / scale).floor() as i32;
    let my = ((mouse.1 - inside[1]) / scale).floor() as i32;
    // `widgets.values()` : premier widget dont `isMouseOver` est vrai. Un widget
    // `hidden` non obtenu n'est jamais survolable (`isMouseOver` renvoie false),
    // mais reste dans la carte : on filtre sans s'arrêter au premier nœud
    // superposé.
    let hovered = if mx > 0 && mx < WINDOW_INSIDE_WIDTH && my > 0 && my < WINDOW_INSIDE_HEIGHT
    {
        tree.nodes.iter().position(|node| {
            let x = sx + node.px();
            let y = sy + node.py();
            let over = mx >= x && mx <= x + 26 && my >= y && my <= y + 26;
            over && advancement_registry()
                .get(&node.id)
                .and_then(|d| d.display.as_ref())
                .map(|d| widget_visible(d.hidden, progress, &node.id))
                .unwrap_or(false)
        })
    } else {
        None
    };

    let fade = with_view(&tree.root, |view| view.fade);
    if fade > 0.0 {
        draw_clipped_rect(gui, inside, inside, [0.0, 0.0, 0.0, fade]);
    }
    if let Some(index) = hovered {
        draw_widget_tooltip(
            gui, scale, inside, tree, index, sx, sy, window_x, screen_w, progress,
        );
    }
    with_view(&tree.root, |view| {
        if hovered.is_some() {
            view.fade = (view.fade + FADE_IN).min(FADE_MAX);
        } else {
            view.fade = (view.fade - FADE_OUT).max(0.0);
        }
    });
}

/// Dessine l'écran « Advancements » complet : fond dirt, fenêtre 252×140,
/// arbre Vanilla de l'onglet actif (ou « aucun arbre » le cas échéant), barre
/// d'onglets, titre, tooltips et bouton Done.
///
/// `active_tab` = indice de l'onglet sélectionné, `empty` = « aucun arbre reçu »
/// (n'a d'effet que si les données ne sont pas chargées — cf. en-tête),
/// `java` = advancements du joueur Java : leur état `done` colore les cadres de
/// l'arbre Vanilla (aucune liste de remplacement), `mouse` = position du curseur
/// en pixels.
pub fn draw_advancements(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &AdvancementsLayout,
    active_tab: usize,
    empty: bool,
    java: Option<&[JavaAdvancement]>,
    mouse: (f32, f32),
) {
    let (sw, sh) = gui.screen;

    // `Screen.renderBackground` : dirt assombrie (0.25).
    draw_dirt_background(gui, scale, 0.0);

    // Fond de fenêtre (repli si `window.png` est absent de l'atlas) : le centre
    // de la texture est transparent, le contenu est dessiné par-dessus, puis le
    // cadre (`renderWindow`) — ordre Vanilla `renderBackground` → `renderInside`
    // → `renderWindow`.
    gui.draw_rect(l.window, BLACK);

    let roots = tab_roots();
    let tree = roots.get(active_tab).and_then(|root| tab_tree(root));
    let inside = inside_rect(scale, l.window);
    // `AdvancementProgress` global (tous onglets confondus) : `done`, critères
    // et `requirements` alimentent cadres, visibilité et tooltip ; vide en
    // monde natif (aucun advancement obtenu).
    let progress = java.map(AdvancementProgress::from_java).unwrap_or_default();

    // `renderInside` : onglet sélectionné → arbre Vanilla ; sinon placeholder
    // `advancements.empty` (seulement si aucune donnée n'est chargée).
    let no_trees = l.tabs.is_empty() || (tree.is_none() && empty);
    if let Some(tree) = tree {
        let (sx, sy) = with_view(&tree.root, |view| {
            if !view.centered {
                let (cx, cy) = tree.centered_scroll();
                view.scroll_x = cx;
                view.scroll_y = cy;
                view.centered = true;
            }
            (view.scroll_x.floor() as i32, view.scroll_y.floor() as i32)
        });
        draw_tab_background(gui, scale, inside, &tree.root, sx, sy);
        draw_connectivity(gui, scale, inside, tree, sx, sy);
        draw_widgets(gui, scale, inside, tree, sx, sy, &progress);
    } else if no_trees {
        gui.draw_rect(inside, BLACK);
        let cx = inside[0] + inside[2] / 2.0;
        let msg = empty_label();
        let mw = gui.text_width(msg, scale);
        gui.draw_text(msg, cx - mw / 2.0, l.empty_y, scale, WHITE);
        let sad = sad_label();
        let sw2 = gui.text_width(sad, scale);
        // `renderInside` : j + 18 + 113 − 9.
        let sy = sad_y(sh / scale, scale);
        gui.draw_text(sad, cx - sw2 / 2.0, sy, scale, WHITE);
    } else {
        gui.draw_rect(inside, BLACK);
    }

    // `renderWindow` : cadre 252×140 (noir + bordure + texture Vanilla).
    draw_window_frame(gui, scale, l.window);

    // Onglets `AdvancementTabType` : Vanilla ne les dessine que si `tabs > 1`.
    let multi = l.tabs.len() > 1;
    if multi {
        draw_tabs(gui, scale, l, active_tab);
    }

    // Titre `gui.advancements` : `renderWindow` → (i + 8, j + 6), 0x404040.
    let title = screen_title();
    gui.draw_text(
        title,
        l.window[0] + 8.0 * scale,
        l.window[1] + 6.0 * scale,
        scale,
        TITLE_GRAY,
    );

    // `renderTooltips` : voile + tooltip du nœud survolé, par-dessus la fenêtre.
    if let Some(tree) = tree {
        draw_tooltips(
            gui,
            scale,
            inside,
            tree,
            mouse,
            (l.window[0] / scale) as i32,
            (sw / scale) as i32,
            &progress,
        );
    }

    // `renderTooltips` (suite) : titre de l'onglet survolé, même si l'onglet
    // n'est pas sélectionné (`advancementtab.getTitle()`). Le libellé du
    // layout est déjà le titre traduit de la racine.
    if multi {
        if let Some(k) = tab_at(l, mouse.0, mouse.1) {
            let title = l.tabs[k].1.clone();
            crate::ui::tooltip::draw_plain(gui, scale, mouse, &[title]);
        }
    }
}

// ─────────────────────────────── Tests ──────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// Positions à 320×240 (échelle 1), d'après `AdvancementsScreen` + `TabNavigationBar`.
    #[test]
    fn advancements_layout_positions_320x240() {
        let names = ["Minecraft", "Adventure", "Husbandry", "Nether", "The End"];
        let l = advancements_layout(320.0, 240.0, 1.0, &names);

        // Titre moteur centré : (width/2, 8).
        assert_eq!(l.title_y, 8.0);

        // Fenêtre : i = (320 − 252)/2 = 34, j = (240 − 140)/2 = 50 (PAS de « −30 »).
        assert_eq!(window_origin(320.0, 240.0), (34, 50));
        assert_eq!(l.window, [34.0, 50.0, 252.0, 140.0]);
        // Zone interne : (i + 9, j + 18, 234×113).
        assert_eq!(inside_rect(1.0, l.window), [43.0, 68.0, 234.0, 113.0]);

        // « aucun arbre » : j + 18 + 56 − 9/2 = 50 + 70 = 120 ; sad_label : 50 + 122 = 172.
        assert_eq!(l.empty_y, 120.0);
        assert_eq!(empty_y(240.0, 1.0), 120.0);
        assert_eq!(sad_y(240.0, 1.0), 172.0);

        // Onglets `AdvancementTabType.ABOVE` autour de la fenêtre : 28×32,
        // x = 34 + 32·k, y = 50 − 28 = 22 (5 onglets < max 8).
        assert_eq!(l.tabs.len(), 5);
        assert_eq!(l.tabs[0].0, [34.0, 22.0, 28.0, 32.0]);
        assert_eq!(l.tabs[1].0, [66.0, 22.0, 28.0, 32.0]);
        assert_eq!(l.tabs[2].0, [98.0, 22.0, 28.0, 32.0]);
        assert_eq!(l.tabs[3].0, [130.0, 22.0, 28.0, 32.0]);
        assert_eq!(l.tabs[4].0, [162.0, 22.0, 28.0, 32.0]);
        // Libellés transmis tels quels (clé inconnue ⇒ libellé).
        assert_eq!(l.tabs[0].1, "Minecraft");
        assert_eq!(l.tabs[4].1, "The End");
        // Clic : strictement à l'intérieur du 2e onglet (x 66…94, y 22…54).
        assert_eq!(tab_at(&l, 70.0, 30.0), Some(1));
        assert_eq!(tab_at(&l, 66.0, 30.0), None); // bord gauche : `isMouseOver` est strict
        assert_eq!(tab_at(&l, 10.0, 30.0), None); // hors de la fenêtre
        assert_eq!(tab_at(&l, 70.0, 60.0), None); // sous l'onglet

        // Vanilla 1.20.1 n'a pas de bouton Done (rect nul).
        assert_eq!(l.done, [0.0, 0.0, 0.0, 0.0]);

        // Échelle 2 : tous les rects doublent.
        let s2 = advancements_layout(320.0, 240.0, 2.0, &names);
        assert_eq!(s2.title_y, 16.0);
        assert_eq!(s2.window, [68.0, 100.0, 504.0, 280.0]);
        assert_eq!(s2.empty_y, 240.0);
        assert_eq!(s2.tabs[0].0, [68.0, 44.0, 56.0, 64.0]);
        assert_eq!(s2.done, [0.0, 0.0, 0.0, 0.0]);
    }

    /// Positionnement des onglets hors du cas « 5 onglets au-dessus » : les
    /// types `BELOW` (8), `LEFT` (5) et `RIGHT` (5) de `AdvancementTabType`,
    /// leurs offsets d'icône, et la sélection (`tab_at`) sur chacun.
    #[test]
    fn onglets_types_positions_et_icones() {
        // `AdvancementTab.create` : ABOVE 0..7, BELOW 8..15, LEFT 16..20,
        // RIGHT 21..25, puis plus de place (max 26 onglets).
        assert_eq!(TabType::for_index(0), Some((TabType::Above, 0)));
        assert_eq!(TabType::for_index(7), Some((TabType::Above, 7)));
        assert_eq!(TabType::for_index(8), Some((TabType::Below, 0)));
        assert_eq!(TabType::for_index(15), Some((TabType::Below, 7)));
        assert_eq!(TabType::for_index(16), Some((TabType::Left, 0)));
        assert_eq!(TabType::for_index(20), Some((TabType::Left, 4)));
        assert_eq!(TabType::for_index(21), Some((TabType::Right, 0)));
        assert_eq!(TabType::for_index(25), Some((TabType::Right, 4)));
        assert_eq!(TabType::for_index(26), None);

        // `AdvancementTabType.drawIcon` (offsets 16×16 dans l'onglet).
        assert_eq!(TabType::Above.icon_offset(), (6.0, 9.0));
        assert_eq!(TabType::Below.icon_offset(), (6.0, 6.0));
        assert_eq!(TabType::Left.icon_offset(), (10.0, 5.0));
        assert_eq!(TabType::Right.icon_offset(), (6.0, 5.0));

        let names: Vec<&str> = (0..26).map(|_| "Tab").collect();
        let l = advancements_layout(320.0, 240.0, 1.0, &names);
        assert_eq!(l.tabs.len(), 26);
        // Fenêtre (34, 50). ABOVE : y = 50 − 32 + 4 = 22, x = 34 + 32·i.
        assert_eq!(l.tabs[7].0, [34.0 + 32.0 * 7.0, 22.0, 28.0, 32.0]);
        // BELOW : y = 50 + 136 = 186, même pas de 32 en x.
        assert_eq!(l.tabs[8].0, [34.0, 186.0, 28.0, 32.0]);
        assert_eq!(l.tabs[15].0, [34.0 + 32.0 * 7.0, 186.0, 28.0, 32.0]);
        // LEFT : x = 34 − 28 = 6, y = 50 + 28·i.
        assert_eq!(l.tabs[16].0, [6.0, 50.0, 32.0, 28.0]);
        assert_eq!(l.tabs[20].0, [6.0, 50.0 + 28.0 * 4.0, 32.0, 28.0]);
        // RIGHT : x = 34 + 248 = 282, y = 50 + 28·i.
        assert_eq!(l.tabs[21].0, [282.0, 50.0, 32.0, 28.0]);
        assert_eq!(l.tabs[25].0, [282.0, 50.0 + 28.0 * 4.0, 32.0, 28.0]);

        // Chaque onglet est sélectionnable en son centre, et l'onglet actif
        // passé à `draw_advancements` est bien celui dont on lit l'arbre.
        for (k, (rect, _)) in l.tabs.iter().enumerate() {
            let cx = rect[0] + rect[2] / 2.0;
            let cy = rect[1] + rect[3] / 2.0;
            assert_eq!(tab_at(&l, cx, cy), Some(k), "centre de l'onglet {k}");
        }
    }

    /// Les onglets viennent des vraies racines : libellés + arbre correct par
    /// onglet (`adv_tab` → `story/adventure/husbandry/nether/end`).
    #[test]
    fn onglets_et_arbres_reels() {
        assert!(crate::minecraft_data::init(), "données Prismarine absentes");
        let labels = default_tabs();
        assert_eq!(
            labels,
            vec!["Minecraft", "Adventure", "Husbandry", "Nether", "The End"]
        );
        let roots = tab_roots();
        assert_eq!(
            roots,
            vec![
                "story/root",
                "adventure/root",
                "husbandry/root",
                "nether/root",
                "end/root"
            ]
        );
        // Chaque index d'onglet (clic sur la barre) → le bon arbre.
        let l = advancements_layout(320.0, 240.0, 1.0, &labels);
        for (k, root) in roots.iter().enumerate() {
            let (rect, _) = &l.tabs[k];
            assert_eq!(
                tab_at(&l, rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0),
                Some(k),
                "clic sur l'onglet {k}"
            );
            let tree = tab_tree(root).expect("arbre absent");
            assert_eq!(tree.root, *root);
            assert!(tree.node(root).is_some(), "racine absente de son arbre");
            assert!(!tree.is_empty());
            // Le libellé de l'onglet est le titre de la racine.
            let title = root_display(root).unwrap().title.resolve();
            assert_eq!(l.tabs[k].1, title);
        }
        // Le placeholder ne s'affiche plus : un onglet a un arbre.
        assert!(tab_tree(&roots[0]).is_some());
    }

    /// Tooltip : titre et description non vides, icône résolue ; la couleur de
    /// description vient du frame (le gris −5592406 est écrasé par le style).
    #[test]
    fn tooltip_titre_et_description() {
        let _ = crate::minecraft_data::init();
        let root = "story/root";
        let display = root_display(root).expect("display de story/root");
        assert_eq!(display.title.resolve(), "Minecraft");
        assert_eq!(
            display.description.resolve(),
            "The heart and story of the game"
        );
        assert_eq!(
            display.icon_texture.as_deref(),
            Some("block/grass_block_side")
        );
        // Couleurs Vanilla : titre −1 (blanc), description −5592406 (0xFFAAAAAA).
        assert_eq!(WHITE, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(
            TOOLTIP_DESC,
            [170.0 / 255.0, 170.0 / 255.0, 170.0 / 255.0, 1.0]
        );
    }

    /// Cadres résolus : `widgets.png` (u = 0/26/52 par frame, v = 154 non obtenu).
    #[test]
    fn cadres_resolus() {
        use crate::minecraft_data::Frame;
        assert_eq!(Frame::Task.texture_u(), 0.0);
        assert_eq!(Frame::Challenge.texture_u(), 26.0);
        assert_eq!(Frame::Goal.texture_u(), 52.0);
        assert_eq!(FRAME_UNOBTAINED_V, 154.0);
        assert_eq!(
            WIDGETS_ATLAS,
            texture_atlas_name("gui/advancements/widgets")
        );
        // L'asset existe (cadres dans widgets.png 256×256).
        let path = std::path::Path::new("assets/minecraft/textures/gui/advancements/widgets.png");
        assert!(path.is_file(), "widgets.png absent");
        let img = image::open(path).expect("widgets.png illisible").to_rgba8();
        assert_eq!(img.dimensions(), (256, 256));
        // Un cadre non obtenu (v=154) a bien des pixels opaques.
        assert!(img.get_pixel(2, 156)[3] > 0);
    }

    /// `FrameType.getChatColor()` : la description du survol est verte pour
    /// task/goal et violet foncé pour challenge (et non le gris −5592406, qui
    /// est écrasé par le style fusionné).
    #[test]
    fn couleurs_de_frame() {
        use crate::minecraft_data::Frame;
        let green = [0x55 as f32 / 255.0, 0xFF as f32 / 255.0, 0x55 as f32 / 255.0, 1.0];
        let purple = [0xAA as f32 / 255.0, 0.0, 0xAA as f32 / 255.0, 1.0];
        assert_eq!(frame_chat_color(Frame::Task), green);
        assert_eq!(frame_chat_color(Frame::Goal), green);
        assert_eq!(frame_chat_color(Frame::Challenge), purple);
        assert_ne!(frame_chat_color(Frame::Task), TOOLTIP_DESC);
        // Barre de progression : v = 0 obtenu / 26 non obtenu (index 0/1).
        assert_eq!(PROGRESS_BAR_DONE_V, 0.0);
        assert_eq!(PROGRESS_BAR_V, 26.0);
        assert_eq!(AdvancementWidgetType::Obtained.index(), 0);
        assert_eq!(AdvancementWidgetType::Unobtained.index(), 1);
        assert_eq!(AdvancementWidgetType::Obtained.bar_v(), 0.0);
        assert_eq!(AdvancementWidgetType::Unobtained.bar_v(), 26.0);
    }

    /// Constructeur d'`AdvancementWidget` : titre tronqué à 163 px, réserve
    /// `« j/i »` quand `requirements > 1`, description repliée par
    /// `findOptimalLines`, `width = l + 3 + 5`.
    #[test]
    fn tooltip_contenu_et_largeur() {
        // Largeur factice : 6 px par caractère (espaces compris).
        let w = |s: &str| s.chars().count() as f32 * 6.0;

        // requirements = 1 → aucune réserve ; description repliée à 35 px.
        let simple = tooltip_content("T", "aa bb cc", 1, w);
        assert_eq!(simple.title, "T");
        assert_eq!(simple.description, vec!["aa bb", "cc"]);
        // l = max(29 + 6, 30) = 35 ; width = 35 + 3 + 5.
        assert_eq!(simple.width, 43);

        // requirements = 11 (2 chiffres) → réserve 12 + 6·2·2 + 6 = 42 px.
        let multi = tooltip_content("T", "aa bb cc", 11, w);
        assert_eq!(multi.description, vec!["aa bb cc"]);
        // l = 29 + 6 + 42 = 77 ; width = 77 + 8.
        assert_eq!(multi.width, 85);

        // Titre trop long : `substrByWidth(..., 163)` (27 caractères à 6 px),
        // sans ellipse.
        let long = "A".repeat(40);
        let cut = tooltip_content(&long, "", 1, w);
        assert_eq!(cut.title.chars().count(), 27);
        assert_eq!(w(&cut.title), 162.0);
        assert_eq!(cut.description.len(), 0);
        assert_eq!(cut.width, 29 + 162 + 8);
    }

    /// `AdvancementProgress.percent` / `getProgressText` : groupes
    /// `requirements` (OU), texte `« j/i »` seulement si plus d'un groupe.
    #[test]
    fn progression_pourcentage_et_texte_tooltip() {
        let _ = crate::minecraft_data::init();
        let id = "husbandry/leash_all_frog_variants";
        assert_eq!(advancement_registry().get(id).unwrap().requirements.len(), 3);

        let mut criteria = BTreeMap::new();
        criteria.insert("minecraft:temperate".to_string(), "date".to_string());
        let partial = AdvancementProgress::from_java(&[crate::world::java_stats::JavaAdvancement {
            id: format!("minecraft:{id}"),
            done: false,
            criteria,
        }]);
        assert_eq!(partial.progress_text(id), Some("1/3".to_string()));
        assert!((partial.percent(id) - 1.0 / 3.0).abs() < 1e-6);
        // Un seul groupe → aucun texte (comme `getProgressText`).
        assert_eq!(partial.progress_text("story/root"), None);
        assert_eq!(partial.percent("story/root"), 0.0);

        // `done` importé sans critères détaillés : 1.0 et « 3/3 ».
        let done = AdvancementProgress::from_java(&[crate::world::java_stats::JavaAdvancement {
            id: format!("minecraft:{id}"),
            done: true,
            criteria: BTreeMap::new(),
        }]);
        assert_eq!(done.percent(id), 1.0);
        assert_eq!(done.progress_text(id), Some("3/3".to_string()));
    }

    /// `drawHover` : découpe de la barre (j, types obtenu/non obtenu).
    #[test]
    fn barre_progression_cas_vanilla() {
        use AdvancementWidgetType::{Obtained as O, Unobtained as U};
        // percent 0 → j < 2 → tout non obtenu, moitié de largeur.
        assert_eq!(hover_progress_bar(100, 0.0), (50, U, U));
        assert_eq!(hover_progress_bar(100, 0.01), (50, U, U));
        // Partiel : gauche obtenue, droite non obtenue.
        assert_eq!(hover_progress_bar(100, 0.5), (50, O, U));
        assert_eq!(hover_progress_bar(37, 0.5), (18, O, U));
        // > width − 2 : deux moitiés obtenues (quirk Vanilla).
        assert_eq!(hover_progress_bar(100, 0.99), (50, O, O));
        // Complet : tout obtenu.
        assert_eq!(hover_progress_bar(100, 1.0), (50, O, O));

        // Les deux blits commencent à `i1` (tooltip), pas au nœud : à gauche
        // d'un nœud à x = 180 le tooltip commence à 112, la barre aussi.
        let parts = hover_progress_bar_parts(112, 40, 100, 0.5);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0, [112.0, 40.0, 50.0, 26.0]);
        assert_eq!(parts[0].1, [0.0, 0.0, 50.0, 26.0]);
        assert_eq!(parts[1].0, [162.0, 40.0, 50.0, 26.0]);
        assert_eq!(parts[1].1, [150.0, 26.0, 50.0, 26.0]);
        let done = hover_progress_bar_parts(112, 40, 100, 1.0);
        assert_eq!(done[0].1, [0.0, 0.0, 50.0, 26.0]);
        assert_eq!(done[1].1, [150.0, 0.0, 50.0, 26.0]);
    }

    /// `drawHover` : ancrage horizontal (`flag`, quirk : fenêtre + scroll +
    /// nœud + largeur + 26 ≥ largeur écran, la souris n'intervient pas).
    #[test]
    fn ancrage_tooltip_et_description() {
        // 34 (fenêtre à 320×240) + 0 + 0 + 100 + 26 = 160 < 320.
        assert_eq!(hover_tooltip_x(34, 0, 0, 100, 320), (false, 0));
        // 34 + 180 + 100 + 26 = 340 ≥ 320 → à gauche : 180 − 100 + 32.
        assert_eq!(hover_tooltip_x(34, 0, 180, 100, 320), (true, 112));
        // La fenêtre compte : sans elle (0), le même nœud reste à droite.
        assert_eq!(hover_tooltip_x(0, 0, 180, 100, 320), (false, 180));
        // Le scroll compte aussi : 34 − 20 + 180 + 100 + 26 = 320.
        assert_eq!(hover_tooltip_x(34, -20, 180, 100, 320), (true, 92));

        // `flag1 = 113 − scrollY − widgetY − 26 <= 6 + lignes·9`.
        assert!(!hover_description_above(0, 40, 1)); // 47 > 15
        assert!(hover_description_above(0, 80, 1)); // 7 <= 15
        assert!(hover_description_above(0, 70, 3)); // 17 <= 33
        assert!(!hover_description_above(0, 50, 3)); // 37 > 33
    }

    /// Connectivité : 8 lignes noires (contour 3 px) puis 3 blanches (cœur),
    /// aux coordonnées exactes de `drawConnectivity`.
    #[test]
    fn connectivite_positions_et_couleurs() {
        let tree = tab_tree("story/root").expect("arbre story");
        // Lien racine → mine_stone : même ordonnée (y = 40).
        let link = tree
            .links()
            .into_iter()
            .find(|l| tree.nodes[l.child].id == "story/mine_stone")
            .expect("lien mine_stone");
        let segs = connectivity_segments(&tree, &link, 0, 0);
        assert_eq!(segs.len(), 11);
        assert_eq!(
            segs[0],
            Segment {
                x1: 13,
                y1: 52,
                x2: 30,
                y2: 52,
                color: LineColor::Black
            }
        );
        assert_eq!(
            segs[7],
            Segment {
                x1: 31,
                y1: 53,
                x2: 31,
                y2: 53,
                color: LineColor::Black
            }
        );
        assert_eq!(
            segs[10],
            Segment {
                x1: 30,
                y1: 53,
                x2: 30,
                y2: 53,
                color: LineColor::White
            }
        );

        // Lien avec ordonnées différentes (cas des verticales de contour).
        let link = tree
            .links()
            .into_iter()
            .find(|l| tree.nodes[l.child].py() != tree.nodes[l.parent].py())
            .expect("lien à ordonnées différentes");
        let parent = &tree.nodes[link.parent];
        let child = &tree.nodes[link.child];
        assert_ne!(parent.py(), child.py());
        let segs = connectivity_segments(&tree, &link, 0, 0);
        let (j, k) = (parent.px() + 30, parent.py() + 13);
        let (l, i1) = (child.px() + 13, child.py() + 13);
        // Contour : verticales j−1 / j+1 de i1 à k.
        assert_eq!(
            segs[6],
            Segment {
                x1: j - 1,
                y1: i1.min(k),
                x2: j - 1,
                y2: i1.max(k),
                color: LineColor::Black
            }
        );
        assert_eq!(
            segs[7],
            Segment {
                x1: j + 1,
                y1: i1.min(k),
                x2: j + 1,
                y2: i1.max(k),
                color: LineColor::Black
            }
        );
        // Cœur : horizontale du nœud enfant vers j, verticale en j.
        assert_eq!(
            segs[9],
            Segment {
                x1: l.min(j),
                y1: i1,
                x2: l.max(j),
                y2: i1,
                color: LineColor::White
            }
        );
        assert_eq!(
            segs[10],
            Segment {
                x1: j,
                y1: i1.min(k),
                x2: j,
                y2: i1.max(k),
                color: LineColor::White
            }
        );
        assert_eq!(
            segs.iter()
                .filter(|s| s.color == LineColor::Black)
                .count(),
            8
        );
        assert_eq!(
            segs.iter()
                .filter(|s| s.color == LineColor::White)
                .count(),
            3
        );
    }

    /// Boîte de description (`blitNineSliced`, widgets.png 200×26 à v = 52) :
    /// 9 quartiers, bords 10 px, source non vide.
    #[test]
    fn boite_description_neuf_slices() {
        let parts = description_box_parts(91, 41);
        assert_eq!(parts.len(), 9);
        assert_eq!(parts[0].0, [0.0, 0.0, 10.0, 10.0]);
        assert_eq!(parts[0].1, [0.0, DESC_BOX_V, 10.0, 10.0]);
        // Centre : 91 − 20 × 41 − 20, source 200 − 20 × 26 − 20 (v = 62).
        assert_eq!(parts[4].0, [10.0, 10.0, 71.0, 21.0]);
        assert_eq!(parts[4].1, [10.0, 62.0, 180.0, 6.0]);
        assert_eq!(parts[8].0, [81.0, 31.0, 10.0, 10.0]);
        assert_eq!(parts[8].1, [190.0, 68.0, 10.0, 10.0]);

        // La région source de `widgets.png` est bien un cadre opaque (et non
        // vide comme le supposait l'ancien commentaire).
        let path = std::path::Path::new("assets/minecraft/textures/gui/advancements/widgets.png");
        let img = image::open(path).expect("widgets.png illisible").to_rgba8();
        assert_eq!(img.get_pixel(0, 52)[3], 0, "marge haute transparente");
        assert!(img.get_pixel(2, 55)[3] > 0, "coin haut-gauche opaque");
        assert!(img.get_pixel(100, 60)[3] > 0, "centre opaque");
        assert!(img.get_pixel(199, 70)[3] > 0, "coin bas-droit opaque");
    }

    /// Fond d'onglet : 17×10 tuiles à partir de `scroll % 16 − 16` ; les tuiles
    /// négatives couvrent la bande gauche/haute (pas de liseré noir).
    #[test]
    fn fond_tuiles_et_scroll_negatif() {
        let origins = background_tile_origins(-5, -37);
        assert_eq!(origins.len(), 170);
        // kx = −5, ky = −37 % 16 = −5 ; première tuile (−1, −1).
        assert_eq!(origins[0], (-21, -21));
        // Une tuile couvre bien l'origine (0, 0).
        assert!(origins
            .iter()
            .any(|(x, y)| *x <= 0 && *x + 16 > 0 && *y <= 0 && *y + 16 > 0));
        // Dernière tuile (15, 8) : 235, 123 ; elle couvre 234.
        assert_eq!(*origins.last().unwrap(), (235, 123));
        // Le scroll positif (théorique) suit la même formule signée.
        let origins = background_tile_origins(5, 5);
        assert_eq!(origins[0], (5 - 16, 5 - 16));
    }

    /// Défilement : état par onglet, bornes de `AdvancementTab.scroll`.
    #[test]
    fn defilement_etat_borne() {
        let root = "adventure/root";
        reset_tab_view(root);
        assert_eq!(tab_scroll(root), (0.0, 0.0));
        // Cran énorme → bornes minimales exactes (adventure : 112×351 →
        // l'axe X tient dans la fenêtre et ne défile pas, l'axe Y oui).
        let tree = tab_tree(root).expect("arbre adventure");
        let (min_x, _min_y, max_x, max_y) = tree.bounds();
        assert!(max_x - min_x <= 234);
        scroll_tab(root, -10_000.0, -10_000.0);
        let (sx, sy) = tab_scroll(root);
        assert_eq!(sx, 0.0);
        assert_eq!(sy, -((max_y - 113) as f64));
        // Retour vers la droite/haut → 0.
        scroll_tab(root, 10_000.0, 10_000.0);
        assert_eq!(tab_scroll(root), (0.0, 0.0));
        reset_tab_view(root);
    }

    /// Glisser : le premier `mouseDragged` est ignoré (`isScrolling` Vanilla),
    /// puis le mouvement défile l'onglet actif ; relâcher termine.
    #[test]
    fn glisser_ignore_le_premier_mouvement() {
        assert!(crate::minecraft_data::init(), "données Prismarine absentes");
        let root = tab_roots()
            .into_iter()
            .find(|root| {
                let (_, min_y, _, max_y) = tab_tree(root)
                    .map(|tree| tree.bounds())
                    .unwrap_or((0, 0, 0, 0));
                max_y - min_y > 113
            })
            .expect("un onglet défile verticalement");
        reset_tab_view(&root);
        begin_drag(&root);
        assert!(is_dragging());
        drag_by(0.0, 50.0);
        assert_eq!(tab_scroll(&root), (0.0, 0.0), "1er mouvement ignoré");
        drag_by(0.0, -20.0);
        assert!(tab_scroll(&root).1 < 0.0, "le 2e mouvement défile");
        end_drag();
        assert!(!is_dragging());
        drag_by(0.0, -20.0);
        assert!(!is_dragging(), "sans début de glissement : sans effet");
        reset_tab_view(&root);
    }

    /// Le repli de texte découpe à 163 unités GUI (comme `findOptimalLines`).
    #[test]
    fn repli_description() {
        assert_eq!(TITLE_MAX_WIDTH, 163.0);
        let w = |s: &str| s.len() as f32 * 6.0;
        let lines = wrap_words(&["aaa", "bbb", "ccc"], w, 20.0);
        assert_eq!(lines, vec!["aaa", "bbb", "ccc"]);
        let lines = wrap_words(&["aaa", "bbb", "ccc"], w, 100.0);
        assert_eq!(lines, vec!["aaa bbb ccc"]);
        let lines = wrap_words(&[], w, 100.0);
        assert_eq!(lines, vec![""]);
    }

    /// L'état de fondu est bien stocké par onglet (voile 0 → 0.3).
    #[test]
    fn fondu_par_onglet() {
        let root = "husbandry/root";
        reset_tab_view(root);
        assert_eq!(tab_fade(root), 0.0);
        with_view(root, |v| v.fade = FADE_MAX);
        assert_eq!(tab_fade(root), FADE_MAX);
        reset_tab_view(root);
        assert_eq!(tab_fade(root), 0.0);
    }

    fn java_adv(id: &str, done: bool) -> JavaAdvancement {
        JavaAdvancement {
            id: id.to_string(),
            done,
            criteria: std::collections::BTreeMap::new(),
        }
    }

    /// État `done` Java → ensemble global indexé par id Vanilla (sans
    /// namespace) ; les ids inconnus du registre sont ignorés au rendu et un
    /// advancement Vanilla absent vaut « non obtenu ».
    #[test]
    fn java_done_set_mapping_et_ids_inconnus() {
        let _ = crate::minecraft_data::init();
        let java = vec![
            java_adv("minecraft:story/form_obsidian", true),
            java_adv("minecraft:story/mine_stone", false),
            java_adv("minecraft:adventure/kill_a_mob", true),
            java_adv("minecraft:custom/unknown_thing", true),
        ];
        let done = java_done_set(&java);
        // Normalisation du namespace + état conservé (y compris `false`).
        assert_eq!(done.get("story/form_obsidian"), Some(&true));
        assert_eq!(done.get("story/mine_stone"), Some(&false));
        assert_eq!(done.get("adventure/kill_a_mob"), Some(&true));
        assert_eq!(done.get("minecraft:story/form_obsidian"), None);
        // Avancement Vanilla absent des données Java → non obtenu.
        assert!(!java_done(&done, "story/upgrade_tools"));
        // Id Java inconnu du registre Vanilla : conservé dans la table mais
        // jamais dessiné (le rendu itère les arbres Vanilla, pas les données
        // Java) — il n'apparaît dans aucun arbre d'onglet.
        assert!(advancement_registry().get("custom/unknown_thing").is_none());
        for root in tab_roots() {
            let tree = tab_tree(&root).expect("arbre d'onglet");
            assert!(tree.node("custom/unknown_thing").is_none(), "{root}");
        }
        // Monde natif : aucune donnée → tout non obtenu.
        assert!(java_done_set(&[]).is_empty());
    }

    /// Cadre obtenu (v = 128) / non obtenu (v = 154) pour le frame Vanilla de
    /// l'advancement (`task` / `goal` / `challenge` conservé).
    #[test]
    fn java_done_cadres_vanilla() {
        let _ = crate::minecraft_data::init();
        let progress = AdvancementProgress::from_java(&[
            java_adv("minecraft:story/form_obsidian", true),
            java_adv("minecraft:adventure/kill_a_mob", false),
        ]);
        let reg = advancement_registry();
        for (id, expected_done) in [
            ("story/form_obsidian", true),
            ("adventure/kill_a_mob", false),
            ("story/mine_stone", false), // absent du fichier Java
        ] {
            let display = reg.get(id).and_then(|d| d.display.as_ref()).expect(id);
            assert_eq!(progress.is_done(id), expected_done, "{id}");
            assert_eq!(
                frame_v(&progress, id),
                if expected_done {
                    FRAME_OBTAINED_V
                } else {
                    FRAME_UNOBTAINED_V
                },
                "{id}"
            );
            // Le type de frame (u) reste celui défini par l'advancement.
            assert!(
                [0.0, 26.0, 52.0].contains(&display.frame.texture_u()),
                "{id} : frame inconnu"
            );
        }
        assert_eq!(FRAME_OBTAINED_V, 128.0);
        assert_eq!(FRAME_UNOBTAINED_V, 154.0);
    }

    /// L'état Java est global : il colore les advancements de tous les onglets,
    /// et les onglets continuent de filtrer les arbres Vanilla.
    #[test]
    fn java_done_global_et_onglets_filtrent() {
        let _ = crate::minecraft_data::init();
        let done = java_done_set(&[
            java_adv("minecraft:story/form_obsidian", true),
            java_adv("minecraft:adventure/kill_a_mob", true),
        ]);
        assert!(java_done(&done, "story/form_obsidian"));
        assert!(java_done(&done, "adventure/kill_a_mob"));
        // Chaque onglet ne montre que son propre arbre (filtrage inchangé).
        let story = tab_tree("story/root").expect("arbre story");
        let adventure = tab_tree("adventure/root").expect("arbre adventure");
        assert!(story.node("story/form_obsidian").is_some());
        assert!(story.node("adventure/kill_a_mob").is_none());
        assert!(adventure.node("adventure/kill_a_mob").is_some());
        assert!(adventure.node("story/form_obsidian").is_none());
        // Les onglets Vanilla restent cliquables (mêmes rects).
        let l = advancements_layout(320.0, 240.0, 1.0, &default_tabs());
        assert_eq!(l.tabs.len(), 5);
        let r = l.tabs[1].0;
        assert_eq!(tab_at(&l, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(1));
    }

    /// `hidden` : invisible tant que non obtenu, visible s'il est `done` en Java
    /// (`!hidden || progress.isDone()`).
    #[test]
    fn java_done_affiche_les_hidden_obtenus() {
        let _ = crate::minecraft_data::init();
        let hidden_id = "husbandry/feed_snifflet";
        let display = advancement_registry()
            .get(hidden_id)
            .and_then(|d| d.display.as_ref())
            .expect("feed_snifflet avec display");
        assert!(display.hidden, "advancement de test attendu hidden");
        let empty = AdvancementProgress::default();
        assert!(!widget_visible(true, &empty, hidden_id));
        let done = AdvancementProgress::from_java(&[java_adv(
            "minecraft:husbandry/feed_snifflet",
            true,
        )]);
        assert!(widget_visible(true, &done, hidden_id));
        // Un advancement non hidden reste visible dans les deux cas.
        assert!(widget_visible(false, &empty, "story/root"));
        assert!(widget_visible(false, &done, "story/root"));
    }

    /// Aucun reste de la liste Java plate / de son défilement propre.
    #[test]
    fn plus_de_liste_java_plate() {
        let src = include_str!("advancements.rs");
        for forbidden in [
            concat!("JavaAdvancement", "Row"),
            concat!("java_advance", "ment_rows"),
            concat!("draw_java_", "list"),
            concat!("java_", "scroll"),
            concat!("scroll_java_", "advancements"),
            concat!("reset_java_", "scroll"),
            concat!("JAVA_", "ROW_HEIGHT"),
            concat!("JAVA_", "DONE"),
            concat!("JAVA_", "TODO"),
        ] {
            assert!(
                !src.contains(forbidden),
                "reste de liste Java : {forbidden}"
            );
        }
    }

    // ── Progression runtime ─────────────────────────────────────────────────

    #[test]
    fn progression_inventory_changed_marque_le_critere_et_done() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::InventoryChanged(
            "cobblestone".to_string()
        )));
        assert!(progress.is_done("story/mine_stone"));
        assert!(
            progress
                .criteria_done("story/mine_stone")
                .is_some_and(|c| c.contains("get_stone")),
            "critère Vanilla get_stone validé"
        );
        // Id avec namespace accepté en lecture.
        assert!(progress.is_done("minecraft:story/mine_stone"));
    }

    #[test]
    fn progression_pas_de_doublon_de_declencheur() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        let trigger = AdvancementTrigger::InventoryChanged("iron_ingot".to_string());
        assert!(progress.apply(&trigger));
        let count = progress.criteria_done("story/smelt_iron").unwrap().len();
        let done = progress.done_count();
        assert!(!progress.apply(&trigger), "second déclenchement ignoré");
        assert_eq!(
            progress.criteria_done("story/smelt_iron").unwrap().len(),
            count
        );
        assert_eq!(progress.done_count(), done);
    }

    #[test]
    fn progression_etat_initial_java() {
        let _ = crate::minecraft_data::init();
        let progress = AdvancementProgress::from_java(&[
            java_adv("minecraft:story/form_obsidian", true),
            java_adv("minecraft:story/mine_stone", false),
        ]);
        assert!(progress.is_done("story/form_obsidian"));
        assert!(!progress.is_done("story/mine_stone"));
    }

    #[test]
    fn progression_sync_vers_java_ecrit_done_et_criteres() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        progress.apply(&AdvancementTrigger::InventoryChanged(
            "iron_ingot".to_string(),
        ));
        let mut java = Vec::new();
        progress.sync_to_java(&mut java);
        let entry = java
            .iter()
            .find(|entry| canonical_id(&entry.id) == "story/smelt_iron")
            .expect("advancement ajouté");
        assert!(entry.done);
        assert!(entry.criteria.contains_key("iron"));
        assert!(!entry.criteria["iron"].is_empty(), "date Vanilla écrite");
        // La synchronisation est idempotente.
        let before = java.len();
        progress.sync_to_java(&mut java);
        assert_eq!(java.len(), before);
        assert_eq!(
            java.iter()
                .filter(|entry| canonical_id(&entry.id) == "story/smelt_iron")
                .count(),
            1
        );
    }

    #[test]
    fn progression_types_de_declencheurs_courants() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        progress.apply(&AdvancementTrigger::EntityKilled("zombie".to_string()));
        assert!(progress.is_done("adventure/kill_a_mob"));
        assert!(progress.is_done("adventure/root"));
        progress.apply(&AdvancementTrigger::DimensionChanged(
            "the_nether".to_string(),
        ));
        assert!(progress.is_done("story/enter_the_nether"));
        assert!(progress.is_done("nether/root"));
        progress.apply(&AdvancementTrigger::ItemConsumed("apple".to_string()));
        assert!(progress.is_done("husbandry/balanced_diet") == false);
        assert!(progress
            .criteria_done("husbandry/balanced_diet")
            .is_some_and(|c| c.contains("apple")));
        progress.apply(&AdvancementTrigger::ItemEnchanted("sword".to_string()));
        assert!(progress.is_done("story/enchant_item"));
        progress.apply(&AdvancementTrigger::VillagerTraded("emerald".to_string()));
        assert!(progress.is_done("adventure/trade"));
        progress.apply(&AdvancementTrigger::RaidVictory);
        assert!(progress.is_done("adventure/hero_of_the_village"));
        progress.apply(&AdvancementTrigger::PlayerDied);
        assert!(progress.is_done("adventure/root"));
    }

    // ── Prédicats Vanilla (sous-ensemble porté) ─────────────────────────────

    #[test]
    fn inventaire_tag_et_item_exact() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        // `stone_tool_materials` (tag) : cobblestone satisfait `get_stone`.
        assert!(progress.apply(&AdvancementTrigger::InventoryChanged(
            "cobblestone".to_string()
        )));
        assert!(progress.is_done("story/mine_stone"));
        // Item hors tag : aucun critère.
        let mut progress = AdvancementProgress::default();
        assert!(!progress.apply(&AdvancementTrigger::InventoryChanged(
            "dirt".to_string()
        )));
        assert!(!progress.is_done("story/mine_stone"));
        // `smelt_iron` : items [iron_ingot] exact.
        assert!(progress.apply(&AdvancementTrigger::InventoryChanged(
            "iron_ingot".to_string()
        )));
        assert!(progress.is_done("story/smelt_iron"));
    }

    #[test]
    fn inventaire_multi_items_et_slots() {
        let _ = crate::minecraft_data::init();
        // `husbandry/froglights` : 3 prédicats distincts (ET).
        let mut progress = AdvancementProgress::default();
        let one = InventorySnapshot {
            items: vec!["ochre_froglight".to_string()],
            stacks: Vec::new(),
            occupied: 1,
            full: 0,
            empty: 35,
        };
        // Tant que les 3 prédicats ne sont pas satisfaits, le critère n'est pas
        // validé (Vanilla ne mémorise pas les prédicats partiels).
        assert!(!progress.apply(&AdvancementTrigger::InventorySnapshot(one)));
        assert!(!progress.is_done("husbandry/froglights"));
        let two = InventorySnapshot {
            items: vec!["ochre_froglight".to_string(), "verdant_froglight".to_string()],
            stacks: Vec::new(),
            occupied: 2,
            full: 0,
            empty: 34,
        };
        assert!(!progress.apply(&AdvancementTrigger::InventorySnapshot(two)));
        assert!(!progress.is_done("husbandry/froglights"));
        let three = InventorySnapshot {
            items: vec![
                "ochre_froglight".to_string(),
                "pearlescent_froglight".to_string(),
                "verdant_froglight".to_string(),
            ],
            stacks: Vec::new(),
            occupied: 3,
            full: 0,
            empty: 33,
        };
        assert!(progress.apply(&AdvancementTrigger::InventorySnapshot(three)));
        assert!(progress.is_done("husbandry/froglights"));
        // `recipes/decorations/chest` : slots.occupied >= 10.
        let mut progress = AdvancementProgress::default();
        let nine = InventorySnapshot {
            items: vec!["stone".to_string()],
            stacks: Vec::new(),
            occupied: 9,
            full: 0,
            empty: 27,
        };
        progress.apply(&AdvancementTrigger::InventorySnapshot(nine));
        assert!(!progress.is_done("recipes/decorations/chest"));
        let ten = InventorySnapshot {
            items: vec!["stone".to_string()],
            stacks: Vec::new(),
            occupied: 10,
            full: 0,
            empty: 26,
        };
        progress.apply(&AdvancementTrigger::InventorySnapshot(ten));
        assert!(progress.is_done("recipes/decorations/chest"));
    }

    #[test]
    fn consume_item_predicat() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        // `husbandry/balanced_diet` : critère `apple` (items [apple]).
        assert!(progress.apply(&AdvancementTrigger::ItemConsumed(
            "apple".to_string()
        )));
        assert!(progress
            .criteria_done("husbandry/balanced_diet")
            .is_some_and(|set| set.contains("apple")));
        assert!(!progress
            .criteria_done("husbandry/balanced_diet")
            .is_some_and(|set| set.contains("bread")));
        // Mauvais item : aucun critère.
        assert!(!progress.apply(&AdvancementTrigger::ItemConsumed(
            "dirt".to_string()
        )));
    }

    #[test]
    fn killed_entity_type_et_requirements_ou() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        // `entity.type == zombie` uniquement.
        assert!(progress.apply(&AdvancementTrigger::EntityKilled(
            "zombie".to_string()
        )));
        assert!(progress.is_done("adventure/kill_a_mob"));
        assert!(progress.is_done("adventure/root"));
        let kill_criteria = progress.criteria_done("adventure/kill_a_mob").unwrap();
        assert!(kill_criteria.contains("minecraft:zombie"));
        assert!(!kill_criteria.contains("minecraft:creeper"));
        // Un type non listé ne valide rien de plus.
        let mut progress = AdvancementProgress::default();
        progress.apply(&AdvancementTrigger::EntityKilled(
            "inconnu".to_string()
        ));
        assert!(!progress.is_done("adventure/kill_a_mob"));
        // requirements ET : un groupe par critère.
        let def = advancement_registry().get("story/mine_stone").unwrap();
        let mut done = BTreeSet::new();
        assert!(!requirements_met(def, &done));
        done.insert("get_stone".to_string());
        assert!(requirements_met(def, &done));
        // requirements OU : `adventure/root` (un groupe de deux critères).
        let root = advancement_registry().get("adventure/root").unwrap();
        let mut done = BTreeSet::new();
        done.insert("killed_something".to_string());
        assert!(requirements_met(root, &done));
    }

    #[test]
    fn placed_block_et_enter_block() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        // `placed_block` + `block_state_property` (wheat).
        assert!(progress.apply(&AdvancementTrigger::BlockPlaced(
            "wheat".to_string()
        )));
        assert!(progress.is_done("husbandry/plant_seed"));
        // Mauvais bloc : rien.
        let mut progress = AdvancementProgress::default();
        assert!(!progress.apply(&AdvancementTrigger::BlockPlaced(
            "dirt".to_string()
        )));
        assert!(!progress.is_done("husbandry/plant_seed"));
        // `enter_block` : end_gateway.
        assert!(progress.apply(&AdvancementTrigger::EnterBlock(
            "end_gateway".to_string()
        )));
        assert!(progress.is_done("end/enter_end_gateway"));
    }

    #[test]
    fn location_position_et_dimension() {
        // `Location` historique ne porte que position/dimension : test du
        // prédicat seul puis vérification qu'aucun critère biome/structure n'est
        // validé sans instantané complet.
        let conditions = serde_json::json!({
            "player": [{
                "condition": "minecraft:entity_properties",
                "entity": "this",
                "predicate": {"location": {
                    "position": {"x": {"min": 10.0, "max": 12.0}, "y": 64.0},
                    "dimension": "minecraft:the_nether"
                }}
            }]
        });
        let event = EventData {
            location: Some((11.0, 64.0, -3.5)),
            dimension: Some("minecraft:the_nether"),
            ..EventData::default()
        };
        assert!(condition_matches("location", &conditions, &event));
        let wrong_x = EventData {
            location: Some((20.0, 64.0, -3.5)),
            ..event
        };
        assert!(!condition_matches("location", &conditions, &wrong_x));
        let wrong_dim = EventData {
            dimension: Some("minecraft:overworld"),
            ..wrong_x
        };
        assert!(!condition_matches("location", &conditions, &wrong_dim));
        // Biome/structure inconnus dans cet événement → jamais de faux positif.
        let mut progress = AdvancementProgress::default();
        assert!(!progress.apply(&AdvancementTrigger::Location {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:the_nether".to_string(),
        }));
        assert!(!progress.is_done("nether/explore_nether"));
        assert!(!progress.is_done("story/follow_ender_eye"));
    }

    #[test]
    fn tick_impossible_et_parents_implicites() {
        let _ = crate::minecraft_data::init();
        // `tick` valide `unlock_right_away` (recette crafting_table) ; le
        // parent `recipes/root` (trigger impossible) est marqué implicitement.
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::Tick));
        assert!(progress.is_done("recipes/decorations/crafting_table"));
        assert!(progress.is_done("recipes/root"));
        // `impossible` ne se déclenche jamais.
        let mut progress = AdvancementProgress::default();
        assert!(!progress.apply(&AdvancementTrigger::Impossible));
        assert!(!progress.is_done("recipes/root"));
    }

    #[test]
    fn predicats_sans_donnees_ne_matchent_pas() {
        let _ = crate::minecraft_data::init();
        // `distance` sans position de référence : non évaluable → false.
        let conditions = serde_json::json!({
            "entity": [{
                "condition": "minecraft:entity_properties",
                "entity": "this",
                "predicate": {"type": "minecraft:zombie", "distance": {"max": 5.0}}
            }]
        });
        let event = EventData {
            entity: Some("zombie"),
            ..EventData::default()
        };
        assert!(!condition_matches(
            "player_killed_entity",
            &conditions,
            &event
        ));
        // `ItemPredicate.count` sans pile complète : false (pas de faux positif).
        let conditions = serde_json::json!({"items": [{"items": ["minecraft:apple"], "count": {"min": 2}}]});
        let event = EventData {
            item: Some("apple"),
            ..EventData::default()
        };
        assert!(!condition_matches("inventory_changed", &conditions, &event));
    }

    // ── Prédicats complétés ─────────────────────────────────────────────────

    fn item(item: &str, count: u32, damage: u16, max_damage: u16) -> ItemSnapshot {
        ItemSnapshot {
            item: item.to_string(),
            count,
            damage,
            max_damage,
            meta: None,
        }
    }

    #[test]
    fn item_predicate_count_durabilite_et_nbt() {
        let _ = crate::minecraft_data::init();
        let stack = item("diamond_pickaxe", 3, 50, 200);
        // count (MinMaxBounds.Ints).
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"count": {"min": 2, "max": 3}}),
            &stack
        ));
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"count": {"min": 4}}),
            &stack
        ));
        // durability = maxDamage − damage (150).
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"durability": {"min": 100, "max": 200}}),
            &stack
        ));
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"durability": {"min": 151}}),
            &stack
        ));
        // Un item non endommageable ne satisfait pas une durabilité bornée.
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"durability": {"min": 1}}),
            &item("apple", 1, 0, 0)
        ));
        // NBT : `ItemMeta.damage` est écrit en Int ; le type doit correspondre.
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.damage = 5;
        let stack = ItemSnapshot {
            item: "diamond_pickaxe".to_string(),
            count: 1,
            damage: 0,
            max_damage: 1561,
            meta: Some(meta),
        };
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"nbt": "{Damage:5}"}),
            &stack
        ));
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"nbt": "{Damage:5b}"}),
            &stack
        ));
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"nbt": "{Damage:6}"}),
            &stack
        ));
    }

    #[test]
    fn item_predicate_potion_et_enchantements() {
        let _ = crate::minecraft_data::init();
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.potion = Some("swiftness".to_string());
        let potion = ItemSnapshot {
            item: "potion".to_string(),
            count: 1,
            damage: 0,
            max_damage: 0,
            meta: Some(meta),
        };
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"potion": "minecraft:swiftness"}),
            &potion
        ));
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"potion": "minecraft:healing"}),
            &potion
        ));
        // Absence de tag `Potion` = `minecraft:empty` (PotionUtils.getPotion).
        let empty = item("potion", 1, 0, 0);
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"potion": "minecraft:empty"}),
            &empty
        ));

        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.enchantments
            .push(crate::minecraft_data::EnchantmentInstance::new("sharpness", 5));
        let sword = ItemSnapshot {
            item: "diamond_sword".to_string(),
            count: 1,
            damage: 0,
            max_damage: 1561,
            meta: Some(meta),
        };
        let pred = serde_json::json!({
            "enchantments": [{"enchantment": "minecraft:sharpness", "levels": {"min": 3}}]
        });
        assert!(item_predicate_matches_snapshot(&pred, &sword));
        let high = serde_json::json!({
            "enchantments": [{"enchantment": "minecraft:sharpness", "levels": {"min": 6}}]
        });
        assert!(!item_predicate_matches_snapshot(&high, &sword));

        // `stored_enchantments` : les livres enchantés du moteur portent leurs
        // enchantements dans `ItemMeta.enchantments` ; les autres items sont faux.
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.enchantments
            .push(crate::minecraft_data::EnchantmentInstance::new("protection", 4));
        let book = ItemSnapshot {
            item: "enchanted_book".to_string(),
            count: 1,
            damage: 0,
            max_damage: 0,
            meta: Some(meta),
        };
        let stored = serde_json::json!({
            "stored_enchantments": [{"enchantment": "minecraft:protection", "levels": {"min": 4}}]
        });
        assert!(item_predicate_matches_snapshot(&stored, &book));
        assert!(!item_predicate_matches_snapshot(&stored, &sword));
        // Clé inconnue : jamais de faux positif.
        assert!(!item_predicate_matches_snapshot(
            &serde_json::json!({"custom": true}),
            &sword
        ));
    }

    #[test]
    fn state_properties_predicate_exact_et_borne() {
        let _ = crate::minecraft_data::init();
        let wheat = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("wheat").expect("wheat"),
        );
        let age = crate::world::block::property(wheat, "age").expect("age");
        assert!(state_properties_match(
            &serde_json::json!({"age": age}),
            wheat
        ));
        assert!(state_properties_match(
            &serde_json::json!({"age": {"min": "0", "max": "7"}}),
            wheat
        ));
        assert!(!state_properties_match(
            &serde_json::json!({"age": {"min": "8"}}),
            wheat
        ));
        assert!(!state_properties_match(
            &serde_json::json!({"propriete_inconnue": "1"}),
            wheat
        ));
    }

    #[test]
    fn location_biome_structure_lumiere_bloc_fluide() {
        let _ = crate::minecraft_data::init();
        let location = LocationSnapshot {
            x: 8.0,
            y: 64.0,
            z: -3.0,
            dimension: "minecraft:the_nether".to_string(),
            biome: Some("minecraft:basalt_deltas".to_string()),
            structure: Some("bastion_remnant".to_string()),
            light: Some(5),
            block: Some("lava".to_string()),
            block_state: crate::minecraft_data::id_by_name("lava")
                .map(crate::world::block::default_state),
            fluid: Some("lava".to_string()),
            fluid_state: crate::minecraft_data::id_by_name("lava")
                .map(crate::world::block::default_state),
            smokey: Some(false),
            block_nbt: None,
        };
        let snapshot = EntitySnapshot {
            kind: "player".to_string(),
            location: Some(location),
            reference: Some((8.0, 64.0, -3.0)),
            ..EntitySnapshot::default()
        };
        let conditions = serde_json::json!({
            "player": [{
                "condition": "minecraft:entity_properties",
                "entity": "this",
                "predicate": {"location": {
                    "biome": "minecraft:basalt_deltas",
                    "structure": "minecraft:bastion_remnant",
                    "light": {"light": {"min": 4, "max": 8}},
                    "block": {"blocks": ["minecraft:lava"]},
                    "fluid": {"fluid": "minecraft:lava"},
                    "smokey": false
                }}
            }]
        });
        let event = EventData {
            entity: Some("player"),
            entity_snapshot: Some(&snapshot),
            ..EventData::default()
        };
        assert!(condition_matches("location", &conditions, &event));
        let mut wrong = snapshot.clone();
        wrong.location.as_mut().unwrap().biome = Some("minecraft:plains".to_string());
        let event = EventData {
            entity: Some("player"),
            entity_snapshot: Some(&wrong),
            ..EventData::default()
        };
        assert!(!condition_matches("location", &conditions, &event));

        // Avancements réels : biome ⇒ critère d'`adventuring_time` ;
        // structure ⇒ `find_bastion`/`find_fortress`/`find_end_city`.
        let mut progress = AdvancementProgress::default();
        let mut biome_only = snapshot.clone();
        biome_only.location.as_mut().unwrap().structure = None;
        progress.apply(&AdvancementTrigger::PlayerLocated(Box::new(biome_only)));
        // Le biome du Nether alimente `nether/explore_nether` (pas
        // `adventuring_time`, qui ne liste que les biomes de l'Overworld).
        assert!(progress
            .criteria_done("nether/explore_nether")
            .is_some_and(|c| c.contains("minecraft:basalt_deltas")));
        assert!(!progress
            .criteria_done("adventure/adventuring_time")
            .is_some_and(|c| c.contains("minecraft:basalt_deltas")));
        let mut overworld = EntitySnapshot::default();
        overworld.kind = "player".to_string();
        overworld.location = Some(LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:overworld".to_string(),
            biome: Some("minecraft:plains".to_string()),
            ..LocationSnapshot::default()
        });
        assert!(progress.apply(&AdvancementTrigger::PlayerLocated(Box::new(overworld))));
        assert!(progress
            .criteria_done("adventure/adventuring_time")
            .is_some_and(|c| c.contains("minecraft:plains")));
        let mut bastion = EntitySnapshot::default();
        bastion.kind = "player".to_string();
        bastion.location = Some(LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:the_nether".to_string(),
            structure: Some("bastion_remnant".to_string()),
            ..LocationSnapshot::default()
        });
        assert!(progress.apply(&AdvancementTrigger::PlayerLocated(Box::new(bastion))));
        assert!(progress.is_done("nether/find_bastion"));
        let mut fortress = EntitySnapshot::default();
        fortress.kind = "player".to_string();
        fortress.location = Some(LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:the_nether".to_string(),
            structure: Some("fortress".to_string()),
            ..LocationSnapshot::default()
        });
        assert!(progress.apply(&AdvancementTrigger::PlayerLocated(Box::new(fortress))));
        assert!(progress.is_done("nether/find_fortress"));
        let mut end_city = EntitySnapshot::default();
        end_city.kind = "player".to_string();
        end_city.location = Some(LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:the_end".to_string(),
            structure: Some("end_city".to_string()),
            ..LocationSnapshot::default()
        });
        assert!(progress.apply(&AdvancementTrigger::PlayerLocated(Box::new(end_city))));
        assert!(progress.is_done("end/find_end_city"));
    }

    #[test]
    fn entity_distance_equipment_flags() {
        let _ = crate::minecraft_data::init();
        let mut equipment = EquipmentSnapshot::default();
        equipment.feet = Some(ItemSnapshot {
            item: "leather_boots".to_string(),
            count: 1,
            damage: 0,
            max_damage: 65,
            meta: None,
        });
        let snapshot = EntitySnapshot {
            kind: "zombie".to_string(),
            location: Some(LocationSnapshot {
                x: 2.0,
                y: 64.0,
                z: 0.0,
                dimension: "minecraft:overworld".to_string(),
                ..LocationSnapshot::default()
            }),
            stepping_on: None,
            equipment: Some(equipment),
            flags: Some(EntityFlagsSnapshot {
                on_fire: true,
                sneaking: false,
                sprinting: false,
                swimming: false,
                baby: false,
            }),
            reference: Some((0.0, 64.0, 0.0)),
            nbt: None,
        };
        let predicate = serde_json::json!({
            "type": "minecraft:zombie",
            "distance": {"absolute": {"max": 5.0}},
            "flags": {"is_on_fire": true, "is_sneaking": false},
            "equipment": {"feet": {"items": ["minecraft:leather_boots"]}}
        });
        assert!(entity_predicate_obj_matches(
            predicate.as_object().unwrap(),
            &snapshot.kind,
            Some(&snapshot)
        ));
        let too_far = serde_json::json!({"distance": {"absolute": {"max": 1.0}}});
        assert!(!entity_predicate_obj_matches(
            too_far.as_object().unwrap(),
            &snapshot.kind,
            Some(&snapshot)
        ));
        let wrong_flag = serde_json::json!({"flags": {"is_sneaking": true}});
        assert!(!entity_predicate_obj_matches(
            wrong_flag.as_object().unwrap(),
            &snapshot.kind,
            Some(&snapshot)
        ));
        // Tag d'entité : zombie n'appartient pas à `#minecraft:raiders`
        // (table locale `EntityTypeTagsProvider`).
        let tag = serde_json::json!({"type": "#minecraft:raiders"});
        assert!(!entity_predicate_obj_matches(
            tag.as_object().unwrap(),
            &snapshot.kind,
            Some(&snapshot)
        ));
    }

    #[test]
    fn changed_dimension_from_et_recipe_unlocked() {
        let _ = crate::minecraft_data::init();
        let conditions = serde_json::json!({
            "from": "minecraft:overworld",
            "to": "minecraft:the_nether"
        });
        let event = EventData {
            from_dimension: Some("minecraft:overworld"),
            dimension: Some("minecraft:the_nether"),
            ..EventData::default()
        };
        assert!(condition_matches("changed_dimension", &conditions, &event));
        // Sans dimension d'origine : faux (pas de faux positif).
        let event = EventData {
            dimension: Some("minecraft:the_nether"),
            ..EventData::default()
        };
        assert!(!condition_matches("changed_dimension", &conditions, &event));

        let conditions = serde_json::json!({"recipe": "minecraft:stone_pickaxe"});
        let event = EventData {
            recipe: Some("stone_pickaxe"),
            ..EventData::default()
        };
        assert!(condition_matches("recipe_unlocked", &conditions, &event));
        let mut progress = AdvancementProgress::default();
        progress.apply(&AdvancementTrigger::RecipeUnlocked(
            "stone_pickaxe".to_string(),
        ));
        // `recipes/tools/stone_pickaxe` : `has_the_recipe` suffit (requirements
        // OU avec `has_cobblestone`).
        assert!(progress.is_done("recipes/tools/stone_pickaxe"));
    }

    #[test]
    fn placed_any_of_et_location_check_decale() {
        let _ = crate::minecraft_data::init();
        let comparator = crate::minecraft_data::id_by_name("comparator")
            .map(|id| {
                crate::world::block::state_with(id, &[("facing", "north")])
                    .expect("comparator facing north")
            })
            .expect("comparator");
        let bookshelf = crate::minecraft_data::id_by_name("chiseled_bookshelf")
            .map(crate::world::block::default_state)
            .expect("chiseled_bookshelf");
        let comparator_name =
            crate::minecraft_data::block_name(crate::world::block::block_of_state(comparator));
        let context = BlockContext {
            block: "chiseled_bookshelf".to_string(),
            state: bookshelf,
            neighbors: vec![(0, 0, 1, comparator_name.to_string(), comparator)],
            ..BlockContext::default()
        };
        let condition = serde_json::json!({
            "condition": "minecraft:any_of",
            "terms": [{
                "condition": "minecraft:location_check",
                "offsetZ": 1,
                "predicate": {"block": {
                    "blocks": ["minecraft:comparator"],
                    "state": {"facing": "north"}
                }}
            }]
        });
        assert!(placed_condition_matches(&condition, &context));
        let wrong = serde_json::json!({
            "condition": "minecraft:any_of",
            "terms": [{
                "condition": "minecraft:location_check",
                "offsetZ": -1,
                "predicate": {"block": {"blocks": ["minecraft:comparator"]}}
            }]
        });
        assert!(!placed_condition_matches(&wrong, &context));

        // NBT de block entity du voisin et du bloc central (`location_check`
        // `block.nbt`) : comparé au NBT `saveWithFullMetadata` fourni.
        let nbt_condition = serde_json::json!({
            "condition": "minecraft:location_check",
            "offsetZ": 1,
            "predicate": {"block": {
                "blocks": ["minecraft:comparator"],
                "nbt": "{OutputSignal:3}"
            }}
        });
        let context_nbt = BlockContext {
            block: "chiseled_bookshelf".to_string(),
            state: bookshelf,
            neighbors: vec![(0, 0, 1, comparator_name.to_string(), comparator)],
            nbt: Some(mc_anvil::nbt::Tag::Compound(vec![(
                "Book".into(),
                mc_anvil::nbt::Tag::Int(1),
            )])),
            neighbor_nbt: vec![(
                0,
                0,
                1,
                mc_anvil::nbt::Tag::Compound(vec![(
                    "OutputSignal".into(),
                    mc_anvil::nbt::Tag::Int(3),
                )]),
            )],
        };
        assert!(placed_condition_matches(&nbt_condition, &context_nbt));
        let wrong_nbt = serde_json::json!({
            "condition": "minecraft:location_check",
            "offsetZ": 0,
            "predicate": {"block": {
                "blocks": ["minecraft:chiseled_bookshelf"],
                "nbt": "{Book:2}"
            }}
        });
        assert!(!placed_condition_matches(&wrong_nbt, &context_nbt));
        // Sans NBT fourni, un prédicat `nbt` est faux (aucun faux positif).
        assert!(!placed_condition_matches(&nbt_condition, &context));
    }

    // ── EntityPredicate complet / tags / DamageSourcePredicate ──────────────

    fn advancement_json(id: &str) -> serde_json::Value {
        let path = std::path::Path::new(crate::minecraft_data::ADVANCEMENTS_DIR)
            .join(format!("{id}.json"));
        let text = std::fs::read_to_string(path).expect("advancement JSON lisible");
        serde_json::from_str(&text).expect("advancement JSON valide")
    }

    fn full_base(kind: &str) -> EntitySnapshotFull {
        EntitySnapshotFull::new(EntitySnapshot {
            kind: kind.to_string(),
            ..EntitySnapshot::default()
        })
    }

    fn predicate_matches(predicate: &serde_json::Value, snapshot: &EntitySnapshotFull) -> bool {
        entity_predicate_view_matches(
            predicate.as_object().expect("predicate objet"),
            &snapshot.base.kind,
            Some(&snapshot.base),
            Some(snapshot),
            snapshot.base.reference,
        )
    }

    #[test]
    fn entity_type_tags_195_et_type_null() {
        let _ = crate::minecraft_data::init();
        for raider in [
            "evoker",
            "pillager",
            "ravager",
            "vindicator",
            "illusioner",
            "witch",
        ] {
            assert!(entity_type_in_tag("minecraft:raiders", raider), "{raider}");
        }
        assert!(!entity_type_in_tag("minecraft:raiders", "zombie"));
        assert!(entity_type_in_tag("#minecraft:arrows", "spectral_arrow"));
        assert!(entity_type_in_tag("impact_projectiles", "egg"));
        assert!(entity_type_in_tag("impact_projectiles", "arrow"));
        assert!(!entity_type_in_tag("inconnu", "zombie"));

        let pillager = full_base("pillager");
        assert!(predicate_matches(
            &serde_json::json!({"type": "#minecraft:raiders"}),
            &pillager
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type": "#minecraft:raiders"}),
            &full_base("zombie")
        ));
        // `"type": null` = `EntityTypePredicate.ANY`.
        assert!(predicate_matches(
            &serde_json::json!({"type": null}),
            &full_base("anything")
        ));
    }

    #[test]
    fn entity_effects_vehicle_passenger_cible_equipe_et_origine() {
        let _ = crate::minecraft_data::init();
        let mut effects = full_base("player");
        effects.base.reference = Some((0.0, 64.0, 0.0));
        effects.effects = Some(vec![ActiveEffectSnapshot {
            effect: "minecraft:speed".to_string(),
            amplifier: 1,
            duration: 200,
            ambient: false,
            visible: true,
        }]);
        let ok = serde_json::json!({
            "effects": {
                "minecraft:speed": {
                    "amplifier": {"min": 1, "max": 2},
                    "duration": {"min": 100},
                    "ambient": false,
                    "visible": true
                }
            }
        });
        assert!(predicate_matches(&ok, &effects));
        assert!(!predicate_matches(
            &serde_json::json!({"effects": {"minecraft:speed": {"amplifier": 2}}}),
            &effects
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"effects": {"minecraft:weakness": {}}}),
            &effects
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"effects": {}}),
            &full_base("zombie")
        ));
        assert!(predicate_matches(
            &serde_json::json!({"effects": null}),
            &full_base("zombie")
        ));

        // Chaîne `vehicle` → `passenger` (boat + goat) et distance héritée de
        // l'origine du joueur (p_36609_).
        let mut goat = full_base("goat");
        goat.base.location = Some(LocationSnapshot {
            x: 2.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        let mut boat = full_base("boat");
        boat.base.location = Some(LocationSnapshot {
            x: 2.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        boat.passengers = vec![Box::new(goat)];
        let mut rider = full_base("player");
        rider.base.reference = Some((0.0, 64.0, 0.0));
        rider.vehicle = Some(Box::new(boat));
        assert!(predicate_matches(
            &serde_json::json!({
                "vehicle": {
                    "type": "minecraft:boat",
                    "passenger": {"type": "minecraft:goat"},
                    "distance": {"absolute": {"max": 5.0}}
                }
            }),
            &rider
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "vehicle": {
                    "passenger": {"type": "minecraft:pig"}
                }
            }),
            &rider
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"vehicle": {"type": "minecraft:minecart"}}),
            &rider
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"vehicle": {"type": "minecraft:boat"}}),
            &effects
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"passenger": {"type": "minecraft:goat"}}),
            &rider
        ));
        assert!(predicate_matches(
            &serde_json::json!({"passenger": {"type": "minecraft:goat"}}),
            rider.vehicle.as_deref().unwrap()
        ));

        // `team` (nom exact de l'équipe).
        let mut team = full_base("player");
        team.team = Some("rouge".to_string());
        assert!(predicate_matches(
            &serde_json::json!({"team": "rouge"}),
            &team
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"team": "bleu"}),
            &team
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"team": "rouge"}),
            &effects
        ));

        // `targeted_entity` (Mob.getTarget()).
        let mut mob = full_base("zombie");
        mob.targeted_entity = Some(Box::new(full_base("pig")));
        assert!(predicate_matches(
            &serde_json::json!({"targeted_entity": {"type": "minecraft:pig"}}),
            &mob
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"targeted_entity": {"type": "minecraft:cow"}}),
            &mob
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"targeted_entity": {"type": "minecraft:pig"}}),
            &full_base("zombie")
        ));
    }

    #[test]
    fn effects_changed_all_potions_et_bornes() {
        let _ = crate::minecraft_data::init();
        let conditions = advancement_json("nether/all_potions")["criteria"]["all_effects"]
            ["conditions"]
            .clone();
        let effects_obj = conditions["effects"].as_object().expect("objet effects");
        let mut effects: Vec<ActiveEffectSnapshot> = effects_obj
            .keys()
            .map(|id| ActiveEffectSnapshot {
                effect: id.clone(),
                amplifier: 0,
                duration: 200,
                ambient: false,
                visible: true,
            })
            .collect();
        assert_eq!(effects.len(), 13);
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::EffectsChanged {
            effects: effects.clone(),
            source: None,
        }));
        assert!(progress.is_done("nether/all_potions"));

        // Un effet manquant ne valide pas le critère.
        effects.pop();
        let mut progress = AdvancementProgress::default();
        assert!(!progress.apply(&AdvancementTrigger::EffectsChanged {
            effects,
            source: None,
        }));
        assert!(!progress
            .criteria_done("nether/all_potions")
            .is_some_and(|criteria| criteria.contains("all_effects")));

        // Bornes `amplifier`/`duration` et booléens `ambient`/`visible`.
        let speed = vec![ActiveEffectSnapshot {
            effect: "speed".to_string(),
            amplifier: 2,
            duration: 100,
            ambient: true,
            visible: false,
        }];
        let spec = serde_json::json!({
            "minecraft:speed": {
                "amplifier": {"min": 1, "max": 2},
                "duration": 100,
                "ambient": true,
                "visible": false
            }
        });
        assert!(effects_predicate_matches(&spec, Some(&speed)));
        assert!(!effects_predicate_matches(
            &serde_json::json!({"minecraft:speed": {"amplifier": {"min": 3}}}),
            Some(&speed)
        ));
        assert!(!effects_predicate_matches(
            &serde_json::json!({"minecraft:speed": {"duration": {"max": 99}}}),
            Some(&speed)
        ));
        assert!(!effects_predicate_matches(
            &serde_json::json!({"minecraft:speed": {"visible": true}}),
            Some(&speed)
        ));
        assert!(!effects_predicate_matches(&spec, None));
        assert!(effects_predicate_matches(
            &serde_json::json!({"minecraft:speed": {}}),
            Some(&speed)
        ));
        assert!(!effects_predicate_matches(
            &serde_json::json!({"minecraft:haste": {}}),
            Some(&speed)
        ));

        // `kill_axolotl_target` : `source` = axolotl (conditions réelles).
        let conditions = advancement_json("husbandry/kill_axolotl_target")["criteria"]
            ["kill_axolotl_target"]["conditions"]
            .clone();
        let mut progress = AdvancementProgress::default();
        assert!(!progress.apply(&AdvancementTrigger::EffectsChanged {
            effects: Vec::new(),
            source: None,
        }));
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::EffectsChanged {
            effects: Vec::new(),
            source: Some(Box::new(full_base("axolotl"))),
        }));
        assert!(progress.is_done("husbandry/kill_axolotl_target"));
        let trigger = AdvancementTrigger::EffectsChanged {
            effects: Vec::new(),
            source: Some(Box::new(full_base("axolotl"))),
        };
        let (name, event) = trigger.event();
        assert_eq!(name, "effects_changed");
        assert!(condition_matches(name, &conditions, &event));
        let trigger = AdvancementTrigger::EffectsChanged {
            effects: Vec::new(),
            source: Some(Box::new(full_base("pig"))),
        };
        let (name, event) = trigger.event();
        assert!(!condition_matches(name, &conditions, &event));
    }

    #[test]
    fn type_specific_variantes_slime_peche_et_foudre() {
        let _ = crate::minecraft_data::init();
        // Conditions réelles `complete_catalogue` (chat).
        let cat_predicate = advancement_json("husbandry/complete_catalogue")["criteria"]
            ["minecraft:all_black"]["conditions"]["entity"][0]["predicate"]
            .clone();
        let mut cat = full_base("cat");
        cat.sub_predicate = Some(EntitySubPredicateSnapshot::Cat {
            variant: "minecraft:all_black".to_string(),
        });
        assert!(predicate_matches(&cat_predicate, &cat));
        let mut wrong_cat = cat.clone();
        wrong_cat.sub_predicate = Some(EntitySubPredicateSnapshot::Cat {
            variant: "minecraft:tabby".to_string(),
        });
        assert!(!predicate_matches(&cat_predicate, &wrong_cat));
        // Variante d'un autre sous-type : faux.
        let mut frog = full_base("frog");
        frog.sub_predicate = Some(EntitySubPredicateSnapshot::Frog {
            variant: "minecraft:all_black".to_string(),
        });
        assert!(!predicate_matches(&cat_predicate, &frog));

        // Frog réel (`leash_all_frog_variants`).
        let frog_predicate = advancement_json("husbandry/leash_all_frog_variants")["criteria"]
            ["minecraft:cold"]["conditions"]["entity"][0]["predicate"]
            .clone();
        let mut cold = full_base("frog");
        cold.sub_predicate = Some(EntitySubPredicateSnapshot::Frog {
            variant: "minecraft:cold".to_string(),
        });
        assert!(predicate_matches(&frog_predicate, &cold));
        assert!(!predicate_matches(&frog_predicate, &frog));

        // Toutes les variantes `EntityVariantPredicate` (1.20.1).
        let variants: Vec<(&str, &str, EntitySubPredicateSnapshot)> = vec![
            (
                "cat",
                "minecraft:tabby",
                EntitySubPredicateSnapshot::Cat {
                    variant: "minecraft:tabby".to_string(),
                },
            ),
            (
                "frog",
                "minecraft:warm",
                EntitySubPredicateSnapshot::Frog {
                    variant: "minecraft:warm".to_string(),
                },
            ),
            (
                "axolotl",
                "minecraft:lucy",
                EntitySubPredicateSnapshot::Axolotl {
                    variant: "minecraft:lucy".to_string(),
                },
            ),
            (
                "boat",
                "minecraft:birch",
                EntitySubPredicateSnapshot::Boat {
                    variant: "minecraft:birch".to_string(),
                },
            ),
            (
                "fox",
                "minecraft:snow",
                EntitySubPredicateSnapshot::Fox {
                    variant: "minecraft:snow".to_string(),
                },
            ),
            (
                "mooshroom",
                "minecraft:brown",
                EntitySubPredicateSnapshot::Mooshroom {
                    variant: "minecraft:brown".to_string(),
                },
            ),
            (
                "painting",
                "minecraft:kebab",
                EntitySubPredicateSnapshot::Painting {
                    variant: "minecraft:kebab".to_string(),
                },
            ),
            (
                "rabbit",
                "minecraft:toast",
                EntitySubPredicateSnapshot::Rabbit {
                    variant: "minecraft:toast".to_string(),
                },
            ),
            (
                "horse",
                "minecraft:dark_brown",
                EntitySubPredicateSnapshot::Horse {
                    variant: "minecraft:dark_brown".to_string(),
                },
            ),
            (
                "llama",
                "minecraft:creamy",
                EntitySubPredicateSnapshot::Llama {
                    variant: "minecraft:creamy".to_string(),
                },
            ),
            (
                "villager",
                "minecraft:plains",
                EntitySubPredicateSnapshot::Villager {
                    variant: "minecraft:plains".to_string(),
                },
            ),
            (
                "parrot",
                "minecraft:red_blue",
                EntitySubPredicateSnapshot::Parrot {
                    variant: "minecraft:red_blue".to_string(),
                },
            ),
            (
                "tropical_fish",
                "minecraft:kob",
                EntitySubPredicateSnapshot::TropicalFish {
                    variant: "minecraft:kob".to_string(),
                },
            ),
        ];
        for (kind, variant, snapshot) in variants {
            let mut entity = full_base(kind);
            entity.sub_predicate = Some(snapshot);
            assert!(
                predicate_matches(
                    &serde_json::json!({
                        "type_specific": {"type": kind, "variant": variant}
                    }),
                    &entity
                ),
                "{kind}"
            );
            assert!(
                !predicate_matches(
                    &serde_json::json!({
                        "type_specific": {"type": kind, "variant": "minecraft:autre"}
                    }),
                    &entity
                ),
                "{kind} mauvaise variante"
            );
        }

        // Slime (`Slime.getSize()`).
        let mut slime = full_base("slime");
        slime.sub_predicate = Some(EntitySubPredicateSnapshot::Slime { size: 3 });
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "slime", "size": {"min": 2}}}),
            &slime
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "slime", "size": 2}}),
            &slime
        ));
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "slime"}}),
            &slime
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "slime", "size": {"min": 1}}}),
            &full_base("zombie")
        ));

        // FishingHook : `in_open_water` absent ⇒ `ANY` (toute entité).
        let mut hook = full_base("fishing_bobber");
        hook.sub_predicate = Some(EntitySubPredicateSnapshot::FishingHook {
            in_open_water: true,
        });
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "fishing_hook", "in_open_water": true}}),
            &hook
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "fishing_hook", "in_open_water": false}}),
            &hook
        ));
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "fishing_hook"}}),
            &full_base("zombie")
        ));

        // Lightning : conditions réelles `lightning_rod_with_villager_no_fire`.
        let lightning_predicate =
            advancement_json("adventure/lightning_rod_with_villager_no_fire")["criteria"]
                ["lightning_rod_with_villager_no_fire"]["conditions"]["lightning"][0]
                ["predicate"]
                .clone();
        let mut lightning = full_base("lightning_bolt");
        lightning.base.location = Some(LocationSnapshot {
            x: 5.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        lightning.base.reference = Some((0.0, 64.0, 0.0));
        lightning.sub_predicate = Some(EntitySubPredicateSnapshot::Lightning(
            LightningBoltSnapshot {
                blocks_set_on_fire: 0,
                entity_struck: Vec::new(),
            },
        ));
        assert!(predicate_matches(&lightning_predicate, &lightning));
        let mut burning = lightning.clone();
        burning.sub_predicate = Some(EntitySubPredicateSnapshot::Lightning(
            LightningBoltSnapshot {
                blocks_set_on_fire: 3,
                entity_struck: Vec::new(),
            },
        ));
        assert!(!predicate_matches(&lightning_predicate, &burning));
        let mut struck = lightning.clone();
        struck.sub_predicate = Some(EntitySubPredicateSnapshot::Lightning(
            LightningBoltSnapshot {
                blocks_set_on_fire: 0,
                entity_struck: vec![full_base("pig")],
            },
        ));
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "lightning",
                    "entity_struck": {"type": "minecraft:pig"}
                }
            }),
            &struck
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "lightning",
                    "entity_struck": {"type": "minecraft:cow"}
                }
            }),
            &struck
        ));

        // Objet sans `type` ou `type: any` = ANY ; type inconnu = faux.
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {}}),
            &full_base("zombie")
        ));
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "any"}}),
            &full_base("zombie")
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "inconnu"}}),
            &full_base("zombie")
        ));
    }

    #[test]
    fn type_specific_player_complet_et_looking_at() {
        let _ = crate::minecraft_data::init();
        let mut parrot = full_base("parrot");
        parrot.base.location = Some(LocationSnapshot {
            x: 3.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        let player_info = PlayerPredicateSnapshot {
            level: Some(30),
            game_mode: Some("creative".to_string()),
            stats: Some(vec![PlayerStatSnapshot {
                stat_type: "minecraft:custom".to_string(),
                stat: "minecraft:jump".to_string(),
                value: 7,
            }]),
            recipes: Some(BTreeSet::from(["stone_pickaxe".to_string()])),
            advancements: Some(BTreeMap::from([(
                "story/mine_stone".to_string(),
                AdvancementProgressSnapshot {
                    done: true,
                    done_criteria: BTreeSet::from(["get_stone".to_string()]),
                },
            )])),
            looking_at: Some(Box::new(parrot)),
        };
        let mut player = full_base("player");
        player.base.location = Some(LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        player.base.reference = Some((0.0, 64.0, 0.0));
        player.sub_predicate = Some(EntitySubPredicateSnapshot::Player(Box::new(player_info)));

        // `looking_at` réel (`spyglass_at_parrot`) + condition déclenchée par
        // `PlayerLocatedFull`.
        let spyglass_predicate = advancement_json("adventure/spyglass_at_parrot")["criteria"]
            ["spyglass_at_parrot"]["conditions"]["player"][0]["predicate"]
            .clone();
        assert!(predicate_matches(&spyglass_predicate, &player));
        let conditions = serde_json::json!({
            "player": [{
                "condition": "minecraft:entity_properties",
                "entity": "this",
                "predicate": {"type_specific": {
                    "type": "player",
                    "looking_at": {"type": "minecraft:parrot"}
                }}
            }]
        });
        let trigger = AdvancementTrigger::PlayerLocatedFull(Box::new(player.clone()));
        let (name, event) = trigger.event();
        assert_eq!(name, "location");
        assert!(condition_matches(name, &conditions, &event));
        let mut no_look = player.clone();
        no_look.sub_predicate = Some(EntitySubPredicateSnapshot::Player(Box::new(
            PlayerPredicateSnapshot::default(),
        )));
        let trigger = AdvancementTrigger::PlayerLocatedFull(Box::new(no_look));
        let (name, event) = trigger.event();
        assert!(!condition_matches(name, &conditions, &event));
        // Distance imbriquée : origine = position du joueur (0,64,0).
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "looking_at": {
                        "type": "parrot",
                        "distance": {"absolute": {"max": 2.0}}
                    }
                }
            }),
            &player
        ));
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "looking_at": {
                        "type": "parrot",
                        "distance": {"absolute": {"max": 4.0}}
                    }
                }
            }),
            &player
        ));

        // `level`, `gamemode`.
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "player", "level": {"min": 30}}}),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "player", "level": {"max": 29}}}),
            &player
        ));
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "player", "gamemode": "creative"}}),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "player", "gamemode": "survival"}}),
            &player
        ));
        // `GameType.byName(nom, null)` : nom inconnu/vide ⇒ null (ANY).
        assert!(predicate_matches(
            &serde_json::json!({"type_specific": {"type": "player", "gamemode": "inconnu"}}),
            &player
        ));

        // `stats` : stat absente = 0 (`StatsCounter.getValue`).
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "stats": [{
                        "type": "minecraft:custom",
                        "stat": "minecraft:jump",
                        "value": {"min": 7, "max": 7}
                    }]
                }
            }),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "stats": [{
                        "type": "minecraft:custom",
                        "stat": "minecraft:jump",
                        "value": 8
                    }]
                }
            }),
            &player
        ));
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "stats": [{
                        "type": "minecraft:custom",
                        "stat": "minecraft:sprint_one_cm",
                        "value": 0
                    }]
                }
            }),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "stats": [{
                        "type": "minecraft:custom",
                        "stat": "minecraft:sprint_one_cm",
                        "value": {"min": 1}
                    }]
                }
            }),
            &player
        ));

        // `recipes`.
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "recipes": {
                        "minecraft:stone_pickaxe": true,
                        "minecraft:iron_pickaxe": false
                    }
                }
            }),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "recipes": {"minecraft:iron_pickaxe": true}
                }
            }),
            &player
        ));

        // `advancements` : booléen (isDone) ou objet de critères.
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {"minecraft:story/mine_stone": true}
                }
            }),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {"minecraft:story/mine_stone": false}
                }
            }),
            &player
        ));
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {
                        "minecraft:story/mine_stone": {"get_stone": true}
                    }
                }
            }),
            &player
        ));
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {
                        "minecraft:story/mine_stone": {"get_stone": false}
                    }
                }
            }),
            &player
        ));
        // Critère inconnu de l'advancement : `getCriterion` null ⇒ faux.
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {
                        "minecraft:story/mine_stone": {"critere_inconnu": false}
                    }
                }
            }),
            &player
        ));
        // Advancement existant absent de l'instantané : progression par défaut.
        assert!(predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {"minecraft:story/form_obsidian": false}
                }
            }),
            &player
        ));
        // Advancement inconnu du registre : `getAdvancement` null ⇒ faux.
        assert!(!predicate_matches(
            &serde_json::json!({
                "type_specific": {
                    "type": "player",
                    "advancements": {"minecraft:inconnu/foo": false}
                }
            }),
            &player
        ));

        // `type_specific: player` exige un joueur (`ServerPlayer`).
        assert!(!predicate_matches(
            &serde_json::json!({"type_specific": {"type": "player"}}),
            &full_base("zombie")
        ));
    }

    // ── NBT block entity / tags de fluides / ItemPredicate / flags / dégâts ─

    #[test]
    fn block_predicate_nbt_et_state_null() {
        let _ = crate::minecraft_data::init();
        let chest_state = crate::minecraft_data::id_by_name("chest")
            .map(crate::world::block::default_state)
            .expect("chest");
        let block_nbt = parse_snbt(
            "{id:\"minecraft:chest\",Items:[{Slot:0b,id:\"minecraft:diamond\",Count:1b}]}",
        )
        .expect("SNBT block entity");
        let mut location = LocationSnapshot {
            block: Some("chest".to_string()),
            block_state: Some(chest_state),
            ..LocationSnapshot::default()
        };
        // Sans NBT de block entity : un `nbt` non nul est faux.
        assert!(!block_predicate_matches(
            &serde_json::json!({
                "blocks": ["minecraft:chest"],
                "nbt": "{id:\"minecraft:chest\"}"
            }),
            &location
        ));
        location.block_nbt = Some(block_nbt);
        assert!(block_predicate_matches(
            &serde_json::json!({
                "blocks": ["minecraft:chest"],
                "nbt": "{Items:[{id:\"minecraft:diamond\"}]}"
            }),
            &location
        ));
        assert!(block_predicate_matches(
            &serde_json::json!({"nbt": "{id:\"minecraft:chest\"}"}),
            &location
        ));
        assert!(!block_predicate_matches(
            &serde_json::json!({"nbt": "{Items:[{id:\"minecraft:dirt\"}]}"}),
            &location
        ));
        // `nbt: null` et `state: null` = ANY.
        assert!(block_predicate_matches(
            &serde_json::json!({"nbt": null, "state": null}),
            &location
        ));
        assert!(block_predicate_matches(
            &serde_json::json!({"state": null}),
            &LocationSnapshot::default()
        ));

        // Predicat `location` complet avec NBT de block entity.
        let snapshot = EntitySnapshot {
            kind: "player".to_string(),
            location: Some(location),
            reference: Some((0.0, 64.0, 0.0)),
            ..EntitySnapshot::default()
        };
        let conditions = serde_json::json!({
            "player": [{
                "condition": "minecraft:entity_properties",
                "entity": "this",
                "predicate": {"location": {"block": {
                    "blocks": ["minecraft:chest"],
                    "nbt": "{id:\"minecraft:chest\",Items:[{id:\"minecraft:diamond\"}]}"
                }}}
            }]
        });
        let event = EventData {
            entity: Some("player"),
            entity_snapshot: Some(&snapshot),
            ..EventData::default()
        };
        assert!(condition_matches("location", &conditions, &event));
    }

    #[test]
    fn fluid_predicate_tags_195_et_proprietes() {
        let _ = crate::minecraft_data::init();
        let water_state = crate::minecraft_data::id_by_name("water")
            .map(crate::world::block::default_state)
            .expect("water");
        let level = crate::world::block::property(water_state, "level").expect("level eau");
        let water = LocationSnapshot {
            fluid: Some("water".to_string()),
            fluid_state: Some(water_state),
            ..LocationSnapshot::default()
        };
        assert!(fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:water"}),
            &water
        ));
        assert!(fluid_predicate_matches(
            &serde_json::json!({"fluid": "minecraft:water", "tag": "minecraft:water"}),
            &water
        ));
        assert!(!fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:lava"}),
            &water
        ));
        assert!(fluid_predicate_matches(
            &serde_json::json!({"state": {"level": level}}),
            &water
        ));
        assert!(fluid_predicate_matches(
            &serde_json::json!({"state": null}),
            &LocationSnapshot::default()
        ));
        let flowing = LocationSnapshot {
            fluid: Some("flowing_water".to_string()),
            ..LocationSnapshot::default()
        };
        assert!(fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:water"}),
            &flowing
        ));
        let lava = LocationSnapshot {
            fluid: Some("lava".to_string()),
            ..LocationSnapshot::default()
        };
        assert!(fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:lava"}),
            &lava
        ));
        assert!(!fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:water"}),
            &lava
        ));
        // Fluide inconnu / absent.
        assert!(!fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:water"}),
            &LocationSnapshot::default()
        ));
        // Tag inconnu.
        assert!(!fluid_predicate_matches(
            &serde_json::json!({"tag": "minecraft:inconnu"}),
            &water
        ));
    }

    #[test]
    fn item_predicate_stored_enchantements_vides_et_nbt_banniere() {
        let _ = crate::minecraft_data::init();
        let sword = item("diamond_sword", 1, 0, 1561);
        // `stored_enchantments: []` ou `null` = NONE : ne contraint rien, même
        // pour un item non-livre (ItemPredicate.matches : length > 0 seulement).
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"stored_enchantments": []}),
            &sword
        ));
        assert!(item_predicate_matches_snapshot(
            &serde_json::json!({"stored_enchantments": null, "enchantments": null}),
            &sword
        ));
        assert!(item_predicate_matches(
            &serde_json::json!({
                "items": ["minecraft:diamond_sword"],
                "stored_enchantments": []
            }),
            "diamond_sword"
        ));

        // SNBT réel de la bannière funeste (`adventure/voluntary_exile`).
        let banner_nbt = advancement_json("adventure/voluntary_exile")["criteria"]
            ["voluntary_exile"]["conditions"]["entity"][0]["predicate"]["equipment"]
            ["head"]["nbt"]
            .as_str()
            .expect("SNBT banniere")
            .to_string();
        let banner_tag = parse_snbt(&banner_nbt).expect("parse SNBT banniere");
        assert!(nbt_predicate_matches(
            &serde_json::json!(banner_nbt),
            Some(&banner_tag)
        ));
        assert!(nbt_predicate_matches(
            &serde_json::json!("{BlockEntityTag:{Patterns:[{Color:9,Pattern:\"mr\"}]}}"),
            Some(&banner_tag)
        ));
        assert!(!nbt_predicate_matches(
            &serde_json::json!("{BlockEntityTag:{Patterns:[{Color:8,Pattern:\"mr\"}]}}"),
            Some(&banner_tag)
        ));
        assert!(!nbt_predicate_matches(
            &serde_json::json!(banner_nbt),
            None
        ));
    }

    #[test]
    fn flags_195_champs_et_null() {
        let _ = crate::minecraft_data::init();
        let flags = EntityFlagsSnapshot {
            on_fire: false,
            sneaking: true,
            sprinting: false,
            swimming: false,
            baby: false,
        };
        assert!(flags_predicate_matches(
            &serde_json::json!({
                "is_sneaking": true,
                "is_on_fire": false,
                "is_baby": false
            }),
            Some(&flags)
        ));
        assert!(!flags_predicate_matches(
            &serde_json::json!({"is_on_fire": true}),
            Some(&flags)
        ));
        // `is_on_ground`/`is_flying` n'existent pas dans
        // `EntityFlagsPredicate` 1.20.1 : clé inconnue ⇒ faux.
        assert!(!flags_predicate_matches(
            &serde_json::json!({"is_on_ground": true}),
            Some(&flags)
        ));
        assert!(!flags_predicate_matches(
            &serde_json::json!({"is_flying": false}),
            Some(&flags)
        ));
        assert!(flags_predicate_matches(&serde_json::Value::Null, None));
        assert!(!flags_predicate_matches(
            &serde_json::json!({"is_sneaking": true}),
            None
        ));
    }

    #[test]
    fn damage_source_killing_blow_et_joueur() {
        let _ = crate::minecraft_data::init();
        let mut ghast = full_base("ghast");
        ghast.base.location = Some(LocationSnapshot {
            x: 5.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:the_nether".to_string(),
            ..LocationSnapshot::default()
        });
        ghast.base.reference = Some((0.0, 64.0, 0.0));
        let mut fireball = full_base("fireball");
        fireball.base.location = Some(LocationSnapshot {
            x: 5.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        let damage = DamageSourceSnapshot {
            damage_type: Some("minecraft:fireball".to_string()),
            direct_entity: Some(Box::new(fireball)),
            source_entity: None,
        };
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::EntityKilledFull {
            entity: Box::new(ghast.clone()),
            damage_source: Some(Box::new(damage.clone())),
        }));
        assert!(progress.is_done("nether/return_to_sender"));

        // Sans source de dégâts : `killing_blow` requis ⇒ `return_to_sender`
        // non validé (d'autres critères `type: ghast` comme `kill_a_mob`
        // peuvent néanmoins l'être).
        let mut progress = AdvancementProgress::default();
        let _ = progress.apply(&AdvancementTrigger::EntityKilledFull {
            entity: Box::new(ghast.clone()),
            damage_source: None,
        });
        assert!(!progress.is_done("nether/return_to_sender"));
        assert!(!progress
            .criteria_done("nether/return_to_sender")
            .is_some_and(|criteria| criteria.contains("killed_ghast")));

        // Mauvais type d'entité directe.
        let wrong_direct = DamageSourceSnapshot {
            damage_type: Some("minecraft:fireball".to_string()),
            direct_entity: Some(Box::new(full_base("arrow"))),
            source_entity: None,
        };
        let mut progress = AdvancementProgress::default();
        let _ = progress.apply(&AdvancementTrigger::EntityKilledFull {
            entity: Box::new(ghast.clone()),
            damage_source: Some(Box::new(wrong_direct)),
        });
        assert!(!progress
            .criteria_done("nether/return_to_sender")
            .is_some_and(|criteria| criteria.contains("killed_ghast")));

        // Mauvais tag de `DamageType` (`magic` n'est pas `is_projectile`).
        let wrong_type = DamageSourceSnapshot {
            damage_type: Some("minecraft:magic".to_string()),
            direct_entity: Some(Box::new(full_base("fireball"))),
            source_entity: None,
        };
        let mut progress = AdvancementProgress::default();
        let _ = progress.apply(&AdvancementTrigger::EntityKilledFull {
            entity: Box::new(ghast.clone()),
            damage_source: Some(Box::new(wrong_type)),
        });
        assert!(!progress
            .criteria_done("nether/return_to_sender")
            .is_some_and(|criteria| criteria.contains("killed_ghast")));

        // `adventure/sniper_duel` : skeleton à ≥ 50 blocs horizontaux + flèche.
        let mut skeleton = full_base("skeleton");
        skeleton.base.location = Some(LocationSnapshot {
            x: 60.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        });
        skeleton.base.reference = Some((0.0, 64.0, 0.0));
        let arrow_damage = DamageSourceSnapshot {
            damage_type: Some("minecraft:arrow".to_string()),
            direct_entity: Some(Box::new(full_base("arrow"))),
            source_entity: None,
        };
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::EntityKilledFull {
            entity: Box::new(skeleton.clone()),
            damage_source: Some(Box::new(arrow_damage.clone())),
        }));
        assert!(progress.is_done("adventure/sniper_duel"));
        skeleton.base.location.as_mut().unwrap().x = 49.0;
        let mut progress = AdvancementProgress::default();
        let _ = progress.apply(&AdvancementTrigger::EntityKilledFull {
            entity: Box::new(skeleton),
            damage_source: Some(Box::new(arrow_damage.clone())),
        });
        assert!(!progress
            .criteria_done("adventure/sniper_duel")
            .is_some_and(|criteria| criteria.contains("killed_skeleton")));

        // `adventure/shoot_arrow` : conditions réelles `damage.type` avec
        // `direct_entity.type = #minecraft:arrows` et `tags is_projectile`.
        let shoot_arrow_pred = advancement_json("adventure/shoot_arrow")["criteria"]
            ["shot_arrow"]["conditions"]["damage"]["type"]
            .clone();
        assert!(damage_source_predicate_matches(
            &shoot_arrow_pred,
            &arrow_damage,
            None
        ));
        let spectral = DamageSourceSnapshot {
            direct_entity: Some(Box::new(full_base("spectral_arrow"))),
            ..arrow_damage.clone()
        };
        assert!(damage_source_predicate_matches(
            &shoot_arrow_pred,
            &spectral,
            None
        ));
        let pig_damage = DamageSourceSnapshot {
            direct_entity: Some(Box::new(full_base("pig"))),
            ..arrow_damage.clone()
        };
        assert!(!damage_source_predicate_matches(
            &shoot_arrow_pred,
            &pig_damage,
            None
        ));

        // `TagPredicate` avec `expected: false`.
        let not_projectile =
            serde_json::json!({"tags": [{"id": "minecraft:is_projectile", "expected": false}]});
        let magic_damage = DamageSourceSnapshot {
            damage_type: Some("minecraft:magic".to_string()),
            ..DamageSourceSnapshot::default()
        };
        assert!(damage_source_predicate_matches(
            &not_projectile,
            &magic_damage,
            None
        ));
        assert!(!damage_source_predicate_matches(
            &not_projectile,
            &arrow_damage,
            None
        ));
        // Tableau `tags` vide = aucune contrainte ; non vide sans type connu ⇒ faux.
        assert!(damage_source_predicate_matches(
            &serde_json::json!({"tags": []}),
            &DamageSourceSnapshot::default(),
            None
        ));
        assert!(!damage_source_predicate_matches(
            &serde_json::json!({"tags": [{"id": "minecraft:is_projectile", "expected": true}]}),
            &DamageSourceSnapshot::default(),
            None
        ));
        // `source_entity` et `direct_entity` absents de l'instantané.
        let source_pred = serde_json::json!({"source_entity": {"type": "minecraft:skeleton"}});
        assert!(!damage_source_predicate_matches(
            &source_pred,
            &arrow_damage,
            None
        ));
        let with_source = DamageSourceSnapshot {
            source_entity: Some(Box::new(full_base("skeleton"))),
            ..arrow_damage
        };
        assert!(damage_source_predicate_matches(
            &source_pred,
            &with_source,
            None
        ));
    }

    // ── Déclencheurs Vanilla étendus (JSON réels) ───────────────────────────

    fn conditions_for(id: &str, trigger: &str) -> Vec<serde_json::Value> {
        let json = advancement_json(id);
        let full = format!("minecraft:{trigger}");
        json["criteria"]
            .as_object()
            .expect("criteria")
            .values()
            .filter(|criterion| criterion["trigger"].as_str() == Some(full.as_str()))
            .map(|criterion| criterion["conditions"].clone())
            .collect()
    }

    fn full_at(kind: &str, x: f64, y: f64, z: f64) -> EntitySnapshotFull {
        let mut snapshot = full_base(kind);
        snapshot.base.location = Some(LocationSnapshot {
            x,
            y,
            z,
            ..LocationSnapshot::default()
        });
        snapshot
    }

    fn item_snapshot(item: &str, count: u32, damage: u16, max_damage: u16) -> ItemSnapshot {
        ItemSnapshot {
            item: item.to_string(),
            count,
            damage,
            max_damage,
            meta: None,
        }
    }

    #[test]
    fn declencheurs_etendus_elevage_recettes_et_objets() {
        let _ = crate::minecraft_data::init();

        // bred_animals : `child` (type), puis `parent`/`partner` échangeables.
        let conditions = conditions_for("husbandry/bred_all_animals", "bred_animals")
            .into_iter()
            .find(|c| c.get("child").is_some())
            .expect("condition child");
        let axolotl = full_base("axolotl");
        let cow = full_base("cow");
        let trigger = AdvancementTrigger::BredAnimals {
            parent: Box::new(axolotl.clone()),
            partner: Box::new(axolotl.clone()),
            child: Some(Box::new(axolotl.clone())),
        };
        let (name, ev) = trigger.event_leaked();
        assert_eq!(name, "bred_animals");
        // La condition axolotl est l'une des 21 conditions `child`.
        let axolotl_condition = conditions_for("husbandry/bred_all_animals", "bred_animals")
            .into_iter()
            .find(|c| c["child"][0]["predicate"]["type"] == "minecraft:axolotl")
            .expect("axolotl");
        assert!(condition_matches("bred_animals", &axolotl_condition, &ev));
        let cow_trigger = AdvancementTrigger::BredAnimals {
            parent: Box::new(axolotl.clone()),
            partner: Box::new(axolotl.clone()),
            child: Some(Box::new(cow.clone())),
        };
        let (_, cow_ev) = cow_trigger.event_leaked();
        assert!(!condition_matches("bred_animals", &conditions, &cow_ev));
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::BredAnimals {
            parent: Box::new(axolotl.clone()),
            partner: Box::new(axolotl.clone()),
            child: Some(Box::new(axolotl.clone())),
        }));
        assert!(progress
            .criteria_done("husbandry/bred_all_animals")
            .is_some_and(|c| c.contains("minecraft:axolotl")));
        // Frog : parent/partner échangeables (`bred_animals` accepte l'ordre inverse).
        let frog_conditions = conditions_for("husbandry/bred_all_animals", "bred_animals")
            .into_iter()
            .find(|c| c.get("parent").is_some())
            .expect("frog parent/partner");
        let frog = full_base("frog");
        assert!(condition_matches(
            "bred_animals",
            &frog_conditions,
            &AdvancementTrigger::BredAnimals {
                parent: Box::new(frog.clone()),
                partner: Box::new(frog.clone()),
                child: None,
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "bred_animals",
            &frog_conditions,
            &AdvancementTrigger::BredAnimals {
                parent: Box::new(frog.clone()),
                partner: Box::new(axolotl.clone()),
                child: None,
            }
            .event_leaked()
            .1
        ));

        // tame_animal : variante de chat (`type_specific`) et condition vide.
        let cat_black = conditions_for("husbandry/complete_catalogue", "tame_animal")
            .into_iter()
            .find(|c| c["entity"][0]["predicate"]["type_specific"]["variant"] == "minecraft:black")
            .expect("chat noir");
        let mut cat = full_base("cat");
        cat.sub_predicate = Some(EntitySubPredicateSnapshot::Cat {
            variant: "minecraft:black".to_string(),
        });
        let (name, ev) = AdvancementTrigger::TameAnimal(Box::new(cat.clone())).event_leaked();
        assert_eq!(name, "tame_animal");
        assert!(condition_matches("tame_animal", &cat_black, &ev));
        let mut wrong_cat = cat.clone();
        wrong_cat.sub_predicate = Some(EntitySubPredicateSnapshot::Cat {
            variant: "minecraft:white".to_string(),
        });
        assert!(!condition_matches(
            "tame_animal",
            &cat_black,
            &AdvancementTrigger::TameAnimal(Box::new(wrong_cat)).event_leaked().1
        ));
        let tame_empty = conditions_for("husbandry/tame_an_animal", "tame_animal")
            .into_iter()
            .next()
            .expect("tame {}");
        assert!(condition_matches("tame_animal", &tame_empty, &ev));

        // filled_bucket / shot_crossbow / used_totem.
        let axolotl_bucket = conditions_for("husbandry/axolotl_in_a_bucket", "filled_bucket")
            .into_iter()
            .next()
            .expect("axolotl bucket");
        let bucket = item_snapshot("axolotl_bucket", 1, 0, 0);
        let (name, ev) = AdvancementTrigger::FilledBucket(bucket.clone()).event_leaked();
        assert_eq!(name, "filled_bucket");
        assert!(condition_matches("filled_bucket", &axolotl_bucket, &ev));
        assert!(!condition_matches(
            "filled_bucket",
            &axolotl_bucket,
            &AdvancementTrigger::FilledBucket(item_snapshot("water_bucket", 1, 0, 0))
                .event_leaked()
                .1
        ));

        let ol_betsy = conditions_for("adventure/ol_betsy", "shot_crossbow")
            .into_iter()
            .next()
            .expect("ol_betsy");
        let (name, ev) =
            AdvancementTrigger::ShotCrossbow(item_snapshot("crossbow", 1, 0, 465)).event_leaked();
        assert_eq!(name, "shot_crossbow");
        assert!(condition_matches("shot_crossbow", &ol_betsy, &ev));
        assert!(!condition_matches(
            "shot_crossbow",
            &ol_betsy,
            &AdvancementTrigger::ShotCrossbow(item_snapshot("bow", 1, 0, 384))
                .event_leaked()
                .1
        ));

        let totem = conditions_for("adventure/totem_of_undying", "used_totem")
            .into_iter()
            .next()
            .expect("totem");
        let (name, ev) =
            AdvancementTrigger::UsedTotem(item_snapshot("totem_of_undying", 1, 0, 0)).event_leaked();
        assert_eq!(name, "used_totem");
        assert!(condition_matches("used_totem", &totem, &ev));
        assert!(!condition_matches(
            "used_totem",
            &totem,
            &AdvancementTrigger::UsedTotem(item_snapshot("apple", 1, 0, 0))
                .event_leaked()
                .1
        ));

        // fishing_rod_hooked : `item` = butin OU entité ferrée (ItemEntity).
        let fishy = conditions_for("husbandry/fishy_business", "fishing_rod_hooked")
            .into_iter()
            .find(|c| c["item"]["items"][0] == "minecraft:cod")
            .expect("cod");
        let rod = item_snapshot("fishing_rod", 1, 0, 64);
        let bobber = full_base("fishing_bobber");
        let (name, ev) = AdvancementTrigger::FishingRodHooked {
            rod: rod.clone(),
            entity: Box::new(bobber.clone()),
            hooked_item: None,
            loot: vec![item_snapshot("cod", 1, 0, 0)],
        }
        .event_leaked();
        assert_eq!(name, "fishing_rod_hooked");
        assert!(condition_matches("fishing_rod_hooked", &fishy, &ev));
        assert!(!condition_matches(
            "fishing_rod_hooked",
            &fishy,
            &AdvancementTrigger::FishingRodHooked {
                rod: rod.clone(),
                entity: Box::new(bobber.clone()),
                hooked_item: None,
                loot: vec![item_snapshot("salmon", 1, 0, 0)],
            }
            .event_leaked()
            .1
        ));
        assert!(condition_matches(
            "fishing_rod_hooked",
            &fishy,
            &AdvancementTrigger::FishingRodHooked {
                rod,
                entity: Box::new(bobber),
                hooked_item: Some(item_snapshot("cod", 1, 0, 0)),
                loot: Vec::new(),
            }
            .event_leaked()
            .1
        ));

        // recipe_crafted : pot décoré (ingrédients = 4 tags) et trim (recipe_id seul).
        let pot = conditions_for(
            "adventure/craft_decorated_pot_using_only_sherds",
            "recipe_crafted",
        )
        .into_iter()
        .next()
        .expect("pot");
        let sherd_id = *crate::minecraft_data::tag_items("decorated_pot_sherds")
            .and_then(|ids| ids.first())
            .expect("tag sherds");
        let sherd_name = crate::minecraft_data::item_name_by_id(sherd_id).expect("nom sherd");
        let sherds = vec![item_snapshot(sherd_name, 1, 0, 0); 4];
        let (name, ev) = AdvancementTrigger::RecipeCrafted {
            recipe: "decorated_pot".to_string(),
            ingredients: sherds.clone(),
        }
        .event_leaked();
        assert_eq!(name, "recipe_crafted");
        assert!(condition_matches("recipe_crafted", &pot, &ev));
        assert!(!condition_matches(
            "recipe_crafted",
            &pot,
            &AdvancementTrigger::RecipeCrafted {
                recipe: "bread".to_string(),
                ingredients: sherds.clone(),
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "recipe_crafted",
            &pot,
            &AdvancementTrigger::RecipeCrafted {
                recipe: "decorated_pot".to_string(),
                ingredients: vec![item_snapshot("brick", 1, 0, 0); 4],
            }
            .event_leaked()
            .1
        ));
        let trim = conditions_for("adventure/trim_with_any_armor_pattern", "recipe_crafted")
            .into_iter()
            .find(|c| {
                c["recipe_id"]
                    .as_str()
                    .is_some_and(|id| id.ends_with("rib_armor_trim_smithing_template_smithing_trim"))
            })
            .expect("trim rib");
        assert!(condition_matches(
            "recipe_crafted",
            &trim,
            &AdvancementTrigger::RecipeCrafted {
                recipe: "rib_armor_trim_smithing_template_smithing_trim".to_string(),
                ingredients: Vec::new(),
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "recipe_crafted",
            &trim,
            &AdvancementTrigger::RecipeCrafted {
                recipe: "coast_armor_trim_smithing_template_smithing_trim".to_string(),
                ingredients: Vec::new(),
            }
            .event_leaked()
            .1
        ));

        // player_generates_container_loot.
        let loot = conditions_for("nether/loot_bastion", "player_generates_container_loot")
            .into_iter()
            .find(|c| c["loot_table"] == "minecraft:chests/bastion_bridge")
            .expect("loot table");
        let (name, ev) = AdvancementTrigger::ContainerLoot("chests/bastion_bridge".to_string()).event_leaked();
        assert_eq!(name, "player_generates_container_loot");
        assert!(condition_matches("player_generates_container_loot", &loot, &ev));
        assert!(!condition_matches(
            "player_generates_container_loot",
            &loot,
            &AdvancementTrigger::ContainerLoot("chests/desert_pyramid".to_string())
                .event_leaked()
                .1
        ));

        // brewed_potion : condition vide réelle + condition `potion` explicite.
        let brew = conditions_for("nether/brew_potion", "brewed_potion")
            .into_iter()
            .next()
            .expect("brew");
        let (name, ev) = AdvancementTrigger::BrewedPotion {
            potion: Some("swiftness".to_string()),
        }
        .event_leaked();
        assert_eq!(name, "brewed_potion");
        assert!(condition_matches("brewed_potion", &brew, &ev));
        assert!(condition_matches(
            "brewed_potion",
            &serde_json::json!({"potion": "minecraft:swiftness"}),
            &ev
        ));
        assert!(!condition_matches(
            "brewed_potion",
            &serde_json::json!({"potion": "minecraft:healing"}),
            &ev
        ));
        assert!(!condition_matches(
            "brewed_potion",
            &serde_json::json!({"potion": "minecraft:swiftness"}),
            &AdvancementTrigger::BrewedPotion { potion: None }.event_leaked().1
        ));

        // construct_beacon.
        let beacon = conditions_for("nether/create_beacon", "construct_beacon")
            .into_iter()
            .next()
            .expect("beacon");
        let full_beacon = conditions_for("nether/create_full_beacon", "construct_beacon")
            .into_iter()
            .next()
            .expect("full beacon");
        let (name, ev) = AdvancementTrigger::ConstructBeacon(4).event_leaked();
        assert_eq!(name, "construct_beacon");
        assert!(condition_matches("construct_beacon", &beacon, &ev));
        assert!(condition_matches("construct_beacon", &full_beacon, &ev));
        assert!(!condition_matches(
            "construct_beacon",
            &full_beacon,
            &AdvancementTrigger::ConstructBeacon(3).event_leaked().1
        ));
        assert!(!condition_matches(
            "construct_beacon",
            &beacon,
            &AdvancementTrigger::ConstructBeacon(0).event_leaked().1
        ));

        // bee_nest_destroyed (enchantement Silk Touch dans l'ItemMeta).
        let nest = conditions_for("husbandry/silk_touch_nest", "bee_nest_destroyed")
            .into_iter()
            .next()
            .expect("nest");
        let mut meta = crate::minecraft_data::ItemMeta::default();
        assert!(meta.add("silk_touch", 1));
        let mut axe = item_snapshot("iron_axe", 1, 0, 250);
        axe.meta = Some(meta);
        let (name, ev) = AdvancementTrigger::BeeNestDestroyed {
            block: "bee_nest".to_string(),
            item: axe.clone(),
            num_bees_inside: 3,
        }
        .event_leaked();
        assert_eq!(name, "bee_nest_destroyed");
        assert!(condition_matches("bee_nest_destroyed", &nest, &ev));
        assert!(!condition_matches(
            "bee_nest_destroyed",
            &nest,
            &AdvancementTrigger::BeeNestDestroyed {
                block: "bee_nest".to_string(),
                item: item_snapshot("iron_axe", 1, 0, 250),
                num_bees_inside: 3,
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "bee_nest_destroyed",
            &nest,
            &AdvancementTrigger::BeeNestDestroyed {
                block: "bee_nest".to_string(),
                item: axe,
                num_bees_inside: 2,
            }
            .event_leaked()
            .1
        ));

        // cured_zombie_villager : condition vide + prédicats explicites.
        let cure = conditions_for("story/cure_zombie_villager", "cured_zombie_villager")
            .into_iter()
            .next()
            .expect("cure");
        let (name, ev) = AdvancementTrigger::CuredZombieVillager {
            zombie: Box::new(full_base("zombie_villager")),
            villager: Box::new(full_base("villager")),
        }
        .event_leaked();
        assert_eq!(name, "cured_zombie_villager");
        assert!(condition_matches("cured_zombie_villager", &cure, &ev));
        assert!(condition_matches(
            "cured_zombie_villager",
            &serde_json::json!({
                "zombie": [{"condition": "minecraft:entity_properties", "entity": "this",
                            "predicate": {"type": "minecraft:zombie_villager"}}],
                "villager": [{"condition": "minecraft:entity_properties", "entity": "this",
                              "predicate": {"type": "minecraft:villager"}}]
            }),
            &ev
        ));
        assert!(!condition_matches(
            "cured_zombie_villager",
            &serde_json::json!({
                "zombie": [{"condition": "minecraft:entity_properties", "entity": "this",
                            "predicate": {"type": "minecraft:zombie"}}]
            }),
            &ev
        ));

        // summoned_entity.
        let wither = conditions_for("nether/summon_wither", "summoned_entity")
            .into_iter()
            .next()
            .expect("wither");
        let (name, ev) = AdvancementTrigger::SummonedEntity(Box::new(full_base("wither"))).event_leaked();
        assert_eq!(name, "summoned_entity");
        assert!(condition_matches("summoned_entity", &wither, &ev));
        assert!(!condition_matches(
            "summoned_entity",
            &wither,
            &AdvancementTrigger::SummonedEntity(Box::new(full_base("iron_golem")))
                .event_leaked()
                .1
        ));

        // started_riding : véhicule + passager.
        let goat_boat = conditions_for("husbandry/ride_a_boat_with_a_goat", "started_riding")
            .into_iter()
            .next()
            .expect("goat boat");
        let mut boat = full_base("boat");
        boat.passengers.push(Box::new(full_base("goat")));
        let mut player = full_base("player");
        player.vehicle = Some(Box::new(boat));
        let trigger = AdvancementTrigger::StartRiding {
            player: Box::new(player.clone()),
        };
        let (name, ev) = trigger.event_leaked();
        assert_eq!(name, "started_riding");
        assert!(condition_matches("started_riding", &goat_boat, &ev));
        let mut wrong_boat = full_base("boat");
        wrong_boat.passengers.push(Box::new(full_base("pig")));
        let mut player_no_goat = full_base("player");
        player_no_goat.vehicle = Some(Box::new(wrong_boat));
        assert!(!condition_matches(
            "started_riding",
            &goat_boat,
            &AdvancementTrigger::StartRiding {
                player: Box::new(player_no_goat),
            }
            .event_leaked()
            .1
        ));

        // sleep_in_bed / avoid_vibration (PlayerTrigger à conditions vides).
        let sleep = conditions_for("adventure/sleep_in_bed", "slept_in_bed")
            .into_iter()
            .next()
            .expect("sleep");
        let (name, ev) = AdvancementTrigger::SleptInBed.event_leaked();
        assert_eq!(name, "slept_in_bed");
        assert!(condition_matches("slept_in_bed", &sleep, &ev));
        let avoid = conditions_for("adventure/avoid_vibration", "avoid_vibration")
            .into_iter()
            .next()
            .expect("avoid");
        let (name, ev) = AdvancementTrigger::AvoidVibration.event_leaked();
        assert_eq!(name, "avoid_vibration");
        assert!(condition_matches("avoid_vibration", &avoid, &ev));

        // slide_down_block.
        let honey = conditions_for("adventure/honey_block_slide", "slide_down_block")
            .into_iter()
            .next()
            .expect("honey");
        let honey_id = crate::minecraft_data::id_by_name("honey_block").expect("honey_block");
        let (name, ev) = AdvancementTrigger::SlideDownBlock {
            block: "honey_block".to_string(),
            state: crate::world::block::default_state(honey_id),
        }
        .event_leaked();
        assert_eq!(name, "slide_down_block");
        assert!(condition_matches("slide_down_block", &honey, &ev));
        assert!(!condition_matches(
            "slide_down_block",
            &honey,
            &AdvancementTrigger::SlideDownBlock {
                block: "stone".to_string(),
                state: crate::world::block::default_state(honey_id),
            }
            .event_leaked()
            .1
        ));

        // used_ender_eye : bornes comparées au carré (`matchesSqr`).
        let (name, ev) = AdvancementTrigger::UsedEnderEye { distance_sqr: 25.0 }.event_leaked();
        assert_eq!(name, "used_ender_eye");
        assert!(condition_matches(
            "used_ender_eye",
            &serde_json::json!({"distance": {"min": 4.0, "max": 5.0}}),
            &ev
        ));
        assert!(!condition_matches(
            "used_ender_eye",
            &serde_json::json!({"distance": {"min": 6.0}}),
            &ev
        ));
    }

    #[test]
    fn declencheurs_etendus_interactions_et_usage() {
        let _ = crate::minecraft_data::init();

        // using_item : longue-vue sur un perroquet.
        let spyglass = conditions_for("adventure/spyglass_at_parrot", "using_item")
            .into_iter()
            .next()
            .expect("spyglass");
        let mut parrot = full_at("parrot", 1.0, 65.0, 0.0);
        parrot.base.reference = Some((0.0, 64.0, 0.0));
        let mut player_info = PlayerPredicateSnapshot {
            looking_at: Some(Box::new(parrot)),
            ..PlayerPredicateSnapshot::default()
        };
        let mut player = full_base("player");
        player.base.reference = Some((0.0, 64.0, 0.0));
        player.sub_predicate = Some(EntitySubPredicateSnapshot::Player(Box::new(
            player_info.clone(),
        )));
        let trigger = AdvancementTrigger::UsingItem {
            item: item_snapshot("spyglass", 1, 0, 0),
            player: Box::new(player.clone()),
        };
        let (name, ev) = trigger.event_leaked();
        assert_eq!(name, "using_item");
        assert!(condition_matches("using_item", &spyglass, &ev));
        assert!(!condition_matches(
            "using_item",
            &spyglass,
            &AdvancementTrigger::UsingItem {
                item: item_snapshot("apple", 1, 0, 0),
                player: Box::new(player.clone()),
            }
            .event_leaked()
            .1
        ));
        player_info.looking_at = None;
        let mut no_target = full_base("player");
        no_target.base.reference = Some((0.0, 64.0, 0.0));
        no_target.sub_predicate = Some(EntitySubPredicateSnapshot::Player(Box::new(player_info)));
        assert!(!condition_matches(
            "using_item",
            &spyglass,
            &AdvancementTrigger::UsingItem {
                item: item_snapshot("spyglass", 1, 0, 0),
                player: Box::new(no_target),
            }
            .event_leaked()
            .1
        ));

        // player_interacted_with_entity : variante de grenouille (laisse).
        let frog_temp = conditions_for("husbandry/leash_all_frog_variants", "player_interacted_with_entity")
            .into_iter()
            .find(|c| c["entity"][0]["predicate"]["type_specific"]["variant"] == "minecraft:temperate")
            .expect("frog temperate");
        let mut frog = full_base("frog");
        frog.sub_predicate = Some(EntitySubPredicateSnapshot::Frog {
            variant: "minecraft:temperate".to_string(),
        });
        let trigger = AdvancementTrigger::PlayerInteractedWithEntity {
            item: item_snapshot("lead", 1, 0, 0),
            entity: Box::new(frog.clone()),
            player: Box::new(full_base("player")),
        };
        let (name, ev) = trigger.event_leaked();
        assert_eq!(name, "player_interacted_with_entity");
        assert!(condition_matches("player_interacted_with_entity", &frog_temp, &ev));
        assert!(!condition_matches(
            "player_interacted_with_entity",
            &frog_temp,
            &AdvancementTrigger::PlayerInteractedWithEntity {
                item: item_snapshot("lead", 1, 0, 0),
                entity: Box::new(full_base("frog")),
                player: Box::new(full_base("player")),
            }
            .event_leaked()
            .1
        ));

        // distract_piglin : `player` avec conditions `inverted` (équipement).
        let piglin_conditions = conditions_for("nether/distract_piglin", "player_interacted_with_entity")
            .into_iter()
            .next()
            .expect("piglin interact");
        let mut piglin = full_base("piglin");
        piglin.base.flags = Some(EntityFlagsSnapshot::default());
        let plain_player = full_base("player");
        let (name, ev) = AdvancementTrigger::PlayerInteractedWithEntity {
            item: item_snapshot("gold_ingot", 1, 0, 0),
            entity: Box::new(piglin.clone()),
            player: Box::new(plain_player.clone()),
        }
        .event_leaked();
        assert_eq!(name, "player_interacted_with_entity");
        assert!(condition_matches("player_interacted_with_entity", &piglin_conditions, &ev));
        let mut equipped_player = full_base("player");
        let mut equipment = EquipmentSnapshot::default();
        equipment.head = Some(item_snapshot("golden_helmet", 1, 0, 77));
        equipped_player.base.equipment = Some(equipment);
        assert!(!condition_matches(
            "player_interacted_with_entity",
            &piglin_conditions,
            &AdvancementTrigger::PlayerInteractedWithEntity {
                item: item_snapshot("gold_ingot", 1, 0, 0),
                entity: Box::new(piglin.clone()),
                player: Box::new(equipped_player),
            }
            .event_leaked()
            .1
        ));

        // thrown_item_picked_up_by_entity / by_player.
        let piglin_pickup = conditions_for("nether/distract_piglin", "thrown_item_picked_up_by_entity")
            .into_iter()
            .next()
            .expect("piglin pickup");
        let (name, ev) = AdvancementTrigger::ThrownItemPickedUpByEntity {
            item: item_snapshot("gold_ingot", 1, 0, 0),
            entity: Box::new(piglin),
            player: Some(Box::new(plain_player)),
        }
        .event_leaked();
        assert_eq!(name, "thrown_item_picked_up_by_entity");
        assert!(condition_matches("thrown_item_picked_up_by_entity", &piglin_pickup, &ev));
        let allay_delivery = conditions_for(
            "husbandry/allay_deliver_item_to_player",
            "thrown_item_picked_up_by_player",
        )
        .into_iter()
        .next()
        .expect("allay delivery");
        let (name, ev) = AdvancementTrigger::ThrownItemPickedUpByPlayer {
            item: item_snapshot("cake", 1, 0, 0),
            thrower: Some(Box::new(full_base("allay"))),
            player: Some(Box::new(full_base("player"))),
        }
        .event_leaked();
        assert_eq!(name, "thrown_item_picked_up_by_player");
        assert!(condition_matches(
            "thrown_item_picked_up_by_player",
            &allay_delivery,
            &ev
        ));
        assert!(!condition_matches(
            "thrown_item_picked_up_by_player",
            &allay_delivery,
            &AdvancementTrigger::ThrownItemPickedUpByPlayer {
                item: item_snapshot("cake", 1, 0, 0),
                thrower: None,
                player: Some(Box::new(full_base("player"))),
            }
            .event_leaked()
            .1
        ));

        // item_durability_changed : `item` + `player.vehicle`.
        let strider_stick = conditions_for("nether/ride_strider", "item_durability_changed")
            .into_iter()
            .next()
            .expect("ride strider");
        let mut player = full_base("player");
        player.vehicle = Some(Box::new(full_base("strider")));
        let trigger = AdvancementTrigger::ItemDurabilityChanged {
            item: item_snapshot("warped_fungus_on_a_stick", 1, 0, 100),
            old_damage: 0,
            new_damage: 1,
            player: Some(Box::new(player)),
        };
        let (name, ev) = trigger.event_leaked();
        assert_eq!(name, "item_durability_changed");
        assert!(condition_matches("item_durability_changed", &strider_stick, &ev));
        assert!(!condition_matches(
            "item_durability_changed",
            &strider_stick,
            &AdvancementTrigger::ItemDurabilityChanged {
                item: item_snapshot("warped_fungus_on_a_stick", 1, 0, 100),
                old_damage: 0,
                new_damage: 1,
                player: Some(Box::new(full_base("player"))),
            }
            .event_leaked()
            .1
        ));
        // Sémantique Java : durability = maxDamage − newDamage ;
        // delta = oldDamage − newDamage (négatif quand l'item s'use).
        let (_, ev) = AdvancementTrigger::ItemDurabilityChanged {
            item: item_snapshot("diamond_pickaxe", 1, 0, 100),
            old_damage: 10,
            new_damage: 15,
            player: None,
        }
        .event_leaked();
        assert!(condition_matches(
            "item_durability_changed",
            &serde_json::json!({"durability": {"min": 85, "max": 85},
                                "delta": {"min": -5, "max": -5}}),
            &ev
        ));
        assert!(!condition_matches(
            "item_durability_changed",
            &serde_json::json!({"delta": {"min": 0}}),
            &ev
        ));

        // target_hit : projectile à ≥ 30 blocs horizontaux, signal 15.
        let bullseye = conditions_for("adventure/bullseye", "target_hit")
            .into_iter()
            .next()
            .expect("bullseye");
        let mut arrow = full_at("arrow", 31.0, 64.0, 0.0);
        arrow.base.reference = Some((0.0, 64.0, 0.0));
        let (name, ev) = AdvancementTrigger::TargetHit {
            projectile: Box::new(arrow.clone()),
            signal_strength: 15,
        }
        .event_leaked();
        assert_eq!(name, "target_hit");
        assert!(condition_matches("target_hit", &bullseye, &ev));
        assert!(!condition_matches(
            "target_hit",
            &bullseye,
            &AdvancementTrigger::TargetHit {
                projectile: Box::new(arrow.clone()),
                signal_strength: 14,
            }
            .event_leaked()
            .1
        ));
        arrow.base.location.as_mut().unwrap().x = 29.0;
        assert!(!condition_matches(
            "target_hit",
            &bullseye,
            &AdvancementTrigger::TargetHit {
                projectile: Box::new(arrow),
                signal_strength: 15,
            }
            .event_leaked()
            .1
        ));

        // nether_travel, fall_from_height, levitation, ride_entity_in_lava.
        let fast_travel = conditions_for("nether/fast_travel", "nether_travel")
            .into_iter()
            .next()
            .expect("fast travel");
        let start = LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            dimension: "minecraft:overworld".to_string(),
            ..LocationSnapshot::default()
        };
        let end = LocationSnapshot {
            x: 7001.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::NetherTravel {
            start: Box::new(start.clone()),
            end: Box::new(end.clone()),
        }
        .event_leaked();
        assert_eq!(name, "nether_travel");
        assert!(condition_matches("nether_travel", &fast_travel, &ev));
        let mut close = end.clone();
        close.x = 6999.0;
        assert!(!condition_matches(
            "nether_travel",
            &fast_travel,
            &AdvancementTrigger::NetherTravel {
                start: Box::new(start.clone()),
                end: Box::new(close),
            }
            .event_leaked()
            .1
        ));

        let fall = conditions_for("adventure/fall_from_world_height", "fall_from_height")
            .into_iter()
            .next()
            .expect("fall world height");
        let fall_start = LocationSnapshot {
            x: 0.0,
            y: 320.0,
            z: 0.0,
            ..LocationSnapshot::default()
        };
        let mut falling = full_at("player", 0.0, -60.0, 0.0);
        let (name, ev) = AdvancementTrigger::FallFromHeight {
            start: Box::new(fall_start.clone()),
            player: Box::new(falling.clone()),
        }
        .event_leaked();
        assert_eq!(name, "fall_from_height");
        assert!(condition_matches("fall_from_height", &fall, &ev));
        falling.base.location.as_mut().unwrap().y = -50.0;
        assert!(!condition_matches(
            "fall_from_height",
            &fall,
            &AdvancementTrigger::FallFromHeight {
                start: Box::new(fall_start),
                player: Box::new(falling),
            }
            .event_leaked()
            .1
        ));

        let levitate = conditions_for("end/levitate", "levitation")
            .into_iter()
            .next()
            .expect("levitate");
        let (name, ev) = AdvancementTrigger::Levitation {
            start: (0.0, 64.0, 0.0),
            end: (0.0, 114.0, 0.0),
            duration: 200,
        }
        .event_leaked();
        assert_eq!(name, "levitation");
        assert!(condition_matches("levitation", &levitate, &ev));
        assert!(!condition_matches(
            "levitation",
            &levitate,
            &AdvancementTrigger::Levitation {
                start: (0.0, 64.0, 0.0),
                end: (0.0, 113.0, 0.0),
                duration: 200,
            }
            .event_leaked()
            .1
        ));
        assert!(condition_matches(
            "levitation",
            &serde_json::json!({"duration": {"min": 150}, "distance": {"y": {"min": 49.0}}}),
            &ev
        ));

        let lava_ride = conditions_for(
            "nether/ride_strider_in_overworld_lava",
            "ride_entity_in_lava",
        )
        .into_iter()
        .next()
        .expect("ride strider lava");
        let lava_start = LocationSnapshot {
            x: 0.0,
            y: 64.0,
            z: 0.0,
            ..LocationSnapshot::default()
        };
        let mut rider = full_at("player", 51.0, 64.0, 0.0);
        rider.base.location.as_mut().unwrap().dimension = "minecraft:overworld".to_string();
        rider.vehicle = Some(Box::new(full_base("strider")));
        let (name, ev) = AdvancementTrigger::RideEntityInLava {
            start: Box::new(lava_start.clone()),
            player: Box::new(rider.clone()),
        }
        .event_leaked();
        assert_eq!(name, "ride_entity_in_lava");
        assert!(condition_matches("ride_entity_in_lava", &lava_ride, &ev));
        let mut too_close = rider.clone();
        too_close.base.location.as_mut().unwrap().x = 49.0;
        assert!(!condition_matches(
            "ride_entity_in_lava",
            &lava_ride,
            &AdvancementTrigger::RideEntityInLava {
                start: Box::new(lava_start.clone()),
                player: Box::new(too_close),
            }
            .event_leaked()
            .1
        ));
        let mut wrong_dim = rider;
        wrong_dim.base.location.as_mut().unwrap().dimension = "minecraft:the_nether".to_string();
        assert!(!condition_matches(
            "ride_entity_in_lava",
            &lava_ride,
            &AdvancementTrigger::RideEntityInLava {
                start: Box::new(lava_start),
                player: Box::new(wrong_dim),
            }
            .event_leaked()
            .1
        ));

        // lightning_strike : éclair sans feu + témoin villageois.
        let lightning_conditions = conditions_for(
            "adventure/lightning_rod_with_villager_no_fire",
            "lightning_strike",
        )
        .into_iter()
        .next()
        .expect("lightning");
        let mut lightning = full_at("lightning_bolt", 5.0, 64.0, 0.0);
        lightning.base.reference = Some((0.0, 64.0, 0.0));
        lightning.sub_predicate = Some(EntitySubPredicateSnapshot::Lightning(
            LightningBoltSnapshot {
                blocks_set_on_fire: 0,
                entity_struck: Vec::new(),
            },
        ));
        let (name, ev) = AdvancementTrigger::LightningStrike {
            lightning: Box::new(lightning.clone()),
            bystanders: vec![full_base("villager")],
        }
        .event_leaked();
        assert_eq!(name, "lightning_strike");
        assert!(condition_matches("lightning_strike", &lightning_conditions, &ev));
        let mut burning = lightning.clone();
        burning.sub_predicate = Some(EntitySubPredicateSnapshot::Lightning(
            LightningBoltSnapshot {
                blocks_set_on_fire: 1,
                entity_struck: Vec::new(),
            },
        ));
        assert!(!condition_matches(
            "lightning_strike",
            &lightning_conditions,
            &AdvancementTrigger::LightningStrike {
                lightning: Box::new(burning),
                bystanders: vec![full_base("villager")],
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "lightning_strike",
            &lightning_conditions,
            &AdvancementTrigger::LightningStrike {
                lightning: Box::new(lightning),
                bystanders: vec![full_base("cow")],
            }
            .event_leaked()
            .1
        ));
    }

    #[test]
    fn declencheurs_etendus_blocs_et_combat() {
        let _ = crate::minecraft_data::init();

        // item_used_on_block : miel sur ruche enfumée.
        let honey_conditions = conditions_for("husbandry/safely_harvest_honey", "item_used_on_block")
            .into_iter()
            .next()
            .expect("honey");
        let beehive_id = crate::minecraft_data::id_by_name("beehive").expect("beehive");
        let mut hive = LocationSnapshot {
            block: Some("beehive".to_string()),
            block_state: Some(crate::world::block::default_state(beehive_id)),
            smokey: Some(true),
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::ItemUsedOnBlock {
            location: Box::new(hive.clone()),
            item: item_snapshot("glass_bottle", 1, 0, 0),
            context: None,
        }
        .event_leaked();
        assert_eq!(name, "item_used_on_block");
        assert!(condition_matches("item_used_on_block", &honey_conditions, &ev));
        hive.smokey = Some(false);
        assert!(!condition_matches(
            "item_used_on_block",
            &honey_conditions,
            &AdvancementTrigger::ItemUsedOnBlock {
                location: Box::new(hive.clone()),
                item: item_snapshot("glass_bottle", 1, 0, 0),
                context: None,
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "item_used_on_block",
            &honey_conditions,
            &AdvancementTrigger::ItemUsedOnBlock {
                location: Box::new(hive),
                item: item_snapshot("bucket", 1, 0, 0),
                context: None,
            }
            .event_leaked()
            .1
        ));

        // ancre de réapparition chargée à 4 (état `charges: "4"`).
        let anchor_conditions = conditions_for("nether/charge_respawn_anchor", "item_used_on_block")
            .into_iter()
            .next()
            .expect("anchor");
        let anchor_id = crate::minecraft_data::id_by_name("respawn_anchor").expect("anchor");
        let full_state = crate::world::block::state_with(anchor_id, &[("charges", "4")])
            .expect("charges 4");
        let anchor = LocationSnapshot {
            block: Some("respawn_anchor".to_string()),
            block_state: Some(full_state),
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::ItemUsedOnBlock {
            location: Box::new(anchor),
            item: item_snapshot("glowstone", 1, 0, 0),
            context: None,
        }
        .event_leaked();
        assert_eq!(name, "item_used_on_block");
        assert!(condition_matches("item_used_on_block", &anchor_conditions, &ev));

        // juke-box dans une prairie avec un disque (`tag: music_discs`).
        let meadow_conditions = conditions_for("adventure/play_jukebox_in_meadows", "item_used_on_block")
            .into_iter()
            .next()
            .expect("meadow");
        let jukebox_id = crate::minecraft_data::id_by_name("jukebox").expect("jukebox");
        let meadow = LocationSnapshot {
            biome: Some("minecraft:meadow".to_string()),
            block: Some("jukebox".to_string()),
            block_state: Some(crate::world::block::default_state(jukebox_id)),
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::ItemUsedOnBlock {
            location: Box::new(meadow.clone()),
            item: item_snapshot("music_disc_cat", 1, 0, 0),
            context: None,
        }
        .event_leaked();
        assert_eq!(name, "item_used_on_block");
        assert!(condition_matches("item_used_on_block", &meadow_conditions, &ev));
        let mut plains = meadow.clone();
        plains.biome = Some("minecraft:plains".to_string());
        assert!(!condition_matches(
            "item_used_on_block",
            &meadow_conditions,
            &AdvancementTrigger::ItemUsedOnBlock {
                location: Box::new(plains),
                item: item_snapshot("music_disc_cat", 1, 0, 0),
                context: None,
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "item_used_on_block",
            &meadow_conditions,
            &AdvancementTrigger::ItemUsedOnBlock {
                location: Box::new(meadow),
                item: item_snapshot("dirt", 1, 0, 0),
                context: None,
            }
            .event_leaked()
            .1
        ));

        // wax_off : hache sur cuivre ciré (l'état transmis est celui d'avant).
        let wax_off = conditions_for("husbandry/wax_off", "item_used_on_block")
            .into_iter()
            .next()
            .expect("wax_off");
        let waxed_id = crate::minecraft_data::id_by_name("waxed_copper_block").expect("waxed");
        let waxed = LocationSnapshot {
            block: Some("waxed_copper_block".to_string()),
            block_state: Some(crate::world::block::default_state(waxed_id)),
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::ItemUsedOnBlock {
            location: Box::new(waxed.clone()),
            item: item_snapshot("iron_axe", 1, 0, 250),
            context: None,
        }
        .event_leaked();
        assert_eq!(name, "item_used_on_block");
        assert!(condition_matches("item_used_on_block", &wax_off, &ev));
        assert!(!condition_matches(
            "item_used_on_block",
            &wax_off,
            &AdvancementTrigger::ItemUsedOnBlock {
                location: Box::new(waxed),
                item: item_snapshot("iron_shovel", 1, 0, 250),
                context: None,
            }
            .event_leaked()
            .1
        ));

        // make_a_sign_glow : `tag: all_signs` + glow_ink_sac.
        let sign_glow = conditions_for("husbandry/make_a_sign_glow", "item_used_on_block")
            .into_iter()
            .next()
            .expect("sign glow");
        let sign_id = crate::minecraft_data::id_by_name("oak_sign").expect("oak_sign");
        let sign = LocationSnapshot {
            block: Some("oak_sign".to_string()),
            block_state: Some(crate::world::block::default_state(sign_id)),
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::ItemUsedOnBlock {
            location: Box::new(sign),
            item: item_snapshot("glow_ink_sac", 1, 0, 0),
            context: None,
        }
        .event_leaked();
        assert_eq!(name, "item_used_on_block");
        assert!(condition_matches("item_used_on_block", &sign_glow, &ev));

        // allay_drop_item_on_block : gâteau déposé sur un note_block.
        let allay_cake = conditions_for(
            "husbandry/allay_deliver_cake_to_note_block",
            "allay_drop_item_on_block",
        )
        .into_iter()
        .next()
        .expect("allay cake");
        let note_id = crate::minecraft_data::id_by_name("note_block").expect("note_block");
        let note = LocationSnapshot {
            block: Some("note_block".to_string()),
            block_state: Some(crate::world::block::default_state(note_id)),
            ..LocationSnapshot::default()
        };
        let (name, ev) = AdvancementTrigger::AllayDropItemOnBlock {
            location: Box::new(note),
            item: item_snapshot("cake", 1, 0, 0),
        }
        .event_leaked();
        assert_eq!(name, "allay_drop_item_on_block");
        assert!(condition_matches("allay_drop_item_on_block", &allay_cake, &ev));
        assert!(!condition_matches(
            "allay_drop_item_on_block",
            &allay_cake,
            &AdvancementTrigger::AllayDropItemOnBlock {
                location: Box::new(LocationSnapshot {
                    block: Some("note_block".to_string()),
                    ..LocationSnapshot::default()
                }),
                item: item_snapshot("apple", 1, 0, 0),
            }
            .event_leaked()
            .1
        ));

        // killed_by_crossbow : 2 victimes distinctes + `unique_entity_types`.
        let two_birds = conditions_for("adventure/two_birds_one_arrow", "killed_by_crossbow")
            .into_iter()
            .next()
            .expect("two birds");
        let (name, ev) = AdvancementTrigger::KilledByCrossbow(vec![
            full_base("phantom"),
            full_base("phantom"),
        ])
        .event_leaked();
        assert_eq!(name, "killed_by_crossbow");
        assert!(condition_matches("killed_by_crossbow", &two_birds, &ev));
        assert!(!condition_matches(
            "killed_by_crossbow",
            &two_birds,
            &AdvancementTrigger::KilledByCrossbow(vec![full_base("phantom")])
                .event_leaked()
                .1
        ));
        let arbalistic = conditions_for("adventure/arbalistic", "killed_by_crossbow")
            .into_iter()
            .next()
            .expect("arbalistic");
        let (name, ev) = AdvancementTrigger::KilledByCrossbow(vec![
            full_base("zombie"),
            full_base("skeleton"),
            full_base("creeper"),
            full_base("spider"),
            full_base("enderman"),
        ])
        .event_leaked();
        assert_eq!(name, "killed_by_crossbow");
        assert!(condition_matches("killed_by_crossbow", &arbalistic, &ev));
        assert!(!condition_matches(
            "killed_by_crossbow",
            &arbalistic,
            &AdvancementTrigger::KilledByCrossbow(vec![
                full_base("zombie"),
                full_base("zombie"),
                full_base("zombie"),
                full_base("zombie"),
                full_base("zombie"),
            ])
            .event_leaked()
            .1
        ));

        // channeled_lightning.
        let channeled = conditions_for("adventure/very_very_frightening", "channeled_lightning")
            .into_iter()
            .next()
            .expect("channeled");
        let (name, ev) =
            AdvancementTrigger::ChanneledLightning(vec![full_base("villager")]).event_leaked();
        assert_eq!(name, "channeled_lightning");
        assert!(condition_matches("channeled_lightning", &channeled, &ev));
        assert!(!condition_matches(
            "channeled_lightning",
            &channeled,
            &AdvancementTrigger::ChanneledLightning(vec![full_base("cow")])
                .event_leaked()
                .1
        ));

        // player_hurt_entity : `damage.type` (tags is_projectile + direct_entity).
        let throw_trident = conditions_for("adventure/throw_trident", "player_hurt_entity")
            .into_iter()
            .next()
            .expect("trident");
        let trident_damage = DamageSourceSnapshot {
            damage_type: Some("minecraft:trident".to_string()),
            direct_entity: Some(Box::new(full_base("trident"))),
            source_entity: Some(Box::new(full_base("player"))),
        };
        let (name, ev) = AdvancementTrigger::PlayerHurtEntity {
            entity: Box::new(full_base("zombie")),
            damage_source: Box::new(trident_damage.clone()),
            dealt: 8.0,
            taken: 0.0,
            blocked: false,
        }
        .event_leaked();
        assert_eq!(name, "player_hurt_entity");
        assert!(condition_matches("player_hurt_entity", &throw_trident, &ev));
        let wrong_direct = DamageSourceSnapshot {
            direct_entity: Some(Box::new(full_base("arrow"))),
            ..trident_damage.clone()
        };
        assert!(!condition_matches(
            "player_hurt_entity",
            &throw_trident,
            &AdvancementTrigger::PlayerHurtEntity {
                entity: Box::new(full_base("zombie")),
                damage_source: Box::new(wrong_direct),
                dealt: 8.0,
                taken: 0.0,
                blocked: false,
            }
            .event_leaked()
            .1
        ));
        let shoot_arrow = conditions_for("adventure/shoot_arrow", "player_hurt_entity")
            .into_iter()
            .next()
            .expect("shoot arrow");
        let arrow_damage = DamageSourceSnapshot {
            damage_type: Some("minecraft:arrow".to_string()),
            direct_entity: Some(Box::new(full_base("spectral_arrow"))),
            source_entity: Some(Box::new(full_base("player"))),
        };
        assert!(condition_matches(
            "player_hurt_entity",
            &shoot_arrow,
            &AdvancementTrigger::PlayerHurtEntity {
                entity: Box::new(full_base("cow")),
                damage_source: Box::new(arrow_damage.clone()),
                dealt: 5.0,
                taken: 0.0,
                blocked: false,
            }
            .event_leaked()
            .1
        ));
        // DamagePredicate : `dealt`, `taken`, `blocked`, `source_entity`.
        assert!(condition_matches(
            "player_hurt_entity",
            &serde_json::json!({"damage": {"dealt": {"min": 4.0}, "blocked": false}}),
            &AdvancementTrigger::PlayerHurtEntity {
                entity: Box::new(full_base("cow")),
                damage_source: Box::new(arrow_damage.clone()),
                dealt: 5.0,
                taken: 0.0,
                blocked: false,
            }
            .event_leaked()
            .1
        ));
        assert!(!condition_matches(
            "player_hurt_entity",
            &serde_json::json!({"damage": {"dealt": {"min": 6.0}}}),
            &AdvancementTrigger::PlayerHurtEntity {
                entity: Box::new(full_base("cow")),
                damage_source: Box::new(arrow_damage.clone()),
                dealt: 5.0,
                taken: 0.0,
                blocked: false,
            }
            .event_leaked()
            .1
        ));

        // entity_hurt_player : `damage.blocked` + tags is_projectile.
        let deflect = conditions_for("story/deflect_arrow", "entity_hurt_player")
            .into_iter()
            .next()
            .expect("deflect arrow");
        let (name, ev) = AdvancementTrigger::EntityHurtPlayer {
            damage_source: Box::new(arrow_damage.clone()),
            dealt: 0.0,
            taken: 0.0,
            blocked: true,
        }
        .event_leaked();
        assert_eq!(name, "entity_hurt_player");
        assert!(condition_matches("entity_hurt_player", &deflect, &ev));
        assert!(!condition_matches(
            "entity_hurt_player",
            &deflect,
            &AdvancementTrigger::EntityHurtPlayer {
                damage_source: Box::new(arrow_damage.clone()),
                dealt: 0.0,
                taken: 0.0,
                blocked: false,
            }
            .event_leaked()
            .1
        ));
        let magic = DamageSourceSnapshot {
            damage_type: Some("minecraft:magic".to_string()),
            ..arrow_damage
        };
        assert!(!condition_matches(
            "entity_hurt_player",
            &deflect,
            &AdvancementTrigger::EntityHurtPlayer {
                damage_source: Box::new(magic),
                dealt: 0.0,
                taken: 0.0,
                blocked: true,
            }
            .event_leaked()
            .1
        ));

        // kill_mob_near_sculk_catalyst : conditions vides + champs KilledTrigger.
        let conditions = conditions_for(
            "adventure/kill_mob_near_sculk_catalyst",
            "kill_mob_near_sculk_catalyst",
        )
        .into_iter()
        .next()
        .expect("sculk catalyst");
        let (name, ev) = AdvancementTrigger::KillMobNearSculkCatalyst {
            entity: Some(Box::new(full_base("zombie"))),
            damage_source: None,
        }
        .event_leaked();
        assert_eq!(name, "kill_mob_near_sculk_catalyst");
        assert!(condition_matches(
            "kill_mob_near_sculk_catalyst",
            &conditions,
            &ev
        ));
        let mut progress = AdvancementProgress::default();
        assert!(progress.apply(&AdvancementTrigger::KillMobNearSculkCatalyst {
            entity: Some(Box::new(full_base("zombie"))),
            damage_source: None,
        }));
        assert!(progress.is_done("adventure/kill_mob_near_sculk_catalyst"));
    }

    #[test]
    fn progression_applique_nouveaux_declencheurs() {
        let _ = crate::minecraft_data::init();
        let mut progress = AdvancementProgress::default();
        // tame_animal : critère `minecraft:black` de complete_catalogue.
        let mut cat = full_base("cat");
        cat.sub_predicate = Some(EntitySubPredicateSnapshot::Cat {
            variant: "minecraft:black".to_string(),
        });
        assert!(progress.apply(&AdvancementTrigger::TameAnimal(Box::new(cat))));
        assert!(progress
            .criteria_done("husbandry/complete_catalogue")
            .is_some_and(|c| c.contains("minecraft:black")));
        // filled_bucket : axolotl_in_a_bucket.
        assert!(progress.apply(&AdvancementTrigger::FilledBucket(item_snapshot(
            "axolotl_bucket",
            1,
            0,
            0
        ))));
        assert!(progress.is_done("husbandry/axolotl_in_a_bucket"));
        // shot_crossbow : ol_betsy.
        assert!(progress.apply(&AdvancementTrigger::ShotCrossbow(item_snapshot(
            "crossbow", 1, 0, 465
        ))));
        assert!(progress.is_done("adventure/ol_betsy"));
        // used_totem : totem_of_undying.
        assert!(progress.apply(&AdvancementTrigger::UsedTotem(item_snapshot(
            "totem_of_undying",
            1,
            0,
            0
        ))));
        assert!(progress.is_done("adventure/totem_of_undying"));
        // fishing_rod_hooked : fishy_business (critère cod).
        let bobber = full_base("fishing_bobber");
        assert!(progress.apply(&AdvancementTrigger::FishingRodHooked {
            rod: item_snapshot("fishing_rod", 1, 0, 64),
            entity: Box::new(bobber),
            hooked_item: None,
            loot: vec![item_snapshot("cod", 1, 0, 0)],
        }));
        assert!(progress
            .criteria_done("husbandry/fishy_business")
            .is_some_and(|c| c.contains("cod")));
        // recipe_crafted : pot décoré.
        let sherd_id = *crate::minecraft_data::tag_items("decorated_pot_sherds")
            .and_then(|ids| ids.first())
            .expect("tag sherds");
        let sherd_name = crate::minecraft_data::item_name_by_id(sherd_id).expect("nom sherd");
        assert!(progress.apply(&AdvancementTrigger::RecipeCrafted {
            recipe: "decorated_pot".to_string(),
            ingredients: vec![item_snapshot(sherd_name, 1, 0, 0); 4],
        }));
        assert!(progress.is_done("adventure/craft_decorated_pot_using_only_sherds"));
        // construct_beacon.
        assert!(progress.apply(&AdvancementTrigger::ConstructBeacon(4)));
        assert!(progress.is_done("nether/create_beacon"));
        assert!(progress.is_done("nether/create_full_beacon"));
        // slept_in_bed.
        assert!(progress.apply(&AdvancementTrigger::SleptInBed));
        assert!(progress.is_done("adventure/sleep_in_bed"));
        // player_generates_container_loot : loot_bastion.
        assert!(progress.apply(&AdvancementTrigger::ContainerLoot(
            "chests/bastion_bridge".to_string()
        )));
        assert!(progress.is_done("nether/loot_bastion"));
    }
}
