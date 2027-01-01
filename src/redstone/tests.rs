// redstone/tests.rs - Tests du noyau redstone sur une grille factice.
//
// Le monde de test (`Grid`) implémente `RedstoneWorld` sur une `HashMap` et
// fournit un **registre factice** (noms ↔ IDs, états à propriétés) branché via
// les fonctions d'injection. Tous les cas Vanilla demandés sont couverts :
// poudre 15→0, pas de boucle, torche inverseuse (+ murale, anti-spam),
// répéteur délais/verrouillage, comparateur comparaison/soustraction (devant
// et derrière un bloc), levier, boutons 20/30, plaque immédiate, lampe,
// pistons (poussée, limite 12, obsidienne, collant), observateur (impulsion et
// face unique).
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::piston::PISTON_ACTIVATION_TICKS;
use super::*;

// ── Registre factice ─────────────────────────────────────────────────────────

/// Blocs du registre de test (index = ID de bloc ; 0 = air).
const NAMES: &[&str] = &[
    "air",
    "stone",
    "dirt",
    "obsidian",
    "glass",
    "chest",
    "redstone_wire",
    "redstone_torch",
    "redstone_wall_torch",
    "repeater",
    "comparator",
    "lever",
    "stone_button",
    "oak_button",
    "stone_pressure_plate",
    "light_weighted_pressure_plate",
    "piston",
    "sticky_piston",
    "piston_head",
    "moving_piston",
    "observer",
    "redstone_lamp",
    "redstone_block",
    "dispenser",
    "dropper",
    "tnt",
    "daylight_detector",
    "target",
    "note_block",
    "rail",
    "powered_rail",
    "detector_rail",
    "activator_rail",
    "bell",
    "jukebox",
    "lightning_rod",
    "oak_planks",
    "sand",
    "glass",
    "gold_block",
    "white_wool",
    "soul_sand",
    "pumpkin",
    "tripwire",
    "tripwire_hook",
    "oak_door",
    "iron_door",
    "oak_trapdoor",
    "iron_trapdoor",
    "oak_fence_gate",
    "composter",
    "cauldron",
    "water_cauldron",
    "lava_cauldron",
    "powder_snow_cauldron",
    "stone_brick_wall",
    "grass",
    "sculk_sensor",
    "structure_block",
    "skeleton_skull",
    "beehive",
    "lectern",
    "slime_block",
    "honey_block",
    "orange_glazed_terracotta",
    "end_portal_frame",
    "heavy_weighted_pressure_plate",
    "oak_pressure_plate",
    "polished_blackstone_pressure_plate",
    "cake",
    "candle_cake",
    "red_candle_cake",
    "respawn_anchor",
    "calibrated_sculk_sensor",
    "hopper",
];

struct Fake {
    /// État → propriétés triées par nom (ID d'état = bloc * 256 + n).
    states: HashMap<u16, Vec<(&'static str, &'static str)>>,
}

static FAKE: OnceLock<Mutex<Fake>> = OnceLock::new();

fn fake() -> &'static Mutex<Fake> {
    FAKE.get_or_init(|| {
        Mutex::new(Fake {
            states: HashMap::new(),
        })
    })
}

/// Verrou tolérant : un test qui panique ne fait pas échouer les autres.
fn lock_fake() -> std::sync::MutexGuard<'static, Fake> {
    fake()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn id_of(name: &str) -> Option<u16> {
    NAMES.iter().position(|n| *n == name).map(|i| i as u16)
}

fn name_of(id: u16) -> &'static str {
    NAMES.get(id as usize).copied().unwrap_or("unknown")
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

/// État canonique `(bloc, propriétés)` — un même contenu donne le même ID
/// (indispensable : le module compare les états).
fn intern(fake: &mut Fake, block: u16, props: Vec<(&'static str, &'static str)>) -> u16 {
    let base = (block as usize) << 8;
    for idx in 0..256 {
        let state = (base + idx) as u16;
        match fake.states.get(&state) {
            Some(existing) if *existing == props => return state,
            None => {
                fake.states.insert(state, props);
                return state;
            }
            Some(_) => {}
        }
    }
    panic!("trop d'états factices pour le bloc {block}");
}

/// Construit un état de test.
fn st(name: &str, props: &[(&str, &str)]) -> u16 {
    let block = id_of(name).unwrap_or_else(|| panic!("bloc de test inconnu : {name}"));
    let mut props: Vec<(&'static str, &'static str)> =
        props.iter().map(|(k, v)| (leak(k), leak(v))).collect();
    props.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let mut fake = lock_fake();
    intern(&mut fake, block, props)
}

/// État par défaut factice : aucune propriété.
fn default_of(block: u16) -> u16 {
    let mut fake = lock_fake();
    intern(&mut fake, block, Vec::new())
}

fn state_prop(state: u16, name: &str) -> Option<&'static str> {
    let fake = lock_fake();
    fake.states
        .get(&state)?
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| *v)
}

fn state_over(state: u16, props: &[(&str, &str)]) -> Option<u16> {
    let mut fake = lock_fake();
    let block = state >> 8;
    if block == 0 || block as usize >= NAMES.len() {
        return None;
    }
    let mut merged = fake.states.get(&state).cloned().unwrap_or_default();
    for (k, v) in props {
        let k = leak(k);
        let v = leak(v);
        match merged.iter_mut().find(|(n, _)| *n == k) {
            Some(pair) => pair.1 = v,
            None => merged.push((k, v)),
        }
    }
    merged.sort_unstable_by(|a, b| a.0.cmp(b.0));
    Some(intern(&mut fake, block, merged))
}

/// Installe registre + accesseurs (idempotent, partagé entre tests).
fn setup() {
    let _ = install_block_registry(id_of, name_of);
    let _ = install_state_accessors(state_prop, state_over, default_of);
    assert!(ready(), "câblage du module redstone");
}

// ── Monde de test ────────────────────────────────────────────────────────────

struct Grid {
    states: HashMap<Pos, u16>,
    /// Ticks planifiés via les hooks `schedule_tick`/`schedule_tick_priority`
    /// (rejoués par `run` avec leur priorité).
    scheduled: Vec<(Pos, u8, TickPriority)>,
    containers: HashMap<Pos, u8>,
    /// Sortie analogique des bureaux de lecture (`has_book=true`).
    lecterns: HashMap<Pos, u8>,
    /// Cadres d'objet : sortie analogique par `(cellule, direction)`.
    item_frames: HashMap<(Pos, Dir), u8>,
    /// Positions ayant reçu `dispense` (hook distributeur/goutteur).
    dispensed: Vec<Pos>,
    /// Positions ayant reçu `ignite_tnt` (hook TNT).
    ignited: Vec<Pos>,
    /// Wagonnets présents sur un rail (rail détecteur).
    minecarts: HashMap<Pos, MinecartKind>,
    /// Sortie analogique du wagonnet (conteneur).
    minecart_output: HashMap<Pos, u8>,
    /// Activations de wagonnets (rail activateur).
    activated: Vec<(Pos, MinecartKind)>,
    /// Notes jouées `(position, instrument, note)`.
    notes: Vec<(Pos, &'static str, u8)>,
    /// Cloches ayant sonné.
    bells: Vec<Pos>,
    sky_light: u8,
    sky_darken: u8,
    sun_angle: f32,
    /// `(position, signal)` reçus par `StructureBlock.neighborChanged`.
    structure_updates: Vec<(Pos, bool)>,
    /// Entités exposées à `entity_contacts` (`None` = monde sans entités,
    /// comportement historique de l'API booléenne).
    entities: Option<Vec<EntityContact>>,
    /// Blocs détruits par un piston (`piston_drop_block`).
    piston_drops: Vec<(Pos, u16)>,
    /// Bornes de construction (défaut : sans limite).
    min_y: i32,
    max_y: i32,
    /// Active les règles de support (`canSurvive`) : un bloc d'air sous un
    /// composant ne le porte pas. Désactivé par défaut pour que les tests
    /// historiques posent des composants en l'air.
    shapes: bool,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
            scheduled: Vec::new(),
            containers: HashMap::new(),
            lecterns: HashMap::new(),
            item_frames: HashMap::new(),
            dispensed: Vec::new(),
            ignited: Vec::new(),
            minecarts: HashMap::new(),
            minecart_output: HashMap::new(),
            activated: Vec::new(),
            notes: Vec::new(),
            bells: Vec::new(),
            sky_light: 15,
            sky_darken: 0,
            sun_angle: 0.0,
            structure_updates: Vec::new(),
            entities: None,
            piston_drops: Vec::new(),
            min_y: i32::MIN / 2,
            max_y: i32::MAX / 2,
            shapes: false,
        }
    }
}

impl Grid {
    /// Support présent en monde factice `shapes = true` : tout bloc autre que
    /// l'air.
    fn support_present(&self, pos: Pos) -> bool {
        if !self.shapes {
            return true;
        }
        let state = self.get_state(pos);
        !matches!(name_of(self.block_id(state)), "air" | "cave_air" | "void_air")
    }
}

impl RedstoneWorld for Grid {
    fn get_state(&self, pos: Pos) -> u16 {
        *self.states.get(&pos).unwrap_or(&0)
    }

    fn set_state(&mut self, pos: Pos, state: u16) -> bool {
        self.states.insert(pos, state);
        true
    }

    fn block_id(&self, state: u16) -> u16 {
        state >> 8
    }

    fn schedule_tick(&mut self, pos: Pos, delay: u8) {
        self.scheduled.push((pos, delay, TickPriority::Normal));
    }

    fn schedule_tick_priority(&mut self, pos: Pos, delay: u8, priority: TickPriority) {
        self.scheduled.push((pos, delay, priority));
    }

    fn container_signal(&self) -> Option<&dyn ContainerSignal> {
        Some(self)
    }

    fn lectern_analog_output(&self, pos: Pos) -> Option<u8> {
        self.lecterns.get(&pos).copied()
    }

    fn item_frame_analog_output(&self, pos: Pos, facing: Dir) -> Option<u8> {
        self.item_frames.get(&(pos, facing)).copied()
    }

    fn dispense(&mut self, pos: Pos) -> bool {
        self.dispensed.push(pos);
        true
    }

    fn ignite_tnt(&mut self, pos: Pos) -> bool {
        self.ignited.push(pos);
        true
    }

    fn sky_light(&self, _pos: Pos) -> u8 {
        self.sky_light
    }

    fn sky_darken(&self) -> u8 {
        self.sky_darken
    }

    fn sun_angle(&self) -> f32 {
        self.sun_angle
    }

    fn minecart_on_rail(&self, pos: Pos) -> bool {
        self.minecarts.contains_key(&pos)
    }

    fn minecart_analog_output(&self, pos: Pos) -> Option<u8> {
        self.minecart_output.get(&pos).copied()
    }

    fn activate_minecart(&mut self, pos: Pos, kind: MinecartKind) -> bool {
        self.activated.push((pos, kind));
        true
    }

    fn note_block_play(&mut self, pos: Pos, instrument: &'static str, note: u8) {
        self.notes.push((pos, instrument, note));
    }

    fn bell_ring(&mut self, pos: Pos) {
        self.bells.push(pos);
    }

    fn structure_block_neighbor_changed(&mut self, pos: Pos, has_signal: bool) {
        self.structure_updates.push((pos, has_signal));
    }

    fn entity_contacts(&self, area: EntityAabb) -> Option<Vec<EntityContact>> {
        self.entities.as_ref().map(|contacts| {
            contacts
                .iter()
                .copied()
                .filter(|contact| contact.aabb.intersects(&area))
                .collect()
        })
    }

    fn all_trigger_contacts(&self) -> Vec<EntityContact> {
        self.entities.clone().unwrap_or_default()
    }

    fn min_build_y(&self) -> i32 {
        self.min_y
    }

    fn max_build_y(&self) -> i32 {
        self.max_y
    }

    fn piston_drop_block(&mut self, pos: Pos, state: u16) {
        self.piston_drops.push((pos, state));
    }

    fn supports_face(&self, pos: Pos, _dir: Dir) -> bool {
        self.support_present(pos)
    }

    fn supports_rigid(&self, pos: Pos) -> bool {
        self.support_present(pos)
    }

    fn supports_center(&self, pos: Pos, _dir: Dir) -> bool {
        self.support_present(pos)
    }

    fn supports_wire(&self, pos: Pos) -> bool {
        let state = self.get_state(pos);
        name_of(self.block_id(state)) == "hopper" || self.support_present(pos)
    }
}

impl ContainerSignal for Grid {
    fn analog_output(&self, pos: Pos) -> Option<u8> {
        self.containers.get(&pos).copied()
    }
}

/// Pose un état puis signale le changement (comme le ferait le moteur).
fn place(world: &mut Grid, ticks: &mut RedstoneTicks, pos: Pos, state: u16) {
    world.set_state(pos, state);
    on_neighbor_changed(world, ticks, pos);
}

/// Support rigide sous un rail (pierre) : `BaseRailBlock.canSurvive`.
fn support_below(world: &mut Grid, pos: Pos) {
    world.set_state((pos.0, pos.1 - 1, pos.2), st("stone", &[]));
}

/// Joue `n` ticks : transfère les ticks planifiés (hook) dans la file du
/// module (dédupliqué), puis draine la file.
fn run(world: &mut Grid, ticks: &mut RedstoneTicks, n: usize) {
    for _ in 0..n {
        for (pos, delay, priority) in std::mem::take(&mut world.scheduled) {
            ticks.schedule_with_priority(pos, delay, priority);
        }
        tick(world, ticks);
    }
}

/// Vrai si `pos` a un tick de `delay` planifié (quelle que soit sa priorité).
fn scheduled_with(world: &Grid, pos: Pos, delay: u8) -> bool {
    world
        .scheduled
        .iter()
        .any(|(p, d, _)| *p == pos && *d == delay)
}

/// Priorité planifiée pour `pos`/`delay` (dernière planification).
fn scheduled_priority(world: &Grid, pos: Pos, delay: u8) -> Option<TickPriority> {
    world
        .scheduled
        .iter()
        .rev()
        .find(|(p, d, _)| *p == pos && *d == delay)
        .map(|(_, _, priority)| *priority)
}

fn prop_of(world: &Grid, pos: Pos, name: &str) -> Option<&'static str> {
    state_prop(world.get_state(pos), name)
}

fn kind_at(world: &Grid, pos: Pos) -> Kind {
    registry::kind(world.block_id(world.get_state(pos)))
}

fn block_at(world: &Grid, pos: Pos) -> u16 {
    world.block_id(world.get_state(pos))
}

fn stone() -> u16 {
    st("stone", &[])
}

fn air() -> u16 {
    st("air", &[])
}

/// Bloc de slime (`SlimeBlock`, sans propriété).
fn slime() -> u16 {
    st("slime_block", &[])
}

/// Bloc de miel (`HoneyBlock`, sans propriété).
fn honey() -> u16 {
    st("honey_block", &[])
}

fn floor_lever() -> u16 {
    st(
        "lever",
        &[("face", "floor"), ("facing", "north"), ("powered", "false")],
    )
}

fn wall_lever(facing: &str) -> u16 {
    st(
        "lever",
        &[("face", "wall"), ("facing", facing), ("powered", "false")],
    )
}

fn wire(power: u8) -> u16 {
    let power = power.to_string();
    st(
        "redstone_wire",
        &[
            ("east", "none"),
            ("north", "none"),
            ("power", power.as_str()),
            ("south", "none"),
            ("west", "none"),
        ],
    )
}

fn lamp(lit: bool) -> u16 {
    st(
        "redstone_lamp",
        &[("lit", if lit { "true" } else { "false" })],
    )
}

fn hopper(facing: &str, enabled: bool) -> u16 {
    st(
        "hopper",
        &[("facing", facing), ("enabled", if enabled { "true" } else { "false" })],
    )
}

fn repeater(facing: &str, delay: u8) -> u16 {
    let delay = delay.to_string();
    st(
        "repeater",
        &[
            ("delay", delay.as_str()),
            ("facing", facing),
            ("locked", "false"),
            ("powered", "false"),
        ],
    )
}

fn comparator(facing: &str, mode: &str) -> u16 {
    st(
        "comparator",
        &[("facing", facing), ("mode", mode), ("powered", "false")],
    )
}

fn piston(name: &str, facing: &str) -> u16 {
    st(name, &[("extended", "false"), ("facing", facing)])
}

fn dispenser(name: &str, facing: &str) -> u16 {
    st(name, &[("facing", facing), ("triggered", "false")])
}

fn daylight(inverted: bool, power: u8) -> u16 {
    let power = power.to_string();
    st(
        "daylight_detector",
        &[
            ("inverted", if inverted { "true" } else { "false" }),
            ("power", power.as_str()),
        ],
    )
}

fn target(power: u8) -> u16 {
    let power = power.to_string();
    st("target", &[("power", power.as_str())])
}

fn note_block(instrument: &str, note: u8, powered: bool) -> u16 {
    let note = note.to_string();
    st(
        "note_block",
        &[
            ("instrument", instrument),
            ("note", note.as_str()),
            ("powered", if powered { "true" } else { "false" }),
        ],
    )
}

fn rail(name: &str, shape: &str, powered: bool) -> u16 {
    st(
        name,
        &[
            ("shape", shape),
            ("powered", if powered { "true" } else { "false" }),
            ("waterlogged", "false"),
        ],
    )
}

fn bell(powered: bool) -> u16 {
    st(
        "bell",
        &[
            ("attachment", "floor"),
            ("facing", "north"),
            ("powered", if powered { "true" } else { "false" }),
        ],
    )
}

fn lightning_rod(powered: bool) -> u16 {
    st(
        "lightning_rod",
        &[
            ("facing", "up"),
            ("powered", if powered { "true" } else { "false" }),
            ("waterlogged", "false"),
        ],
    )
}

// ── Poudre de redstone ───────────────────────────────────────────────────────

/// Une source (levier) alimente une ligne : 15, 14, …, 1 puis 0 au-delà de 15.
#[test]
fn poudre_decroit_de_15_a_0_sur_16_blocs() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), floor_lever());
    for x in 1..=16 {
        place(&mut world, &mut ticks, (x, 0, 0), wire(0));
    }
    toggle_lever(&mut world, &mut ticks, (0, 0, 0));
    for x in 1..=15u8 {
        assert_eq!(power_at(&world, (x as i32, 0, 0)), 16 - x, "poudre à x={x}");
    }
    assert_eq!(
        power_at(&world, (16, 0, 0)),
        0,
        "aucune remontée au-delà de 15"
    );
    // Extinction : la ligne retombe à 0.
    toggle_lever(&mut world, &mut ticks, (0, 0, 0));
    for x in 1..=16 {
        assert_eq!(power_at(&world, (x, 0, 0)), 0, "extinction x={x}");
    }
}

/// Un anneau de poudres alimenté par un bloc de redstone atteint un point fixe
/// (les poudres ne s'alimentent pas en boucle).
#[test]
fn poudre_pas_de_boucle_dans_un_anneau() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let ring = [
        (0, 0, 0),
        (1, 0, 0),
        (2, 0, 0),
        (2, 0, 1),
        (2, 0, 2),
        (1, 0, 2),
        (0, 0, 2),
        (0, 0, 1),
    ];
    for pos in ring {
        place(&mut world, &mut ticks, pos, wire(0));
    }
    place(&mut world, &mut ticks, (1, 0, 1), st("redstone_block", &[]));
    // Les 4 poudres collées à la source valent 15, les 4 coins 14.
    let expected = [
        ((0, 0, 0), 14u8),
        ((1, 0, 0), 15),
        ((2, 0, 0), 14),
        ((2, 0, 1), 15),
        ((2, 0, 2), 14),
        ((1, 0, 2), 15),
        ((0, 0, 2), 14),
        ((0, 0, 1), 15),
    ];
    for (pos, value) in expected {
        assert_eq!(power_at(&world, pos), value, "anneau {pos:?}");
    }
    // Point fixe : plusieurs ticks ne changent plus rien.
    let before: Vec<u8> = ring.iter().map(|pos| power_at(&world, *pos)).collect();
    run(&mut world, &mut ticks, 5);
    let after: Vec<u8> = ring.iter().map(|pos| power_at(&world, *pos)).collect();
    assert_eq!(before, after, "pas d'amplification en boucle");
}

/// Une poudre **isolée** (aucun voisin connecté) alimentée par le bloc qui la
/// porte alimente quand même les mécanismes adjacents : Vanilla pose la poudre
/// avec les « stubs » `side` (état dotState).
#[test]
fn poudre_isolee_alimente_par_le_dessous_et_stubs() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, -1, 0),
        st("redstone_torch", &[("lit", "true")]),
    );
    place(&mut world, &mut ticks, (0, 0, 0), stone());
    place(&mut world, &mut ticks, (0, 1, 0), wire(0));
    place(&mut world, &mut ticks, (1, 1, 0), lamp(false));
    assert_eq!(
        power_at(&world, (0, 1, 0)),
        15,
        "poudre alimentée par le bloc porteur"
    );
    assert_eq!(
        prop_of(&world, (1, 1, 0), "lit"),
        Some("true"),
        "stub `side` vers la lampe"
    );
}

// ── Torches ──────────────────────────────────────────────────────────────────

/// Torche au sol : alimentée par le bloc qui la porte → éteinte après 2 ticks,
/// rallumée après 2 ticks quand le signal disparaît.
#[test]
fn torche_inverseuse() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 1, 0),
        st("redstone_torch", &[("lit", "true")]),
    );
    place(&mut world, &mut ticks, (1, 0, 0), wall_lever("east"));
    // Poudre voisine de la torche (pas du levier) : éteinte ⇒ 0.
    place(&mut world, &mut ticks, (0, 1, 1), wire(0));
    assert_eq!(power_at(&world, (0, 1, 1)), 15, "torche allumée alimente");

    toggle_lever(&mut world, &mut ticks, (1, 0, 0));
    assert_eq!(
        prop_of(&world, (0, 1, 0), "lit"),
        Some("true"),
        "clignotement 2 ticks"
    );
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, (0, 1, 0), "lit"), Some("true"));
    run(&mut world, &mut ticks, 1);
    assert_eq!(
        prop_of(&world, (0, 1, 0), "lit"),
        Some("false"),
        "torche éteinte"
    );
    assert_eq!(power_at(&world, (0, 1, 1)), 0);

    toggle_lever(&mut world, &mut ticks, (1, 0, 0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 1, 0), "lit"), Some("true"), "rallumée");
    assert_eq!(power_at(&world, (0, 1, 1)), 15);
}

/// Torche murale : alimente tout **sauf le bloc d'accroche**, y compris vers
/// le bas (contrairement à la torche au sol).
#[test]
fn torche_murale_alimente_tout_sauf_le_support() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    // Support à l'est, torche `facing=west` (elle pointe à l'ouest, le support
    // est derrière : `pos + facing.opposite()`).
    place(&mut world, &mut ticks, (2, 1, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (1, 1, 0),
        st(
            "redstone_wall_torch",
            &[("facing", "west"), ("lit", "true")],
        ),
    );
    place(&mut world, &mut ticks, (0, 1, 0), wire(0)); // devant → 15
    place(&mut world, &mut ticks, (1, 2, 0), wire(0)); // au-dessus → 15
    place(&mut world, &mut ticks, (1, 0, 0), wire(0)); // en dessous → 15
    place(&mut world, &mut ticks, (3, 1, 0), wire(0)); // derrière le support → 0
    assert_eq!(power_at(&world, (0, 1, 0)), 15, "faible horizontal");
    assert_eq!(power_at(&world, (1, 2, 0)), 15, "vers le haut");
    assert_eq!(power_at(&world, (1, 0, 0)), 15, "vers le bas (murale)");
    assert_eq!(power_at(&world, (3, 1, 0)), 0, "pas le bloc d'accroche");
}

/// Anti-spam : 8 extinctions en moins de 60 ticks ⇒ torche brûlée (160 ticks).
#[test]
fn torche_anti_spam_apres_8_extinctions() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 1, 0),
        st("redstone_torch", &[("lit", "true")]),
    );
    place(&mut world, &mut ticks, (1, 0, 0), wall_lever("east"));
    for _ in 0..8 {
        toggle_lever(&mut world, &mut ticks, (1, 0, 0));
        run(&mut world, &mut ticks, 2); // extinction
        toggle_lever(&mut world, &mut ticks, (1, 0, 0));
        run(&mut world, &mut ticks, 2); // rallumage (bloqué à la 8e)
    }
    assert_eq!(
        prop_of(&world, (0, 1, 0), "lit"),
        Some("false"),
        "torche brûlée"
    );
    // Toujours brûlée à mi-parcours des 160 ticks.
    run(&mut world, &mut ticks, 100);
    assert_eq!(prop_of(&world, (0, 1, 0), "lit"), Some("false"));
    // Fin du refroidissement : elle se rallume.
    run(&mut world, &mut ticks, 70);
    assert_eq!(prop_of(&world, (0, 1, 0), "lit"), Some("true"), "refroidie");
}

// ── Répéteur ─────────────────────────────────────────────────────────────────

/// Délais 1..4 ⇒ 2/4/6/8 ticks avant la sortie.
#[test]
fn repeteur_delais_2_4_6_8() {
    for delay in 1..=4u8 {
        setup();
        let mut world = Grid::default();
        let mut ticks = RedstoneTicks::new();
        place(&mut world, &mut ticks, (0, 0, 0), floor_lever());
        place(&mut world, &mut ticks, (1, 0, 0), repeater("west", delay));
        place(&mut world, &mut ticks, (2, 0, 0), wire(0));
        world.scheduled.clear();

        toggle_lever(&mut world, &mut ticks, (0, 0, 0));
        assert!(
            scheduled_with(&world, (1, 0, 0), delay * 2),
            "délai {delay} planifié en {} ticks",
            delay * 2
        );
        run(&mut world, &mut ticks, (delay * 2 - 1) as usize);
        assert_eq!(
            prop_of(&world, (1, 0, 0), "powered"),
            Some("false"),
            "delay={delay}"
        );
        assert_eq!(power_at(&world, (2, 0, 0)), 0, "sortie pas encore propagée");
        run(&mut world, &mut ticks, 1);
        assert_eq!(
            prop_of(&world, (1, 0, 0), "powered"),
            Some("true"),
            "delay={delay}"
        );
        assert_eq!(power_at(&world, (2, 0, 0)), 15, "sortie propagée");

        // Retombée : même délai.
        toggle_lever(&mut world, &mut ticks, (0, 0, 0));
        run(&mut world, &mut ticks, (delay * 2 - 1) as usize);
        assert_eq!(power_at(&world, (2, 0, 0)), 15, "retombée en attente");
        run(&mut world, &mut ticks, 1);
        assert_eq!(power_at(&world, (2, 0, 0)), 0, "retombée propagée");
    }
}

/// Verrouillage : une porte logique alimentée sur le côté fige le répéteur.
#[test]
fn repeteur_verrouille_par_une_porte_laterale() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (-1, 0, 0), floor_lever());
    place(&mut world, &mut ticks, (0, 0, 0), repeater("west", 1));
    place(&mut world, &mut ticks, (0, 0, 2), floor_lever());
    place(&mut world, &mut ticks, (0, 0, 1), repeater("south", 1));

    // B (au sud) alimenté : A passe `locked`.
    toggle_lever(&mut world, &mut ticks, (0, 0, 2));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 1), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "locked"), Some("true"));

    // A ignore son entrée tant qu'il est verrouillé.
    toggle_lever(&mut world, &mut ticks, (-1, 0, 0));
    run(&mut world, &mut ticks, 5);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "verrouillé = figé"
    );

    // Déverrouillage : A rattrape le signal présent.
    toggle_lever(&mut world, &mut ticks, (0, 0, 2));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "locked"), Some("false"));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
}

// ── Comparateur ──────────────────────────────────────────────────────────────

/// Comparateur : lecture d'un conteneur, comparaison puis soustraction.
///
/// L'entrée de côté (4) est fournie par un **second comparateur** alimenté par
/// un conteneur à 4 : une poudre forcée à la main serait recalculée à 0 dès
/// qu'un voisin la notifie.
#[test]
fn comparateur_comparaison_et_soustraction() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    // Entrée principale : conteneur devant (+facing = est), sortie à l'ouest.
    world.containers.insert((1, 0, 0), 10);
    // Entrée de côté (nord) : comparateur B, entrée au nord, sortie au sud.
    world.containers.insert((0, 0, -2), 4);
    place(&mut world, &mut ticks, (0, 0, -2), st("chest", &[]));
    place(&mut world, &mut ticks, (1, 0, 0), st("chest", &[]));
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        comparator("north", "compare"),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        comparator("east", "compare"),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));

    run(&mut world, &mut ticks, 2);
    assert_eq!(
        prop_of(&world, (0, 0, -1), "powered"),
        Some("true"),
        "comparateur latéral"
    );
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 10, "comparaison");

    // Mode soustraction : 10 - 4 = 6.
    let current = world.get_state((0, 0, 0));
    world.set_state(
        (0, 0, 0),
        state_over(current, &[("mode", "subtract")]).unwrap(),
    );
    on_neighbor_changed(&mut world, &mut ticks, (0, 0, 0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 6, "soustraction");

    // Conteneur vidé : plus de sortie.
    world.containers.insert((1, 0, 0), 0);
    on_neighbor_changed(&mut world, &mut ticks, (1, 0, 0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);
}

/// Comparateur : un conteneur derrière un bloc plein est lu (`getPower`).
#[test]
fn comparateur_lit_derriere_un_bloc_plein() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    world.containers.insert((2, 0, 0), 7);
    place(&mut world, &mut ticks, (2, 0, 0), st("chest", &[]));
    place(&mut world, &mut ticks, (1, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        comparator("east", "compare"),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 7);
}

/// Un comparateur lit le **rail détecteur** devant lui
/// (`DetectorRailBlock.hasAnalogOutputSignal` → signal du wagonnet), comme un
/// conteneur : la sortie analogique ne doit pas être ignorée.
#[test]
fn comparateur_lit_un_rail_detecteur() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let rail_pos = (1, 0, 0);
    support_below(&mut world, rail_pos);
    place(
        &mut world,
        &mut ticks,
        rail_pos,
        rail("detector_rail", "north_south", false),
    );
    world.minecarts.insert(rail_pos, MinecartKind::Hopper);
    world.minecart_output.insert(rail_pos, 9);
    assert!(on_minecart_pass(
        &mut world,
        &mut ticks,
        rail_pos,
        MinecartKind::Hopper
    ));
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        comparator("east", "compare"),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(
        power_at(&world, (-1, 0, 0)),
        9,
        "sortie du wagonnet via le rail détecteur"
    );
}

// ── Levier, bouton, plaque ───────────────────────────────────────────────────

/// `ComparatorBlock.checkTickOnNeighbor` : priorité **NORMAL** (et non
/// VERY_HIGH/HIGH comme un répéteur) ; HIGH seulement si la diode derrière est
/// mal orientée (`shouldPrioritize`).
#[test]
fn comparateur_priorite_normal() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let comp = (0, 0, 0);
    place(&mut world, &mut ticks, comp, comparator("east", "compare"));
    // Alimente l'entrée (est) : planifie la mise à jour de 2 ticks.
    place(&mut world, &mut ticks, (1, 0, 0), st("redstone_block", &[]));
    assert_eq!(
        scheduled_priority(&world, comp, 2),
        Some(TickPriority::Normal),
        "comparateur : NORMAL (Vanilla ComparatorBlock.checkTickOnNeighbor)"
    );
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, comp, "powered"), Some("true"));
}

/// Levier : bascule immédiate, faible dans toutes les directions, fort vers le
/// bloc qui le porte.
#[test]
fn levier_bascule_faible_et_fort() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), stone());
    place(&mut world, &mut ticks, (0, 1, 0), floor_lever());
    place(&mut world, &mut ticks, (1, 1, 0), wire(0)); // voisine du levier
    place(&mut world, &mut ticks, (1, 0, 0), wire(0)); // voisine du bloc porteur

    toggle_lever(&mut world, &mut ticks, (0, 1, 0));
    assert_eq!(prop_of(&world, (0, 1, 0), "powered"), Some("true"));
    assert_eq!(power_at(&world, (1, 1, 0)), 15, "faible horizontal");
    assert_eq!(power_at(&world, (1, 0, 0)), 15, "fort via le bloc porteur");

    toggle_lever(&mut world, &mut ticks, (0, 1, 0));
    assert_eq!(power_at(&world, (1, 1, 0)), 0);
    assert_eq!(power_at(&world, (1, 0, 0)), 0);
}

/// Bouton : pierre 20 ticks, bois 30 ; déjà pressé = clic consommé.
#[test]
fn bouton_pierre_20_et_bois_30() {
    for (name, release) in [("stone_button", 20u8), ("oak_button", 30u8)] {
        setup();
        let mut world = Grid::default();
        let mut ticks = RedstoneTicks::new();
        let button = st(
            name,
            &[("face", "floor"), ("facing", "north"), ("powered", "false")],
        );
        place(&mut world, &mut ticks, (0, 0, 0), button);
        place(&mut world, &mut ticks, (1, 0, 0), lamp(false));
        world.scheduled.clear();

        assert!(press_button(&mut world, &mut ticks, (0, 0, 0)), "{name}");
        assert!(
            !press_button(&mut world, &mut ticks, (0, 0, 0)),
            "déjà pressé"
        );
        assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
        assert_eq!(
            prop_of(&world, (1, 0, 0), "lit"),
            Some("true"),
            "allumage immédiat"
        );
        assert!(
            scheduled_with(&world, (0, 0, 0), release),
            "{name} : relâche en {release} ticks"
        );

        run(&mut world, &mut ticks, (release - 1) as usize);
        assert_eq!(
            prop_of(&world, (0, 0, 0), "powered"),
            Some("true"),
            "{name}"
        );
        run(&mut world, &mut ticks, 1);
        assert_eq!(
            prop_of(&world, (0, 0, 0), "powered"),
            Some("false"),
            "{name}"
        );
        run(&mut world, &mut ticks, 4); // lampe : extinction différée
        assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("false"), "{name}");
    }
}

/// Plaque : effet immédiat ; re-vérification tant qu'elle est pressée.
#[test]
fn plaque_immediate_et_reverification() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        st("stone_pressure_plate", &[("powered", "false")]),
    );
    place(&mut world, &mut ticks, (1, 0, 0), lamp(false));
    world.scheduled.clear();

    assert!(set_pressure_plate(&mut world, &mut ticks, (0, 0, 0), true));
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("true"), "immédiat");
    assert!(scheduled_with(&world, (0, 0, 0), 20));
    run(&mut world, &mut ticks, 20);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("true"),
        "reste pressée"
    );
    assert!(scheduled_with(&world, (0, 0, 0), 20), "re-planifiée");

    assert!(set_pressure_plate(&mut world, &mut ticks, (0, 0, 0), false));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("false"));

    // Plaque pondérée : propriété `power`, période 10 ticks.
    place(
        &mut world,
        &mut ticks,
        (0, 0, 2),
        st("light_weighted_pressure_plate", &[("power", "0")]),
    );
    world.scheduled.clear();
    assert!(set_pressure_plate(&mut world, &mut ticks, (0, 0, 2), true));
    assert_eq!(prop_of(&world, (0, 0, 2), "power"), Some("15"));
    assert!(scheduled_with(&world, (0, 0, 2), 10));
    assert!(set_pressure_plate(&mut world, &mut ticks, (0, 0, 2), false));
    assert_eq!(prop_of(&world, (0, 0, 2), "power"), Some("0"));
}

// ── Lampe ────────────────────────────────────────────────────────────────────

/// Lampe : allumage immédiat, extinction différée de 4 ticks.
#[test]
fn hopper_enabled_suit_le_signal_recu() {
    setup();
    let mut world = Grid::default();
    let hopper_pos = (4, 5, 0);
    let source_pos = (4, 5, -1);
    world.states.insert(hopper_pos, hopper("north", true));
    let mut ticks = RedstoneTicks::new();

    // Signal présent (bloc de redstone voisin) → `enabled=false`.
    world.states.insert(source_pos, st("redstone_block", &[]));
    on_neighbor_changed(&mut world, &mut ticks, hopper_pos);
    let disabled = world.get_state(hopper_pos);
    assert_eq!(state_prop(disabled, "enabled"), Some("false"));
    assert_eq!(state_prop(disabled, "facing"), Some("north"), "facing conservé");

    // Signal retiré → `enabled=true`.
    world.states.remove(&source_pos);
    on_neighbor_changed(&mut world, &mut ticks, hopper_pos);
    assert_eq!(state_prop(world.get_state(hopper_pos), "enabled"), Some("true"));
}

#[test]
fn lampe_allumage_immediat_extinction_4_ticks() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), floor_lever());
    place(&mut world, &mut ticks, (1, 0, 0), lamp(false));
    world.scheduled.clear();

    toggle_lever(&mut world, &mut ticks, (0, 0, 0));
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("true"), "immédiat");
    toggle_lever(&mut world, &mut ticks, (0, 0, 0));
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("true"), "délai");
    assert!(scheduled_with(&world, (1, 0, 0), 4));
    run(&mut world, &mut ticks, 3);
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("true"));
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("false"));
}

// ── Piston ───────────────────────────────────────────────────────────────────

/// Un bloc `PistonBehavior.DESTROY` (torche de redstone) est **détruit** par
/// l'extension, pas déplacé ni bloquant (Vanilla `PistonStructureResolver`
/// ajoute la torche à `toDestroy` et poursuit).
#[test]
fn piston_detruit_une_torche_devant_lui() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("redstone_torch", &[("lit", "true")]),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(
        kind_at(&world, (1, 0, 0)),
        Kind::PistonHead,
        "la torche est détruite, la tête occupe la case"
    );
    assert!(ticks.moving_len() == 0);
}

/// Piston : pousse une rangée ; refuse plus de 12 blocs et l'obsidienne.
/// Le déplacement passe par `moving_piston` et se termine après 2 ticks.
#[test]
fn piston_pousse_rangee_limite_12_et_obsidienne() {
    setup();
    // Cas nominal : 3 blocs poussés d'une case, via `moving_piston` 2 ticks.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    for x in 1..=3 {
        place(&mut world, &mut ticks, (x, 0, 0), stone());
    }
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("false"),
        "activation différée (tick de piston)"
    );
    assert!(
        scheduled_with(&world, (0, 0, 0), PISTON_ACTIVATION_TICKS),
        "checkIfExtend planifie 2 ticks"
    );
    assert_eq!(
        scheduled_priority(&world, (0, 0, 0), PISTON_ACTIVATION_TICKS),
        Some(TickPriority::Normal),
        "extension : priorité NORMAL"
    );

    // Tick d'activation : les blocs deviennent des `moving_piston`.
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    for x in 1..=4 {
        assert_eq!(
            kind_at(&world, (x, 0, 0)),
            Kind::MovingPiston,
            "moving_piston en x={x}"
        );
        assert!(ticks.is_moving((x, 0, 0)));
    }
    assert_eq!(prop_of(&world, (2, 0, 0), "facing"), Some("east"));
    assert_eq!(prop_of(&world, (2, 0, 0), "type"), Some("normal"));

    // Résolution après 2 ticks : tête + blocs décalés.
    run(&mut world, &mut ticks, 2);
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::PistonHead);
    assert_eq!(prop_of(&world, (1, 0, 0), "facing"), Some("east"));
    assert_eq!(prop_of(&world, (1, 0, 0), "type"), Some("normal"));
    for x in 2..=4 {
        assert_eq!(
            block_at(&world, (x, 0, 0)),
            id_of("stone").unwrap(),
            "bloc décalé x={x}"
        );
    }
    assert_eq!(ticks.moving_len(), 0, "plus de mouvement en cours");

    // 13 blocs : refusé.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    for x in 1..=13 {
        place(&mut world, &mut ticks, (x, 0, 0), stone());
    }
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("false"),
        "> 12 refusé"
    );
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("stone").unwrap());

    // Obsidienne devant : refusé.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(&mut world, &mut ticks, (1, 0, 0), st("obsidian", &[]));
    place(&mut world, &mut ticks, (2, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("false"),
        "obsidienne refusée"
    );
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("obsidian").unwrap());
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("stone").unwrap());

    // Coupure : rétraction différée, la tête disparaît après 2 ticks.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(&mut world, &mut ticks, (1, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4); // extension complète
    place(&mut world, &mut ticks, (0, 0, -1), air());
    assert_eq!(
        scheduled_priority(&world, (0, 0, 0), PISTON_ACTIVATION_TICKS),
        Some(TickPriority::VeryHigh),
        "rétraction : priorité VERY_HIGH"
    );
    run(&mut world, &mut ticks, 2); // tick de rétraction
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("false"));
    assert_eq!(
        kind_at(&world, (1, 0, 0)),
        Kind::MovingPiston,
        "tête en cours de rétraction"
    );
    run(&mut world, &mut ticks, 2); // résolution
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::Other);
    assert_eq!(block_at(&world, (1, 0, 0)), 0, "tête retirée");
}

/// Piston collant : ramène le bloc poussé lors de la rétraction (2 ticks).
#[test]
fn piston_collant_ramene_le_bloc() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("stone").unwrap());

    // Coupe l'alimentation : la pierre revient devant le piston en 2 ticks.
    place(&mut world, &mut ticks, (0, 0, -1), air());
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("false"));
    assert_eq!(
        kind_at(&world, (1, 0, 0)),
        Kind::MovingPiston,
        "bloc tiré en cours de rétraction"
    );
    assert_eq!(block_at(&world, (2, 0, 0)), 0, "case d'origine libérée");
    run(&mut world, &mut ticks, 2);
    assert_eq!(
        block_at(&world, (1, 0, 0)),
        id_of("stone").unwrap(),
        "bloc ramené"
    );
    assert_eq!(block_at(&world, (2, 0, 0)), 0, "case d'origine libérée");
}

/// Cycle `moving_piston` : direction/type conservés, tête posée seulement à la
/// résolution, nettoyage de l'état transitoire.
#[test]
fn piston_moving_piston_duree_et_nettoyage() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "up"),
    );
    place(&mut world, &mut ticks, (0, 1, 0), stone());
    place(&mut world, &mut ticks, (1, 0, 0), st("redstone_block", &[]));

    run(&mut world, &mut ticks, 2);
    // Tête et bloc poussé sont des `moving_piston` orientés vers le haut.
    for y in (1..=2).rev() {
        assert_eq!(kind_at(&world, (0, y, 0)), Kind::MovingPiston);
        assert_eq!(prop_of(&world, (0, y, 0), "facing"), Some("up"));
        assert_eq!(prop_of(&world, (0, y, 0), "type"), Some("sticky"));
    }
    assert!(ticks.is_moving((0, 1, 0)), "tête en mouvement");
    assert!(ticks.is_moving((0, 2, 0)), "bloc poussé en mouvement");

    run(&mut world, &mut ticks, 2);
    assert_eq!(kind_at(&world, (0, 1, 0)), Kind::PistonHead);
    assert_eq!(prop_of(&world, (0, 1, 0), "type"), Some("sticky"));
    assert_eq!(block_at(&world, (0, 2, 0)), id_of("stone").unwrap());
    assert!(!ticks.is_moving((0, 1, 0)));
    assert_eq!(ticks.moving_len(), 0);
}

/// Nettoyage : un `moving_piston` orphelin (sans enregistrement transitoire,
/// ex. rechargement) se résout en air au lieu de rester indéfiniment.
#[test]
fn moving_piston_orphelin_est_nettoye() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (3, 0, 3);
    place(
        &mut world,
        &mut ticks,
        pos,
        st("moving_piston", &[("facing", "north"), ("type", "normal")]),
    );
    assert_eq!(kind_at(&world, pos), Kind::MovingPiston);
    ticks.schedule(pos, 0);
    run(&mut world, &mut ticks, 1);
    assert_eq!(block_at(&world, pos), 0, "moving_piston orphelin nettoyé");
    assert_eq!(ticks.moving_len(), 0);
}

/// Priorités Vanilla : à échéance égale, un répéteur (`HIGH`) passe avant une
/// torche (`NORMAL`) même si la torche a été planifiée en premier.
#[test]
fn priorite_repeateur_avant_torche() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let lever = (0, 0, 0);
    let repeater_pos = (1, 0, 0);
    let support = (5, 0, 0);
    let torch = (5, 1, 0);
    place(&mut world, &mut ticks, lever, floor_lever());
    place(&mut world, &mut ticks, repeater_pos, repeater("west", 1));
    place(&mut world, &mut ticks, (2, 0, 0), wire(0));
    place(&mut world, &mut ticks, support, stone());
    place(
        &mut world,
        &mut ticks,
        torch,
        st("redstone_torch", &[("lit", "false")]),
    );
    // Repart d'une file vide et d'états cohérents pour ne comparer que les
    // deux planifications du même tick.
    world.scheduled.clear();
    ticks = RedstoneTicks::new();

    // Torche planifiée **en premier** (ordre d'insertion défavorable).
    on_neighbor_changed(&mut world, &mut ticks, support);
    toggle_lever(&mut world, &mut ticks, lever);
    assert_eq!(
        scheduled_priority(&world, torch, 2),
        Some(TickPriority::Normal)
    );
    assert_eq!(
        scheduled_priority(&world, repeater_pos, 2),
        Some(TickPriority::High)
    );

    for (pos, delay, priority) in std::mem::take(&mut world.scheduled) {
        ticks.schedule_with_priority(pos, delay, priority);
    }
    assert!(ticks.take_due().is_empty(), "pas encore échus");
    let order = ticks.take_due();
    assert_eq!(
        order,
        vec![repeater_pos, torch],
        "HIGH servi avant NORMAL, indépendamment de l'insertion"
    );
}

/// Un piston alimenté par intermittence ne fait pas enfler la file et se
/// stabilise : même scénario, même résultat (déterminisme).
#[test]
fn piston_determinisme_et_anti_boucle() {
    fn scenario() -> Vec<(Pos, u16)> {
        setup();
        let mut world = Grid::default();
        let mut ticks = RedstoneTicks::new();
        place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
        for x in 1..=2 {
            place(&mut world, &mut ticks, (x, 0, 0), stone());
        }
        for i in 0..40usize {
            if i % 8 == 0 {
                let power = if (i / 8) % 2 == 0 {
                    st("redstone_block", &[])
                } else {
                    air()
                };
                place(&mut world, &mut ticks, (0, 0, -1), power);
            }
            run(&mut world, &mut ticks, 2);
            assert!(ticks.len() <= 16, "file bornée ({} entrées)", ticks.len());
        }
        run(&mut world, &mut ticks, 20);
        assert_eq!(ticks.moving_len(), 0, "mouvements soldés");
        let mut states: Vec<(Pos, u16)> = world.states.into_iter().collect();
        states.sort_unstable();
        states
    }
    assert_eq!(scenario(), scenario(), "déterminisme du cycle piston");
}

// ── Observateur ──────────────────────────────────────────────────────────────

/// Observateur : impulsion de 2 ticks quand le bloc devant change.
#[test]
fn observateur_impulsion_2_ticks() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        st("observer", &[("facing", "east"), ("powered", "false")]),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (1, 0, 0), stone());
    run(&mut world, &mut ticks, 5); // la pose a pu déclencher une impulsion
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);

    // Changement d'état du bloc observé.
    world.set_state((1, 0, 0), st("dirt", &[]));
    on_neighbor_changed(&mut world, &mut ticks, (1, 0, 0));
    run(&mut world, &mut ticks, 1);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "délai 2 ticks"
    );
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 15, "impulsion derrière");
    run(&mut world, &mut ticks, 2);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "impulsion 2 ticks"
    );
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);
}

/// Observateur : ne détecte que la face observée.
#[test]
fn observateur_ne_detecte_pas_derriere() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        st("observer", &[("facing", "east"), ("powered", "false")]),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (0, 0, -1), stone());
    world.set_state((0, 0, -1), st("dirt", &[]));
    on_neighbor_changed(&mut world, &mut ticks, (0, 0, -1));
    run(&mut world, &mut ticks, 5);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);
}

// ── Distributeur / goutteur ──────────────────────────────────────────────────

/// Front montant : `triggered` passe à vrai et le tick de distribution est
/// planifié à **4 ticks** ; le tick échu appelle `dispense`. Un second front
/// montant (après retombée) redistribue ; le signal maintenu ne redistribue
/// pas.
#[test]
fn distributeur_front_montant_planifie_4_ticks_et_distribue() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (2, 0, 2);
    place(&mut world, &mut ticks, pos, dispenser("dispenser", "east"));
    place(&mut world, &mut ticks, (1, 0, 2), floor_lever());
    world.scheduled.clear();
    world.dispensed.clear();

    // Front montant : triggered + tick 4.
    toggle_lever(&mut world, &mut ticks, (1, 0, 2));
    assert_eq!(prop_of(&world, pos, "triggered"), Some("true"));
    assert!(
        scheduled_with(&world, pos, 4),
        "tick planifié à 4 ticks ({:?})",
        world.scheduled
    );
    assert!(world.dispensed.is_empty(), "pas encore distribué");
    run(&mut world, &mut ticks, 3);
    assert!(world.dispensed.is_empty(), "3 ticks : pas encore");
    run(&mut world, &mut ticks, 1);
    assert_eq!(world.dispensed, vec![pos], "distribution au 4e tick");

    // Signal maintenu : pas de nouvelle distribution.
    world.scheduled.clear();
    run(&mut world, &mut ticks, 10);
    assert_eq!(
        world.dispensed.len(),
        1,
        "signal maintenu : une seule distribution"
    );
    assert_eq!(prop_of(&world, pos, "triggered"), Some("true"));

    // Front descendant : triggered retombe (pas de tick).
    toggle_lever(&mut world, &mut ticks, (1, 0, 2));
    assert_eq!(prop_of(&world, pos, "triggered"), Some("false"));
    run(&mut world, &mut ticks, 4);
    assert_eq!(world.dispensed.len(), 1);

    // Nouveau front montant : redistribue.
    toggle_lever(&mut world, &mut ticks, (1, 0, 2));
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        world.dispensed.len(),
        2,
        "un front montant = une distribution"
    );
}

/// Le goutteur suit le même déclenchement ; un signal **au-dessus** du bloc
/// suffit (`hasNeighborSignal(pos.above())`).
#[test]
fn goutteur_declenche_aussi_par_le_dessus() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (4, 0, 4);
    place(&mut world, &mut ticks, pos, dispenser("dropper", "down"));
    place(&mut world, &mut ticks, (4, 2, 4), st("redstone_block", &[]));
    world.scheduled.clear();
    world.dispensed.clear();

    // Le bloc de redstone est posé **au-dessus de la case au-dessus** : il
    // alimente la case (4,1,4), pas le goutteur — donc pas de déclenchement.
    run(&mut world, &mut ticks, 4);
    assert!(
        world.dispensed.is_empty(),
        "signal hors du voisinage direct"
    );

    // Bloc de redstone **directement au-dessus** du goutteur : déclenche.
    place(&mut world, &mut ticks, (4, 1, 4), st("redstone_block", &[]));
    assert_eq!(prop_of(&world, pos, "triggered"), Some("true"));
    assert!(scheduled_with(&world, pos, 4));
    run(&mut world, &mut ticks, 4);
    assert_eq!(world.dispensed, vec![pos], "déclenché par le dessus");
}

// ── TNT ──────────────────────────────────────────────────────────────────────

/// TNT : le signal redstone l'amorce (`ignite_tnt`) et retire le bloc
/// (`TntBlock.neighborChanged` → `removeBlock`).
#[test]
fn tnt_explose_au_signal_redstone() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (6, 0, 6);
    place(
        &mut world,
        &mut ticks,
        pos,
        st("tnt", &[("unstable", "false")]),
    );
    world.ignited.clear();
    place(&mut world, &mut ticks, (5, 0, 6), st("redstone_block", &[]));
    assert_eq!(world.ignited, vec![pos], "TNT amorcé");
    assert_eq!(block_at(&world, pos), 0, "le bloc TNT est retiré");

    // Sans signal : rien.
    let pos2 = (8, 0, 6);
    place(
        &mut world,
        &mut ticks,
        pos2,
        st("tnt", &[("unstable", "false")]),
    );
    world.ignited.clear();
    place(&mut world, &mut ticks, (8, 0, 8), stone());
    run(&mut world, &mut ticks, 5);
    assert!(world.ignited.is_empty(), "pas de signal : pas d'amorçage");
    assert_eq!(
        block_at(&world, pos2),
        id_of("tnt").unwrap(),
        "le TNT reste posé"
    );
}

// ── Détecteur de lumière du jour ────────────────────────────────────────────

#[test]
fn detecteur_lumiere_formule_vanilla() {
    // Ciel plein, zénith : 15.
    assert_eq!(daylight_power(15, 0, 0.0, false), 15);
    // Minuit (angle PI) : 0.
    assert_eq!(daylight_power(15, 0, std::f32::consts::PI, false), 0);
    // Ciel partiel : la puissance suit la lumière du ciel.
    assert_eq!(daylight_power(7, 0, 0.0, false), 7);
    // Assombrissement (pluie/orage) soustrait.
    assert_eq!(daylight_power(15, 5, 0.0, false), 10);
    // Inversé : 15 - (sky - darken), sans cosinus.
    assert_eq!(daylight_power(0, 0, std::f32::consts::PI, true), 15);
    assert_eq!(daylight_power(15, 0, 0.0, true), 0);
    assert_eq!(daylight_power(15, 5, 0.0, true), 5);
    // Angle intermédiaire : décroissance progressive.
    let p = daylight_power(15, 0, std::f32::consts::FRAC_PI_2, false);
    assert!(p < 15, "soleil bas : puissance réduite ({p})");
}

#[test]
fn detecteur_lumiere_suit_le_ciel_et_linversion() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (0, 0, 0);
    place(&mut world, &mut ticks, pos, daylight(false, 0));
    // Pose : recalcul immédiat, plein jour.
    assert_eq!(prop_of(&world, pos, "power"), Some("15"));

    // Nuit (sky light 0) : le tick de 20 rafraîchit.
    world.sky_light = 0;
    run(&mut world, &mut ticks, 20);
    assert_eq!(prop_of(&world, pos, "power"), Some("0"));

    // Inversion : un ciel noir donne 15.
    assert!(cycle_inverted(&mut world, &mut ticks, pos));
    assert_eq!(prop_of(&world, pos, "inverted"), Some("true"));
    assert_eq!(prop_of(&world, pos, "power"), Some("15"));

    // Plein jour inversé : 0.
    world.sky_light = 15;
    run(&mut world, &mut ticks, 20);
    assert_eq!(prop_of(&world, pos, "power"), Some("0"));

    // La sortie est faible dans toutes les directions.
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 0);
    world.sky_light = 0;
    run(&mut world, &mut ticks, 20);
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 15);
}

#[test]
fn detecteur_lumiere_alimente_une_poudre() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    world.sky_light = 0; // nuit
    let detector = (20, 0, 20);
    place(&mut world, &mut ticks, detector, daylight(true, 0));
    place(&mut world, &mut ticks, (21, 0, 20), wire(0));
    // Inversé (ciel noir) : la poudre reçoit 15.
    assert_eq!(prop_of(&world, (21, 0, 20), "power"), Some("15"));
    assert_eq!(power_at(&world, (21, 0, 20)), 15);
}

// ── Bloc cible ───────────────────────────────────────────────────────────────

#[test]
fn cible_puissance_selon_impact() {
    // Centre = 15, bord = 1, jamais 0.
    assert_eq!(target_hit_power(Dir::Up, (0.5, 0.5, 0.5)), 15);
    assert_eq!(target_hit_power(Dir::Up, (0.75, 0.5, 0.5)), 8);
    assert_eq!(target_hit_power(Dir::Up, (0.99, 0.5, 0.5)), 1);
    assert_eq!(target_hit_power(Dir::Up, (0.0, 0.5, 0.0)), 1);
    // Faces latérales : l'axe ignoré change.
    assert_eq!(target_hit_power(Dir::North, (0.5, 0.5, 0.9)), 15);
    assert_eq!(target_hit_power(Dir::East, (0.9, 0.5, 0.5)), 15);
}

#[test]
fn cible_impulsion_puis_retombee() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (1, 0, 1);
    place(&mut world, &mut ticks, pos, target(0));
    let power = on_projectile_hit(
        &mut world,
        &mut ticks,
        pos,
        TargetHit::new(Dir::Up, (0.5, 0.5, 0.5)),
        true,
    );
    assert_eq!(power, 15);
    assert_eq!(prop_of(&world, pos, "power"), Some("15"));
    assert_eq!(power::weak_power(&world, pos, Dir::South, true), 15);

    // Un second impact pendant la décroissance ne relance pas le compte.
    on_projectile_hit(
        &mut world,
        &mut ticks,
        pos,
        TargetHit::new(Dir::Up, (0.99, 0.5, 0.5)),
        true,
    );
    assert_eq!(
        prop_of(&world, pos, "power"),
        Some("15"),
        "premier impact gagne"
    );

    run(&mut world, &mut ticks, 19);
    assert_eq!(prop_of(&world, pos, "power"), Some("15"), "20 ticks flèche");
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, pos, "power"), Some("0"));

    // Autre projectile : 8 ticks.
    on_projectile_hit(
        &mut world,
        &mut ticks,
        pos,
        TargetHit::new(Dir::Up, (0.5, 0.5, 0.5)),
        false,
    );
    run(&mut world, &mut ticks, 7);
    assert_eq!(prop_of(&world, pos, "power"), Some("15"));
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, pos, "power"), Some("0"));
}

// ── Bloc de note ─────────────────────────────────────────────────────────────

#[test]
fn note_front_montant_et_instrument_du_dessous() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (3, 0, 3);
    place(&mut world, &mut ticks, pos, note_block("harp", 5, false));
    place(&mut world, &mut ticks, (3, -1, 3), stone());
    place(&mut world, &mut ticks, (4, 0, 3), floor_lever());
    // Instrument recalculé d'après le bloc du dessous.
    assert_eq!(prop_of(&world, pos, "instrument"), Some("basedrum"));
    assert!(world.notes.is_empty(), "levier au repos");

    toggle_lever(&mut world, &mut ticks, (4, 0, 3));
    assert_eq!(
        world.notes,
        vec![(pos, "basedrum", 5u8)],
        "front montant = une note"
    );
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));

    // Toujours alimenté : pas de nouvelle note.
    on_neighbor_changed(&mut world, &mut ticks, pos);
    assert_eq!(world.notes.len(), 1);

    // Front descendant puis montant : rejoue.
    toggle_lever(&mut world, &mut ticks, (4, 0, 3));
    toggle_lever(&mut world, &mut ticks, (4, 0, 3));
    assert_eq!(world.notes.len(), 2);
}

#[test]
fn note_instruments_par_famille() {
    assert_eq!(note::instrument_of_name("stone"), "basedrum");
    assert_eq!(note::instrument_of_name("oak_planks"), "bass");
    assert_eq!(note::instrument_of_name("sand"), "snare");
    assert_eq!(note::instrument_of_name("glass"), "hat");
    assert_eq!(note::instrument_of_name("white_wool"), "guitar");
    assert_eq!(note::instrument_of_name("gold_block"), "bell");
    assert_eq!(note::instrument_of_name("soul_sand"), "cow_bell");
    assert_eq!(note::instrument_of_name("pumpkin"), "didgeridoo");
    assert_eq!(note::instrument_of_name("skeleton_skull"), "skeleton");
    assert_eq!(note::instrument_of_name("player_head"), "custom_head");
    assert_eq!(note::instrument_of_name("dirt"), "harp");
    assert!(note::pitch(12) == 1.0);
    assert!(note::pitch(0) < 1.0);
}

// ── Rails ────────────────────────────────────────────────────────────────────

#[test]
fn rail_propulse_propage_sur_huit_blocs() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    // Ligne est-ouest x = 2..=10 (8 blocs après la source).
    for x in 2..=11 {
        support_below(&mut world, (x, 0, 0));
    }
    for x in 2..=10 {
        place(
            &mut world,
            &mut ticks,
            (x, 0, 0),
            rail("powered_rail", "east_west", false),
        );
    }
    place(
        &mut world,
        &mut ticks,
        (11, 0, 0),
        rail("powered_rail", "east_west", false),
    );
    // Source adjacente au premier rail.
    place(&mut world, &mut ticks, (1, 0, 0), st("redstone_block", &[]));

    for x in 2..=10 {
        assert!(powered_rail_at(&world, (x, 0, 0)), "rail propulsé à x={x}");
    }
    assert!(
        !powered_rail_at(&world, (11, 0, 0)),
        "portée de 8 blocs : le 9e rail reste éteint"
    );
}

#[test]
fn rail_detecteur_wagonnet_et_decroissance() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (2, 0, 4);
    support_below(&mut world, pos);
    place(
        &mut world,
        &mut ticks,
        pos,
        rail("detector_rail", "east_west", false),
    );
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 0);

    // Wagonnet présent : front montant immédiat.
    world.minecarts.insert(pos, MinecartKind::Normal);
    assert!(on_minecart_pass(
        &mut world,
        &mut ticks,
        pos,
        MinecartKind::Normal
    ));
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 15);
    // Fort vers le bas uniquement.
    assert_eq!(power::strong_power(&world, pos, Dir::Up, true), 15);
    assert_eq!(power::strong_power(&world, pos, Dir::North, true), 0);

    // Toujours présent après 20 ticks : reste allumé.
    run(&mut world, &mut ticks, 20);
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));

    // Départ : retombée au prochain contrôle.
    world.minecarts.remove(&pos);
    run(&mut world, &mut ticks, 20);
    assert_eq!(prop_of(&world, pos, "powered"), Some("false"));
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 0);
}

#[test]
fn rail_activateur_alimente_active_le_wagonnet() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (4, 0, 6);
    support_below(&mut world, pos);
    place(
        &mut world,
        &mut ticks,
        pos,
        rail("activator_rail", "east_west", false),
    );
    assert!(!on_minecart_pass(
        &mut world,
        &mut ticks,
        pos,
        MinecartKind::Tnt
    ));
    assert!(world.activated.is_empty(), "rail non alimenté");

    place(&mut world, &mut ticks, (5, 0, 6), st("redstone_block", &[]));
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));
    assert!(on_minecart_pass(
        &mut world,
        &mut ticks,
        pos,
        MinecartKind::Tnt
    ));
    assert_eq!(world.activated, vec![(pos, MinecartKind::Tnt)]);
}

#[test]
fn rail_activateur_ne_propage_pas() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    for x in 2..=4 {
        support_below(&mut world, (x, 0, 8));
        place(
            &mut world,
            &mut ticks,
            (x, 0, 8),
            rail("activator_rail", "east_west", false),
        );
    }
    place(&mut world, &mut ticks, (1, 0, 8), st("redstone_block", &[]));
    assert_eq!(prop_of(&world, (2, 0, 8), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (3, 0, 8), "powered"), Some("false"));
}

#[test]
fn rail_simple_courbe_au_carrefour_et_propage_la_forme() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let a = (0, 0, 0);
    let b = (0, 0, 1);
    let c = (1, 0, 1);
    for pos in [a, b, c] {
        support_below(&mut world, pos);
    }
    place(&mut world, &mut ticks, a, rail("rail", "north_south", false));
    place(&mut world, &mut ticks, b, rail("rail", "north_south", false));
    assert_eq!(prop_of(&world, a, "shape"), Some("north_south"));
    assert_eq!(prop_of(&world, b, "shape"), Some("north_south"));

    // Troisième rail à l'est de B : C devient est-ouest et B se courbe en
    // north_east (connexions nord A et est C), comme `RailState.place`.
    place(&mut world, &mut ticks, c, rail("rail", "north_south", false));
    assert_eq!(prop_of(&world, c, "shape"), Some("east_west"));
    assert_eq!(prop_of(&world, b, "shape"), Some("north_east"));
    assert_eq!(prop_of(&world, a, "shape"), Some("north_south"));
}

#[test]
fn rail_pente_ascendante_et_destruction_sans_support() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let a = (0, 0, 0);
    let b = (0, 0, 1);
    let upper = (0, 1, 2);
    for pos in [a, b] {
        support_below(&mut world, pos);
    }
    // Le rail supérieur repose sur un bloc plein en (0, 0, 2), qui sert aussi
    // de support à la pente ascendante de B (`shouldBeRemoved`).
    world.set_state((0, 0, 2), st("stone", &[]));
    place(&mut world, &mut ticks, a, rail("rail", "north_south", false));
    place(&mut world, &mut ticks, b, rail("rail", "north_south", false));
    place(&mut world, &mut ticks, upper, rail("rail", "north_south", false));
    assert_eq!(prop_of(&world, b, "shape"), Some("ascending_south"));
    assert_eq!(prop_of(&world, upper, "shape"), Some("north_south"));

    // Retrait du support sous B : le voisinage est notifié, B est détruit et
    // son butin est mis en file (`dropResources`).
    let b_state = world.get_state(b);
    world.set_state((0, -1, 1), 0);
    on_neighbor_changed(&mut world, &mut ticks, (0, -1, 1));
    assert_eq!(world.get_state(b), 0, "rail sans support retiré");
    assert!(
        world.piston_drops.contains(&(b, b_state)),
        "butin du rail détruit : {:?}",
        world.piston_drops
    );
}

#[test]
fn rails_propulses_se_alignent_sur_leur_axe_place() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let a = (2, 0, 0);
    let b = (2, 0, 1);
    support_below(&mut world, a);
    support_below(&mut world, b);
    // Isolé : la forme de pose (`east_west`) est conservée ; dès qu'un second
    // rail droit apparaît au sud, les deux s'alignent north_south (connexion
    // propageant la forme d'un rail droit vers son voisin).
    place(&mut world, &mut ticks, a, rail("powered_rail", "east_west", false));
    assert_eq!(prop_of(&world, a, "shape"), Some("east_west"));
    place(&mut world, &mut ticks, b, rail("powered_rail", "north_south", false));
    assert_eq!(prop_of(&world, a, "shape"), Some("north_south"));
    assert_eq!(prop_of(&world, b, "shape"), Some("north_south"));
}

// ── Cloche, paratonnerre, jukebox ───────────────────────────────────────────

#[test]
fn cloche_sonne_au_front_montant_seulement() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (6, 0, 0);
    place(&mut world, &mut ticks, pos, bell(false));
    place(&mut world, &mut ticks, (7, 0, 0), st("redstone_block", &[]));
    assert_eq!(world.bells, vec![pos]);
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));

    // Toujours alimentée : pas de nouveau son.
    on_neighbor_changed(&mut world, &mut ticks, pos);
    assert_eq!(world.bells.len(), 1);

    // Retrait puis ré-alimentation : nouveau front.
    world.set_state((7, 0, 0), air());
    on_neighbor_changed(&mut world, &mut ticks, (7, 0, 0));
    assert_eq!(prop_of(&world, pos, "powered"), Some("false"));
    place(&mut world, &mut ticks, (7, 0, 0), st("redstone_block", &[]));
    assert_eq!(world.bells.len(), 2);
}

#[test]
fn paratonnerre_impulsion_huit_ticks() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (8, 0, 0);
    place(&mut world, &mut ticks, pos, lightning_rod(false));
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 0);
    assert!(lightning_strike(&mut world, &mut ticks, pos));
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 15);
    // Fort vers `facing` (up) uniquement.
    assert_eq!(power::strong_power(&world, pos, Dir::Up, true), 15);
    run(&mut world, &mut ticks, 7);
    assert_eq!(prop_of(&world, pos, "powered"), Some("true"));
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, pos, "powered"), Some("false"));
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 0);
}

#[test]
fn jukebox_emet_15_si_disque() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (9, 0, 0);
    place(
        &mut world,
        &mut ticks,
        pos,
        st("jukebox", &[("has_record", "true")]),
    );
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 15);
    place(
        &mut world,
        &mut ticks,
        pos,
        st("jukebox", &[("has_record", "false")]),
    );
    assert_eq!(power::weak_power(&world, pos, Dir::North, true), 0);
}

#[test]
fn rail_detecteur_sortie_analogique_wagonnet() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (2, 0, 10);
    support_below(&mut world, pos);
    place(
        &mut world,
        &mut ticks,
        pos,
        rail("detector_rail", "north_south", false),
    );
    world.minecarts.insert(pos, MinecartKind::Hopper);
    world.minecart_output.insert(pos, 9);
    assert!(on_minecart_pass(
        &mut world,
        &mut ticks,
        pos,
        MinecartKind::Hopper
    ));
    assert_eq!(rail::detector_analog_output(&world, pos), Some(9));
    // Après le départ du wagonnet et la décroissance : aucune sortie.
    world.minecarts.remove(&pos);
    run(&mut world, &mut ticks, 20);
    assert_eq!(rail::detector_analog_output(&world, pos), None);
}

#[test]
fn cible_et_paratonnerre_poses_alimentes_retombent() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    // Pose d'une cible déjà `power` sans décroissance : Vanilla la remet à 0.
    place(&mut world, &mut ticks, (0, 4, 0), target(12));
    assert_eq!(prop_of(&world, (0, 4, 0), "power"), Some("0"));
    // Même règle pour un paratonnerre `powered` chargé sans tick.
    place(&mut world, &mut ticks, (1, 4, 0), lightning_rod(true));
    assert_eq!(prop_of(&world, (1, 4, 0), "powered"), Some("false"));
}

/// `TargetBlock.onPlace`/`LightningRodBlock.onPlace` ne sont **pas** des
/// comportements de voisinage : un bloc adjacent modifié ne remet pas la
/// puissance/sortie à zéro (Vanilla n'a pas de `neighborChanged` pour ces
/// remises à zéro).
#[test]
fn cible_et_paratonnerre_ne_retombent_pas_sur_un_voisin() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let target_pos = (4, 4, 0);
    let rod_pos = (5, 4, 0);
    // États posés directement (pas via `place`, qui simule l'onPlace).
    world.set_state(target_pos, target(12));
    world.set_state(rod_pos, lightning_rod(true));
    on_neighbor_changed(&mut world, &mut ticks, (4, 5, 0));
    on_neighbor_changed(&mut world, &mut ticks, (5, 5, 0));
    assert_eq!(
        prop_of(&world, target_pos, "power"),
        Some("12"),
        "un voisin ne remet pas la cible à 0"
    );
    assert_eq!(
        prop_of(&world, rod_pos, "powered"),
        Some("true"),
        "un voisin n'éteint pas le paratonnerre"
    );
}

// ── Blocs ouvrables : portes / trappes / portillons ──────────────────────────

fn door_state(name: &str, half: &str, open: bool, powered: bool) -> u16 {
    st(
        name,
        &[
            ("facing", "north"),
            ("half", half),
            ("hinge", "left"),
            ("open", if open { "true" } else { "false" }),
            ("powered", if powered { "true" } else { "false" }),
        ],
    )
}

fn trapdoor_state(name: &str, open: bool, powered: bool) -> u16 {
    st(
        name,
        &[
            ("facing", "north"),
            ("half", "bottom"),
            ("open", if open { "true" } else { "false" }),
            ("powered", if powered { "true" } else { "false" }),
            ("waterlogged", "false"),
        ],
    )
}

fn fence_gate_state(open: bool, powered: bool) -> u16 {
    st(
        "oak_fence_gate",
        &[
            ("facing", "north"),
            ("in_wall", "false"),
            ("open", if open { "true" } else { "false" }),
            ("powered", if powered { "true" } else { "false" }),
        ],
    )
}

/// Porte bois : le signal ouvre les **deux moitiés** (`open`/`powered`), la
/// coupure les referme. Une porte en fer réagit aussi au signal mais refuse
/// l'ouverture à la main.
#[test]
fn porte_redstone_ouvre_les_deux_moities_et_le_fer_refuse_la_main() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        door_state("oak_door", "lower", false, false),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 1, 0),
        door_state("oak_door", "upper", false, false),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    assert_eq!(prop_of(&world, (0, 0, 0), "open"), Some("true"));
    assert_eq!(prop_of(&world, (0, 1, 0), "open"), Some("true"));
    assert_eq!(prop_of(&world, (0, 1, 0), "powered"), Some("true"));

    // Retrait de l'alimentation : les deux moitiés se referment.
    place(&mut world, &mut ticks, (0, 0, -1), st("air", &[]));
    assert_eq!(prop_of(&world, (0, 0, 0), "open"), Some("false"));
    assert_eq!(prop_of(&world, (0, 1, 0), "open"), Some("false"));

    // Porte bois à la main : bascule sans alimentation.
    assert!(use_openable(&mut world, &mut ticks, (0, 0, 0)));
    assert_eq!(prop_of(&world, (0, 0, 0), "open"), Some("true"));
    assert_eq!(prop_of(&world, (0, 1, 0), "open"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));

    // Porte en fer : aucune interaction à la main, mais le signal l'ouvre.
    let iron = (2, 0, 0);
    place(
        &mut world,
        &mut ticks,
        iron,
        door_state("iron_door", "lower", false, false),
    );
    place(
        &mut world,
        &mut ticks,
        (2, 1, 0),
        door_state("iron_door", "upper", false, false),
    );
    assert!(!use_openable(&mut world, &mut ticks, iron));
    assert_eq!(prop_of(&world, iron, "open"), Some("false"));
    place(
        &mut world,
        &mut ticks,
        (2, 0, -1),
        st("redstone_block", &[]),
    );
    assert_eq!(prop_of(&world, iron, "open"), Some("true"));
    assert_eq!(prop_of(&world, (2, 1, 0), "open"), Some("true"));
}

/// Trappe et portillon : `open = powered = signal` ; le fer de la trappe
/// refuse la main, le portillon bois bascule.
#[test]
fn trappe_et_portillon_suivent_le_signal() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let trap = (0, 0, 0);
    place(
        &mut world,
        &mut ticks,
        trap,
        trapdoor_state("oak_trapdoor", false, false),
    );
    place(&mut world, &mut ticks, (0, 0, 1), st("redstone_block", &[]));
    assert_eq!(prop_of(&world, trap, "open"), Some("true"));
    assert_eq!(prop_of(&world, trap, "powered"), Some("true"));
    place(&mut world, &mut ticks, (0, 0, 1), st("air", &[]));
    assert_eq!(prop_of(&world, trap, "open"), Some("false"));

    let gate = (4, 0, 0);
    place(&mut world, &mut ticks, gate, fence_gate_state(false, false));
    place(&mut world, &mut ticks, (4, 0, 1), st("redstone_block", &[]));
    assert_eq!(prop_of(&world, gate, "open"), Some("true"));
    place(&mut world, &mut ticks, (4, 0, 1), st("air", &[]));
    assert_eq!(prop_of(&world, gate, "open"), Some("false"));
    assert!(use_openable(&mut world, &mut ticks, gate));
    assert_eq!(prop_of(&world, gate, "open"), Some("true"));

    // Trappe en fer : main refusée.
    let iron_trap = (0, 4, 0);
    place(
        &mut world,
        &mut ticks,
        iron_trap,
        trapdoor_state("iron_trapdoor", false, false),
    );
    assert!(!use_openable(&mut world, &mut ticks, iron_trap));
    assert_eq!(prop_of(&world, iron_trap, "open"), Some("false"));
}

// ── Fil de déclenchement ─────────────────────────────────────────────────────

fn hook_state(facing: &str) -> u16 {
    st(
        "tripwire_hook",
        &[
            ("facing", facing),
            ("attached", "false"),
            ("powered", "false"),
        ],
    )
}

fn tripwire_state() -> u16 {
    st(
        "tripwire",
        &[
            ("attached", "false"),
            ("disarmed", "false"),
            ("east", "false"),
            ("north", "false"),
            ("powered", "false"),
            ("south", "false"),
            ("west", "false"),
        ],
    )
}

fn build_tripwire(world: &mut Grid, ticks: &mut RedstoneTicks) {
    place(world, ticks, (0, 0, 0), hook_state("east"));
    for x in 1..=3 {
        place(world, ticks, (x, 0, 0), tripwire_state());
    }
    place(world, ticks, (4, 0, 0), hook_state("west"));
}

/// Chaîne de 4 fils : les connexions est/ouest sont posées, les deux crochets
/// sont `attached` ; un passage d'entité alimente les crochets 10 ticks.
#[test]
fn tripwire_connexion_et_impulsion_10_ticks() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    build_tripwire(&mut world, &mut ticks);
    assert_eq!(prop_of(&world, (1, 0, 0), "east"), Some("true"));
    assert_eq!(prop_of(&world, (1, 0, 0), "west"), Some("true"));
    assert_eq!(prop_of(&world, (3, 0, 0), "east"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "attached"), Some("true"));
    assert_eq!(prop_of(&world, (4, 0, 0), "attached"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));

    assert!(on_entity_cross(&mut world, &mut ticks, (2, 0, 0)));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (4, 0, 0), "powered"), Some("true"));
    assert_eq!(
        power_at(&world, (0, 1, 0)),
        15,
        "crochet : 15 faible dans toutes les directions"
    );

    // Sans entité re-vérifiée par `entity_on_tripwire` (Grid : false), le
    // fil retombe après 10 ticks et les crochets aussi.
    run(&mut world, &mut ticks, 10);
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (4, 0, 0), "powered"), Some("false"));
    assert_eq!(power_at(&world, (0, 1, 0)), 0);
}

/// Cisailles : `disarmed=true` ; le fil peut encore être sous tension mais les
/// crochets n'émettent plus.
#[test]
fn tripwire_desarme_aux_cisailles() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    build_tripwire(&mut world, &mut ticks);
    assert!(disarm_tripwire(&mut world, &mut ticks, (2, 0, 0)));
    assert_eq!(prop_of(&world, (2, 0, 0), "disarmed"), Some("true"));
    assert!(on_entity_cross(&mut world, &mut ticks, (2, 0, 0)));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("true"));
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "un fil désarmé ne fait pas émettre le crochet"
    );
    assert_eq!(power_at(&world, (0, 1, 0)), 0);
}

// ── Composteur / chaudron : sortie analogique ─────────────────────────────────

/// `hasAnalogOutputSignal` : le comparateur lit directement `level` du
/// composteur et le niveau du chaudron (3 pour la lave, 0 pour le vide).
#[test]
fn comparateur_lit_composteur_et_chaudron() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("composter", &[("level", "5")]),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        comparator("east", "compare"),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 5, "composteur niveau 5");

    // Chaudron d'eau niveau 2.
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("water_cauldron", &[("level", "2")]),
    );
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 2, "chaudron d'eau niveau 2");

    // Chaudron de lave : 3.
    place(&mut world, &mut ticks, (1, 0, 0), st("lava_cauldron", &[]));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 3, "lave = 3");

    // Chaudron vide : 0.
    place(&mut world, &mut ticks, (1, 0, 0), st("cauldron", &[]));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 0, "vide = 0");

    // Ruche / nid : `honey_level` 0..5.
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("beehive", &[("honey_level", "4")]),
    );
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 4, "ruche niveau 4");
}

/// `LecternBlock.getAnalogOutputSignal` : le comparateur lit la page du
/// bureau via `RedstoneWorld::lectern_analog_output` (0 sans livre).
#[test]
fn comparateur_lit_bureau_de_lecture() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let lectern_pos = (1, 0, 0);
    world.lecterns.insert(lectern_pos, 8);
    place(
        &mut world,
        &mut ticks,
        lectern_pos,
        st(
            "lectern",
            &[("facing", "north"), ("has_book", "true"), ("powered", "false")],
        ),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        comparator("east", "compare"),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 8, "page médiane = 8");

    // Changement de page : nouvelle sortie analogique.
    world.lecterns.insert(lectern_pos, 1);
    on_neighbor_changed(&mut world, &mut ticks, lectern_pos);
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 1, "première page = 1");

    // Dernière page = 15.
    world.lecterns.insert(lectern_pos, 15);
    on_neighbor_changed(&mut world, &mut ticks, lectern_pos);
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 15);

    // Bureau vide (`has_book=false`) : sortie 0 même si un signal traîne.
    place(
        &mut world,
        &mut ticks,
        lectern_pos,
        st(
            "lectern",
            &[("facing", "north"), ("has_book", "false"), ("powered", "false")],
        ),
    );
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);
}

/// `ComparatorBlock.getItemFrame` / `ItemFrame.getAnalogOutput` : derrière un
/// bloc plein, le comparateur lit un cadre d'objet de même direction
/// (`rotation % 8 + 1`, 0 si vide) ; une direction différente ou aucun cadre
/// ne donne rien.
#[test]
fn comparateur_lit_cadre_objet_derriere_un_bloc() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    // Comparateur en (0,0,0) facing=east → devant (1,0,0) pierre → au-delà
    // (2,0,0) : cadre d'objet de direction East.
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("stone", &[]),
    );
    place(&mut world, &mut ticks, (0, 0, 0), comparator("east", "compare"));
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    let frame_pos = (2, 0, 0);

    // Cadre absent : 0.
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);

    // Cadre plein rotation 3 → 3 % 8 + 1 = 4. Le comparateur est derrière le
    // bloc plein : `neighbor_changed` le notifie comme
    // `updateNeighbourForOutputSignal` (source = cadre).
    world.item_frames.insert((frame_pos, Dir::East), 4);
    neighbor_changed(&mut world, &mut ticks, (0, 0, 0), frame_pos);
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 4);

    // Rotation 7 → 8 (maximum d'un cadre).
    world.item_frames.insert((frame_pos, Dir::East), 8);
    neighbor_changed(&mut world, &mut ticks, (0, 0, 0), frame_pos);
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 8);

    // Mauvaise direction : le cadre n'est pas vu (`getDirection() == facing`).
    world.item_frames.insert((frame_pos, Dir::East), 8);
    world.item_frames.insert((frame_pos, Dir::West), 7);
    neighbor_changed(&mut world, &mut ticks, (0, 0, 0), frame_pos);
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 8);

    // Cadre vide : sortie 0 lue (elle remplace le signal direct éventuel).
    world.item_frames.insert((frame_pos, Dir::East), 0);
    neighbor_changed(&mut world, &mut ticks, (0, 0, 0), frame_pos);
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 0);
}

/// `LecternBlock.getSignal` / `getDirectSignal` : 15 faible pendant
/// l'impulsion `powered`, fort vers le bas seulement
/// (`direction == Direction.UP` : récepteur sous le bureau ⇒ `dir == Up`).
#[test]
fn bureau_de_lecture_emet_15_faible_et_fort_vers_le_bas() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (0, 0, 0);
    place(
        &mut world,
        &mut ticks,
        pos,
        st(
            "lectern",
            &[("facing", "north"), ("has_book", "true"), ("powered", "true")],
        ),
    );
    assert_eq!(
        super::power::weak_power(&world, pos, Dir::North, true),
        15,
        "signal faible 15"
    );
    assert_eq!(
        super::power::strong_power(&world, pos, Dir::Up, true),
        15,
        "signal fort vers le bas (récepteur sous le bureau)"
    );
    assert_eq!(
        super::power::strong_power(&world, pos, Dir::Down, true),
        0,
        "pas de signal fort vers le haut"
    );
    assert_eq!(
        super::power::strong_power(&world, pos, Dir::North, true),
        0,
        "pas de signal fort horizontal"
    );
    // Impulsion terminée : plus d'émission.
    place(
        &mut world,
        &mut ticks,
        pos,
        st(
            "lectern",
            &[("facing", "north"), ("has_book", "true"), ("powered", "false")],
        ),
    );
    assert_eq!(
        super::power::weak_power(&world, pos, Dir::North, true),
        0
    );
}

// ── Audit avancé : niveaux, blocs solides, horloges, pistons ─────────────────

/// La poudre monte puis descend une marche : décroissance de 1 par poudre,
/// avec les connexions `up` de Vanilla.
#[test]
fn poudre_etapes_montee_et_descente() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), st("redstone_block", &[]));
    place(&mut world, &mut ticks, (1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (2, 0, 0), stone());
    place(&mut world, &mut ticks, (2, 1, 0), wire(0)); // sur le bloc
    place(&mut world, &mut ticks, (3, 0, 0), wire(0)); // redescend
    place(&mut world, &mut ticks, (4, 0, 0), wire(0));

    assert_eq!(power_at(&world, (1, 0, 0)), 15);
    assert_eq!(power_at(&world, (2, 1, 0)), 14, "montée d'une marche");
    assert_eq!(power_at(&world, (3, 0, 0)), 13, "descente d'une marche");
    assert_eq!(power_at(&world, (4, 0, 0)), 12);
    // Point fixe.
    let before = power_at(&world, (4, 0, 0));
    run(&mut world, &mut ticks, 5);
    assert_eq!(power_at(&world, (4, 0, 0)), before);
}

/// Un bloc plein conduit le signal **fort** (torche dessous), mais une poudre
/// ne traverse pas un bloc seulement **faiblement** alimenté par une autre
/// poudre (règle « weak power » de Vanilla).
#[test]
fn bloc_solide_conduit_le_fort_mais_pas_le_faible_de_la_poudre() {
    setup();
    // (a) Torche sous un bloc plein : le bloc ré-émet 15 vers la poudre.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        st("redstone_torch", &[("lit", "true")]),
    );
    place(&mut world, &mut ticks, (0, 1, 0), stone());
    place(&mut world, &mut ticks, (1, 1, 0), wire(0));
    assert_eq!(power_at(&world, (1, 1, 0)), 15, "fort conduit par le bloc");

    // (b) Poudre → bloc (alimentation faible) → la poudre suivante reste à 0.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), st("redstone_block", &[]));
    place(&mut world, &mut ticks, (1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (2, 0, 0), stone());
    place(&mut world, &mut ticks, (3, 0, 0), wire(0));
    assert_eq!(power_at(&world, (1, 0, 0)), 15);
    assert_eq!(power_at(&world, (2, 0, 0)), 15, "bloc faiblement alimenté");
    assert_eq!(
        power_at(&world, (3, 0, 0)),
        0,
        "pas de transmission à travers un bloc faiblement alimenté"
    );
}

/// Deux chemins qui se rejoignent : la poudre prend le **maximum**, jamais la
/// somme (pas de remontée de puissance).
#[test]
fn poudre_fusion_prend_le_maximum_pas_la_somme() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), st("redstone_block", &[]));
    place(&mut world, &mut ticks, (1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (0, 0, 1), wire(0));
    place(&mut world, &mut ticks, (1, 0, 1), wire(0));
    place(&mut world, &mut ticks, (2, 0, 1), wire(0));
    place(&mut world, &mut ticks, (2, 0, 0), wire(0));

    assert_eq!(power_at(&world, (1, 0, 0)), 15);
    assert_eq!(power_at(&world, (0, 0, 1)), 15);
    assert_eq!(
        power_at(&world, (1, 0, 1)),
        14,
        "deux sources 15 ne s'additionnent pas"
    );
    assert_eq!(
        power_at(&world, (2, 0, 0)),
        14,
        "chemin le plus court gagne"
    );
}

/// Un tick de répéteur déjà planifié est ignoré si la porte est verrouillée
/// entre-temps ; au déverrouillage, la sortie rattrape l'entrée avec son délai.
#[test]
fn repeteur_ne_sort_pas_pendant_un_tick_verrouille() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (-1, 0, 0), floor_lever());
    place(&mut world, &mut ticks, (0, 0, 0), repeater("west", 2));
    place(&mut world, &mut ticks, (0, 0, 2), floor_lever());
    place(&mut world, &mut ticks, (0, 0, 1), repeater("south", 1));

    toggle_lever(&mut world, &mut ticks, (-1, 0, 0));
    toggle_lever(&mut world, &mut ticks, (0, 0, 2));
    run(&mut world, &mut ticks, 2); // le verrou arrive avant l'échéance (4)
    assert_eq!(prop_of(&world, (0, 0, 0), "locked"), Some("true"));
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "tick verrouillé ignoré"
    );

    toggle_lever(&mut world, &mut ticks, (0, 0, 2));
    run(&mut world, &mut ticks, 2); // déverrouillage
    assert_eq!(prop_of(&world, (0, 0, 0), "locked"), Some("false"));
    run(&mut world, &mut ticks, 4); // délai 2 ⇒ 4 ticks
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
}

/// Le répéteur alimente **fortement** le bloc devant sa sortie : la poudre
/// voisine de ce bloc reçoit 15.
#[test]
fn repeteur_alimente_fort_le_bloc_devant() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (1, 0, 0), floor_lever());
    place(&mut world, &mut ticks, (0, 0, 0), repeater("east", 1));
    place(&mut world, &mut ticks, (-1, 0, 0), stone());
    place(&mut world, &mut ticks, (-1, 0, 1), wire(0));

    toggle_lever(&mut world, &mut ticks, (1, 0, 0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
    assert_eq!(
        power_at(&world, (-1, 0, 1)),
        15,
        "bloc de sortie fortement alimenté"
    );
}

/// Les entrées latérales du comparateur ne lisent que les composants de
/// transmission : une torche latérale ne modifie pas la sortie.
#[test]
fn comparateur_ignore_une_torche_laterale() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    world.containers.insert((1, 0, 0), 10);
    place(&mut world, &mut ticks, (1, 0, 0), st("chest", &[]));
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        comparator("east", "compare"),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    place(
        &mut world,
        &mut ticks,
        (0, 0, 1),
        st("redstone_torch", &[("lit", "true")]),
    );
    run(&mut world, &mut ticks, 2);
    assert_eq!(
        power_at(&world, (-1, 0, 0)),
        10,
        "la torche latérale n'est pas une entrée de côté"
    );
}

/// Un observateur posé `powered` sans tick en attente revient immédiatement au
/// repos (`ObserverBlock.onPlace`), au lieu d'émettre 15 indéfiniment.
#[test]
fn observateur_powered_pose_sans_tick_revient_au_repos() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        st("observer", &[("facing", "east"), ("powered", "true")]),
    );
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "remis au repos"
    );
    assert_eq!(power_at(&world, (-1, 0, 0)), 0, "sortie retombée");
}

/// Un changement du bloc observé pendant l'impulsion ne redémarre pas le
/// minuteur : l'impulsion dure bien 2 ticks.
#[test]
fn observateur_ignore_les_changements_pendant_limpulsion() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        st("observer", &[("facing", "east"), ("powered", "false")]),
    );
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (1, 0, 0), stone());
    run(&mut world, &mut ticks, 5);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));

    world.set_state((1, 0, 0), st("dirt", &[]));
    on_neighbor_changed(&mut world, &mut ticks, (1, 0, 0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));

    // Nouveau changement pendant l'impulsion : ignoré.
    world.set_state((1, 0, 0), st("sand", &[]));
    on_neighbor_changed(&mut world, &mut ticks, (1, 0, 0));
    run(&mut world, &mut ticks, 1);
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
    run(&mut world, &mut ticks, 1);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("false"),
        "fin de l'impulsion inchangée"
    );
}

// ── Piston : limite, destruction, non-poussables, notifications ─────────────

/// Exactement 12 blocs poussés : accepté (le 13e est refusé, cf. test
/// historique).
#[test]
fn piston_pousse_exactement_douze_blocs() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    for x in 1..=12 {
        place(&mut world, &mut ticks, (x, 0, 0), stone());
    }
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::PistonHead);
    assert_eq!(
        block_at(&world, (13, 0, 0)),
        id_of("stone").unwrap(),
        "12e bloc déplacé"
    );
}

/// Les blocs `DESTROY` (plante) sont détruits ; la ligne s'arrête et les blocs
/// au-delà ne bougent pas.
#[test]
fn piston_detruit_la_plante_et_arrete_la_ligne() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(&mut world, &mut ticks, (1, 0, 0), st("grass", &[]));
    place(&mut world, &mut ticks, (2, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::PistonHead);
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("stone").unwrap());
}

/// Le piston collant ne tire ni les blocs `DESTROY` ni les non-poussables :
/// ils restent en place, seule la tête est retirée.
#[test]
fn piston_collant_ne_ramene_pas_les_blocs_non_tirables() {
    for (block, name) in [("grass", "plante"), ("obsidian", "obsidienne")] {
        setup();
        let mut world = Grid::default();
        let mut ticks = RedstoneTicks::new();
        place(
            &mut world,
            &mut ticks,
            (0, 0, 0),
            piston("sticky_piston", "east"),
        );
        place(&mut world, &mut ticks, (1, 0, 0), stone());
        place(
            &mut world,
            &mut ticks,
            (0, 0, -1),
            st("redstone_block", &[]),
        );
        run(&mut world, &mut ticks, 4);
        assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
        assert_eq!(block_at(&world, (2, 0, 0)), id_of("stone").unwrap());

        // Le bloc poussé est remplacé sur place par un bloc non tirable.
        world.set_state((2, 0, 0), st(block, &[]));
        on_neighbor_changed(&mut world, &mut ticks, (2, 0, 0));
        place(&mut world, &mut ticks, (0, 0, -1), air());
        run(&mut world, &mut ticks, 2);
        run(&mut world, &mut ticks, 2);

        assert_eq!(
            prop_of(&world, (0, 0, 0), "extended"),
            Some("false"),
            "{name}"
        );
        assert_eq!(
            block_at(&world, (2, 0, 0)),
            id_of(block).unwrap(),
            "{name} reste en place"
        );
        assert_eq!(block_at(&world, (1, 0, 0)), 0, "{name} : tête retirée");
    }
}

/// Le déplacement d'un bloc de redstone par le piston met à jour les
/// mécanismes voisins de l'ancienne et de la nouvelle case.
#[test]
fn piston_deplace_un_bloc_et_met_a_jour_les_voisins() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(&mut world, &mut ticks, (0, 0, -1), floor_lever());
    place(&mut world, &mut ticks, (1, 0, 1), lamp(false));
    place(&mut world, &mut ticks, (2, 0, 1), lamp(false));
    place(&mut world, &mut ticks, (1, 0, 0), st("redstone_block", &[]));
    assert_eq!(
        prop_of(&world, (1, 0, 1), "lit"),
        Some("true"),
        "bloc de redstone posé devant la lampe"
    );
    // Le levier (derrière le piston) déclenche l'extension : un bloc de
    // redstone placé devant le piston ne l'alimente pas (exception Vanilla).
    toggle_lever(&mut world, &mut ticks, (0, 0, -1));
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(
        block_at(&world, (2, 0, 0)),
        id_of("redstone_block").unwrap(),
        "bloc déplacé"
    );
    // Extinction de lampe différée de 4 ticks (Vanilla).
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (1, 0, 1), "lit"),
        Some("false"),
        "ancienne case : voisin éteint"
    );
    assert_eq!(
        prop_of(&world, (2, 0, 1), "lit"),
        Some("true"),
        "nouvelle case : voisin allumé"
    );
}

/// Un bloc à entité (coffre) refuse la poussée.
#[test]
fn piston_refuse_un_bloc_a_entite() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(&mut world, &mut ticks, (1, 0, 0), st("chest", &[]));
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("false"));
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("chest").unwrap());
}

// ── Piston collant : chaînes slime/miel (`PistonStructureResolver`) ─────────

/// Piston collant : une **chaîne de 3 blocs de slime** est poussée d'un bloc
/// (propagation en ligne `addBlockLine` sur les blocs collants).
#[test]
fn piston_collant_pousse_la_chaine_de_slime() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    for x in 1..=3 {
        place(&mut world, &mut ticks, (x, 0, 0), slime());
    }
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::PistonHead);
    for x in 2..=4 {
        assert_eq!(
            block_at(&world, (x, 0, 0)),
            id_of("slime_block").unwrap(),
            "slime poussé en x={x}"
        );
    }
    assert_eq!(block_at(&world, (5, 0, 0)), 0, "la chaîne fait 3 blocs");
}

/// Rétraction collante : la **chaîne entière** revient (la traction calcule la
/// structure collée avec `PistonStructureResolver`, pas seulement le bloc du
/// devant).
#[test]
fn piston_collant_ramene_la_chaine_de_slime() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    for x in 1..=3 {
        place(&mut world, &mut ticks, (x, 0, 0), slime());
    }
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(block_at(&world, (4, 0, 0)), id_of("slime_block").unwrap());

    // Coupe : toute la chaîne collée revient devant le piston.
    place(&mut world, &mut ticks, (0, 0, -1), air());
    run(&mut world, &mut ticks, 2);
    for x in 1..=3 {
        assert!(
            ticks.is_moving((x, 0, 0)),
            "bloc tiré en mouvement en x={x}"
        );
    }
    assert_eq!(block_at(&world, (4, 0, 0)), 0, "case d'origine libérée");
    run(&mut world, &mut ticks, 2);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("false"));
    for x in 1..=3 {
        assert_eq!(
            block_at(&world, (x, 0, 0)),
            id_of("slime_block").unwrap(),
            "slime ramené en x={x}"
        );
    }
    assert_eq!(block_at(&world, (4, 0, 0)), 0);
    assert_eq!(ticks.moving_len(), 0, "mouvements soldés");
}

/// `PistonStructureResolver.canStickToEachOther` : slime↔slime collent,
/// **slime↔honey non** — le miel derrière un slime n'est pas ramené, un miel
/// latéral à un slime n'est pas entraîné (alors qu'un slime latéral l'est).
#[test]
fn piston_collant_slime_et_miel_ne_se_collent_pas() {
    // Chaîne mixte : seul le slime du devant revient, le miel et le slime
    // restent derrière.
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(&mut world, &mut ticks, (2, 0, 0), honey());
    place(&mut world, &mut ticks, (3, 0, 0), slime());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    // Poussée en ligne : les trois blocs glissent d'une case (la poussée ne
    // dépend pas du collage).
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::PistonHead);
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (3, 0, 0)), id_of("honey_block").unwrap());
    assert_eq!(block_at(&world, (4, 0, 0)), id_of("slime_block").unwrap());

    place(&mut world, &mut ticks, (0, 0, -1), air());
    run(&mut world, &mut ticks, 4);
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (2, 0, 0)), 0, "seul le slime est tiré");
    assert_eq!(
        block_at(&world, (3, 0, 0)),
        id_of("honey_block").unwrap(),
        "le miel ne colle pas au slime"
    );
    assert_eq!(block_at(&world, (4, 0, 0)), id_of("slime_block").unwrap());

    // Branchement latéral : un miel sur le côté d'un slime n'est pas
    // entraîné.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(&mut world, &mut ticks, (1, 1, 0), honey());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::PistonHead);
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(
        block_at(&world, (1, 1, 0)),
        id_of("honey_block").unwrap(),
        "miel latéral : non entraîné"
    );
    assert_eq!(block_at(&world, (2, 1, 0)), 0);

    // À l'inverse, un slime latéral à un slime est entraîné
    // (`addBranchingBlocks`).
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(&mut world, &mut ticks, (1, 1, 0), slime());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(
        block_at(&world, (2, 1, 0)),
        id_of("slime_block").unwrap(),
        "slime latéral : entraîné"
    );
    assert_eq!(block_at(&world, (1, 1, 0)), 0);
}

/// Limite Vanilla `MAX_PUSH_DEPTH = 12` : la structure collée **entière**
/// compte (ligne + blocs ramenés par le branchement) ; le 13e bloc fait
/// échouer toute la poussée.
#[test]
fn piston_collant_limite_12_blocs_avec_branchement() {
    // 11 blocs en ligne + 1 bloc latéral ramené par le slime = 12 : accepté.
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    for x in 1..=10 {
        place(&mut world, &mut ticks, (x, 0, 0), stone());
    }
    place(&mut world, &mut ticks, (11, 0, 0), slime());
    place(&mut world, &mut ticks, (11, 1, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("true"),
        "12 blocs : poussée acceptée"
    );
    assert_eq!(block_at(&world, (11, 1, 0)), 0);
    assert_eq!(block_at(&world, (12, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (12, 1, 0)), id_of("stone").unwrap());

    // Un bloc de plus en ligne (13 au total avec le latéral) : refusé.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    for x in 1..=12 {
        place(&mut world, &mut ticks, (x, 0, 0), stone());
    }
    place(&mut world, &mut ticks, (11, 0, 0), slime());
    place(&mut world, &mut ticks, (11, 1, 0), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("false"),
        "> 12 blocs : refusé"
    );
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("stone").unwrap());
    assert_eq!(block_at(&world, (11, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (11, 1, 0)), id_of("stone").unwrap());
}

/// Bloc obsidien non déplaçable : dans la ligne d'une chaîne collante, il
/// refuse **toute** la poussée (aucun bloc ne bouge).
#[test]
fn piston_collant_obsidien_bloque_la_structure() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(&mut world, &mut ticks, (2, 0, 0), slime());
    place(&mut world, &mut ticks, (3, 0, 0), st("obsidian", &[]));
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("false"),
        "obsidienne : poussée refusée"
    );
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (3, 0, 0)), id_of("obsidian").unwrap());
}

/// Conflit (`isStickyBlock` + collision) : un bloc entraîné par le collage
/// latéral dont la trajectoire rencontre un bloc immobile fait échouer toute
/// la structure — le piston reste **bloqué** (sans le bloc immobile, la même
/// structure se pousse normalement).
#[test]
fn piston_collant_conflit_bloque_le_piston() {
    // (2,0,1) est entraîné par le slime de (2,0,0) ; sa destination est
    // occupée par l'obsidienne : conflit, rien ne bouge.
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(&mut world, &mut ticks, (2, 0, 0), slime());
    place(&mut world, &mut ticks, (2, 0, 1), stone());
    place(&mut world, &mut ticks, (3, 0, 1), st("obsidian", &[]));
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 0, 0), "extended"),
        Some("false"),
        "conflit : piston bloqué"
    );
    assert_eq!(block_at(&world, (1, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (2, 0, 1)), id_of("stone").unwrap());
    assert_eq!(block_at(&world, (3, 0, 1)), id_of("obsidian").unwrap());

    // Même structure sans le bloc immobile : la poussée a lieu, le bloc
    // latéral suit le slime.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(&mut world, &mut ticks, (2, 0, 0), slime());
    place(&mut world, &mut ticks, (2, 0, 1), stone());
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (3, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(block_at(&world, (3, 0, 1)), id_of("stone").unwrap());
}

/// `PistonBehavior.PUSH_ONLY` (terracotta vernie) : poussée dans l'axe exact
/// du piston, mais jamais entraînée par un branchement latéral
/// (`isPushable(..., pushDirection, ..., direction)`).
#[test]
fn piston_terracotta_vernie_poussable_axe_exact_seulement() {
    // Dans l'axe : poussée normale.
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("orange_glazed_terracotta", &[]),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(
        block_at(&world, (2, 0, 0)),
        id_of("orange_glazed_terracotta").unwrap(),
        "terracotta poussée dans l'axe"
    );

    // Latéral : pas entraînée par le slime collant.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (0, 0, 0),
        piston("sticky_piston", "east"),
    );
    place(&mut world, &mut ticks, (1, 0, 0), slime());
    place(
        &mut world,
        &mut ticks,
        (1, 1, 0),
        st("orange_glazed_terracotta", &[]),
    );
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(prop_of(&world, (0, 0, 0), "extended"), Some("true"));
    assert_eq!(block_at(&world, (2, 0, 0)), id_of("slime_block").unwrap());
    assert_eq!(
        block_at(&world, (1, 1, 0)),
        id_of("orange_glazed_terracotta").unwrap(),
        "terracotta latérale : non entraînée"
    );
    assert_eq!(block_at(&world, (2, 1, 0)), 0);
}

/// Capteur sculk : `getSignal` = `power` dans toutes les directions,
/// `getDirectSignal` = `power` uniquement vers le bas
/// (`direction == Direction.UP` : récepteur sous le capteur ⇒ `dir == Up`).
#[test]
fn capteur_sculk_signe_faible_et_fort_vers_le_bas() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let sensor = (0, 0, 0);
    place(
        &mut world,
        &mut ticks,
        sensor,
        st(
            "sculk_sensor",
            &[("power", "9"), ("sculk_sensor_phase", "active")],
        ),
    );
    assert_eq!(power_at(&world, (1, 0, 0)), 9, "faible horizontal");
    assert_eq!(
        power::weak_power(&world, sensor, Dir::Down, true),
        9,
        "faible vers le bas"
    );
    // Récepteur sous le capteur ⇒ dir = Up : fort ; ailleurs : 0.
    assert_eq!(
        power::strong_power(&world, sensor, Dir::Up, true),
        9,
        "fort vers le bas"
    );
    for dir in [Dir::Down, Dir::North, Dir::South, Dir::East, Dir::West] {
        assert_eq!(
            power::strong_power(&world, sensor, dir, true),
            0,
            "pas de signal fort {dir:?}"
        );
    }

    // Inactif : puissance 0, aucune sortie.
    world.set_state(
        sensor,
        st(
            "sculk_sensor",
            &[("power", "0"), ("sculk_sensor_phase", "inactive")],
        ),
    );
    assert_eq!(power_at(&world, (1, 0, 0)), 0);
}

/// Structure block : le noyau redstone signale le front montant ET descendant
/// au hook `StructureBlock.neighborChanged` (le block entity applique ensuite
/// `powered`/`trigger`, testé dans `block_entity::structure`).
#[test]
fn structure_block_recoit_le_signal_de_voisinage() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (0, 0, 0);
    place(&mut world, &mut ticks, pos, st("structure_block", &[]));
    world.structure_updates.clear();

    // Front montant : un bloc de redstone adjacent.
    place(
        &mut world,
        &mut ticks,
        (1, 0, 0),
        st("redstone_block", &[]),
    );
    assert!(
        world
            .structure_updates
            .iter()
            .any(|(p, signal)| *p == pos && *signal),
        "signal haut transmis au bloc de structure"
    );

    // Front descendant : le bloc de redstone disparaît.
    world.structure_updates.clear();
    place(&mut world, &mut ticks, (1, 0, 0), air());
    assert!(
        world
            .structure_updates
            .iter()
            .any(|(p, signal)| *p == pos && !*signal),
        "signal bas transmis au bloc de structure"
    );
}

/// Oscillateur torche + répéteur : les ticks s'enchaînent sans boucle infinie
/// (file bornée) et la torche finit par se brûler après 8 extinctions.
#[test]
fn horloge_torche_repeteur_ne_boucle_pas_infiniment() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let torch = (-1, 1, 0);
    // Sortie du répéteur → bloc support de la torche (aucune poudre au niveau
    // du sol : évite le couplage diagonal des poudres).
    place(&mut world, &mut ticks, (0, 0, 0), repeater("east", 1));
    place(&mut world, &mut ticks, (-1, 0, 0), stone());
    place(
        &mut world,
        &mut ticks,
        torch,
        st("redstone_torch", &[("lit", "true")]),
    );
    // Sortie de la torche → bloc d'entrée du répéteur (via poudre au-dessus).
    place(&mut world, &mut ticks, (1, 0, 0), stone());
    for x in 0..=1 {
        place(&mut world, &mut ticks, (x, 1, 0), wire(0));
    }

    let mut last = prop_of(&world, torch, "lit");
    let mut transitions = 0;
    for _ in 0..60 {
        for (pos, delay, priority) in std::mem::take(&mut world.scheduled) {
            ticks.schedule_with_priority(pos, delay, priority);
        }
        tick(&mut world, &mut ticks);
        let lit = prop_of(&world, torch, "lit");
        if lit != last {
            transitions += 1;
            last = lit;
        }
        assert!(
            ticks.len() <= 16,
            "file de ticks bornée ({} entrées)",
            ticks.len()
        );
    }
    assert!(
        transitions >= 2,
        "l'oscillateur doit basculer plusieurs fois (reçu {transitions})"
    );
}

// ── Interactions à la main (bloc de note, cloche, répéteur, comparateur) ─────

/// `NoteBlock.use` / `attack` : cycle de la note 0..24→0, instrument
/// recalculé (`setInstrument`), lecture émise via `note_block_play`.
#[test]
fn note_use_cycle_instrument_et_lecture() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (3, 0, 3);
    place(&mut world, &mut ticks, pos, note_block("harp", 0, false));
    place(&mut world, &mut ticks, (3, -1, 3), stone());

    let (note, instrument) =
        note_block_use(&mut world, &mut ticks, pos, true).expect("bloc de note");
    assert_eq!((note, instrument), (1, "basedrum"));
    assert_eq!(world.notes, vec![(pos, "basedrum", 1)]);
    assert_eq!(prop_of(&world, pos, "note"), Some("1"));
    assert_eq!(
        prop_of(&world, pos, "instrument"),
        Some("basedrum"),
        "instrument recalculé au clic"
    );

    // 24 → 0 (cycle sur 25 notes).
    let current = world.get_state(pos);
    world.set_state(pos, state_over(current, &[("note", "24")]).unwrap());
    let (note, _) = note_block_use(&mut world, &mut ticks, pos, true).unwrap();
    assert_eq!(note, 0);
    assert_eq!(prop_of(&world, pos, "note"), Some("0"));
    assert_eq!(world.notes.last(), Some(&(pos, "basedrum", 0)));

    // `attack` (sans cycle) : rejoue la note sans modifier l'état.
    let (note, _) = note_block_use(&mut world, &mut ticks, pos, false).unwrap();
    assert_eq!(note, 0);
    assert_eq!(prop_of(&world, pos, "note"), Some("0"));
    assert_eq!(world.notes.len(), 3);

    // Tête au-dessus : instrument « skeleton », joué même si le dessus n'est
    // pas de l'air (`worksAboveNoteBlock`).
    place(&mut world, &mut ticks, (3, 1, 3), st("skeleton_skull", &[]));
    let (note, instrument) = note_block_use(&mut world, &mut ticks, pos, true).unwrap();
    assert_eq!((note, instrument), (1, "skeleton"));
    assert_eq!(prop_of(&world, pos, "instrument"), Some("skeleton"));
    assert_eq!(world.notes.len(), 4);

    // Pas un bloc de note → None.
    assert!(note_block_use(&mut world, &mut ticks, (9, 0, 0), true).is_none());
}

/// `BellBlock.onHit` à la main (`bell_ring`) : son sans toucher `powered` ;
/// `false` pour un bloc qui n'est pas une cloche.
#[test]
fn cloche_sonne_a_la_main() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (6, 0, 0);
    place(&mut world, &mut ticks, pos, bell(false));
    assert!(bell_ring(&mut world, pos));
    assert_eq!(world.bells, vec![pos]);
    assert_eq!(
        prop_of(&world, pos, "powered"),
        Some("false"),
        "la main ne touche pas powered"
    );
    assert!(!bell_ring(&mut world, (7, 0, 0)), "pas une cloche");
    assert_eq!(world.bells.len(), 1);
}

/// `RepeaterBlock.use` : cycle du délai 1→2→3→4→1.
#[test]
fn repeater_use_cycle_le_delai() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let pos = (1, 0, 0);
    place(&mut world, &mut ticks, pos, repeater("east", 1));
    for expected in ["2", "3", "4", "1"] {
        assert!(repeater_use(&mut world, &mut ticks, pos));
        assert_eq!(prop_of(&world, pos, "delay"), Some(expected));
    }
    assert!(!repeater_use(&mut world, &mut ticks, (5, 0, 0)));
}

/// `ComparatorBlock.use` : cycle compare ↔ subtract et `refreshOutputState`
/// immédiat (sortie 10 - 4 = 6 en soustraction, 10 en comparaison).
#[test]
fn comparator_use_cycle_le_mode_et_rafraichit_la_sortie() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    world.containers.insert((1, 0, 0), 10);
    world.containers.insert((0, 0, -2), 4);
    place(&mut world, &mut ticks, (0, 0, -2), st("chest", &[]));
    place(&mut world, &mut ticks, (1, 0, 0), st("chest", &[]));
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        comparator("north", "compare"),
    );
    place(&mut world, &mut ticks, (0, 0, 0), comparator("east", "compare"));
    place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
    run(&mut world, &mut ticks, 2);
    assert_eq!(power_at(&world, (-1, 0, 0)), 10, "comparaison");

    // Clic : compare → subtract, sortie mise à jour immédiatement.
    assert_eq!(
        comparator_use(&mut world, &mut ticks, (0, 0, 0)),
        Some(true)
    );
    assert_eq!(prop_of(&world, (0, 0, 0), "mode"), Some("subtract"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 6, "10 - 4 = 6");

    // Clic : subtract → compare, sortie revenue à 10.
    assert_eq!(
        comparator_use(&mut world, &mut ticks, (0, 0, 0)),
        Some(false)
    );
    assert_eq!(prop_of(&world, (0, 0, 0), "mode"), Some("compare"));
    assert_eq!(power_at(&world, (-1, 0, 0)), 10);

    // Pas un comparateur → None.
    assert_eq!(comparator_use(&mut world, &mut ticks, (3, 0, 0)), None);
}


// ── Cadre de portail de l'End, gâteau, ancre : sorties analogiques ───────────

/// `EndPortalFrameBlock.getAnalogOutputSignal` (15 si `eye`), `CakeBlock`
/// (`(7 - bites) * 2`), `CandleCakeBlock` (`FULL_CAKE_SIGNAL` = 14) et
/// `RespawnAnchorBlock` (`floor(charge / 4 * 15)`) lus directement par le
/// comparateur (`BlockState.hasAnalogOutputSignal`).
#[test]
fn comparateur_lit_cadre_portail_end_gateaux_et_ancre() {
    let cases: &[(u16, u8, &str)] = &[
        (
            st("end_portal_frame", &[("facing", "north"), ("eye", "true")]),
            15,
            "cadre avec œil",
        ),
        (
            st("end_portal_frame", &[("facing", "north"), ("eye", "false")]),
            0,
            "cadre vide",
        ),
        (st("cake", &[("bites", "0")]), 14, "gâteau entier"),
        (st("cake", &[("bites", "3")]), 8, "gâteau à moitié"),
        (st("cake", &[("bites", "6")]), 2, "dernière part"),
        (st("candle_cake", &[]), 14, "gâteau à bougie"),
        (st("red_candle_cake", &[]), 14, "gâteau à bougie rouge"),
        (st("respawn_anchor", &[("charge", "0")]), 0, "ancre vide"),
        (st("respawn_anchor", &[("charge", "1")]), 3, "ancre charge 1"),
        (st("respawn_anchor", &[("charge", "2")]), 7, "ancre charge 2"),
        (st("respawn_anchor", &[("charge", "3")]), 11, "ancre charge 3"),
        (st("respawn_anchor", &[("charge", "4")]), 15, "ancre pleine"),
    ];
    for (front, expected, label) in cases {
        setup();
        let mut world = Grid::default();
        let mut ticks = RedstoneTicks::new();
        place(&mut world, &mut ticks, (1, 0, 0), *front);
        place(
            &mut world,
            &mut ticks,
            (0, 0, 0),
            comparator("east", "compare"),
        );
        place(&mut world, &mut ticks, (-1, 0, 0), wire(0));
        run(&mut world, &mut ticks, 2);
        assert_eq!(
            power_at(&world, (-1, 0, 0)),
            *expected,
            "{label} (sortie analogique)"
        );
    }
}

// ── Plaques de pression : comptage d'entités ─────────────────────────────────

fn contact_box(min: [f64; 3], max: [f64; 3], living: bool) -> EntityContact {
    EntityContact::new(EntityAabb::new(min, max), living)
}

/// `n` entités distinctes dont l'AABB intersecte `TOUCH_AABB` d'une plaque à
/// l'origine (0,0625..0,9375 × 0..0,25 × 0,0625..0,9375).
fn inside_plate_contacts(n: usize, living: bool) -> Vec<EntityContact> {
    (0..n)
        .map(|i| {
            let x = if i % 2 == 0 { 0.3 } else { 0.5 };
            let z = if i % 3 == 0 { 0.3 } else { 0.5 };
            contact_box([x, 0.0, z], [x + 0.12, 0.2, z + 0.12], living)
        })
        .collect()
}

/// `PressurePlateBlock` : `Sensitivity.MOBS` (pierre / pierre noire polie)
/// ignore les items ; `EVERYTHING` (bois) les compte ; spectateurs et
/// `ignoringBlockTriggers` sont exclus (`getEntityCount`).
#[test]
fn plaque_pression_compte_entites_et_sensibilite() {
    setup();
    let plate = (0, 0, 0);
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        plate,
        st("stone_pressure_plate", &[("powered", "false")]),
    );
    place(&mut world, &mut ticks, (1, 0, 0), lamp(false));
    place(&mut world, &mut ticks, (0, -1, 0), stone());
    place(&mut world, &mut ticks, (1, -1, 0), wire(0));
    world.entities = Some(vec![]);

    // Plaque MOBS : un item (non vivant) ne déclenche pas.
    world.entities = Some(vec![contact_box(
        [0.3, 0.0, 0.3],
        [0.5, 0.2, 0.5],
        false,
    )]);
    assert!(pressure_plate_entity_inside(
        &mut world, &mut ticks, plate
    ));
    assert_eq!(prop_of(&world, plate, "powered"), Some("false"));

    // Vivant : pressée immédiatement, 15 faible + 15 fort via le bloc dessous.
    world.entities = Some(vec![contact_box(
        [0.3, 0.0, 0.3],
        [0.5, 1.8, 0.5],
        true,
    )]);
    assert!(pressure_plate_entity_inside(
        &mut world, &mut ticks, plate
    ));
    assert_eq!(prop_of(&world, plate, "powered"), Some("true"));
    assert_eq!(prop_of(&world, (1, 0, 0), "lit"), Some("true"));
    assert_eq!(power_at(&world, (1, -1, 0)), 15, "fort sous la plaque");
    assert!(scheduled_with(&world, plate, 20));

    // Spectateur : la plaque se relâche au tick suivant (20 ticks).
    let mut spectator = contact_box([0.3, 0.0, 0.3], [0.5, 1.8, 0.5], true);
    spectator.spectator = true;
    world.entities = Some(vec![spectator]);
    run(&mut world, &mut ticks, 20);
    assert_eq!(
        prop_of(&world, plate, "powered"),
        Some("false"),
        "spectateur ignoré"
    );

    // `ignoringBlockTriggers` (armure marqueur, chauve-souris…) ignoré.
    let mut ignoring = contact_box([0.3, 0.0, 0.3], [0.5, 1.8, 0.5], true);
    ignoring.ignoring_block_triggers = true;
    world.entities = Some(vec![ignoring]);
    assert!(pressure_plate_entity_inside(
        &mut world, &mut ticks, plate
    ));
    assert_eq!(prop_of(&world, plate, "powered"), Some("false"));

    // Plaque en bois (EVERYTHING) : un item suffit.
    let wood = (0, 0, 0);
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        wood,
        st("oak_pressure_plate", &[("powered", "false")]),
    );
    world.entities = Some(vec![contact_box(
        [0.3, 0.0, 0.3],
        [0.5, 0.2, 0.5],
        false,
    )]);
    assert!(pressure_plate_entity_inside(
        &mut world, &mut ticks, wood
    ));
    assert_eq!(prop_of(&world, wood, "powered"), Some("true"));
    assert!(scheduled_with(&world, wood, 20));

    // Pierre noire polie : aussi MOBS.
    let black = (0, 0, 0);
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        black,
        st("polished_blackstone_pressure_plate", &[("powered", "false")]),
    );
    world.entities = Some(vec![contact_box(
        [0.3, 0.0, 0.3],
        [0.5, 0.2, 0.5],
        false,
    )]);
    assert!(pressure_plate_entity_inside(
        &mut world, &mut ticks, black
    ));
    assert_eq!(prop_of(&world, black, "powered"), Some("false"));
}

/// Plaques pondérées : or `maxWeight = 15` (`min(15, n)`), fer
/// `maxWeight = 150` (`ceil(min(150, n) / 150 * 15)`) ; comptent toutes les
/// entités (`Entity.class`, items inclus), hors spectateurs /
/// `ignoringBlockTriggers` ; `entityInside` ne recompte pas si déjà pressée,
/// le tick de 10 ticks le fait.
#[test]
fn plaques_ponderees_comptage_et_signal_analogique() {
    setup();
    let gold = (0, 0, 0);
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        gold,
        st("light_weighted_pressure_plate", &[("power", "0")]),
    );
    place(&mut world, &mut ticks, (1, 0, 0), wire(0));
    place(&mut world, &mut ticks, (0, -1, 0), stone());
    place(&mut world, &mut ticks, (1, -1, 0), wire(0));
    world.entities = Some(vec![]);

    // 1 item (Entity.class, non vivant) : or = 1, fort vers le bas = 1.
    world.entities = Some(inside_plate_contacts(1, false));
    assert!(pressure_plate_entity_inside(&mut world, &mut ticks, gold));
    assert_eq!(prop_of(&world, gold, "power"), Some("1"));
    assert_eq!(power_at(&world, (1, 0, 0)), 1, "faible");
    assert_eq!(power_at(&world, (1, -1, 0)), 1, "fort sous la plaque");
    assert!(scheduled_with(&world, gold, 10));

    // 15 entités pendant que la plaque est déjà pressée : `entityInside` ne
    // fait rien, le tick de 10 ticks met à jour le signal.
    world.entities = Some(inside_plate_contacts(15, false));
    assert!(pressure_plate_entity_inside(&mut world, &mut ticks, gold));
    assert_eq!(prop_of(&world, gold, "power"), Some("1"));
    run(&mut world, &mut ticks, 10);
    assert_eq!(prop_of(&world, gold, "power"), Some("15"));
    assert_eq!(power_at(&world, (1, 0, 0)), 15);

    // Au-delà de maxWeight : plafonné à 15.
    world.entities = Some(inside_plate_contacts(20, false));
    run(&mut world, &mut ticks, 10);
    assert_eq!(prop_of(&world, gold, "power"), Some("15"));

    // Entité hors `TOUCH_AABB` (pieds à y = 0,3 > 0,25) : ignorée, relâche.
    world.entities = Some(vec![contact_box(
        [0.3, 0.3, 0.3],
        [0.5, 1.8, 0.5],
        false,
    )]);
    run(&mut world, &mut ticks, 10);
    assert_eq!(prop_of(&world, gold, "power"), Some("0"));
    assert_eq!(power_at(&world, (1, 0, 0)), 0);

    // Plaque de fer (maxWeight 150) : ceil(min(150, n) / 150 * 15).
    let heavy = (0, 0, 0);
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        heavy,
        st("heavy_weighted_pressure_plate", &[("power", "0")]),
    );
    world.entities = Some(vec![]);
    for (count, expected) in [
        (1usize, 1u8),
        (10, 1),
        (11, 2),
        (20, 2),
        (21, 3),
        (149, 15),
        (150, 15),
        (200, 15),
        (0, 0),
    ] {
        world.entities = Some(inside_plate_contacts(count, false));
        if expected == 1 && count == 1 {
            assert!(pressure_plate_entity_inside(&mut world, &mut ticks, heavy));
        } else {
            run(&mut world, &mut ticks, 10);
        }
        assert_eq!(
            prop_of(&world, heavy, "power").and_then(|v| v.parse::<u8>().ok()),
            Some(expected),
            "fer : {count} entité(s)"
        );
    }
}

// ── Fil de déclenchement : entités (items, mobs) ─────────────────────────────

/// `TripWireBlock.checkPressed` : toute `Entity` (item inclus) dans l'AABB de
/// `getShape` déclenche ; spectateurs et `ignoringBlockTriggers` exclus ; la
/// boîte attachée va de 1/16 à 2,5/16, la non attachée de 0 à 8/16.
#[test]
fn tripwire_declenche_par_objet_et_respecte_les_predicats() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    build_tripwire(&mut world, &mut ticks);
    world.entities = Some(vec![]);

    // Spectateur ignoré.
    let mut spectator = contact_box([2.3, 0.0, 0.3], [2.5, 0.3, 0.5], true);
    spectator.spectator = true;
    world.entities = Some(vec![spectator]);
    assert!(on_entity_cross(&mut world, &mut ticks, (2, 0, 0)));
    assert_eq!(
        prop_of(&world, (2, 0, 0), "powered"),
        Some("false"),
        "spectateur ignoré"
    );

    // `ignoringBlockTriggers` (chauve-souris, armure marqueur…) ignoré.
    let mut ignoring = contact_box([2.3, 0.0, 0.3], [2.5, 0.3, 0.5], true);
    ignoring.ignoring_block_triggers = true;
    world.entities = Some(vec![ignoring]);
    assert!(on_entity_cross(&mut world, &mut ticks, (2, 0, 0)));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("false"));

    // Un item (non vivant) déclenche le fil (`Entity.class`), les 4 fils et
    // les deux crochets passent à `powered`.
    world.entities = Some(vec![contact_box(
        [2.3, 0.0, 0.3],
        [2.5, 0.3, 0.5],
        false,
    )]);
    assert!(on_entity_cross(&mut world, &mut ticks, (2, 0, 0)));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (4, 0, 0), "powered"), Some("true"));
    assert!(scheduled_with(&world, (2, 0, 0), 10));

    // Entité trop haute pour un fil attaché (pieds à y = 0,2 > 2,5/16) :
    // le tick de 10 ticks relâche le fil et les crochets.
    world.entities = Some(vec![contact_box(
        [2.3, 0.2, 0.3],
        [2.5, 1.0, 0.5],
        false,
    )]);
    run(&mut world, &mut ticks, 10);
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (4, 0, 0), "powered"), Some("false"));

    // Fil non attaché (sans crochets) : la boîte monte jusqu'à 8/16 = 0,5.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), tripwire_state());
    world.entities = Some(vec![contact_box(
        [0.3, 0.4, 0.3],
        [0.5, 1.8, 0.5],
        false,
    )]);
    assert!(on_entity_cross(&mut world, &mut ticks, (0, 0, 0)));
    assert_eq!(
        prop_of(&world, (0, 0, 0), "powered"),
        Some("true"),
        "fil non attaché : contact jusqu'à y = 0,5"
    );

    // Frontière stricte : une entité dont les pieds sont à y = 0,5 ne
    // intersecte pas `box(0, 0, 0, 16, 8, 16)`.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), tripwire_state());
    world.entities = Some(vec![contact_box(
        [0.3, 0.5, 0.3],
        [0.5, 1.8, 0.5],
        false,
    )]);
    assert!(on_entity_cross(&mut world, &mut ticks, (0, 0, 0)));
    assert_eq!(prop_of(&world, (0, 0, 0), "powered"), Some("false"));
}

// ── Capteur sculk calibré ────────────────────────────────────────────────────

/// `CalibratedSculkSensorBlock.getSignal` : 0 vers `facing`, `power` ailleurs ;
/// `getDirectSignal` hérité : fort vers le bas seulement (`dir == Up`).
#[test]
fn capteur_sculk_calibre_filtre_la_face() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let sensor = (0, 0, 0);
    place(
        &mut world,
        &mut ticks,
        sensor,
        st(
            "calibrated_sculk_sensor",
            &[
                ("facing", "north"),
                ("power", "9"),
                ("sculk_sensor_phase", "active"),
            ],
        ),
    );
    // Récepteur au sud : direction récepteur→émetteur = north == facing ⇒ 0.
    assert_eq!(power_at(&world, (0, 0, 1)), 0, "face facing exclue");
    // Récepteur au nord : direction = south != facing ⇒ 9.
    assert_eq!(power_at(&world, (0, 0, -1)), 9);
    assert_eq!(power_at(&world, (1, 0, 0)), 9);
    assert_eq!(power::strong_power(&world, sensor, Dir::Up, true), 9);
    assert_eq!(power::strong_power(&world, sensor, Dir::Down, true), 0);
    assert_eq!(power::strong_power(&world, sensor, Dir::South, true), 0);
}

// ── Déclencheurs automatiques via AABB des entités ───────────────────────────

/// `process_entity_triggers` (`Entity.checkInsideBlocks`) : parcourt l'AABB de
/// chaque entité et appelle `entityInside` sur les plaques/fils recouverts,
/// sans que l'appelant connaisse les blocs. Vérifie plaque MOBS (mob vivant),
/// plaque bois (item), relâche après tick planifié, et fil de déclenchement.
#[test]
fn process_entity_triggers_declenche_plaques_et_fils() {
    setup();
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(
        &mut world,
        &mut ticks,
        (10, 0, 0),
        st("stone_pressure_plate", &[("powered", "false")]),
    );
    place(
        &mut world,
        &mut ticks,
        (13, 0, 0),
        st("oak_pressure_plate", &[("powered", "false")]),
    );
    build_tripwire(&mut world, &mut ticks);
    world.entities = Some(vec![]);

    // Aucune entité : rien ne s'active.
    process_entity_triggers(&mut world, &mut ticks);
    assert_eq!(prop_of(&world, (10, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("false"));

    // Un item (non vivant) : plaque MOBS non pressée, plaque bois pressée.
    world.entities = Some(vec![
        contact_box([10.3, 0.0, 0.3], [10.5, 0.2, 0.5], false),
        contact_box([13.3, 0.0, 0.3], [13.5, 0.2, 0.5], false),
    ]);
    process_entity_triggers(&mut world, &mut ticks);
    assert_eq!(
        prop_of(&world, (10, 0, 0), "powered"),
        Some("false"),
        "plaque pierre : un item ne déclenche pas"
    );
    assert_eq!(
        prop_of(&world, (13, 0, 0), "powered"),
        Some("true"),
        "plaque bois : tout item déclenche"
    );

    // Un mob vivant sur la plaque de pierre et sur le fil : les deux
    // s'activent (le fil via `updateSource` alimente les crochets).
    world.entities = Some(vec![
        contact_box([10.3, 0.0, 0.3], [10.5, 1.8, 0.5], true),
        contact_box([2.3, 0.0, 0.3], [2.5, 1.8, 0.5], true),
    ]);
    process_entity_triggers(&mut world, &mut ticks);
    assert_eq!(prop_of(&world, (10, 0, 0), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("true"));
    assert_eq!(prop_of(&world, (0, 0, 0), "attached"), Some("true"));

    // Entités parties : les ticks planifiés (20 pour la plaque, 10 pour le
    // fil) relâchent tout.
    world.entities = Some(vec![]);
    run(&mut world, &mut ticks, 20);
    assert_eq!(prop_of(&world, (10, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (13, 0, 0), "powered"), Some("false"));
    assert_eq!(prop_of(&world, (2, 0, 0), "powered"), Some("false"));
}

// ── Piston : butin des blocs détruits, bornes de construction, tête orpheline ─

/// `PistonBaseBlock.moveBlocks` appelle `dropResources` (enregistré par
/// `piston_drop_block`) pour chaque bloc `DESTROY` ; `isPushable` refuse de
/// pousser hors des bornes de construction (bas vers le bas / haut vers le
/// haut) ; une tête dont la base a disparu est retirée (`canSurvive` faux).
#[test]
fn piston_butin_bornes_et_tete_orpheline() {
    setup();
    let torch_state = st("redstone_torch", &[("lit", "true")]);
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 0, 0), piston("piston", "east"));
    place(&mut world, &mut ticks, (1, 0, 0), torch_state);
    place(
        &mut world,
        &mut ticks,
        (0, 0, -1),
        st("redstone_block", &[]),
    );
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        world.piston_drops,
        vec![((1, 0, 0), torch_state)],
        "le bloc DESTROY lâche son butin"
    );

    // Borne basse : pousser un bloc vers le bas à `minBuildHeight` échoue.
    let mut world = Grid::default();
    world.min_y = 0;
    world.max_y = 5;
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 1, 0), piston("piston", "down"));
    place(&mut world, &mut ticks, (0, 0, 0), stone());
    place(&mut world, &mut ticks, (0, 2, 0), st("redstone_block", &[]));
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 1, 0), "extended"),
        Some("false"),
        "poussée vers le bas sous la borne basse refusée"
    );
    assert_eq!(block_at(&world, (0, 0, 0)), id_of("stone").unwrap());

    // Borne haute : pousser un bloc vers le haut depuis `maxBuildHeight - 1`
    // échoue.
    let mut world = Grid::default();
    world.min_y = 0;
    world.max_y = 5;
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, 4, 0), piston("piston", "up"));
    place(&mut world, &mut ticks, (0, 5, 0), stone());
    place(&mut world, &mut ticks, (0, 3, 0), st("redstone_block", &[]));
    run(&mut world, &mut ticks, 4);
    assert_eq!(
        prop_of(&world, (0, 4, 0), "extended"),
        Some("false"),
        "poussée vers le haut au plafond refusée"
    );
    assert_eq!(block_at(&world, (0, 5, 0)), id_of("stone").unwrap());

    // Tête orpheline : la base étendue disparaît, le voisinage nettoie la tête.
    let mut world = Grid::default();
    let mut ticks = RedstoneTicks::new();
    let extended = st(
        "piston",
        &[("extended", "true"), ("facing", "up")],
    );
    let head = st(
        "piston_head",
        &[("facing", "up"), ("short", "false"), ("type", "normal")],
    );
    place(&mut world, &mut ticks, (0, 0, 0), extended);
    place(&mut world, &mut ticks, (0, 1, 0), head);
    assert_eq!(kind_at(&world, (0, 1, 0)), Kind::PistonHead);
    // Base remplacée par de l'air puis notification de voisinage.
    world.states.insert((0, 0, 0), 0);
    on_neighbor_changed(&mut world, &mut ticks, (0, 0, 0));
    assert_eq!(
        block_at(&world, (0, 1, 0)),
        0,
        "tête sans base retirée"
    );
    // Un `moving_piston` de même facing reste un support valide pendant le
    // mouvement.
    let base = st("piston", &[("extended", "true"), ("facing", "east")]);
    let head = st(
        "piston_head",
        &[("facing", "east"), ("short", "false"), ("type", "normal")],
    );
    let moving = st("moving_piston", &[("facing", "east"), ("type", "normal")]);
    world.states.insert((0, 0, 0), base);
    world.states.insert((1, 0, 0), head);
    world.states.insert((0, 0, 0), moving);
    on_neighbor_changed(&mut world, &mut ticks, (1, 0, 0));
    assert_eq!(
        kind_at(&world, (1, 0, 0)),
        Kind::PistonHead,
        "tête supportée par moving_piston conservée"
    );
}

// ── Support (`canSurvive`) des composants ────────────────────────────────────

/// Poudre de redstone : cassée avec son butin quand le bloc dessous
/// disparaît ; un hopper dessous la porte (Vanilla `canSurviveOn`).
#[test]
fn poudre_tombe_sans_support_et_hopper_porte() {
    setup();
    let mut world = Grid::default();
    world.shapes = true;
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (0, -1, 0), stone());
    place(&mut world, &mut ticks, (0, 0, 0), wire(0));
    assert_eq!(kind_at(&world, (0, 0, 0)), Kind::Wire);
    // Retrait du support : la poudre est détruite et dépose son butin.
    world.set_state((0, -1, 0), air());
    on_neighbor_changed(&mut world, &mut ticks, (0, -1, 0));
    assert_eq!(kind_at(&world, (0, 0, 0)), Kind::Other, "air");
    assert!(
        world
            .piston_drops
            .iter()
            .any(|(p, s)| *p == (0, 0, 0) && world.block_id(*s) == id_of("redstone_wire").unwrap()),
        "dropResources de la poudre : {:?}",
        world.piston_drops
    );

    // Un hopper sous la poudre la porte.
    let mut world = Grid::default();
    world.shapes = true;
    let mut ticks = RedstoneTicks::new();
    place(&mut world, &mut ticks, (2, -1, 0), hopper("down", true));
    place(&mut world, &mut ticks, (2, 0, 0), wire(0));
    assert_eq!(kind_at(&world, (2, 0, 0)), Kind::Wire);
}

/// Torches au sol et murales : `canSurvive` les casse avec butin dès que le
/// support (dessous / mur d'accroche) manque.
#[test]
fn torches_tombent_sans_support() {
    setup();
    let mut world = Grid::default();
    world.shapes = true;
    let mut ticks = RedstoneTicks::new();
    let torch = st("redstone_torch", &[("lit", "true")]);
    let wall_torch = st(
        "redstone_wall_torch",
        &[("facing", "north"), ("lit", "true")],
    );
    place(&mut world, &mut ticks, (0, -1, 0), stone());
    place(&mut world, &mut ticks, (0, 0, 0), torch);
    place(&mut world, &mut ticks, (1, 0, 1), stone());
    place(&mut world, &mut ticks, (1, 0, 0), wall_torch);
    assert_eq!(kind_at(&world, (0, 0, 0)), Kind::Torch);
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::WallTorch);

    // Un voisin sans rapport ne casse rien.
    place(&mut world, &mut ticks, (5, 0, 5), stone());
    on_neighbor_changed(&mut world, &mut ticks, (5, 0, 5));
    assert_eq!(kind_at(&world, (0, 0, 0)), Kind::Torch);
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::WallTorch);

    // Support mural (nord de la torche murale orientée north) : (1,0,1).
    world.set_state((1, 0, 1), air());
    on_neighbor_changed(&mut world, &mut ticks, (1, 0, 1));
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::Other);
    assert!(world.piston_drops.contains(&((1, 0, 0), wall_torch)));

    world.set_state((0, -1, 0), air());
    on_neighbor_changed(&mut world, &mut ticks, (0, -1, 0));
    assert_eq!(kind_at(&world, (0, 0, 0)), Kind::Other);
    assert!(world.piston_drops.contains(&((0, 0, 0), torch)));
}

/// Répéteurs, comparateurs, leviers, boutons et plaques : tous exigent un
/// support dessous et tombent avec leur butin quand il disparaît.
#[test]
fn diodes_boutons_leviers_plaques_tombent_sans_support() {
    setup();
    let mut world = Grid::default();
    world.shapes = true;
    let mut ticks = RedstoneTicks::new();
    let components: [(i32, u16); 5] = [
        (0, repeater("north", 1)),
        (1, comparator("north", "compare")),
        (2, floor_lever()),
        (3, st("stone_button", &[("face", "floor"), ("facing", "north"), ("powered", "false")])),
        (4, st("stone_pressure_plate", &[("powered", "false")])),
    ];
    for (x, state) in components {
        place(&mut world, &mut ticks, (x, -1, 0), stone());
        place(&mut world, &mut ticks, (x, 0, 0), state);
    }
    // Support du comparateur retiré : lui seul tombe.
    world.set_state((1, -1, 0), air());
    on_neighbor_changed(&mut world, &mut ticks, (1, -1, 0));
    assert_eq!(kind_at(&world, (1, 0, 0)), Kind::Other);
    assert_eq!(kind_at(&world, (0, 0, 0)), Kind::Repeater);

    for (x, state) in components {
        if x == 1 {
            continue;
        }
        world.set_state((x, -1, 0), air());
        on_neighbor_changed(&mut world, &mut ticks, (x, -1, 0));
        assert_eq!(
            kind_at(&world, (x, 0, 0)),
            Kind::Other,
            "composant {x} détruit sans support"
        );
        assert!(
            world.piston_drops.contains(&((x, 0, 0), state)),
            "butin du composant {x}"
        );
    }
}

/// **Mesure reproductible** (`#[ignore]`) : `process_entity_triggers` avec
/// 4 000 entités réparties sur une grille serrée (beaucoup de cellules
/// partagées, cas d'une ferme à mobs/village). La déduplication des cellules
/// utilise un `PosSet` au lieu d'un `Vec::contains` quadratique ; l'ordre de
/// première apparition est inchangé.
#[test]
#[ignore]
fn bench_process_entity_triggers_dedup() {
    setup();
    let mut world = Grid::default();
    let mut contacts = Vec::with_capacity(4000);
    for i in 0..4000 {
        let x = (i % 20) as f64 * 0.4;
        let z = ((i / 20) % 20) as f64 * 0.4;
        let y = (i / 400) as f64 * 0.4;
        contacts.push(EntityContact::new(
            EntityAabb::new([x, y, z], [x + 0.6, y + 1.8, z + 0.6]),
            true,
        ));
    }
    world.entities = Some(contacts);
    let mut ticks = RedstoneTicks::new();
    // Chauffe.
    for _ in 0..20 {
        process_entity_triggers(&mut world, &mut ticks);
    }
    let iterations = 300u32;
    let start = std::time::Instant::now();
    for _ in 0..iterations {
        process_entity_triggers(&mut world, &mut ticks);
    }
    let elapsed = start.elapsed();
    let per_call = elapsed.as_secs_f64() * 1000.0 / iterations as f64;
    eprintln!(
        "process_entity_triggers (4000 entités serrées) : {:.4} ms/appel",
        per_call
    );
    assert!(per_call.is_finite());
}
