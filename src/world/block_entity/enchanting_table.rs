// world/block_entity/enchanting_table.rs — Table d'enchantement
// (`EnchantmentTableBlock`, `EnchantmentTableBlockEntity`, Minecraft 1.20.1).
//
// Portage de :
//   · `EnchantmentTableBlockEntity` : compteurs d'animation du livre
//     (`time`, `flip`/`oFlip`/`flipT`/`flipA`, `open`/`oOpen`, `rot`/`oRot`/
//     `tRot`) et `CustomName` ;
//   · `setPlacedBy` : reprise du nom personnalisé de l'item posé ;
//   · `EnchantmentTableBlock.getMenuProvider` : `CustomName` affiché comme
//     titre du menu (`Container.enchanting_title`) ;
//   · rendu : `EnchantTableRenderer` (livre `BookModel`) branché dans
//     `app/frame.rs` via `BlockEntityKind::EnchantingTableBook` (compteur
//     `time`, orientation `rot/oRot`, pages `flip/oFlip`, ouverture
//     `open/oOpen`).
//
// Écarts documentés :
//   · `EnchantmentTableBlockEntity.bookAnimationTick` est un ticker client
//     Vanilla ; ici l'app le fait avancer à 20 Hz avec la position du joueur
//     (`App::tick_enchanting_tables`) et sans `partialTick` stocké dans le
//     block entity. Le renderer interpole les champs avec la fraction de
//     `time` (horloge d'animation) comme les autres block entities ;
//   · le ticker d'animation fait avancer le générateur aléatoire global de
//     l'app (`App.rng`) au lieu d'un `RandomSource` dédié.

use crate::entity::rand_int;

/// Rayon de détection du joueur (`getNearestPlayer(..., 3.0D, false)`).
pub const PLAYER_RANGE: f64 = 3.0;

/// État `EnchantmentTableBlockEntity`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnchantingTableState {
    /// `time` (compteur d'animation).
    pub time: i32,
    /// `flip` / `oFlip` / `flipT` / `flipA` : page en cours et cible.
    pub flip: f32,
    pub o_flip: f32,
    pub flip_t: f32,
    pub flip_a: f32,
    /// `open` / `oOpen` : ouverture du livre (0..1).
    pub open: f32,
    pub o_open: f32,
    /// `rot` / `oRot` / `tRot` : orientation du livre (radians).
    pub rot: f32,
    pub o_rot: f32,
    pub t_rot: f32,
    /// `CustomName` (texte brut du composant).
    pub custom_name: Option<String>,
}

impl EnchantingTableState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `EnchantmentTableBlockEntity.bookAnimationTick` : le livre s'ouvre si
    /// un joueur est à moins de 3 blocs du centre du bloc, sinon il se ferme
    /// et tourne doucement. `player` = `(x, y, z)` du joueur.
    pub fn book_animation_tick(
        &mut self,
        pos: (i32, i32, i32),
        player: Option<(f64, f64, f64)>,
        rng: &mut u32,
    ) {
        self.o_open = self.open;
        self.o_rot = self.rot;
        let cx = pos.0 as f64 + 0.5;
        let cy = pos.1 as f64 + 0.5;
        let cz = pos.2 as f64 + 0.5;
        let near = player.filter(|&(px, py, pz)| {
            let dx = px - cx;
            let dy = py - cy;
            let dz = pz - cz;
            dx * dx + dy * dy + dz * dz <= PLAYER_RANGE * PLAYER_RANGE
        });
        if let Some((px, _, pz)) = near {
            let dx = px - cx;
            let dz = pz - cz;
            self.t_rot = dz.atan2(dx) as f32;
            self.open += 0.1;
            if self.open < 0.5 || rand_int(rng, 40) == 0 {
                let before = self.flip_t;
                loop {
                    self.flip_t += rand_int(rng, 4) as f32 - rand_int(rng, 4) as f32;
                    if self.flip_t != before {
                        break;
                    }
                }
            }
        } else {
            self.t_rot += 0.02;
            self.open -= 0.1;
        }
        let wrap = |v: f32| -> f32 {
            let mut v = v;
            while v >= std::f32::consts::PI {
                v -= std::f32::consts::TAU;
            }
            while v < -std::f32::consts::PI {
                v += std::f32::consts::TAU;
            }
            v
        };
        self.rot = wrap(self.rot);
        self.t_rot = wrap(self.t_rot);
        let mut f2 = self.t_rot - self.rot;
        while f2 >= std::f32::consts::PI {
            f2 -= std::f32::consts::TAU;
        }
        while f2 < -std::f32::consts::PI {
            f2 += std::f32::consts::TAU;
        }
        self.rot = wrap(self.rot + f2 * 0.4);
        self.open = self.open.clamp(0.0, 1.0);
        self.time = self.time.wrapping_add(1);
        self.o_flip = self.flip;
        let f = ((self.flip_t - self.flip) * 0.4).clamp(-0.2, 0.2);
        self.flip_a += (f - self.flip_a) * 0.9;
        self.flip += self.flip_a;
    }

    /// `saveAdditional` natif : seul `CustomName` est persisté.
    pub fn save_data(
        &self,
        extra: &mut std::collections::HashMap<String, serde_json::Value>,
    ) {
        if let Some(name) = &self.custom_name {
            extra.insert(
                "custom_name".to_string(),
                serde_json::Value::String(name.clone()),
            );
        }
    }

    /// `load` natif.
    pub fn load_data(extra: &std::collections::HashMap<String, serde_json::Value>) -> Self {
        let mut state = Self::new();
        state.custom_name = extra
            .get("custom_name")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        state
    }

    /// `saveAdditional` Anvil (`CustomName` en composant JSON 1.20).
    pub fn to_anvil(
        original: Option<&mc_anvil::nbt::Tag>,
        state: &Self,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> mc_anvil::nbt::Tag {
        let same_id = original
            .and_then(|t| t.get("id"))
            .and_then(mc_anvil::nbt::Tag::as_str)
            == Some("minecraft:enchanting_table");
        let mut tag = if same_id {
            original
                .cloned()
                .unwrap_or_else(|| mc_anvil::nbt::Tag::Compound(Vec::new()))
        } else {
            mc_anvil::nbt::Tag::Compound(Vec::new())
        };
        tag.set(
            "id",
            mc_anvil::nbt::Tag::String("minecraft:enchanting_table".to_string()),
        );
        tag.set("x", mc_anvil::nbt::Tag::Int(x));
        tag.set("y", mc_anvil::nbt::Tag::Int(world_y));
        tag.set("z", mc_anvil::nbt::Tag::Int(z));
        match &state.custom_name {
            Some(name) => tag.set(
                "CustomName",
                mc_anvil::nbt::Tag::String(crate::minecraft_data::component_json_text(name)),
            ),
            None => {
                tag.remove("CustomName");
            }
        }
        tag
    }

    /// `load` Anvil (`CustomName` composant JSON ou chaîne).
    pub fn from_anvil(tag: &mc_anvil::nbt::Tag) -> Self {
        let mut state = Self::new();
        state.custom_name = tag
            .get("CustomName")
            .and_then(mc_anvil::nbt::Tag::as_str)
            .map(crate::minecraft_data::component_plain_text);
        state
    }
}

/// Vrai pour le bloc `enchanting_table`.
pub fn is_enchanting_table_block(block_id: u16) -> bool {
    crate::minecraft_data::block_name(block_id) == "enchanting_table"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_ouverture_et_fermeture() {
        let mut state = EnchantingTableState::new();
        let mut rng = 7u32;
        // Joueur à 2 blocs (dans le rayon 3) : ouverture progressive.
        for _ in 0..10 {
            state.book_animation_tick((0, 64, 0), Some((2.5, 64.5, 0.5)), &mut rng);
        }
        assert!((state.open - 1.0).abs() < 1e-5, "livre ouvert après 10 ticks");
        assert_eq!(state.time, 10);
        assert!(state.t_rot.abs() < 1e-5, "joueur à l'est → angle 0");
        // Sans joueur : fermeture progressive et rotation lente.
        for _ in 0..20 {
            state.book_animation_tick((0, 64, 0), None, &mut rng);
        }
        assert!(state.open.abs() < 1e-5, "livre refermé");
        assert!(state.rot.is_finite() && state.t_rot.is_finite());
        // Joueur hors rayon (> 3) : ignoré, le livre reste fermé.
        let mut far = EnchantingTableState::new();
        far.book_animation_tick((0, 64, 0), Some((3.6, 64.5, 0.5)), &mut rng);
        assert!(far.open <= 0.0);
    }

    #[test]
    fn nom_personnalise_anvil_et_etat() {
        let mut state = EnchantingTableState::new();
        state.custom_name = Some("Table de l'atelier".to_string());
        let out = EnchantingTableState::to_anvil(None, &state, 1, 2, 3);
        assert_eq!(
            out.get("id").and_then(mc_anvil::nbt::Tag::as_str),
            Some("minecraft:enchanting_table")
        );
        assert_eq!(
            out.get("CustomName").and_then(mc_anvil::nbt::Tag::as_str),
            Some("{\"text\":\"Table de l'atelier\"}")
        );
        let parsed = EnchantingTableState::from_anvil(&out);
        assert_eq!(parsed.custom_name.as_deref(), Some("Table de l'atelier"));
    }

    #[test]
    fn persistance_native_conserve_le_nom_seulement() {
        let mut state = EnchantingTableState::new();
        state.custom_name = Some("Table nommée".to_string());
        state.time = 42;
        state.open = 0.5;
        let saved = crate::world::block_entity::BlockEntity::EnchantingTable(state)
            .to_saved((4, 70, -3));
        assert_eq!(saved.kind, "enchanting_table");
        assert_eq!(
            saved.extra.get("custom_name").and_then(|v| v.as_str()),
            Some("Table nommée")
        );
        let (pos, be) =
            crate::world::block_entity::from_saved(&saved).expect("BE native");
        assert_eq!(pos, (4, 70, -3));
        match be {
            crate::world::block_entity::BlockEntity::EnchantingTable(restored) => {
                assert_eq!(restored.custom_name.as_deref(), Some("Table nommée"));
                assert_eq!(restored.time, 0, "animation transiente non persistée");
                assert_eq!(restored.open, 0.0);
            }
            other => panic!("table d'enchantement attendue, obtenu {other:?}"),
        }
    }
}
