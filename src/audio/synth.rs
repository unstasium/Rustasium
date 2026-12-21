// audio/synth.rs - Synthèse de secours (aucun `.ogg` dans `assets/minecraft/sounds/`)
//
// Le moteur est *best-effort* : quand un fichier son Vanilla est absent (ce qui
// est le cas d'un `assets/` non extrait du JAR), un son est **synthétisé** pour
// conserver une ambiance cohérente : un bruit blanc filtré (passe-bas 1 pôle)
// + une éventuelle composante tonale, à enveloppe décroissante quadratique
// (pas/casse/pose) ou constante (ambiances bouclées).
//
// Le timbre dépend du **matériau** (`Material`, dérivé du `SoundType` Vanilla)
// et de l'**action** (`Action`) :
//   - pierre/verre/métal : passe-bas élevé (son net) et tonalité aiguë ;
//   - herbe/laine/neige  : passe-bas bas (son étouffé) ;
//   - lave               : passe-bas très bas → son étouffé (documenté) ;
//   - eau/éclaboussure   : bruit filtré + tonalité moyenne (goutte) ;
//   - UI                 : clic court et net (tonalité dominante).
use rodio::buffer::SamplesBuffer;

/// Fréquence d'échantillonnage de la synthèse (le mixer de `rodio` rééchan-
/// tillonne vers celle du périphérique si besoin).
pub const SYNTH_SR: u32 = 44100;

/// Matériau sonore de secours, dérivé du `SoundType` Vanilla du bloc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    /// Silence (air, fluides : sons gérés par les événements d'eau/lave).
    None,
    Stone,
    Wood,
    Gravel,
    Sand,
    Snow,
    /// Laine/étoffe (fichiers Vanilla `dig/cloth1…`).
    Cloth,
    Glass,
    Metal,
    /// Plantes, herbe, feuilles, fleurs.
    Plant,
    /// Bloc gluant (slime, miel).
    Slime,
    Water,
    Lava,
    /// Sons d'interface (menus).
    Ui,
}

impl Material {
    /// Multiplicateur du passe-bas 1 pôle (1.0 = référence « pierre »,
    /// plus petit = plus étouffé).
    pub fn lp(self) -> f32 {
        match self {
            Material::None => 0.0,
            Material::Stone => 1.30,
            Material::Wood => 0.90,
            Material::Gravel => 0.75,
            Material::Sand => 0.55,
            Material::Snow => 0.45,
            Material::Cloth => 0.60,
            Material::Glass => 1.20,
            Material::Metal => 1.45,
            Material::Plant => 0.35,
            Material::Slime => 0.50,
            Material::Water => 0.55,
            Material::Lava => 0.12,
            Material::Ui => 1.50,
        }
    }

    /// Fréquence (Hz) de la composante tonale (0 = aucune).
    pub fn tone(self) -> f32 {
        match self {
            Material::None => 0.0,
            Material::Stone => 220.0,
            Material::Wood => 180.0,
            Material::Gravel => 150.0,
            Material::Sand => 130.0,
            Material::Snow => 120.0,
            Material::Cloth => 110.0,
            Material::Glass => 900.0,
            Material::Metal => 520.0,
            Material::Plant => 140.0,
            Material::Slime => 80.0,
            Material::Water => 300.0,
            Material::Lava => 60.0,
            Material::Ui => 1250.0,
        }
    }
}

/// Action jouée (détermine l'enveloppe et la part bruit/tonalité).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Pas.
    Step,
    /// Casse de bloc (ou coup pendant le minage).
    Break,
    /// Pose de bloc.
    Place,
    /// Éclaboussure / entrée d'eau.
    Splash,
    /// Ambiance continue d'eau ou de lave (boucle).
    Ambient,
    /// Clic d'interface (menus).
    Ui,
}

/// Paramètres d'un son synthétisé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Synth {
    /// Durée du buffer (ms) — `0` = silence.
    pub ms: u32,
    /// Amplitude globale (0..1).
    pub amp: f32,
    /// Coefficient du passe-bas 1 pôle (0 = étouffé, 1 = net).
    pub lp: f32,
    /// Fréquence de la composante tonale (Hz, 0 = aucune).
    pub tone: f32,
    /// Amplitude de la composante tonale.
    pub tone_amp: f32,
    /// Enveloppe constante (ambiance destinée à être bouclée) au lieu de la
    /// décroissance quadratique des sons courts.
    pub looped: bool,
}

impl Synth {
    /// Silence (aucune source n'est créée).
    pub const SILENT: Synth = Synth {
        ms: 0,
        amp: 0.0,
        lp: 0.0,
        tone: 0.0,
        tone_amp: 0.0,
        looped: false,
    };

    /// Le son ne produit rien (durée ou amplitude nulles).
    pub fn is_silent(&self) -> bool {
        self.ms == 0 || self.amp <= 0.0
    }

    /// Synthèse de secours d'une action sur un matériau.
    ///
    /// Repli **documenté** : Vanilla n'a pas de synthèse, il joue toujours le
    /// fichier `.ogg` (`SoundEvent`). Les constantes sont calibrées à l'oreille
    /// pour rester proches du fichier qu'elles remplacent (pierre nette,
    /// herbe étouffée, lave très étouffée, clic UI net et bref).
    pub fn block(mat: Material, action: Action) -> Synth {
        if mat == Material::None {
            return Synth::SILENT;
        }
        // (durée ms, amplitude, passe-bas de base, part tonale)
        let (ms, amp, base_lp, tone_amp) = match action {
            Action::Step => (55, 0.18, 0.16, 0.0),
            Action::Break => (120, 0.26, 0.30, 0.12),
            Action::Place => (70, 0.22, 0.60, 0.35),
            Action::Splash => (240, 0.24, 0.50, 0.30),
            Action::Ambient => (2_000, 0.12, 0.50, 0.15),
            Action::Ui => (45, 0.20, 1.00, 0.75),
        };
        Synth {
            ms,
            amp,
            lp: (base_lp * mat.lp()).clamp(0.02, 0.95),
            tone: mat.tone(),
            tone_amp,
            looped: action == Action::Ambient,
        }
    }

    /// Synthèse de secours d'une ambiance d'eau/lave (boucle).
    pub fn ambient(mat: Material) -> Synth {
        Synth::block(mat, Action::Ambient)
    }
}

/// Rend le son synthétisé : mono, [`SYNTH_SR`] Hz.
pub fn render(spec: Synth, seed: u32) -> SamplesBuffer<f32> {
    if spec.is_silent() {
        return SamplesBuffer::new(1, SYNTH_SR, Vec::new());
    }
    let n = (SYNTH_SR as u64 * spec.ms as u64 / 1000) as usize;
    if n == 0 {
        return SamplesBuffer::new(1, SYNTH_SR, Vec::new());
    }
    let mut data = vec![0.0f32; n];
    let mut rng = seed | 1;
    let mut prev = 0.0f32;
    // Rampe de 10 ms (début/fin) : évite le « clic » des sons bouclés et des
    // enveloppes qui démarrent à pleine amplitude.
    let ramp = (SYNTH_SR as usize / 100).max(1);
    for (i, s) in data.iter_mut().enumerate() {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        let white = (rng as f32 / u32::MAX as f32) * 2.0 - 1.0;
        prev += spec.lp * (white - prev);
        let env = if spec.looped {
            let attack = i as f32 / ramp as f32;
            let release = (n - i) as f32 / ramp as f32;
            attack.min(release).min(1.0)
        } else {
            let t = i as f32 / n as f32;
            (1.0 - t) * (1.0 - t) // décroissance quadratique
        };
        let tone = if spec.tone > 0.0 {
            let t = i as f32 / SYNTH_SR as f32;
            (2.0 * std::f32::consts::PI * spec.tone * t).sin() * spec.tone_amp
        } else {
            0.0
        };
        *s = (prev + tone) * env * spec.amp;
    }
    SamplesBuffer::new(1, SYNTH_SR, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;

    /// Un silence ne produit aucun échantillon ; les matériaux « None » aussi.
    #[test]
    fn silence_sans_echantillon() {
        assert!(Synth::SILENT.is_silent());
        assert_eq!(render(Synth::SILENT, 1).count(), 0);
        assert_eq!(Synth::block(Material::None, Action::Step), Synth::SILENT);
        assert_eq!(
            render(Synth::block(Material::None, Action::Break), 1).count(),
            0
        );
    }

    /// Une casse dure plus longtemps et sonne plus fort qu'un pas du même
    /// matériau ; l'ambiance est plus longue que tout le reste.
    #[test]
    fn durees_et_amplitudes_croissantes() {
        let step = Synth::block(Material::Stone, Action::Step);
        let brk = Synth::block(Material::Stone, Action::Break);
        let amb = Synth::ambient(Material::Water);
        assert!(step.ms < brk.ms, "le pas doit être plus court que la casse");
        assert!(
            step.amp < brk.amp,
            "le pas doit être plus discret que la casse"
        );
        assert!(amb.ms > brk.ms, "l'ambiance doit être longue (bouclée)");
        assert!(amb.looped);
        assert!(!brk.looped);
    }

    /// Le son synthétisé est bien mono, à `SYNTH_SR`, d'amplitude ≤ demandée
    /// et jamais silencieux pour un matériau réel.
    #[test]
    fn buffer_conforme() {
        let spec = Synth::block(Material::Stone, Action::Break);
        let buf = render(spec, 0xDEAD_BEEF);
        assert_eq!(buf.channels(), 1);
        assert_eq!(buf.sample_rate(), SYNTH_SR);
        assert_eq!(
            buf.count(),
            (SYNTH_SR as u64 * spec.ms as u64 / 1000) as usize
        );
        let max = {
            let b = render(spec, 0xDEAD_BEEF);
            b.fold(0.0f32, |m, s| m.max(s.abs()))
        };
        assert!(max > 0.01, "son synthétisé inaudible ({})", max);
        assert!(max <= spec.amp + 1e-6, "amplitude dépassée : {}", max);
    }

    /// La lave est bien plus étouffée que la pierre : la variation
    /// échantillon à échantillon est nettement plus faible (passe-bas).
    #[test]
    fn lave_etouffee() {
        let rough = |m: Material| {
            let s = render(Synth::block(m, Action::Ambient), 7);
            let v: Vec<f32> = s.collect();
            let mut acc = 0.0;
            for w in v.windows(2) {
                acc += (w[1] - w[0]).abs();
            }
            acc / (v.len() - 1) as f32
        };
        let stone = rough(Material::Stone);
        let lava = rough(Material::Lava);
        assert!(
            lava < stone * 0.5,
            "lave pas assez étouffée : {} vs {}",
            lava,
            stone
        );
    }

    /// L'ambiance bouclée ne « claque » pas : ses extrémités sont atténuées
    /// (rampes de 10 ms), donc la première et la dernière valeur sont quasi nulles.
    #[test]
    fn boucle_sans_clic() {
        let v: Vec<f32> = render(Synth::ambient(Material::Water), 3).collect();
        let n = v.len();
        assert!(v[0].abs() < 1e-3, "attaque non nulle : {}", v[0]);
        assert!(v[n - 1].abs() < 1e-2, "fin non atténuée : {}", v[n - 1]);
    }

    /// Le clic d'interface est bref et net (passe-bas élevé, tonalité forte).
    #[test]
    fn clic_ui_net_et_bref() {
        let ui = Synth::block(Material::Ui, Action::Ui);
        let plant = Synth::block(Material::Plant, Action::Step);
        assert!(ui.ms <= 60, "clic trop long : {} ms", ui.ms);
        assert!(
            ui.lp > plant.lp,
            "le clic doit être plus net qu'un pas dans l'herbe"
        );
        assert!(ui.tone_amp > plant.tone_amp);
    }
}
