// audio/spatial.rs - Audio 3D : atténuation Vanilla + panoramique stéréo
//
// Vanilla décode chaque son en 3D (`SoundEngine` + OpenAL) : la distance
// applique une **atténuation linéaire sur 16 blocs** (`attenuation_distance`
// des `sounds.json`, formule `1 - d/16` bornée à `[0, 1]`) et la direction
// relative gauche/droite donne le **panoramique**. `rodio` ne fait ni l'un ni
// l'autre : on calcule donc les deux gains stéréo ici (`spatial_gain`) puis on
// les applique au flux avec [`PanSource`].
//
// Convention d'orientation : celle de la caméra du moteur
// (`physics::player::Camera::forward_vector`) — yaw en degrés, `up = +Y`,
//   avant  = ( cos yaw, 0, sin yaw)
//   droite = (-sin yaw, 0, cos yaw)   (produit vectoriel `avant × up`)
// Un son pile dans l'axe avant/arrière sort à l'identique des deux côtés
// (`sin(angle) = 0`), un son à droite ne sort qu'à droite.
use rodio::Source;

/// Distance d'atténuation Vanilla (`sounds.json` : `attenuation_distance`,
/// 16 blocs par défaut) : le son s'éteint linéairement jusqu'à cette distance.
pub const ATTENUATION_DISTANCE: f32 = 16.0;

/// Sous cette distance, le son est considéré dans l'axe vertical : aucun
/// panoramique (la direction horizontale n'est pas définie).
const PAN_EPSILON: f32 = 1e-4;

/// Position et orientation de l'auditeur (le joueur).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    /// Position des yeux (blocs monde).
    pub pos: [f32; 3],
    /// Yaw en degrés (convention caméra, cf. en-tête du module).
    pub yaw: f32,
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            yaw: 0.0,
        }
    }
}

/// Gains stéréo calculés pour un son spatialisé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialGain {
    /// Atténuation de distance (`1 - d/16`, bornée `[0, 1]`).
    pub attenuation: f32,
    /// Panoramique signé (`sin(angle)` : -1 = gauche, +1 = droite).
    pub pan: f32,
    /// Gain du canal gauche (panoramique × atténuation).
    pub left: f32,
    /// Gain du canal droit (panoramique × atténuation).
    pub right: f32,
}

impl SpatialGain {
    /// Le son est hors de portée (aucune source à créer).
    pub fn is_inaudible(&self) -> bool {
        self.attenuation <= 0.0
    }
}

/// Distance euclidienne 3D entre deux positions.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Atténuation Vanilla : `clamp(1 - d/distance, 0, 1)` pour la distance
/// d'atténuation effective (`max(volume, 1) × attenuation_distance`).
pub fn attenuation_with(distance_to_source: f32, attenuation_distance: f32) -> f32 {
    if attenuation_distance <= 0.0 {
        return 0.0;
    }
    (1.0 - distance_to_source / attenuation_distance).clamp(0.0, 1.0)
}

/// Atténuation à la distance Vanilla par défaut (16 blocs).
pub fn attenuation(distance: f32) -> f32 {
    attenuation_with(distance, ATTENUATION_DISTANCE)
}

/// Panoramique `sin(angle)` : projection horizontale de la direction du son
/// sur la **droite** de l'auditeur, normalisée (positif = à droite).
pub fn pan(listener: Listener, emitter: [f32; 3]) -> f32 {
    let dx = emitter[0] - listener.pos[0];
    let dz = emitter[2] - listener.pos[2];
    let horizontal = (dx * dx + dz * dz).sqrt();
    if horizontal < PAN_EPSILON {
        return 0.0; // son à la verticale : pas de direction gauche/droite
    }
    let yaw = listener.yaw.to_radians();
    let right = yaw.cos() * dz - yaw.sin() * dx;
    (right / horizontal).clamp(-1.0, 1.0)
}

/// Gains gauche/droite (« balance ») : le côté opposé s'éteint progressivement
/// (0 à 90°), le côté du son reste à plein gain. Un son dans l'axe reste à
/// 1.0/1.0 — comme Vanilla, où un son non atténué sort à plein volume des deux
/// oreilles.
pub fn stereo_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    let left = if p > 0.0 { 1.0 - p } else { 1.0 };
    let right = if p < 0.0 { 1.0 + p } else { 1.0 };
    (left, right)
}

/// Gain spatialisé complet d'un son émis à `emitter` pour `listener`
/// (atténuation + panoramique, bornés).
pub fn spatial_gain(listener: Listener, emitter: [f32; 3]) -> SpatialGain {
    spatial_gain_with(listener, emitter, ATTENUATION_DISTANCE)
}

/// Gain spatialisé avec la distance d'atténuation effective de Vanilla :
/// `SoundEngine.play` utilise `max(volume, 1) × attenuation_distance`.
pub fn spatial_gain_with(
    listener: Listener,
    emitter: [f32; 3],
    attenuation_distance: f32,
) -> SpatialGain {
    let attenuation = attenuation_with(distance(listener.pos, emitter), attenuation_distance);
    let pan = pan(listener, emitter);
    let (left, right) = stereo_gains(pan);
    SpatialGain {
        attenuation,
        pan,
        left: left * attenuation,
        right: right * attenuation,
    }
}

/// Source stéréo appliquant les gains gauche/droite d'un son.
///
/// - gains différents : l'entrée est **moyennée en mono** puis dupliquée sur
///   deux canaux (chaque canal reçoit son gain) ;
/// - gains égaux : l'entrée est transmise telle quelle (pas de perte de
///   stéréo pour les sons d'interface, qui sont déjà stéréo dans Vanilla).
pub struct PanSource<S: Source<Item = f32>> {
    input: S,
    mode: PanMode,
    /// Échantillon courant de la trame mono convertie.
    frame: [f32; 2],
    index: usize,
    /// Nombre de canaux de l'entrée (pour moyenner une trame).
    in_channels: u16,
}

#[derive(Debug, Clone, Copy)]
enum PanMode {
    /// Transmission directe (gains égaux).
    Pass(f32),
    /// Moyenne mono + gains par canal.
    Mix { left: f32, right: f32 },
}

impl<S: Source<Item = f32>> PanSource<S> {
    /// Enveloppe `input` avec les gains `left`/`right` (`1.0, 1.0` = inchangé).
    pub fn new(input: S, left: f32, right: f32) -> Self {
        let mode = if (left - right).abs() < 1e-6 {
            PanMode::Pass(left)
        } else {
            PanMode::Mix { left, right }
        };
        let in_channels = input.channels().max(1);
        Self {
            input,
            mode,
            frame: [0.0, 0.0],
            index: 0,
            in_channels,
        }
    }
}

impl<S: Source<Item = f32>> Iterator for PanSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self.mode {
            PanMode::Pass(gain) => self.input.next().map(|s| s * gain),
            PanMode::Mix { left, right } => {
                if self.index == 0 {
                    // Lit une trame d'entrée et la moyenne (mono).
                    let mut acc = 0.0;
                    let mut count = 0;
                    for _ in 0..self.in_channels {
                        match self.input.next() {
                            Some(s) => {
                                acc += s;
                                count += 1;
                            }
                            None => break,
                        }
                    }
                    if count == 0 {
                        return None;
                    }
                    let mono = acc / count as f32;
                    self.frame = [mono * left, mono * right];
                }
                let out = self.frame[self.index];
                self.index ^= 1;
                Some(out)
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self.mode {
            PanMode::Pass(_) => self.input.size_hint(),
            // Deux échantillons de sortie par trame d'entrée.
            PanMode::Mix { .. } => {
                let (lo, hi) = self.input.size_hint();
                (lo.saturating_mul(2), hi.map(|h| h.saturating_mul(2)))
            }
        }
    }
}

impl<S: Source<Item = f32>> Source for PanSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        match self.mode {
            PanMode::Pass(_) => self.input.current_frame_len(),
            // Une trame de sortie correspond à `2` échantillons par canal.
            PanMode::Mix { .. } => self.input.current_frame_len().map(|n| n * 2),
        }
    }

    fn channels(&self) -> u16 {
        match self.mode {
            PanMode::Pass(_) => self.input.channels(),
            PanMode::Mix { .. } => 2,
        }
    }

    fn sample_rate(&self) -> u32 {
        self.input.sample_rate()
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        self.input.total_duration()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    fn listener(pos: [f32; 3], yaw: f32) -> Listener {
        Listener { pos, yaw }
    }

    /// Atténuation Vanilla : plein volume à 0 bloc, moitié à 8, inaudible à
    /// 16 et au-delà.
    #[test]
    fn attenuation_lineaire_sur_16_blocs() {
        assert!((attenuation(0.0) - 1.0).abs() < 1e-6);
        assert!((attenuation(8.0) - 0.5).abs() < 1e-6);
        assert!(attenuation(16.0).abs() < 1e-6);
        assert_eq!(attenuation(24.0), 0.0);
        assert_eq!(attenuation(1000.0), 0.0);
        // La distance 3D (donc verticale) compte : 8 blocs vers le haut.
        let g = spatial_gain(listener([0.0; 3], 0.0), [0.0, 8.0, 0.0]);
        assert!(
            (g.attenuation - 0.5).abs() < 1e-6,
            "atténuation verticale ignorée"
        );
    }

    /// `SoundEngine.play` : portée `max(volume, 1) × attenuation_distance`
    /// (explosion volume 4 → 64 blocs, portail 10 blocs).
    #[test]
    fn attenuation_selon_la_portee_effective() {
        assert!((attenuation_with(32.0, 64.0) - 0.5).abs() < 1e-6);
        assert_eq!(attenuation_with(64.0, 64.0), 0.0);
        assert_eq!(attenuation_with(10.0, 10.0), 0.0);
        assert_eq!(attenuation_with(5.0, 10.0), 0.5);
        assert_eq!(attenuation_with(5.0, 0.0), 0.0);
    }

    /// Panoramique : source à droite (yaw 0 → avant = +X, droite = +Z) →
    /// tout à droite ; à gauche → tout à gauche ; devant/derrière → équilibré.
    #[test]
    fn panoramique_gauche_droite_face() {
        let l = listener([0.0; 3], 0.0);
        // yaw = 0 : avant = +X, droite = +Z.
        let right = pan(l, [0.0, 0.0, 4.0]);
        assert!(
            (right - 1.0).abs() < 1e-6,
            "source à droite : pan = {}",
            right
        );
        let left = pan(l, [0.0, 0.0, -4.0]);
        assert!(
            (left + 1.0).abs() < 1e-6,
            "source à gauche : pan = {}",
            left
        );
        let front = pan(l, [4.0, 0.0, 0.0]);
        assert!(front.abs() < 1e-6, "source devant : pan = {}", front);
        let back = pan(l, [-4.0, 0.0, 0.0]);
        assert!(back.abs() < 1e-6, "source derrière : pan = {}", back);

        // Les gains suivent : la droite s'éteint pour un son à droite.
        let g = spatial_gain(l, [0.0, 0.0, 4.0]);
        assert!(g.right > g.left, "panoramique inversé");
        assert!(g.left.abs() < 1e-6, "canal gauche non coupé : {}", g.left);
        let front = spatial_gain(l, [4.0, 0.0, 0.0]);
        assert!((front.left - front.right).abs() < 1e-6);
        assert!((front.left - front.attenuation).abs() < 1e-6);
    }

    /// Le panoramique suit le yaw de l'auditeur : en tournant d'un quart de
    /// tour, la même source passe à gauche/droite.
    #[test]
    fn panoramique_suit_le_yaw() {
        let src = [0.0, 0.0, 4.0];
        assert!(pan(listener([0.0; 3], 0.0), src) > 0.99); // à droite
        assert!(pan(listener([0.0; 3], 90.0), src).abs() < 1e-6); // derrière
        assert!(pan(listener([0.0; 3], 180.0), src) < -0.99); // à gauche
        assert!(pan(listener([0.0; 3], 270.0), src).abs() < 1e-6); // devant
                                                                   // Un demi-tour partiel donne un panoramique partiel.
        let p = pan(listener([0.0; 3], 45.0), src);
        assert!(p > 0.5 && p < 0.99, "panoramique intermédiaire : {}", p);
    }

    /// Un son à la verticale (ou pile sur l'auditeur) reste au centre.
    #[test]
    fn vertical_au_centre() {
        let l = listener([3.0, 4.0, 5.0], 33.0);
        assert_eq!(pan(l, [3.0, 12.0, 5.0]), 0.0);
        assert_eq!(pan(l, [3.0, 4.0, 5.0]), 0.0);
        let g = spatial_gain(l, [3.0, 12.0, 5.0]);
        assert!((g.left - g.right).abs() < 1e-6);
    }

    /// `PanSource` duplique bien le signal mono sur deux canaux avec les bons
    /// gains, et transmet tel quel quand les gains sont égaux.
    #[test]
    fn pan_source_duplique_et_pond_les_canaux() {
        let mono = SamplesBuffer::new(1, 44_100, vec![1.0f32, 1.0, 1.0, 1.0]);
        let out: Vec<f32> = PanSource::new(mono, 0.0, 1.0).collect();
        assert_eq!(out, vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);

        let mono = SamplesBuffer::new(1, 44_100, vec![1.0f32, -1.0]);
        let src = PanSource::new(mono, 0.5, 0.5);
        assert_eq!(
            src.channels(),
            1,
            "gains égaux : la source ne doit pas être dupliquée"
        );
        let out: Vec<f32> =
            PanSource::new(SamplesBuffer::new(1, 44_100, vec![1.0f32, -1.0]), 0.5, 0.5).collect();
        assert_eq!(out, vec![0.5, -0.5]);

        // Stéréo en entrée : moyenne des deux canaux avant application du gain.
        let stereo = SamplesBuffer::new(2, 44_100, vec![1.0f32, 0.0, 0.0, 1.0]);
        let out: Vec<f32> = PanSource::new(stereo, 1.0, 0.0).collect();
        assert_eq!(out, vec![0.5, 0.0, 0.5, 0.0]);
    }
}
