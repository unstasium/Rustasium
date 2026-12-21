// death.rs - Écran de mort (portage de `client/gui/screens/DeathScreen.java`, 1.20.1).
//
// Géométrie Vanilla (unités GUI ; `gw`/`gh` = width/height, `scale` = pixels par unité GUI) :
//   fond       : fillGradient(0, 0, width, height, 1615855616, -1602211792)
//                soit 0x60500000 (haut) → 0xA0803030 (bas) — valeurs Java vérifiées.
//   titre      : pose ×2 → drawCenteredString(font, title, width / 2 / 2, 30)
//                ⇒ texte 2× centré en (width/2, 60 px), blanc 0xFFFFFF.
//   cause      : drawCenteredString(font, causeOfDeath, width/2, 85)  (seulement si non nulle).
//   score      : drawCenteredString(font, "Score: N", width/2, 100) — base blanche,
//                nombre en jaune ChatFormatting.YELLOW (0xFFFF55).
//   « Respawn »     : (width/2 - 100, height/4 + 72, 200, 20)   [`deathScreen.respawn`]
//   « Title Screen »: (width/2 - 100, height/4 + 96, 200, 20)   [`deathScreen.titleScreen`]
//
// Boutons : `init()` les désactive (`setButtonsActive(false)`) et `tick()` les active quand
// `delayTicker == 20` (1 s à 20 tps) → condition [`buttons_active`] sur un compteur de
// **ticks** (pas de frames) : l'horloge [`tick_clock`] est avancée à chaque frame par
// `app/gui.rs` avec le `dt` réel, et `App::death_ticks` est réécrit avec sa valeur en
// ticks (le compteur brut de `app/frame.rs` compterait des frames).
//
// Hardcore (`hardcore = true`) : titre `deathScreen.title.hardcore` (« Game Over! ») et premier
// bouton `deathScreen.spectate` (« Spectate World ») au lieu de `deathScreen.respawn`.
// Il n'existe pas de libellé textuel « Hardcore » dans DeathScreen 1.20.1.
//
// Score : ligne « Score: N » en (width/2, 100), nombre jaune ; affichée seulement si
// `score > 0` (aucune source de score dans ce moteur : `app/frame.rs` passe 0 → masquée).
// Cause de mort : `causeOfDeath` est `null` dans notre moteur (aucune source de dégâts) →
// `None` ; la ligne ne serait dessinée que si elle existait.
//
// Câblage (écran modal, ne se ferme pas avec Échap — `shouldCloseOnEsc() = false`,
// `isPauseScreen() = false`, le monde continue de tourner derrière) :
//   - Respawn (non-hardcore) → `minecraft.player.respawn()` puis fermer l'écran ;
//   - Title Screen (non-hardcore) → `ConfirmScreen` (`deathScreen.quit.confirm`, oui
//     `deathScreen.titleScreen` / non `deathScreen.respawn`) ;
//   - Title Screen (hardcore) → retour direct au titre (sauvegarde puis `TitleScreen`).
// Clics : `App::on_death_click` (app/events.rs) via [`death_button_at`] — mêmes rects que
// le dessin, boutons inactifs tant que [`buttons_active`] est faux.

use crate::menu::{draw_button_labeled, hit};
use crate::render::gui::{GuiRenderer, WHITE};
use std::sync::Mutex;
use std::time::Instant;

/// `fillGradient(..., 1615855616, -1602211792)` : haut 0x60500000 (A=0x60, R=0x50).
pub const BG_TOP: [f32; 4] = [80.0 / 255.0, 0.0, 0.0, 96.0 / 255.0];
/// Bas du dégradé : 0xA0803030 (A=0xA0, R=0x80, V=0x30, B=0x30).
pub const BG_BOTTOM: [f32; 4] = [128.0 / 255.0, 48.0 / 255.0, 48.0 / 255.0, 160.0 / 255.0];
/// `ChatFormatting.YELLOW` (0xFFFF55) : score du joueur.
pub const YELLOW: [f32; 4] = [1.0, 1.0, 85.0 / 255.0, 1.0];
/// Délai (ticks) avant activation des boutons : `delayTicker == 20` dans `DeathScreen.tick()`.
pub const BUTTON_DELAY: u32 = 20;
/// Durée d'un tick Vanilla (20 TPS) : 1 tick = 50 ms.
pub const TICK_SECONDS: f32 = 1.0 / 20.0;

/// Vrai quand le délai Vanilla est écoulé (`delayTicker >= 20` → boutons actifs).
pub fn buttons_active(ticks: u32) -> bool {
    ticks >= BUTTON_DELAY
}

/// La ligne « Score: N » est-elle dessinée ? Vanilla la dessine toujours ;
/// l'audit retenu pour ce port ne l'affiche que si le joueur a un score > 0.
/// Le moteur n'a pas encore de source de score (`app/frame.rs` passe 0).
pub fn shows_score(score: i32) -> bool {
    score > 0
}

/// Accumulateur de ticks (20 Hz) façon `tick_accumulator` de la physique :
/// avancé avec le `dt` réel, il convertit des secondes en ticks entiers quel
/// que soit le framerate.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct DeathDelay {
    accumulator: f32,
    ticks: u32,
}

impl DeathDelay {
    fn ticks(&self) -> u32 {
        self.ticks
    }

    /// Avance de `dt` secondes et renvoie le nombre de ticks entiers écoulés.
    fn advance(&mut self, dt: f32) -> u32 {
        if dt > 0.0 {
            self.accumulator += dt;
        }
        // Tolérance : `1.0 / TICK_SECONDS` n'est pas exact en flottant
        // (1 s = 19.999999 ticks) ; sans elle, une frame de 1 s ne donnerait
        // que 19 ticks.
        while self.accumulator >= TICK_SECONDS - 1e-6 {
            self.accumulator -= TICK_SECONDS;
            if self.accumulator < 0.0 {
                self.accumulator = 0.0;
            }
            self.ticks = self.ticks.saturating_add(1);
        }
        self.ticks
    }
}

/// Horloge de ticks de l'écran de mort (une seule fenêtre par processus).
struct Clock {
    last: Instant,
    delay: DeathDelay,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);

/// Avance l'horloge de ticks du DeathScreen (20 Hz) et renvoie le nombre de
/// ticks écoulés depuis l'ouverture de l'écran. À appeler **une fois par frame**
/// depuis `App::build_gui` avec `self.dead` : `dead == false` ferme l'écran et
/// remet l'horloge à zéro (prochaine mort = nouveau délai de 1 s).
pub fn tick_clock(dead: bool) -> u32 {
    let now = Instant::now();
    let mut guard = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !dead {
        *guard = None;
        return 0;
    }
    match guard.as_mut() {
        Some(clock) => {
            // `dt` plafonné comme dans `on_redraw` (pas de saut après un freeze).
            let dt = (now - clock.last).as_secs_f32().clamp(0.0, 0.25);
            clock.last = now;
            clock.delay.advance(dt)
        }
        None => {
            *guard = Some(Clock {
                last: now,
                delay: DeathDelay::default(),
            });
            0
        }
    }
}

/// Bouton du `DeathScreen` visé par un clic (mêmes rects que le dessin).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathAction {
    /// `deathScreen.respawn` (`deathScreen.spectate` en hardcore) : respawn.
    Respawn,
    /// `deathScreen.titleScreen` : confirmation `deathScreen.quit.confirm`.
    TitleScreen,
}

/// Bouton touché par `(mx, my)`, ou `None` : boutons inactifs tant que le délai
/// de [`BUTTON_DELAY`] ticks n'est pas écoulé (`buttons_active`).
pub fn death_button_at(l: &DeathLayout, active: bool, mx: f32, my: f32) -> Option<DeathAction> {
    if !active {
        return None;
    }
    if hit(l.respawn, mx, my) {
        Some(DeathAction::Respawn)
    } else if hit(l.title_screen, mx, my) {
        Some(DeathAction::TitleScreen)
    } else {
        None
    }
}

/// Traduction avec libellé de secours (en_us) si `language.json` n'est pas chargé.
fn label(key: &str, fallback: &'static str) -> &'static str {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Positions d'un `DeathScreen` (en pixels écran).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeathLayout {
    /// Ordonnée du titre (pose ×2 : y = 30 GUI → 60 px).
    pub title_y: f32,
    /// Ordonnée de la cause de mort (`drawCenteredString(..., 85)`).
    pub cause_y: f32,
    /// Ordonnée de la ligne « Score: N » (`drawCenteredString(..., 100)`).
    pub score_y: f32,
    /// Rect du bouton Respawn / Spectate World.
    pub respawn: [f32; 4],
    /// Rect du bouton Title Screen.
    pub title_screen: [f32; 4],
}

/// Layout fidèle à `DeathScreen.init()` / `render()`.
pub fn death_layout(gw: f32, gh: f32, scale: f32) -> DeathLayout {
    let cx = gw / 2.0;
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    DeathLayout {
        // `pose().scale(2, 2, 2)` puis `drawCenteredString(..., 30, 0xFFFFFF)`.
        title_y: 60.0 * scale,
        cause_y: 85.0 * scale,
        score_y: 100.0 * scale,
        respawn: r(cx - 100.0, gh / 4.0 + 72.0, 200.0, 20.0),
        title_screen: r(cx - 100.0, gh / 4.0 + 96.0, 200.0, 20.0),
    }
}

/// Nombre de bandes du dégradé vertical (`fillGradient` est interpolé linéairement).
const BG_STRIPS: usize = 64;

/// Fond : dégradé vertical rouge translucide 0x60500000 → 0xA0803030.
pub fn draw_background(gui: &mut GuiRenderer) {
    let (w, h) = gui.screen;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let n = BG_STRIPS as f32;
    let strip_h = h / n;
    for i in 0..BG_STRIPS {
        // Couleur au milieu de la bande (milieu = moyenne exacte du gradient linéaire).
        let t = (i as f32 + 0.5) / n;
        let c = [
            BG_TOP[0] + (BG_BOTTOM[0] - BG_TOP[0]) * t,
            BG_TOP[1] + (BG_BOTTOM[1] - BG_TOP[1]) * t,
            BG_TOP[2] + (BG_BOTTOM[2] - BG_TOP[2]) * t,
            BG_TOP[3] + (BG_BOTTOM[3] - BG_TOP[3]) * t,
        ];
        let y0 = i as f32 * strip_h;
        // La dernière bande est collée au bas pour éviter un liseré d'arrondi.
        let y1 = if i + 1 == BG_STRIPS {
            h
        } else {
            (i as f32 + 1.0) * strip_h
        };
        gui.draw_rect([0.0, y0, w, y1 - y0], c);
    }
}

/// `GuiGraphics.drawCenteredString` : texte centré horizontalement sur `cx`.
fn draw_centered(gui: &mut GuiRenderer, cx: f32, y: f32, text: &str, scale: f32, color: [f32; 4]) {
    let tw = gui.text_width(text, scale);
    gui.draw_text(text, cx - tw / 2.0, y, scale, color);
}

/// Libellé du titre : « You Died! » ou « Game Over! » en hardcore.
pub fn title_text(hardcore: bool) -> &'static str {
    if hardcore {
        label("deathScreen.title.hardcore", "Game Over!")
    } else {
        label("deathScreen.title", "You Died!")
    }
}

/// Libellé du premier bouton : « Respawn » ou « Spectate World » en hardcore.
pub fn respawn_text(hardcore: bool) -> &'static str {
    if hardcore {
        label("deathScreen.spectate", "Spectate World")
    } else {
        label("deathScreen.respawn", "Respawn")
    }
}

/// Libellé du bouton « Title Screen » (`deathScreen.titleScreen`).
pub fn title_screen_text() -> &'static str {
    label("deathScreen.titleScreen", "Title Screen")
}

/// Titre du `ConfirmScreen` de sortie (`deathScreen.quit.confirm`).
pub fn quit_confirm_title() -> &'static str {
    label("deathScreen.quit.confirm", "Are you sure you want to quit?")
}

/// Dessine `DeathScreen` : fond, titre 2×, cause, score, boutons.
#[allow(clippy::too_many_arguments)]
pub fn draw_death(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &DeathLayout,
    hardcore: bool,
    score: i32,
    cause_of_death: Option<&str>,
    buttons_active: bool,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let cx = sw / 2.0;

    // `fillGradient(0, 0, width, height, 1615855616, -1602211792)`.
    draw_background(gui);

    // Titre : pose ×2 (`this.width / 2 / 2, 30`) → 2× la taille de police, y doublé.
    draw_centered(gui, cx, l.title_y, title_text(hardcore), scale * 2.0, WHITE);

    // Cause de mort (si connue) : centrée en (width/2, 85).
    if let Some(cause) = cause_of_death {
        draw_centered(gui, cx, l.cause_y, cause, scale, WHITE);
    }

    // « Score: N » centré en (width/2, 100) : base blanche, nombre jaune.
    // Affiché seulement si le joueur a un score > 0 (aucune source de score dans
    // ce moteur : `app/frame.rs` passe 0, la ligne reste masquée).
    if shows_score(score) {
        let prefix = format!("{}: ", label("deathScreen.score", "Score"));
        let number = score.to_string();
        let pw = gui.text_width(&prefix, scale);
        let total = pw + gui.text_width(&number, scale);
        let x0 = cx - total / 2.0;
        gui.draw_text(&prefix, x0, l.score_y, scale, WHITE);
        gui.draw_text(&number, x0 + pw, l.score_y, scale, YELLOW);
    }

    // Boutons (désactivés pendant les 20 premiers ticks, comme `setButtonsActive`).
    draw_button_labeled(
        gui,
        l.respawn,
        respawn_text(hardcore),
        buttons_active && hit(l.respawn, mouse.0, mouse.1),
        !buttons_active,
        scale,
    );
    draw_button_labeled(
        gui,
        l.title_screen,
        title_screen_text(),
        buttons_active && hit(l.title_screen, mouse.0, mouse.1),
        !buttons_active,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn death_layout_positions_320x240() {
        // 320×240, scale 1 : titre 2× à y = 60 (= height/4 ici), cause 85, score 100.
        let l = death_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 60.0);
        assert_eq!(l.cause_y, 85.0);
        assert_eq!(l.score_y, 100.0);
        // Respawn  = (width/2 - 100, height/4 + 72, 200, 20) = (60, 132, 200, 20).
        assert_eq!(l.respawn, [60.0, 132.0, 200.0, 20.0]);
        // Title Screen = (width/2 - 100, height/4 + 96, 200, 20) = (60, 156, 200, 20).
        assert_eq!(l.title_screen, [60.0, 156.0, 200.0, 20.0]);

        // Échelle 2 : ordonnées et rects doublent.
        let s2 = death_layout(320.0, 240.0, 2.0);
        assert_eq!(s2.title_y, 120.0);
        assert_eq!(s2.respawn, [120.0, 264.0, 400.0, 40.0]);
        assert_eq!(s2.title_screen, [120.0, 312.0, 400.0, 40.0]);
    }

    /// Routage des clics : mêmes rects que le dessin, et boutons inactifs tant
    /// que le délai Vanilla (20 ticks) n'est pas écoulé.
    #[test]
    fn death_buttons_routing_and_delay() {
        let l = death_layout(320.0, 240.0, 1.0);
        let respawn_c = (
            l.respawn[0] + l.respawn[2] / 2.0,
            l.respawn[1] + l.respawn[3] / 2.0,
        );
        let title_c = (
            l.title_screen[0] + l.title_screen[2] / 2.0,
            l.title_screen[1] + l.title_screen[3] / 2.0,
        );

        // Délai : aucun bouton cliquable avant 20 ticks (même sur les rects).
        assert!(!buttons_active(0));
        assert!(!buttons_active(BUTTON_DELAY - 1));
        assert_eq!(death_button_at(&l, false, respawn_c.0, respawn_c.1), None);
        assert_eq!(death_button_at(&l, false, title_c.0, title_c.1), None);

        // Après le délai : Respawn / Title Screen.
        assert!(buttons_active(BUTTON_DELAY));
        assert!(buttons_active(BUTTON_DELAY + 5));
        assert_eq!(
            death_button_at(&l, true, respawn_c.0, respawn_c.1),
            Some(DeathAction::Respawn)
        );
        assert_eq!(
            death_button_at(&l, true, title_c.0, title_c.1),
            Some(DeathAction::TitleScreen)
        );
        // Hors boutons (titre, fond, entre les deux) → aucun.
        assert_eq!(death_button_at(&l, true, 160.0, 60.0), None);
        assert_eq!(death_button_at(&l, true, 10.0, 10.0), None);
    }

    /// Délai en ticks (20 Hz) : 20 ticks = 1 s, quel que soit le découpage des
    /// frames (l'accumulateur conserve le reste, comme la physique).
    #[test]
    fn death_delay_is_tick_based() {
        let mut d = DeathDelay::default();
        assert_eq!(d.ticks(), 0);
        assert!(!buttons_active(d.ticks()));

        // 19 frames de 50 ms → 19 ticks.
        for _ in 0..19 {
            assert_eq!(d.advance(TICK_SECONDS), d.ticks());
        }
        assert_eq!(d.ticks(), 19);
        assert!(!buttons_active(d.ticks()));

        // La 20e frame active les boutons (1 s).
        d.advance(TICK_SECONDS);
        assert_eq!(d.ticks(), 20);
        assert!(buttons_active(d.ticks()));

        // Découpage irrégulier : 0.7 s en frames de 1/60 s → 14 ticks (reste conservé).
        let mut d2 = DeathDelay::default();
        for _ in 0..42 {
            d2.advance(1.0 / 60.0);
        }
        assert_eq!(d2.ticks(), 14, "42 frames de 1/60 s = 0.7 s = 14 ticks");
        // 0.3 s de plus → 20 ticks (1 s).
        for _ in 0..18 {
            d2.advance(1.0 / 60.0);
        }
        assert!(buttons_active(d2.ticks()));

        // Frame très longue (freeze) : le temps continue d'avancer (bornage à
        // l'appel, pas dans l'accumulateur).
        let mut d3 = DeathDelay::default();
        d3.advance(1.0);
        assert_eq!(d3.ticks(), 20);
        assert!(buttons_active(d3.ticks()));
    }

    /// Score : la ligne « Score: N » n'est dessinée que si `score > 0`.
    #[test]
    fn score_only_drawn_when_positive() {
        assert!(!shows_score(0));
        assert!(!shows_score(-3));
        assert!(shows_score(1));
        assert!(shows_score(42));
    }
}
