// ui/toast.rs — Toasts Vanilla (advancements, recettes, système) avec icône
// et animation d'entrée/sortie.
//
// Références Java (client 1.20.1, décompilé) :
// - `net.minecraft.client.gui.components.toasts.ToastComponent` : pile de
//   toasts en haut à droite, **5 visibles au maximum**, glissement latéral
//   (le toast entre par la droite et ressort par la droite) ;
// - `AdvancementToast` : fond sombre `toasts.png` (0, 0, 160, 32), cadre de
//   type `widgets.png` (0/26/52, 0, 26, 26) puis icône 16×16 en (8, 8),
//   titre jaune en (30, 7), description blanche en (30, 18) ;
// - `RecipeToast` : fond clair `toasts.png` (0, 32, 160, 32), titre sombre ;
// - `SystemToast` / `TutorialToast` : fonds (0, 64) et (0, 96).
//
// Écarts assumés :
// - la durée de visibilité est fixée à 6 s (120 ticks) au lieu de la valeur
//   interne de `ToastComponent` (qui dépend du type) ;
// - le glissement utilise un lissage `smoothstep` sur 10 ticks, au lieu de la
//   courbe quadratique exacte de `ToastComponent` ;
// - pas de son d'interface (`SoundEvents.UI_TOAST_IN`/`OUT`) : le routage
//   audio est hors de ce module (à câbler par l'appelant si souhaité) ;
// - les toasts ne sont pas cliquables (Vanilla ne l'est pas non plus).
//
// L'API est volontairement séparée en deux couches :
// 1. [`Toast`] / [`ToastQueue`] : état pur, testable sans GPU ni horloge
//    (les fonctions `*_at` acceptent un `Instant` explicite) ;
// 2. [`draw`] / [`draw_global`] : dessin via `GuiRenderer`, la queue globale
//    étant fournie pour les appelants qui n'ont pas d'état à stocker.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::minecraft_data::{texture_atlas_name, AdvancementDef, Frame};
use crate::render::gui::GuiRenderer;
use crate::ui::WHITE;

/// Taille Vanilla d'un toast (`Toast.getWidth()` / `getHeight()`), en GUI px.
pub const TOAST_WIDTH: f32 = 160.0;
pub const TOAST_HEIGHT: f32 = 32.0;
/// Marge avec le bord droit/haut et espacement vertical entre deux toasts.
pub const TOAST_MARGIN: f32 = 4.0;
pub const TOAST_GAP: f32 = 4.0;
/// `ToastComponent.MAX_VISIBLE_TOASTS` : au-delà, les nouveaux sont ignorés.
pub const MAX_VISIBLE_TOASTS: usize = 5;
/// Ticks par seconde (la simulation Vanilla tourne à 20 tps).
pub const TICKS_PER_SECOND: u32 = 20;
/// Glissement d'entrée puis de sortie.
pub const SLIDE_TICKS: u32 = 10;
/// Durée d'affichage fixe (approximation documentée).
pub const HOLD_TICKS: u32 = 100;
/// Durée de vie totale : entrée + maintien + sortie.
pub const TOTAL_TICKS: u32 = SLIDE_TICKS + HOLD_TICKS + SLIDE_TICKS;

/// Durée de vie totale en secondes (pratique pour les appelants).
pub const TOTAL_SECONDS: f32 = TOTAL_TICKS as f32 / TICKS_PER_SECOND as f32;

/// Texture des fonds de toast (`textures/gui/toasts.png`).
pub const TOAST_TEXTURE: &str = "minecraft_textures_gui_toasts";
/// Texture des cadres d'advancement (`textures/gui/advancements/widgets.png`).
pub const FRAME_TEXTURE: &str = "minecraft_textures_gui_advancements_widgets";

/// Type de toast : détermine le fond et la couleur des textes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ToastKind {
    /// Advancement obtenu (`AdvancementToast`).
    Advancement,
    /// Recette débloquée (`RecipeToast`).
    Recipe,
    /// Message système (`SystemToast`).
    System,
    /// Tutoriel (`TutorialToast`).
    Tutorial,
}

impl ToastKind {
    /// Sous-rectangle du fond dans `toasts.png` (Vanilla : 4 bandes de 32 px).
    pub fn background(self) -> [f32; 4] {
        let v = match self {
            ToastKind::Advancement => 0.0,
            ToastKind::Recipe => 32.0,
            ToastKind::System => 64.0,
            ToastKind::Tutorial => 96.0,
        };
        [0.0, v, TOAST_WIDTH, TOAST_HEIGHT]
    }

    /// Couleur Vanilla du titre (`AdvancementToast` : jaune).
    pub fn title_color(self) -> [f32; 4] {
        match self {
            ToastKind::Advancement => [1.0, 1.0, 0.25, 1.0],
            // Fonds clairs (recette, tutoriel) : texte foncé.
            ToastKind::Recipe | ToastKind::Tutorial => [0.12, 0.12, 0.12, 1.0],
            ToastKind::System => WHITE,
        }
    }

    /// Couleur de la description (blanc sur fond sombre, gris foncé sur clair).
    pub fn subtitle_color(self) -> [f32; 4] {
        match self {
            ToastKind::Advancement | ToastKind::System => WHITE,
            ToastKind::Recipe | ToastKind::Tutorial => [0.32, 0.32, 0.32, 1.0],
        }
    }
}

/// Icône affichée à gauche du texte.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ToastIcon {
    /// Région d'atlas déjà résolue (`minecraft_textures_item_diamond`).
    Atlas(String),
    /// Bloc rendu en icône isométrique (`draw_block_icon`).
    Block(u16),
    /// Aucune icône (toast système).
    None,
}

/// Un toast en attente/affichage (état pur).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub kind: ToastKind,
    pub title: String,
    pub subtitle: String,
    pub icon: ToastIcon,
    /// Cadre d'advancement (`None` pour les autres types).
    pub frame: Option<Frame>,
}

impl Toast {
    pub fn new(kind: ToastKind, title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
            icon: ToastIcon::None,
            frame: None,
        }
    }

    pub fn with_icon(mut self, icon: ToastIcon) -> Self {
        self.icon = icon;
        self
    }

    /// Toast de recette (`RecipeToast`) : « New Recipe(s) Unlocked! ».
    pub fn recipe(title: impl Into<String>, icon: ToastIcon) -> Self {
        Self::new(ToastKind::Recipe, title, "").with_icon(icon)
    }

    /// Toast système (`SystemToast`) : titre + description, sans icône.
    pub fn system(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::System,
            title: title.into(),
            subtitle: subtitle.into(),
            icon: ToastIcon::None,
            frame: None,
        }
    }

    /// Construit le toast d'un advancement s'il doit être affiché
    /// (`display.show_toast == true` et `display.hidden == false`).
    ///
    /// Renvoie `None` pour les advancements sans `display` (recettes racines)
    /// ou masqués — comme `AdvancementToast.addToast`.
    pub fn advancement(def: &AdvancementDef) -> Option<Self> {
        let display = def.display.as_ref()?;
        if !display.show_toast || display.hidden {
            return None;
        }
        let icon = display
            .icon_texture
            .as_deref()
            .map(texture_atlas_name)
            .map(ToastIcon::Atlas)
            .unwrap_or(ToastIcon::None);
        Some(Self {
            kind: ToastKind::Advancement,
            title: display.title.resolve(),
            subtitle: display.description.resolve(),
            icon,
            frame: Some(display.frame),
        })
    }
}

/// Nombre de ticks écoulés depuis `spawned`, saturé à `u32::MAX`.
fn elapsed_ticks(spawned: Instant, now: Instant) -> u32 {
    if now <= spawned {
        return 0;
    }
    let secs = now.duration_since(spawned).as_secs_f32();
    (secs * TICKS_PER_SECOND as f32) as u32
}

/// Lissage de la course d'entrée/sortie (0 = hors écran, 1 = entièrement là).
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Opacité/avancement de sortie d'un toast à `age_ticks` (0..=1).
///
/// `0` = entièrement hors écran à droite, `1` = position finale.
pub fn visibility_at(age_ticks: u32) -> f32 {
    if age_ticks >= TOTAL_TICKS {
        return 0.0;
    }
    let enter = (age_ticks as f32 / SLIDE_TICKS as f32).min(1.0);
    let leave = ((TOTAL_TICKS - age_ticks) as f32 / SLIDE_TICKS as f32).min(1.0);
    smoothstep(enter.min(leave))
}

/// Rectangle d'un toast (pixels écran), `index` = rang dans la pile (0 = haut).
///
/// Vanilla ancre la pile en haut à droite ; pendant le glissement, le toast
/// part de `screen_gui_width` et s'arrête à `screen_gui_width - 160 - marge`.
pub fn toast_rect(index: usize, visibility: f32, screen_gui_width: f32, scale: f32) -> [f32; 4] {
    let visibility = visibility.clamp(0.0, 1.0);
    let x = (screen_gui_width - (TOAST_WIDTH + TOAST_MARGIN) * visibility) * scale;
    let y = (TOAST_MARGIN + index as f32 * (TOAST_HEIGHT + TOAST_GAP)) * scale;
    [x, y, TOAST_WIDTH * scale, TOAST_HEIGHT * scale]
}

/// Toast actif : le toast + son instant d'apparition.
#[derive(Clone, Debug)]
struct ActiveToast {
    toast: Toast,
    spawned: Instant,
}

/// File de toasts (max 5). Les toasts expirés sont retirés lors des
/// opérations (`push`, `prune`, `visible`), sans tick explicite : l'horloge
/// murale suffit et évite de coupler l'UI à la boucle de jeu.
#[derive(Debug, Default)]
pub struct ToastQueue {
    toasts: VecDeque<ActiveToast>,
}

impl ToastQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Longueur brute (y compris toasts en cours de sortie).
    pub fn len(&self) -> usize {
        self.toasts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.toasts.is_empty()
    }

    /// Ajoute un toast si la pile n'est pas pleine. Renvoie `false` si les
    /// 5 emplacements sont occupés (`ToastComponent.addToast`).
    pub fn push(&mut self, toast: Toast) -> bool {
        self.push_at(toast, Instant::now())
    }

    /// Variante testable avec un instant explicite.
    pub fn push_at(&mut self, toast: Toast, now: Instant) -> bool {
        self.prune_at(now);
        if self.toasts.len() >= MAX_VISIBLE_TOASTS {
            return false;
        }
        self.toasts.push_back(ActiveToast {
            toast,
            spawned: now,
        });
        true
    }

    /// Retire les toasts dont la durée de vie est écoulée.
    pub fn prune_at(&mut self, now: Instant) {
        self.toasts
            .retain(|active| elapsed_ticks(active.spawned, now) < TOTAL_TICKS);
    }

    /// Toasts visibles avec leur âge en ticks, du plus ancien au plus récent.
    /// La file est élaguée au passage.
    pub fn visible_at(&mut self, now: Instant) -> Vec<(&Toast, u32)> {
        self.prune_at(now);
        self.toasts
            .iter()
            .map(|active| (&active.toast, elapsed_ticks(active.spawned, now)))
            .collect()
    }

    /// Vide la file (changement de monde, retour au menu).
    pub fn clear(&mut self) {
        self.toasts.clear();
    }
}

// ─────────────────────────────── dessin ─────────────────────────────────────

/// Tronque un texte pour qu'il tienne dans `max_width` px (ajoute `…`).
/// Évite qu'un titre d'advancement long déborde du toast.
fn fit_text(gui: &GuiRenderer, text: &str, max_width: f32, scale: f32) -> String {
    if gui.text_width(text, scale) <= max_width {
        return text.to_string();
    }
    let mut out = String::new();
    let ellipsis = "...";
    let budget = (max_width - gui.text_width(ellipsis, scale)).max(0.0);
    for ch in text.chars() {
        out.push(ch);
        if gui.text_width(&out, scale) > budget {
            out.pop();
            break;
        }
    }
    out.push_str(ellipsis);
    out
}

/// Dessine un toast à `age` ticks. Séparé de [`draw`] pour rester testable
/// (aucune dépendance à l'horloge).
pub fn draw_toast(gui: &mut GuiRenderer, toast: &Toast, age_ticks: u32, index: usize, scale: f32) {
    let visibility = visibility_at(age_ticks);
    if visibility <= 0.0 {
        return;
    }
    let (w, _) = gui.screen;
    let screen_gui_width = w / scale;
    let [x, y, tw, th] = toast_rect(index, visibility, screen_gui_width, scale);
    let s = scale;

    // Fond (toasts.png), puis cadre d'advancement et icône.
    gui.draw_region(
        TOAST_TEXTURE,
        [x, y, tw, th],
        toast.kind.background(),
        WHITE,
    );

    if let Some(frame) = toast.frame {
        gui.draw_region(
            FRAME_TEXTURE,
            [x + 3.0 * s, y + 3.0 * s, 26.0 * s, 26.0 * s],
            [frame.texture_u(), 0.0, 26.0, 26.0],
            WHITE,
        );
    }

    match &toast.icon {
        ToastIcon::Atlas(name) => {
            gui.draw_region(
                name,
                [x + 8.0 * s, y + 8.0 * s, 16.0 * s, 16.0 * s],
                [0.0, 0.0, 16.0, 16.0],
                WHITE,
            );
        }
        ToastIcon::Block(id) => {
            gui.draw_block_icon([x + 8.0 * s, y + 8.0 * s, 16.0 * s, 16.0 * s], *id, WHITE);
        }
        ToastIcon::None => {}
    }

    // Texte : 30 px à gauche, titre à 7, description à 18 (Vanilla).
    let text_x = x + 30.0 * s;
    let max_width = tw - 32.0 * s;
    let title = fit_text(gui, &toast.title, max_width, s);
    gui.draw_text(&title, text_x, y + 7.0 * s, s, toast.kind.title_color());
    if !toast.subtitle.is_empty() {
        let subtitle = fit_text(gui, &toast.subtitle, max_width, s);
        gui.draw_text(
            &subtitle,
            text_x,
            y + 18.0 * s,
            s,
            toast.kind.subtitle_color(),
        );
    }
}

/// Dessine toute la file à `now` (élague au passage).
pub fn draw_at(gui: &mut GuiRenderer, queue: &mut ToastQueue, scale: f32, now: Instant) {
    let visible = queue.visible_at(now);
    for (index, (toast, age)) in visible.into_iter().enumerate() {
        draw_toast(gui, toast, age, index, scale);
    }
}

// ───────────────────────────── file globale ─────────────────────────────────

/// File partagée pour les appelants qui n'ont pas d'état UI à stocker.
///
/// L'usage recommandé reste une [`ToastQueue`] possédée par l'application ;
/// la file globale évite de modifier la structure `App` (fichier hors
/// périmètre) tout en permettant le câblage immédiat des déclencheurs.
fn global() -> &'static Mutex<ToastQueue> {
    static QUEUE: OnceLock<Mutex<ToastQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(ToastQueue::new()))
}

fn lock_global() -> std::sync::MutexGuard<'static, ToastQueue> {
    // Une panic dans un test/dessin ne doit pas rendre les toasts inutilisables.
    global().lock().unwrap_or_else(|e| e.into_inner())
}

/// Ajoute un toast à la file globale ; `false` si elle est pleine.
pub fn push(toast: Toast) -> bool {
    lock_global().push(toast)
}

/// Ajoute le toast d'un advancement à la file globale (no-op si masqué).
pub fn push_advancement(def: &AdvancementDef) -> bool {
    match Toast::advancement(def) {
        Some(toast) => push(toast),
        None => false,
    }
}

/// Dessine la file globale (à appeler après le HUD/les écrans).
pub fn draw_global(gui: &mut GuiRenderer, scale: f32) {
    let mut queue = lock_global();
    draw_at(gui, &mut queue, scale, Instant::now());
}

/// Nombre de toasts dans la file globale (tests/diagnostic).
pub fn global_len() -> usize {
    lock_global().len()
}

/// Vide la file globale.
pub fn clear_global() {
    lock_global().clear();
}

/// Durée de vie totale en `Duration` (utilitaire pour les appelants).
pub fn total_duration() -> Duration {
    Duration::from_secs_f32(TOTAL_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advancement_def() -> AdvancementDef {
        use crate::minecraft_data::{DisplayInfo, TextComponent};
        AdvancementDef {
            id: "story/mine_stone".to_string(),
            parent: None,
            display: Some(DisplayInfo {
                title: TextComponent::Literal("Stone Age".to_string()),
                description: TextComponent::Literal("Mine stone".to_string()),
                icon_item: "wooden_pickaxe".to_string(),
                icon_texture: Some("item/wooden_pickaxe".to_string()),
                frame: Frame::Task,
                background: None,
                show_toast: true,
                announce_to_chat: true,
                hidden: false,
            }),
            criteria: Vec::new(),
            requirements: Vec::new(),
            rewards: Default::default(),
            children: Vec::new(),
        }
    }

    #[test]
    fn toast_advancement_resout_titre_icone_et_cadre() {
        let toast = Toast::advancement(&advancement_def()).expect("toast attendu");
        assert_eq!(toast.kind, ToastKind::Advancement);
        assert_eq!(toast.title, "Stone Age");
        assert_eq!(toast.subtitle, "Mine stone");
        assert_eq!(
            toast.icon,
            ToastIcon::Atlas("minecraft_textures_item_wooden_pickaxe".to_string())
        );
        assert_eq!(toast.frame, Some(Frame::Task));
    }

    #[test]
    fn advancement_sans_display_ou_masque_ne_produit_pas_de_toast() {
        let mut def = advancement_def();
        def.display = None;
        assert!(Toast::advancement(&def).is_none());

        let mut def = advancement_def();
        if let Some(d) = def.display.as_mut() {
            d.show_toast = false;
        }
        assert!(Toast::advancement(&def).is_none());

        let mut def = advancement_def();
        if let Some(d) = def.display.as_mut() {
            d.hidden = true;
        }
        assert!(Toast::advancement(&def).is_none());
    }

    #[test]
    fn fonds_vanilla_des_quatre_types() {
        assert_eq!(ToastKind::Advancement.background(), [0.0, 0.0, 160.0, 32.0]);
        assert_eq!(ToastKind::Recipe.background(), [0.0, 32.0, 160.0, 32.0]);
        assert_eq!(ToastKind::System.background(), [0.0, 64.0, 160.0, 32.0]);
        assert_eq!(ToastKind::Tutorial.background(), [0.0, 96.0, 160.0, 32.0]);
        // Textes foncés sur les fonds clairs (recette/tutoriel), clairs sur
        // les fonds sombres (advancement/système).
        assert!(ToastKind::Recipe.title_color()[0] < 0.5);
        assert!(ToastKind::Tutorial.title_color()[0] < 0.5);
        assert!(ToastKind::Advancement.title_color()[0] > 0.9);
        assert_eq!(ToastKind::System.title_color(), WHITE);
    }

    #[test]
    fn visibilite_entree_maintien_sortie() {
        assert_eq!(visibility_at(0), 0.0);
        assert!(visibility_at(1) > 0.0 && visibility_at(1) < 1.0);
        assert_eq!(visibility_at(SLIDE_TICKS), 1.0);
        assert_eq!(visibility_at(SLIDE_TICKS + HOLD_TICKS / 2), 1.0);
        assert!(visibility_at(TOTAL_TICKS - 1) < 1.0);
        assert_eq!(visibility_at(TOTAL_TICKS), 0.0);
        // Monotone croissante pendant l'entrée.
        let mut previous = -1.0;
        for age in 0..=SLIDE_TICKS {
            let v = visibility_at(age);
            assert!(v >= previous);
            previous = v;
        }
    }

    #[test]
    fn geometrie_ancre_en_haut_a_droite() {
        // Entièrement visible : bord droit à width − 160 − marge.
        let r = toast_rect(0, 1.0, 320.0, 1.0);
        assert_eq!(r, [320.0 - 164.0, 4.0, 160.0, 32.0]);
        // Deuxième toast 4 px plus bas.
        let r2 = toast_rect(1, 1.0, 320.0, 1.0);
        assert_eq!(r2[1], 4.0 + 32.0 + 4.0);
        // Hors écran quand la visibilité est nulle.
        let hidden = toast_rect(0, 0.0, 320.0, 1.0);
        assert_eq!(hidden[0], 320.0);
        // Échelle 2 : tout est doublé en pixels.
        let s2 = toast_rect(0, 1.0, 320.0, 2.0);
        assert_eq!(s2, [2.0 * (320.0 - 164.0), 8.0, 320.0, 64.0]);
    }

    #[test]
    fn file_limitee_a_cinq_et_expire_apres_la_duree_de_vie() {
        let start = Instant::now();
        let mut queue = ToastQueue::new();
        for i in 0..MAX_VISIBLE_TOASTS {
            assert!(queue.push_at(Toast::system(format!("t{i}"), ""), start));
        }
        assert_eq!(queue.len(), MAX_VISIBLE_TOASTS);
        // Sixième refusé (comportement `ToastComponent.addToast`).
        assert!(!queue.push_at(Toast::system("extra", ""), start + Duration::from_millis(1)));
        assert_eq!(queue.len(), MAX_VISIBLE_TOASTS);

        // À mi-vie, les 5 sont visibles.
        let mid = start + Duration::from_millis(500);
        assert_eq!(queue.visible_at(mid).len(), MAX_VISIBLE_TOASTS);
        assert_eq!(queue.visible_at(mid)[0].1, 10);

        // Après la durée de vie, la file est vidée.
        let end = start + total_duration() + Duration::from_millis(10);
        assert_eq!(queue.visible_at(end).len(), 0);
        assert!(queue.is_empty());
    }

    #[test]
    fn un_emplacement_se_libere_apres_expiration() {
        let start = Instant::now();
        let mut queue = ToastQueue::new();
        for _ in 0..MAX_VISIBLE_TOASTS {
            queue.push_at(Toast::system("t", ""), start);
        }
        assert!(!queue.push_at(Toast::system("refus", ""), start));
        // Après expiration, un nouveau toast passe.
        let later = start + total_duration() + Duration::from_millis(1);
        assert!(queue.push_at(Toast::system("ok", ""), later));
        let visible = queue.visible_at(later);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].0.title, "ok");
    }

    #[test]
    fn ordre_conserve_et_clear() {
        let start = Instant::now();
        let mut queue = ToastQueue::new();
        queue.push_at(Toast::system("premier", ""), start);
        queue.push_at(
            Toast::system("second", ""),
            start + Duration::from_millis(1),
        );
        let titles: Vec<_> = queue
            .visible_at(start + Duration::from_millis(2))
            .into_iter()
            .map(|(t, _)| t.title.clone())
            .collect();
        assert_eq!(titles, ["premier", "second"]);
        queue.clear();
        assert!(queue.is_empty());
    }

    #[test]
    fn file_globale_ne_panique_pas_et_se_vide() {
        clear_global();
        push(Toast::system("global", "test"));
        assert!(global_len() >= 1);
        clear_global();
        assert_eq!(global_len(), 0);
    }
}
