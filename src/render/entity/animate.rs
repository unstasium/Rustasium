// render/entity/animate.rs - Dispatch des animations (`setupAnim`) par famille.
//
// Chaque famille (`models/<famille>.rs`) porte son `setupAnim` :
//   - `part_rotation(name, base, params)` : rotation pure d'une partie, utilisée
//     au rendu via `pose` (aucune mutation du modèle partagé) ;
//   - `animate(model, params)` : applique les rotations à un modèle cloné
//     (`models::apply_pose`), point d'entrée des vagues suivantes.
//
// Ce module dispatche `ModelKind` → famille et conserve la signature publique
// `pose(&EntityRenderData)` utilisée par `render/entity/mod.rs`.
//
// L'API reçoit `limb_swing` comme **phase 0..1 d'un cycle complet** (deux pas) :
// l'angle Vanilla vaut donc `limb_swing * 2π` (Vanilla utilise
// `cos(limbSwing * 0.6662F)` sur la distance de marche accumulée).
use super::model::ModelPart;
use super::models::{self, AnimParams};
use super::{EntityRenderData, ModelKind};

/// Ré-exports des constantes d'animation partagées (portées par `models`).
pub use super::models::{clamp_head_yaw, ARM_SWING, LEG_SWING, ZOMBIE_ARM_X};

/// Rotation animée d'une partie nommée (`setupAnim` de la famille), à partir de
/// la rotation initiale du modèle (`PartPose`) et des données de rendu.
pub fn part_rotation(data: &EntityRenderData, name: &str, base: [f32; 3]) -> [f32; 3] {
    let p = AnimParams::from(data);
    match data.model {
        ModelKind::Zombie | ModelKind::Husk => models::zombie::part_rotation(name, base, &p),
        ModelKind::Skeleton | ModelKind::Stray | ModelKind::WitherSkeleton => {
            models::skeleton::part_rotation(name, base, &p)
        }
        ModelKind::Creeper => models::creeper::part_rotation(name, base, &p),
        ModelKind::Cow | ModelKind::Mooshroom => models::cow::part_rotation(name, base, &p),
        ModelKind::Pig => models::pig::part_rotation(name, base, &p),
        ModelKind::Sheep => models::sheep::part_rotation(name, base, &p),
        ModelKind::Spider | ModelKind::CaveSpider => models::spider::part_rotation(name, base, &p),
        ModelKind::Enderman => models::enderman::part_rotation(name, base, &p),
        ModelKind::Chicken => models::chicken::part_rotation(name, base, &p),
        ModelKind::Rabbit => models::rabbit::part_rotation(name, base, &p),
        ModelKind::Wolf => models::wolf::part_rotation(name, base, &p),
        ModelKind::Fox => models::fox::part_rotation(name, base, &p),
        ModelKind::Cat => models::cat::part_rotation(name, base, &p),
        ModelKind::Ocelot => models::ocelot::part_rotation(name, base, &p),
        ModelKind::Villager | ModelKind::WanderingTrader => {
            models::villager::part_rotation(name, base, &p)
        }
        ModelKind::IronGolem => models::iron_golem::part_rotation(name, base, &p),
        ModelKind::SnowGolem => models::snow_golem::part_rotation(name, base, &p),
        ModelKind::Slime => models::slime::part_rotation(name, base, &p),
        ModelKind::MagmaCube => models::lava_slime::part_rotation(name, base, &p),
        ModelKind::Bat => models::bat::part_rotation(name, base, &p),
        ModelKind::Squid | ModelKind::GlowSquid => models::squid::part_rotation(name, base, &p),
        ModelKind::Cod => models::cod::part_rotation(name, base, &p),
        ModelKind::Salmon => models::salmon::part_rotation(name, base, &p),
        ModelKind::Pufferfish => models::pufferfish_big::part_rotation(name, base, &p),
        ModelKind::TropicalFish => models::tropical_fish_a::part_rotation(name, base, &p),
        ModelKind::Horse | ModelKind::SkeletonHorse | ModelKind::ZombieHorse => {
            models::horse::part_rotation(name, base, &p)
        }
        ModelKind::Donkey | ModelKind::Mule => models::chested_horse::part_rotation(name, base, &p),
        ModelKind::Llama => models::llama::part_rotation(name, base, &p),
        ModelKind::Ghast => models::ghast::part_rotation(name, base, &p),
        ModelKind::Blaze => models::blaze::part_rotation(name, base, &p),
        ModelKind::Phantom => models::phantom::part_rotation(name, base, &p),
        ModelKind::Guardian | ModelKind::ElderGuardian => {
            models::guardian::part_rotation(name, base, &p)
        }
        ModelKind::Hoglin | ModelKind::Zoglin => models::hoglin::part_rotation(name, base, &p),
        ModelKind::Piglin | ModelKind::PiglinBrute => {
            models::piglin::part_rotation(name, base, &p)
        }
        ModelKind::ZombifiedPiglin => {
            // `PiglinModel.setupAnim` : `animateZombieArms` pour les
            // zombifiés (état neutre par défaut, `pose_ext` porte la colère).
            models::piglin::part_rotation_zombified(name, base, &p, false, 0.0)
        }
        ModelKind::Strider => models::strider::part_rotation(name, base, &p),
        ModelKind::Tadpole => models::tadpole::part_rotation(name, base, &p),
        ModelKind::Allay => models::allay::part_rotation(name, base, &p),
        ModelKind::Bee => models::bee::part_rotation(name, base, &p),
        ModelKind::Axolotl => models::axolotl::part_rotation(name, base, &p),
        ModelKind::Goat => models::goat::part_rotation(name, base, &p),
        ModelKind::Panda => models::panda::part_rotation(name, base, &p),
        ModelKind::Parrot => models::parrot::part_rotation(name, base, &p),
        ModelKind::PolarBear => models::polar_bear::part_rotation(name, base, &p),
        ModelKind::Dolphin => models::dolphin::part_rotation(name, base, &p),
        ModelKind::Turtle => models::turtle::part_rotation(name, base, &p),
        ModelKind::Frog => models::frog::part_rotation(name, base, &p),
        ModelKind::Warden => models::warden::part_rotation(name, base, &p),
        ModelKind::EnderDragon => models::ender_dragon::part_rotation(name, base, &p),
        ModelKind::Wither => models::wither_boss::part_rotation(name, base, &p),
        ModelKind::Silverfish => models::silverfish::part_rotation(name, base, &p),
        ModelKind::Endermite => models::endermite::part_rotation(name, base, &p),
        ModelKind::Vex => models::vex::part_rotation(name, base, &p),
        ModelKind::Illusioner | ModelKind::Evoker | ModelKind::Vindicator | ModelKind::Pillager => {
            models::illager::part_rotation(name, base, &p)
        }
        ModelKind::Ravager => models::ravager::part_rotation(name, base, &p),
        ModelKind::Witch => models::witch::part_rotation(name, base, &p),
        ModelKind::Shulker => models::shulker::part_rotation(name, base, &p),
        ModelKind::Drowned => models::drowned::part_rotation(name, base, &p),
        ModelKind::ZombieVillager => models::zombie_villager::part_rotation(name, base, &p),
        ModelKind::Camel => models::camel::part_rotation(name, base, &p),
        ModelKind::Sniffer => models::sniffer::part_rotation(name, base, &p),
    }
}

/// `setupAnim` d'une famille : applique les rotations au modèle (cloné par
/// l'appelant ; le rendu utilise `part_rotation` pour ne jamais muter le modèle
/// partagé).
pub fn animate(kind: ModelKind, model: &mut ModelPart, p: &AnimParams) {
    match kind {
        ModelKind::Zombie | ModelKind::Husk => models::zombie::animate(model, p),
        ModelKind::Skeleton | ModelKind::Stray | ModelKind::WitherSkeleton => {
            models::skeleton::animate(model, p)
        }
        ModelKind::Creeper => models::creeper::animate(model, p),
        ModelKind::Cow | ModelKind::Mooshroom => models::cow::animate(model, p),
        ModelKind::Pig => models::pig::animate(model, p),
        ModelKind::Sheep => models::sheep::animate(model, p),
        ModelKind::Spider | ModelKind::CaveSpider => models::spider::animate(model, p),
        ModelKind::Enderman => models::enderman::animate(model, p),
        ModelKind::Chicken => models::chicken::animate(model, p),
        ModelKind::Rabbit => models::rabbit::animate(model, p),
        ModelKind::Wolf => models::wolf::animate(model, p),
        ModelKind::Fox => models::fox::animate(model, p),
        ModelKind::Cat => models::cat::animate(model, p),
        ModelKind::Ocelot => models::ocelot::animate(model, p),
        ModelKind::Villager | ModelKind::WanderingTrader => models::villager::animate(model, p),
        ModelKind::IronGolem => models::iron_golem::animate(model, p),
        ModelKind::SnowGolem => models::snow_golem::animate(model, p),
        ModelKind::Slime => models::slime::animate(model, p),
        ModelKind::MagmaCube => models::lava_slime::animate(model, p),
        ModelKind::Bat => models::bat::animate(model, p),
        ModelKind::Squid | ModelKind::GlowSquid => models::squid::animate(model, p),
        ModelKind::Cod => models::cod::animate(model, p),
        ModelKind::Salmon => models::salmon::animate(model, p),
        ModelKind::Pufferfish => models::pufferfish_big::animate(model, p),
        ModelKind::TropicalFish => models::tropical_fish_a::animate(model, p),
        ModelKind::Horse | ModelKind::SkeletonHorse | ModelKind::ZombieHorse => {
            models::horse::animate(model, p)
        }
        ModelKind::Donkey | ModelKind::Mule => models::chested_horse::animate(model, p),
        ModelKind::Llama => models::llama::animate(model, p),
        ModelKind::Ghast => models::ghast::animate(model, p),
        ModelKind::Blaze => models::blaze::animate(model, p),
        ModelKind::Phantom => models::phantom::animate(model, p),
        ModelKind::Guardian | ModelKind::ElderGuardian => models::guardian::animate(model, p),
        ModelKind::Hoglin | ModelKind::Zoglin => models::hoglin::animate(model, p),
        ModelKind::Piglin | ModelKind::PiglinBrute => models::piglin::animate(model, p),
        ModelKind::ZombifiedPiglin => models::piglin::animate_zombified(model, p),
        ModelKind::Strider => models::strider::animate(model, p),
        ModelKind::Tadpole => models::tadpole::animate(model, p),
        ModelKind::Allay => models::allay::animate(model, p),
        ModelKind::Bee => models::bee::animate(model, p),
        ModelKind::Axolotl => models::axolotl::animate(model, p),
        ModelKind::Goat => models::goat::animate(model, p),
        ModelKind::Panda => models::panda::animate(model, p),
        ModelKind::Parrot => models::parrot::animate(model, p),
        ModelKind::PolarBear => models::polar_bear::animate(model, p),
        ModelKind::Dolphin => models::dolphin::animate(model, p),
        ModelKind::Turtle => models::turtle::animate(model, p),
        ModelKind::Frog => models::frog::animate(model, p),
        ModelKind::Warden => models::warden::animate(model, p),
        ModelKind::EnderDragon => models::ender_dragon::animate(model, p),
        ModelKind::Wither => models::wither_boss::animate(model, p),
        ModelKind::Silverfish => models::silverfish::animate(model, p),
        ModelKind::Endermite => models::endermite::animate(model, p),
        ModelKind::Vex => models::vex::animate(model, p),
        ModelKind::Illusioner | ModelKind::Evoker | ModelKind::Vindicator | ModelKind::Pillager => {
            models::illager::animate(model, p)
        }
        ModelKind::Ravager => models::ravager::animate(model, p),
        ModelKind::Witch => models::witch::animate(model, p),
        ModelKind::Shulker => models::shulker::animate(model, p),
        ModelKind::Drowned => models::drowned::animate(model, p),
        ModelKind::ZombieVillager => models::zombie_villager::animate(model, p),
        ModelKind::Camel => models::camel::animate(model, p),
        ModelKind::Sniffer => models::sniffer::animate(model, p),
    }
}

/// Closure de pose prête pour `ModelPart::render_posed`.
pub fn pose(data: &EntityRenderData) -> impl Fn(&str, [f32; 3]) -> [f32; 3] + '_ {
    move |name, base| part_rotation(data, name, base)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(model: ModelKind) -> EntityRenderData {
        EntityRenderData {
            renderer_scale: [1.0; 3],
            model,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        }
    }

    /// À `limb_swing = 0.5` (demi-cycle) et `amount = 1`, les jambes d'un
    /// humanoïde sont exactement opposées (`cos(π) = −1` / `cos(2π) = 1`) et le
    /// bras droit suit la jambe gauche (comme Vanilla).
    #[test]
    fn marche_jambes_opposees() {
        let d = EntityRenderData {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            ..data(ModelKind::Zombie)
        };
        let right = part_rotation(&d, "right_leg", [0.0; 3])[0];
        let left = part_rotation(&d, "left_leg", [0.0; 3])[0];
        assert!(
            (right - (-LEG_SWING)).abs() < 1e-5,
            "jambe droite = {}",
            right
        );
        assert!((left - LEG_SWING).abs() < 1e-5, "jambe gauche = {}", left);
        assert!((right + left).abs() < 1e-5, "jambes opposées");
        // Bras d'un humanoïde non zombie (squelette) : opposés à la jambe du même
        // côté, et opposés entre eux.
        let sk = EntityRenderData {
            model: ModelKind::Skeleton,
            ..d
        };
        let right_arm = part_rotation(&sk, "right_arm", [0.0; 3])[0];
        let left_arm = part_rotation(&sk, "left_arm", [0.0; 3])[0];
        assert!((right_arm - ARM_SWING).abs() < 1e-5);
        assert!((left_arm - (-ARM_SWING)).abs() < 1e-5);
        assert!((right_arm + left_arm).abs() < 1e-5);
        // Vanilla : le bras droit suit la jambe **gauche** (même phase cos(π)),
        // le bras gauche la jambe droite (l'amplitude diffère : 1.0 vs 1.4).
        assert!(right_arm > 0.0 && left > 0.0, "bras droit ≡ jambe gauche");
        assert!(left_arm < 0.0 && right < 0.0, "bras gauche ≡ jambe droite");
        // À la phase 0.25 (quart de cycle), les jambes croisent (rotation nulle).
        let d = EntityRenderData {
            limb_swing: 0.25,
            ..d
        };
        assert!(part_rotation(&d, "right_leg", [0.0; 3])[0].abs() < 1e-5);
    }

    /// Quadrupèdes : les 4 pattes alternent deux à deux (opposition) et
    /// l'amplitude suit `limb_swing_amount`.
    #[test]
    fn marche_quadrupede_pattes_opposees() {
        let d = EntityRenderData {
            limb_swing: 0.5,
            limb_swing_amount: 0.5,
            ..data(ModelKind::Cow)
        };
        let rh = part_rotation(&d, "right_hind_leg", [0.0; 3])[0];
        let lh = part_rotation(&d, "left_hind_leg", [0.0; 3])[0];
        let rf = part_rotation(&d, "right_front_leg", [0.0; 3])[0];
        let lf = part_rotation(&d, "left_front_leg", [0.0; 3])[0];
        assert!((rh - (-LEG_SWING * 0.5)).abs() < 1e-5);
        assert!((lh - LEG_SWING * 0.5).abs() < 1e-5);
        assert!((rh + lh).abs() < 1e-5);
        // Diagonale opposée : right_hind ≡ left_front, left_hind ≡ right_front.
        assert!((rh - lf).abs() < 1e-5);
        assert!((lh - rf).abs() < 1e-5);
        // Amount nul → pattes au repos.
        let idle = EntityRenderData {
            limb_swing_amount: 0.0,
            ..d
        };
        assert!(part_rotation(&idle, "right_hind_leg", [0.0; 3])[0].abs() < 1e-5);
    }

    /// Tête : `netHeadYaw` direct (humanoïdes comme quadrupèdes), tangage direct.
    #[test]
    fn tete_lacet_et_tangage() {
        for model in [
            ModelKind::Zombie,
            ModelKind::Skeleton,
            ModelKind::Cow,
            ModelKind::Pig,
            ModelKind::Sheep,
            ModelKind::Creeper,
        ] {
            let d = EntityRenderData {
                head_yaw: 200.0,
                head_pitch: 30.0,
                ..data(model)
            };
            let head = part_rotation(&d, "head", [0.0; 3]);
            // `LivingEntityRenderer` transmet `netHeadYaw` sans écrêtage.
            assert!(
                (head[1].to_degrees() - 200.0).abs() < 1e-3,
                "{:?} : lacet = {}",
                model,
                head[1].to_degrees()
            );
            // `QuadrupedModel.setupAnim` pose `head.yRot = netHeadYaw` et ne
            // touche jamais `body.yRot` (le corps reste droit).
            let body = part_rotation(&d, "body", [0.0; 3]);
            assert_eq!(body[1], 0.0, "{:?} : corps tourné", model);
            assert!((head[0].to_degrees() - 30.0).abs() < 1e-4);
        }
        // Lacet négatif direct, sans rotation du corps.
        let d = EntityRenderData {
            head_yaw: -120.0,
            ..data(ModelKind::Pig)
        };
        assert_eq!(part_rotation(&d, "body", [0.0; 3])[1], 0.0);
        let head = part_rotation(&d, "head", [0.0; 3])[1];
        assert!(
            (head.to_degrees() - (-120.0)).abs() < 1e-3,
            "tête = {}",
            head.to_degrees()
        );
        // Les humanoïdes ne reportent rien sur le corps.
        let d = EntityRenderData {
            head_yaw: 90.0,
            ..data(ModelKind::Zombie)
        };
        assert_eq!(part_rotation(&d, "body", [0.0; 3]), [0.0; 3]);
    }

    /// Zombie : bras tendus vers l'avant (`−π/2.25`), squelette : balancement.
    #[test]
    fn zombie_bras_tendus() {
        let zombie = EntityRenderData {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            ..data(ModelKind::Zombie)
        };
        let arm = part_rotation(&zombie, "right_arm", [0.0; 3]);
        assert!((arm[0] - ZOMBIE_ARM_X).abs() < 1e-6, "x = {}", arm[0]);
        assert!(arm[0].to_degrees() < -79.0 && arm[0].to_degrees() > -81.0);
        assert!((arm[1] - (-0.1)).abs() < 1e-6);
        assert!((arm[2] - 0.1).abs() < 1e-6);
        let left = part_rotation(&zombie, "left_arm", [0.0; 3]);
        assert!((left[1] - 0.1).abs() < 1e-6);
        assert!((left[2] - (-0.1)).abs() < 1e-6);

        // Squelette : les bras balancent (amplitude `amount`, phase `cos(π)`).
        let skeleton = EntityRenderData {
            model: ModelKind::Skeleton,
            ..zombie
        };
        let arm = part_rotation(&skeleton, "right_arm", [0.0; 3]);
        assert!((arm[0] - (-ARM_SWING)).abs() < 1e-5, "x = {}", arm[0]);
        let left = part_rotation(&skeleton, "left_arm", [0.0; 3]);
        assert!((left[0] - ARM_SWING).abs() < 1e-5, "x = {}", left[0]);
    }

    /// Le chapeau suit la tête (Vanilla `this.hat.copyFrom(this.head)`).
    #[test]
    fn chapeau_suit_la_tete() {
        let d = EntityRenderData {
            head_yaw: 45.0,
            head_pitch: -20.0,
            ..data(ModelKind::Skeleton)
        };
        assert_eq!(
            part_rotation(&d, "hat", [0.0; 3]),
            part_rotation(&d, "head", [0.0; 3])
        );
    }

    /// Toutes les familles du registre s'animent sans panic : les rotations de
    /// chaque partie du modèle sont finies, quel que soit le builder réutilisé.
    #[test]
    fn toutes_les_familles_s_animent() {
        use crate::render::entity::models;
        for model in ModelKind::ALL {
            let d = EntityRenderData {
                limb_swing: 0.3,
                limb_swing_amount: 0.8,
                head_yaw: 45.0,
                head_pitch: -10.0,
                ..data(model)
            };
            let template = models::template(model);
            for (name, _) in &template.children {
                let r = part_rotation(&d, name, [0.1, 0.2, 0.3]);
                assert!(r.iter().all(|v| v.is_finite()), "{:?}/{}", model, name);
            }
        }
    }

    /// Le dispatch par famille (`animate`) applique exactement les rotations de
    /// `part_rotation` (chemin de rendu) à chaque partie du modèle cloné.
    #[test]
    fn dispatch_par_famille_mute_le_modele() {
        use crate::render::entity::models;

        /// Compare récursivement les rotations animées à `part_rotation`.
        fn verifie_rotations(pristine: &ModelPart, modele: &ModelPart, d: &EntityRenderData) {
            for ((nom, avant), (_, apres)) in pristine.children.iter().zip(&modele.children) {
                assert_eq!(
                    apres.rotation,
                    part_rotation(d, nom, avant.rotation.map(f32::to_radians)).map(f32::to_degrees),
                    "{:?}/{}",
                    d.model,
                    nom
                );
                verifie_rotations(avant, apres, d);
            }
        }

        for kind in ModelKind::ALL {
            let d = EntityRenderData {
                limb_swing: 0.3,
                limb_swing_amount: 0.8,
                head_yaw: 45.0,
                head_pitch: -10.0,
                ..data(kind)
            };
            let p = AnimParams::from(&d);
            let pristine = models::template(kind).clone();
            let mut modele = pristine.clone();
            animate(kind, &mut modele, &p);
            verifie_rotations(&pristine, &modele, &d);
        }
    }
}
