// onboarding.rs — façade de l'écran d'accueil « Accessibilité » (portage de
// `AccessibilityOnboardingScreen.java` 1.20.1) : les libellés et l'état du narrateur
// vivent dans `crate::data::onboarding_text`, le layout et le rendu dans
// `crate::ui::screens::onboarding`. Les chemins `crate::onboarding::...` restent
// inchangés pour `crate::app`.
//
// Câblage (main.rs) : cet écran s'affiche au démarrage quand `options.onboardAccessibility` est vrai
// (`this.options.onboardAccessibility = false` + sauvegarde dès qu'on quitte, comme `closeAndSetScreen`) :
//   narrator / accessibility → sous-écran Options « Accessibility » (GameState::OptionsSub)
//   language                 → GameState::Language ;   continue / Échap → écran titre (MainMenu)
//   Fond : panorama de l'écran titre (`TitleScreen.CUBE_MAP`, comme le menu principal) + voile 0x90101010.

pub use crate::data::onboarding_text::*;
pub use crate::ui::screens::onboarding::*;
