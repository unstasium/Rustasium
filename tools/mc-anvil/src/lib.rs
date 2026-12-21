//! `mc-anvil` — couche de compatibilité des mondes Minecraft Java 1.20.1.
//!
//! Ce crate est **indépendant du moteur de rendu**. Il fournit :
//! - [`nbt`] : lecture/écriture NBT complète (ordre et types préservés) ;
//! - [`region`] : lecture/écriture des régions Anvil (`.mca`) ;
//! - [`chunk`] : vue d'un chunk (sections, palettes, block entities, lumière) ;
//! - [`world`] : inspection, vérification, aller-retour sans perte et patch.
//!
//! Principe directeur : **ne jamais reconstruire ce qu'on ne comprend pas**.
//! On garde l'arbre NBT original et on ne modifie que les champs nécessaires.

pub mod chunk;
pub mod level_edit;
pub mod nbt;
pub mod poi;
pub mod region;
pub mod world;
