// audio/rng.rs - PRNG xorshift32 du moteur audio.
//
// Utilisé pour les choix aléatoires **locaux à l'audio** : variante du fichier
// joué (`dig/stone1`…`dig/stone4`), ordre des pistes de musique et durée des
// silences.
// Aucune allocation, aucune dépendance, reproductible (tests) : une graine fixe
// produit toujours la même séquence.
use std::fmt;

/// Générateur xorshift32 (état 32 bits, période 2³²-1 si la graine est non nulle).
#[derive(Clone, Copy)]
pub struct Rng(u32);

impl Rng {
    /// Crée un générateur (graine nulle remplacée par 1 : xorshift ne doit
    /// jamais rester bloqué sur un état nul).
    pub const fn new(seed: u32) -> Self {
        Self(if seed == 0 { 1 } else { seed })
    }

    /// Prochain entier 32 bits.
    pub fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// Flottant dans `[0, 1)` (24 bits de mantisse, comme `nextFloat`).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }

    /// Flottant dans `[min, max)`.
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_f32() * (max - min)
    }

    /// Entier dans `[0, n)` (`0` si `n == 0`).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u32() as usize) % n
        }
    }
}

impl fmt::Debug for Rng {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Rng({:#010x})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le générateur est déterministe et ne renvoie jamais deux fois la même
    /// valeur de suite (période courte testée sur 10 000 tirages).
    #[test]
    fn deterministe_et_varie() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        let mut first = a.next_u32();
        assert_eq!(first, b.next_u32(), "premier tirage identique");
        for _ in 0..10_000 {
            let v = a.next_u32();
            assert_eq!(v, b.next_u32(), "deux générateurs de même graine divergent");
            assert_ne!(v, first, "valeur répétée : xorshift bloqué");
            first = v;
        }
    }

    /// `next_f32` reste dans `[0, 1)`, `range` dans `[min, max)`, `below`
    /// dans `0..n` (`below(0) == 0`).
    #[test]
    fn bornes() {
        let mut r = Rng::new(7);
        for _ in 0..1_000 {
            let v = r.next_f32();
            assert!((0.0..1.0).contains(&v), "next_f32 hors bornes : {}", v);
            let v = r.range(-2.0, 3.0);
            assert!((-2.0..3.0).contains(&v), "range hors bornes : {}", v);
            assert!(r.below(4) < 4);
            assert_eq!(r.below(0), 0);
        }
    }
}
