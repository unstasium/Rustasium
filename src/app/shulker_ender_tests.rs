// app/shulker_ender_tests.rs — tests d'intégration boîtes de shulker et
// coffre de l'Ender (1.20.1), isolés du registre global par `test_lock`.

use std::sync::{Arc, Mutex, MutexGuard};

use cgmath::Point3;
use winit::event::MouseButton;

use crate::container::{ContainerKind, SlotRef};
use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::world::block::{default_state, property, state_with};
use crate::world::block_entity::{
    self, ender_chest, shulker_box, BlockEntity, HopperState, ShulkerBoxState, SHULKER_BOX_SLOTS,
};
use crate::world::chunk::{Chunk, BLOCK_AIR, BLOCK_STONE};
use crate::world::raycast::RaycastResult;
use crate::{App, GameState};

fn data() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
}

fn fresh_app() -> (App, MutexGuard<'static, ()>) {
    let guard = block_entity::test_lock();
    block_entity::clear_registry();
    crate::container::clear_all_block_entity_meta();
    let mut app = App::new();
    app.audio = None;
    app.ender_chests.clear();
    (app, guard)
}

fn empty_world(cells: &[(i32, i32)]) -> crate::world::world::World {
    let mut world = crate::world::world::World::new();
    for &(cx, cz) in cells {
        world
            .chunks
            .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
    }
    world
}

fn block_id(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
}

fn shulker_meta_with(meta: &ItemMeta) -> Vec<Option<ItemMeta>> {
    let mut metas = vec![None; SHULKER_BOX_SLOTS];
    metas[0] = Some(meta.clone());
    metas
}

fn hit_at(pos: (i32, i32, i32), face: crate::world::chunk::Face) -> RaycastResult {
    RaycastResult {
        block_pos: pos,
        face,
        hit_pos: Point3::new(pos.0 as f32 + 0.5, pos.1 as f32 + 1.0, pos.2 as f32 + 0.5),
        distance: 1.0,
        state: default_state(BLOCK_STONE),
    }
}

/// Boîte de shulker : ouverture → menu 3×9 (`shulker_box.png`), clics,
/// métadonnées, shift-clic, refus des boîtes de shulker, titre personnalisé,
/// fermeture/réouverture sans perte.
#[test]
fn shulker_menu_aller_retour_metadonnees_titre_texture() {
    data();
    let (mut app, _guard) = fresh_app();
    let red = block_id("red_shulker_box");
    let pos = (2, 100, 2);
    app.world = Arc::new(Mutex::new(empty_world(&[(0, 0)])));
    {
        let mut w = app.world.lock().unwrap();
        let st = state_with(red, &[("facing", "up")]).unwrap();
        w.set_state_world(pos.0, pos.1, pos.2, st);
    }
    let mut state = ShulkerBoxState::new();
    state.slots[0] = ItemStack::new(BLOCK_STONE, 5);
    block_entity::store(pos, BlockEntity::ShulkerBox(state));
    let mut named = ItemMeta::new();
    named.add("sharpness", 3);
    named.custom_name = Some("Lame".to_string());
    crate::container::store_block_entity_meta(pos, shulker_meta_with(&named));

    app.open_shulker_box(pos);
    assert!(app.inventory.open);
    assert_eq!(app.game_state, GameState::Furnace);
    {
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.kind, ContainerKind::ShulkerBox);
        assert_eq!(c.container_slots(), 27);
        let layout = crate::ui::container::container_layout(
            ContainerKind::ShulkerBox,
            320.0,
            240.0,
            1.0,
        );
        assert_eq!(layout.texture, "minecraft_textures_gui_container_shulker_box");
        assert_eq!(layout.title, crate::ui::lang_or("container.shulkerBox", "Shulker Box"));
        assert_eq!(layout.panel[3], 167.0, "ShulkerBoxScreen ++imageHeight");
        assert_eq!(crate::ui::container::container_title(c, &layout), "Shulker Box");
        // Slots : rangée machine à y=18 ; inventaire joueur à 84 ; hotbar 142.
        let chest0 = layout
            .slots
            .iter()
            .find(|s| s.slot == SlotRef::Chest(0))
            .unwrap();
        assert_eq!((chest0.rect[0] - layout.panel[0], chest0.rect[1] - layout.panel[1]), (8.0, 18.0));
        let inv9 = layout
            .slots
            .iter()
            .find(|s| s.slot == SlotRef::Player(9))
            .unwrap();
        assert_eq!((inv9.rect[1] - layout.panel[1]), 84.0);
        let hot0 = layout
            .slots
            .iter()
            .find(|s| s.slot == SlotRef::Player(0))
            .unwrap();
        assert_eq!((hot0.rect[1] - layout.panel[1]), 142.0);
        assert_eq!(c.menu_slots().len(), 27 + 36);
    }

    // Clic : dépôt du curseur + métadonnée dans un slot vide, puis retrait.
    {
        let c = app.container.as_mut().unwrap();
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        c.cursor = ItemStack::new_item(sword, 1);
        c.cursor_meta = Some(named.clone());
        c.click(SlotRef::Chest(4), false, &mut app.inventory);
        assert!(c.cursor.is_empty());
        assert_eq!(c.slot_stack(SlotRef::Chest(4), &app.inventory).id, sword);
        assert_eq!(c.slot_meta(SlotRef::Chest(4), &app.inventory), Some(named.clone()));
        c.click(SlotRef::Chest(4), false, &mut app.inventory);
        assert_eq!(c.cursor.id, sword);
        assert_eq!(c.cursor_meta.as_ref(), Some(&named));
        assert!(c.slot_stack(SlotRef::Chest(4), &app.inventory).is_empty());
        c.click(SlotRef::Chest(4), false, &mut app.inventory);
    }

    // Shift-clic joueur → boîte : empile sur la pile de pierre du slot 0.
    app.inventory.slots[9] = ItemStack::new(BLOCK_STONE, 7);
    {
        let c = app.container.as_mut().unwrap();
        c.quick_move(SlotRef::Player(9), &mut app.inventory);
        assert!(app.inventory.slots[9].is_empty());
        assert_eq!(c.slot_stack(SlotRef::Chest(0), &app.inventory), ItemStack::new(BLOCK_STONE, 12));
    }

    // `ShulkerBoxSlot.mayPlace` : aucune boîte de shulker dans une boîte.
    {
        let c = app.container.as_mut().unwrap();
        c.cursor = ItemStack::new(red, 1);
        c.click(SlotRef::Chest(5), false, &mut app.inventory);
        assert!(c.slot_stack(SlotRef::Chest(5), &app.inventory).is_empty());
        assert_eq!(c.cursor.id, red);
        c.cursor = ItemStack::EMPTY;
        app.inventory.slots[10] = ItemStack::new(red, 1);
        c.quick_move(SlotRef::Player(10), &mut app.inventory);
        assert_eq!(app.inventory.slots[10].id, red, "shift-clic refusé");
        assert!(c.slot_stack(SlotRef::Chest(5), &app.inventory).is_empty());
    }

    // Nom personnalisé : titre de la fenêtre.
    if let Some(BlockEntity::ShulkerBox(s)) = app.container.as_ref().and_then(|c| c.block_entity_state()).map(|(_, be)| be) {
        assert!(s.slots.iter().any(|slot| slot.id == BLOCK_STONE));
    }
    app.container.as_mut().unwrap().shulker.as_mut().unwrap().custom_name =
        Some("Sac de voyage".to_string());
    {
        let c = app.container.as_ref().unwrap();
        let layout = crate::ui::container::container_layout(
            ContainerKind::ShulkerBox,
            320.0,
            240.0,
            1.0,
        );
        assert_eq!(crate::ui::container::container_title(c, &layout), "Sac de voyage");
    }

    app.close_container();
    let stored = match block_entity::get(pos) {
        Some(BlockEntity::ShulkerBox(s)) => s,
        other => panic!("boîte attendue, obtenu {other:?}"),
    };
    assert_eq!(stored.slots[0], ItemStack::new(BLOCK_STONE, 12));
    assert_eq!(stored.custom_name.as_deref(), Some("Sac de voyage"));
    let metas = crate::container::block_entity_meta_at(pos).expect("métadonnées");
    assert_eq!(metas[0].as_ref(), Some(&named));

    // Réouverture : contenu + métadonnées + nom toujours là.
    app.open_shulker_box(pos);
    {
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.slot_stack(SlotRef::Chest(0), &app.inventory).count, 12);
        assert_eq!(c.slot_meta(SlotRef::Chest(0), &app.inventory), Some(named.clone()));
        assert_eq!(c.shulker.as_ref().unwrap().custom_name.as_deref(), Some("Sac de voyage"));
    }
    app.close_container();

    // Comparateur : sortie analogique du conteneur (`signal_from_slots`).
    {
        let world = app.world.lock().unwrap();
        assert!(block_entity::container_signal_at(&world, pos).unwrap() > 0);
    }
    // 27 piles pleines → 15 ; vide → 0.
    if let Some(BlockEntity::ShulkerBox(s)) = block_entity::get(pos) {
        let mut full = s;
        full.slots = [ItemStack::new(BLOCK_STONE, 64); 27];
        block_entity::store(pos, BlockEntity::ShulkerBox(full));
    }
    {
        let world = app.world.lock().unwrap();
        assert_eq!(block_entity::container_signal_at(&world, pos), Some(15));
    }
    block_entity::forget(pos);
    block_entity::clear_item_meta(pos);
    block_entity::store(pos, BlockEntity::ShulkerBox(ShulkerBoxState::new()));
    {
        let world = app.world.lock().unwrap();
        assert_eq!(block_entity::container_signal_at(&world, pos), Some(0));
    }
    block_entity::forget(pos);
}

/// `ShulkerBoxBlock.canOpen` : la zone balayée par le couvercle (progression
/// 0→0.5 dans la direction `facing`) doit être libre pour une boîte fermée ;
/// un état d'animation non fermé reste ouvrable malgré le bloc.
#[test]
fn shulker_can_open_collision_et_etat_anime() {
    data();
    let (mut app, _guard) = fresh_app();
    let red = block_id("red_shulker_box");
    let pos = (2, 100, 2);
    app.world = Arc::new(Mutex::new(empty_world(&[(0, 0)])));
    {
        let mut w = app.world.lock().unwrap();
        for dx in -2i32..=2 {
            for dy in -2i32..=2 {
                for dz in -2i32..=2 {
                    w.set_block_world(
                        pos.0 + dx,
                        pos.1 + dy,
                        pos.2 + dz,
                        BLOCK_AIR,
                    );
                }
            }
        }
        w.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            state_with(red, &[("facing", "up")]).unwrap(),
        );
    }
    block_entity::store(pos, BlockEntity::ShulkerBox(ShulkerBoxState::new()));
    {
        let w = app.world.lock().unwrap();
        assert!(shulker_box::can_open(&w, pos), "air au-dessus : ouvert");
    }
    // Bloc au-dessus (facing=up) : collision dans y+1..y+1.5.
    {
        let mut w = app.world.lock().unwrap();
        w.set_block_world(pos.0, pos.1 + 1, pos.2, BLOCK_STONE);
    }
    {
        let w = app.world.lock().unwrap();
        assert!(!shulker_box::can_open(&w, pos));
    }
    app.open_shulker_box(pos);
    assert!(app.container.is_none(), "ouverture refusée");
    assert!(
        matches!(block_entity::get(pos), Some(BlockEntity::ShulkerBox(_))),
        "état de la boîte intact"
    );

    // Orientation latérale : facing=east → un bloc à l'est bloque, à l'ouest non.
    {
        let mut w = app.world.lock().unwrap();
        w.set_block_world(pos.0, pos.1 + 1, pos.2, BLOCK_AIR);
        w.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            state_with(red, &[("facing", "east")]).unwrap(),
        );
        w.set_block_world(pos.0 + 1, pos.1, pos.2, BLOCK_STONE);
    }
    {
        let w = app.world.lock().unwrap();
        assert!(!shulker_box::can_open_face(&w, pos, "east"));
        assert!(shulker_box::can_open_face(&w, pos, "west"));
    }
    // facing=down : un bloc sous la boîte bloque.
    {
        let mut w = app.world.lock().unwrap();
        w.set_block_world(pos.0 + 1, pos.1, pos.2, BLOCK_AIR);
        w.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            state_with(red, &[("facing", "down")]).unwrap(),
        );
        w.set_block_world(pos.0, pos.1 - 1, pos.2, BLOCK_STONE);
    }
    {
        let w = app.world.lock().unwrap();
        assert!(!shulker_box::can_open(&w, pos));
    }

    // Animation en cours (`OPENING`) : `canOpen` accepte sans tester la zone.
    let mut opening = ShulkerBoxState::new();
    opening.trigger_event(1, 1);
    block_entity::store(pos, BlockEntity::ShulkerBox(opening));
    {
        let w = app.world.lock().unwrap();
        assert!(shulker_box::can_open(&w, pos));
    }
    app.open_shulker_box(pos);
    assert!(app.container.is_some(), "boîte en mouvement : ouverture acceptée");
    assert_eq!(
        app.container
            .as_ref()
            .unwrap()
            .shulker
            .as_ref()
            .unwrap()
            .animation_status,
        shulker_box::AnimationStatus::Opening
    );
    let _ = app.container.take();
    block_entity::clear_registry();
}

/// Ouverture réelle via `open_shulker_box` : chaque tick `OPENING` pousse les
/// entités dont l'AABB intersecte la tranche balayée (`moveCollidedEntities` :
/// joueur, item, mob, armor stand sans gravité ; le marqueur est ignoré), la
/// 10ᵉ transition déclenche `doNeighborUpdates` sans panic et l'état passe
/// `OPENED` ; une fois ouvert, plus aucune poussée.
#[test]
fn shulker_ouverture_pousse_les_entites() {
    use crate::entity::armor_stand::ArmorStand;
    use crate::entity::ItemEntity;
    use crate::physics::PlayerPhysics;
    use cgmath::Vector3;

    data();
    let (mut app, _guard) = fresh_app();
    let red = block_id("red_shulker_box");
    let pos = (2, 100, 2);
    app.world = Arc::new(Mutex::new(empty_world(&[(0, 0)])));
    {
        let mut w = app.world.lock().unwrap();
        let st = state_with(red, &[("facing", "up")]).unwrap();
        w.set_state_world(pos.0, pos.1, pos.2, st);
        for dy in 1..=4 {
            w.set_block_world(pos.0, pos.1 + dy, pos.2, BLOCK_AIR);
        }
    }
    block_entity::store(pos, BlockEntity::ShulkerBox(ShulkerBoxState::new()));

    let top = Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32 + 1.0, pos.2 as f32 + 0.5);
    let mut rng = 7u32;
    let mut item = ItemEntity::spawn(BLOCK_STONE, 1, pos.0, pos.1 + 1, pos.2, &mut rng);
    item.position = top;
    item.prev_position = top;
    app.items.push(item);
    app.player = Some(PlayerPhysics::new(Point3::new(top.x, top.y, top.z)));
    let mut mob_rng = 11u32;
    app.mobs.push(crate::entity::mob::Mob::new(
        crate::entity::registry::MobKind::Zombie,
        top,
        &mut mob_rng,
    ));
    let mut marker = ArmorStand::new(top, 0.0, None);
    marker.marker = true;
    let marker_y = marker.position.y;
    app.worlds.armor_stands.push(marker);
    let mut floating = ArmorStand::new(top, 0.0, None);
    floating.no_gravity = true;
    let floating_y = floating.position.y;
    app.worlds.armor_stands.push(floating);

    let item_y = app.items[0].position.y;
    let mob_y = app.mobs[0].position.y;
    let player_y = app.player.as_ref().unwrap().position.y;

    app.open_shulker_box(pos);
    assert!(app.container.is_some(), "boîte ouverte");
    for _ in 0..10 {
        app.tick_block_entities();
    }
    assert_eq!(
        app.container
            .as_ref()
            .unwrap()
            .shulker
            .as_ref()
            .unwrap()
            .animation_status,
        shulker_box::AnimationStatus::Opened
    );
    for (name, start, now) in [
        ("item", item_y, app.items[0].position.y),
        ("joueur", player_y, app.player.as_ref().unwrap().position.y),
        ("zombie", mob_y, app.mobs[0].position.y),
        (
            "armor stand sans gravité",
            floating_y,
            app.worlds.armor_stands[1].position.y,
        ),
    ] {
        assert!(
            (now - start - 1.1).abs() < 1e-3,
            "{name} poussé de {} au lieu de 1.1",
            now - start
        );
    }
    assert!(
        (app.worlds.armor_stands[0].position.y - marker_y).abs() < 1e-6,
        "marqueur non poussé (PushReaction.IGNORE)"
    );
    assert!(!app.player.as_ref().unwrap().on_ground);
    assert!(!app.items[0].on_ground);

    // Couvercle ouvert : aucune poussée supplémentaire.
    app.tick_block_entities();
    assert!((app.items[0].position.y - (item_y + 1.1)).abs() < 1e-3);
    crate::entity::xp_orb::clear_xp_orbs();
    crate::entity::falling_block::clear_falling_blocks();
    crate::entity::mob::projectile::clear_projectiles();
}

/// Casse : survie = boîte + contenu dans `BlockEntityTag.Items` (jamais les
/// piles séparées), créatif non vide = boîte avec contenu, créatif vide = rien,
/// pose = orientation face cliquée + restauration contenu/nom/métadonnées.
#[test]
fn shulker_casse_survie_creatif_et_pose() {
    data();
    let (mut app, _guard) = fresh_app();
    let red = block_id("red_shulker_box");
    let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
    app.world = Arc::new(Mutex::new(empty_world(&[(0, 0), (0, 1)])));

    let mut state = ShulkerBoxState::new();
    state.slots[0] = ItemStack::new(BLOCK_STONE, 3);
    state.slots[5] = ItemStack {
        id: sword,
        count: 1,
        item: true,
        damage: 7,
    };
    state.custom_name = Some("Boîte".to_string());
    let mut sword_meta = ItemMeta::new();
    sword_meta.add("sharpness", 5);
    sword_meta.damage = 7;
    let mut metas = vec![None; SHULKER_BOX_SLOTS];
    metas[5] = Some(sword_meta.clone());

    // Survie : `drop_contents` (appelé par la casse) dépose une seule entité
    // boîte de shulker avec le contenu dans son `ItemMeta`.
    let pos = (4, 100, 4);
    app.game_mode = crate::gamerules::GameMode::Survival;
    block_entity::store(pos, BlockEntity::ShulkerBox(state.clone()));
    crate::container::store_block_entity_meta(pos, metas.clone());
    if let Ok(mut w) = app.world.lock() {
        w.set_block_world(pos.0, pos.1, pos.2, red);
        w.set_block_world(pos.0, pos.1, pos.2, BLOCK_AIR);
    }
    app.drop_contents(pos, red);
    assert_eq!(app.items.len(), 1, "une seule entité : la boîte avec son contenu");
    let ent = &app.items[0];
    assert_eq!(ent.block_id, red);
    let meta = ent.meta.clone().expect("BlockEntityTag.Items + nom");
    assert_eq!(meta.custom_name.as_deref(), Some("Boîte"));
    assert_eq!(meta.block_entity_items.len(), 2);
    let item5 = meta.block_entity_items.iter().find(|i| i.slot == 5).unwrap();
    assert_eq!(item5.id, "minecraft:diamond_sword");
    assert_eq!(item5.count, 1);
    assert_eq!(item5.damage, 7);
    assert_eq!(item5.meta.as_deref().and_then(|m| Some(m.level("sharpness"))), Some(5));
    assert!(!block_entity::is_registered(pos));
    assert!(crate::container::block_entity_meta_at(pos).is_none());

    // Pose avec l'item récupéré (métadonnée de la pile tenue) : contenu,
    // métadonnées et nom restaurés, `facing` = face cliquée.
    app.inventory.select_slot(0);
    app.inventory.slots[0] = ItemStack::new(red, 1);
    app.inventory.set_meta(0, Some(meta.clone()));
    let player = crate::physics::PlayerPhysics::new(Point3::new(100.0, 100.0, 100.0));
    let place = (6, 100, 4);
    {
        let mut world = app.world.lock().unwrap();
        world.set_block_world(place.0, place.1, place.2, BLOCK_STONE);
        world.set_block_world(place.0, place.1 + 1, place.2, BLOCK_AIR);
    }
    let world_arc = app.world.clone();
    let mut world = world_arc.lock().unwrap();
    assert!(app.place_block(&mut world, &hit_at(place, crate::world::chunk::Face::Up), &player));
    assert_eq!(world.get_block_world(6, 101, 4), red);
    assert_eq!(property(world.get_state_world(6, 101, 4), "facing"), Some("up"));
    let restored = match block_entity::get((6, 101, 4)) {
        Some(BlockEntity::ShulkerBox(s)) => s,
        other => panic!("boîte posée attendue, obtenu {other:?}"),
    };
    assert_eq!(restored.slots[0], ItemStack::new(BLOCK_STONE, 3));
    assert_eq!(restored.slots[5].id, sword);
    assert_eq!(restored.slots[5].damage, 7);
    assert_eq!(restored.custom_name.as_deref(), Some("Boîte"));
    let restored_metas = crate::container::block_entity_meta_at((6, 101, 4)).unwrap();
    assert_eq!(restored_metas[5].as_ref().map(|m| m.level("sharpness")), Some(5));
    drop(world);

    // Orientation sur les 6 faces (`ShulkerBoxBlock.getStateForPlacement`).
    for (face, expected) in [
        (crate::world::chunk::Face::Up, "up"),
        (crate::world::chunk::Face::Down, "down"),
        (crate::world::chunk::Face::North, "north"),
        (crate::world::chunk::Face::South, "south"),
        (crate::world::chunk::Face::West, "west"),
        (crate::world::chunk::Face::East, "east"),
    ] {
        let st = crate::app::gameplay::placement_state(
            red,
            face,
            Point3::new(0.5, 0.0, 0.5),
            0,
            0.0,
        );
        assert_eq!(property(st, "facing"), Some(expected), "{face:?}");
    }

    // Créatif non vide : dépose la boîte avec son contenu (`playerWillDestroy`).
    let creative_pos = (8, 100, 4);
    app.game_mode = crate::gamerules::GameMode::Creative;
    block_entity::store(creative_pos, BlockEntity::ShulkerBox(state.clone()));
    crate::container::store_block_entity_meta(creative_pos, metas.clone());
    let before = app.items.len();
    app.drop_contents(creative_pos, red);
    assert_eq!(app.items.len(), before + 1);
    assert_eq!(app.items.last().unwrap().block_id, red);
    assert!(app.items.last().unwrap().meta.as_ref().is_some_and(|m| m.block_entity_items.len() == 2));

    // Créatif vide : rien (`playerWillDestroy` ne dépose que non vide).
    let empty_creative = (10, 100, 4);
    block_entity::store(empty_creative, BlockEntity::ShulkerBox(ShulkerBoxState::new()));
    let before = app.items.len();
    app.drop_contents(empty_creative, red);
    assert_eq!(app.items.len(), before, "créatif vide : aucun drop");
    assert!(!block_entity::is_registered(empty_creative));

    // Survie vide : la boîte simple tombe.
    app.game_mode = crate::gamerules::GameMode::Survival;
    let empty_survival = (12, 100, 4);
    block_entity::store(empty_survival, BlockEntity::ShulkerBox(ShulkerBoxState::new()));
    let before = app.items.len();
    app.drop_contents(empty_survival, red);
    assert_eq!(app.items.len(), before + 1);
    assert_eq!(app.items.last().unwrap().block_id, red);
    assert!(app.items.last().unwrap().meta.is_none());

    // Bloc ouvert cassé : le contenu vivant suit l'item, aucune résurrection.
    let open_pos = (14, 100, 4);
    app.world.lock().unwrap().set_block_world(open_pos.0, open_pos.1, open_pos.2, red);
    block_entity::store(
        open_pos,
        BlockEntity::ShulkerBox({
            let mut s = ShulkerBoxState::new();
            s.slots[2] = ItemStack::new(BLOCK_STONE, 1);
            s
        }),
    );
    app.open_shulker_box(open_pos);
    {
        let c = app.container.as_mut().unwrap();
        c.cursor = ItemStack::new(BLOCK_STONE, 9);
        c.click(SlotRef::Chest(3), false, &mut app.inventory);
    }
    app.world
        .lock()
        .unwrap()
        .set_block_world(open_pos.0, open_pos.1, open_pos.2, BLOCK_AIR);
    app.drop_contents(open_pos, red);
    let dropped_meta = app
        .items
        .last()
        .and_then(|e| e.meta.clone())
        .expect("contenu de la fenêtre ouverte");
    assert!(dropped_meta.block_entity_items.iter().any(|i| i.slot == 3 && i.count == 9));
    app.close_container();
    assert!(
        !block_entity::is_registered(open_pos),
        "pas de résurrection à la fermeture"
    );
    block_entity::clear_item_meta(open_pos);
}

/// Hopper (aspire/pousse, refuse une boîte de shulker) et distributeur
/// (`ShulkerBoxDispenseBehavior` : orientation, contenu, échec sonore).
#[test]
fn shulker_hopper_et_distributeur() {
    data();
    let (_app, _guard) = fresh_app();
    let red = block_id("red_shulker_box");
    let dispenser_id = block_id("dispenser");

    // Hopper : aspiration depuis une boîte de shulker au-dessus.
    let mut map: crate::world::world::PosMap<BlockEntity> = Default::default();
    let suck_shulker = (20, 101, 0);
    let suck_hopper = (20, 100, 0);
    let mut sh = ShulkerBoxState::new();
    sh.slots[0] = ItemStack::new(BLOCK_STONE, 2);
    map.insert(suck_shulker, BlockEntity::ShulkerBox(sh));
    let mut h = HopperState::default();
    h.tick(suck_hopper, &mut map);
    assert_eq!(h.slots[0], ItemStack::new(BLOCK_STONE, 1), "aspiré");
    match map.get(&suck_shulker) {
        Some(BlockEntity::ShulkerBox(s)) => {
            assert_eq!(s.slots[0], ItemStack::new(BLOCK_STONE, 1))
        }
        other => panic!("shulker attendu {other:?}"),
    }

    // Poussée du hopper vers la boîte en dessous.
    let shulker_pos = (20, 100, 0);
    let hopper_pos = (20, 101, 0);
    map.insert(shulker_pos, BlockEntity::ShulkerBox(ShulkerBoxState::new()));
    let mut h = HopperState::default();
    h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
    h.tick(hopper_pos, &mut map);
    assert!(h.is_empty());
    match map.get(&shulker_pos) {
        Some(BlockEntity::ShulkerBox(s)) => assert_eq!(s.slots[0], ItemStack::new(BLOCK_STONE, 1)),
        other => panic!("shulker attendu {other:?}"),
    }

    // Entrée d'une boîte de shulker refusée (`canPlaceItemThroughFace`).
    map.insert(shulker_pos, BlockEntity::ShulkerBox(ShulkerBoxState::new()));
    let mut h = HopperState::default();
    h.slots[0] = ItemStack::new(red, 1);
    h.tick(hopper_pos, &mut map);
    assert_eq!(h.slots[0].id, red, "boîte de shulker conservée dans le hopper");
    match map.get(&shulker_pos) {
        Some(BlockEntity::ShulkerBox(s)) => assert!(s.is_empty()),
        other => panic!("shulker attendu {other:?}"),
    }

    // Distributeur : pose devant, `facing` horizontal si le dessous de la
    // cible est vide, sinon `up` ; contenu/nom restaurés depuis la pile.
    let mut world = empty_world(&[(0, 0)]);
    let dpos = (10, 100, 10);
    let front = (10, 100, 11);
    let below = (10, 99, 11);
    let dst = state_with(dispenser_id, &[("facing", "south"), ("triggered", "false")]).unwrap();
    world.set_state_world(dpos.0, dpos.1, dpos.2, dst);
    let mut src_state = ShulkerBoxState::new();
    src_state.slots[0] = ItemStack::new(BLOCK_STONE, 4);
    src_state.custom_name = Some("Distribuée".to_string());
    let src_meta = shulker_box::item_meta_from_state(&src_state, &[], |_| None);
    let mut be = block_entity::DispenserState::new(false);
    be.slots[0] = ItemStack::new(red, 1);
    block_entity::store(dpos, BlockEntity::Dispenser(be));
    crate::container::store_block_entity_meta(dpos, vec![Some(src_meta)]);
    let mut dirty = Vec::new();
    assert!(block_entity::dispenser::dispense_from(&mut world, dpos, &mut dirty));
    let _ = world.take_dispenser_sounds();
    assert_eq!(world.get_block_world(front.0, front.1, front.2), red);
    assert_eq!(
        property(world.get_state_world(front.0, front.1, front.2), "facing"),
        Some("south"),
        "dessous vide → direction du distributeur"
    );
    match block_entity::get(front) {
        Some(BlockEntity::ShulkerBox(s)) => {
            assert_eq!(s.slots[0], ItemStack::new(BLOCK_STONE, 4));
            assert_eq!(s.custom_name.as_deref(), Some("Distribuée"));
        }
        other => panic!("boîte posée par le distributeur attendue, obtenu {other:?}"),
    }
    let sounds = {
        // Le son a été drainé ci-dessus : on revérifie sur un second essai.
        let mut w = empty_world(&[(0, 0)]);
        let dpos2 = (2, 100, 2);
        let front2 = (2, 100, 3);
        w.set_state_world(
            dpos2.0,
            dpos2.1,
            dpos2.2,
            state_with(dispenser_id, &[("facing", "south"), ("triggered", "false")]).unwrap(),
        );
        w.set_block_world(front2.0, front2.1, front2.2, BLOCK_STONE); // bloqué
        let mut be = block_entity::DispenserState::new(false);
        be.slots[0] = ItemStack::new(red, 1);
        block_entity::store(dpos2, BlockEntity::Dispenser(be));
        let mut dirty = Vec::new();
        assert!(block_entity::dispenser::dispense_from(&mut w, dpos2, &mut dirty));
        assert_eq!(w.get_block_world(front2.0, front2.1, front2.2), BLOCK_STONE);
        let s = w.take_dispenser_sounds();
        assert!(s.iter().any(|(_, name, _, _)| *name == "block.dispenser.fail"));
        assert!(matches!(
            block_entity::get(dpos2),
            Some(BlockEntity::Dispenser(d)) if d.slots[0].id == red
        ));
        s
    };
    let _ = sounds;
    // Dessous solide → `facing=up`.
    world.set_state_world(dpos.0, dpos.1, dpos.2, dst);
    world.set_block_world(front.0, front.1, front.2, BLOCK_AIR);
    world.set_block_world(below.0, below.1, below.2, BLOCK_STONE);
    let mut be = block_entity::DispenserState::new(false);
    be.slots[0] = ItemStack::new(red, 1);
    block_entity::store(dpos, BlockEntity::Dispenser(be));
    let mut dirty = Vec::new();
    assert!(block_entity::dispenser::dispense_from(&mut world, dpos, &mut dirty));
    assert_eq!(
        property(world.get_state_world(front.0, front.1, front.2), "facing"),
        Some("up")
    );
    let _ = world.take_dispenser_sounds();
    block_entity::forget(dpos);
    block_entity::forget(front);
    block_entity::forget((2, 100, 2));
}

/// Coffre de l'Ender : menu 3×9 (`generic_54.png`, titre `container.enderchest`),
/// dépôt/retrait/fermeture, inventaire partagé entre deux coffres du même
/// joueur, bloc au-dessus conducteur, aucun block entity pour les hoppers,
/// butin 8 obsidiennes sans soie / coffre avec soie.
#[test]
fn ender_chest_ui_persistance_et_casse() {
    data();
    let (mut app, _guard) = fresh_app();
    let ender = block_id("ender_chest");
    let p1 = (2, 100, 2);
    let p2 = (4, 100, 2);
    app.world = Arc::new(Mutex::new(empty_world(&[(0, 0)])));
    {
        let mut w = app.world.lock().unwrap();
        w.set_block_world(p1.0, p1.1, p1.2, ender);
        w.set_block_world(p2.0, p2.1, p2.2, ender);
    }
    app.open_ender_chest(p1);
    assert!(app.inventory.open);
    {
        let c = app.container.as_ref().unwrap();
        assert_eq!(c.kind, ContainerKind::Chest);
        assert!(c.ender.is_some());
        assert_eq!(c.container_slots(), 27);
        let layout = crate::ui::container::container_layout(
            ContainerKind::Chest,
            320.0,
            240.0,
            1.0,
        );
        assert_eq!(layout.texture, "minecraft_textures_gui_container_generic_54");
        assert_eq!(layout.panel[3], 168.0);
        assert_eq!(crate::ui::container::container_title(c, &layout), "Ender Chest");
        assert_eq!(
            crate::ui::container::container_title(c, &layout),
            crate::ui::lang_or("container.enderchest", "Ender Chest")
        );
    }
    // Dépôt + shift-clic.
    {
        let c = app.container.as_mut().unwrap();
        c.cursor = ItemStack::new(BLOCK_STONE, 9);
        c.click(SlotRef::Chest(1), false, &mut app.inventory);
        assert!(c.cursor.is_empty());
        app.inventory.slots[9] = ItemStack::new(crate::world::chunk::BLOCK_DIRT, 4);
        c.quick_move(SlotRef::Player(9), &mut app.inventory);
        assert!(app.inventory.slots[9].is_empty());
    }
    app.close_container();
    let local = ender_chest::LOCAL_PLAYER_UUID;
    let stored = app.ender_chests.get(local).expect("inventaire Ender sauvegardé").clone();
    assert_eq!(stored.slots[1], ItemStack::new(BLOCK_STONE, 9));
    assert_eq!(stored.slots[0], ItemStack::new(crate::world::chunk::BLOCK_DIRT, 4));
    assert!(block_entity::get(p1).is_none(), "aucun contenu dans le bloc");

    // Deuxième coffre (autre position) : même inventaire du joueur.
    app.open_ender_chest(p2);
    assert_eq!(
        app.container
            .as_ref()
            .unwrap()
            .slot_stack(SlotRef::Chest(1), &app.inventory),
        ItemStack::new(BLOCK_STONE, 9)
    );
    // Retrait vers le curseur.
    {
        let c = app.container.as_mut().unwrap();
        c.click(SlotRef::Chest(1), false, &mut app.inventory);
        assert_eq!(c.cursor.count, 9);
        c.cursor = ItemStack::EMPTY;
    }
    app.close_container();
    assert!(app
        .ender_chests
        .get(local)
        .unwrap()
        .slots[1]
        .is_empty());

    // Bloc conducteur au-dessus : `EnderChestBlock.use` n'ouvre pas.
    {
        let mut w = app.world.lock().unwrap();
        w.set_block_world(p2.0, p2.1 + 1, p2.2, BLOCK_STONE);
    }
    app.open_ender_chest(p2);
    assert!(app.container.is_none(), "bloc plein au-dessus : pas d'ouverture");
    {
        let mut w = app.world.lock().unwrap();
        w.set_block_world(p2.0, p2.1 + 1, p2.2, BLOCK_AIR);
    }

    // Hoppers : aucun block entity → aucun conteneur à proximité.
    let mut map: crate::world::world::PosMap<BlockEntity> = Default::default();
    let mut h = HopperState::default();
    h.slots[0] = ItemStack::new(BLOCK_STONE, 1);
    h.tick((p2.0, p2.1 + 1, p2.2), &mut map);
    assert_eq!(h.slots[0].count, 1, "un hopper au-dessus n'insère rien");
    assert!(h.is_empty() == false);
    assert!(block_entity::get(p2).is_none());

    // Butin : le coffre de l'Ender exige une pioche
    // (`requiresCorrectToolForDrops`) ; sans soie 8 obsidiennes, avec soie le
    // bloc `ender_chest`.
    let mut rng = 0x1234u32;
    let bare = crate::app::gameplay::resolve_block_drops_state_tool(
        ender,
        default_state(ender),
        None,
        crate::minecraft_data::loot::HeldTool::NONE,
        &mut rng,
    );
    assert!(bare.is_empty(), "main nue : rien (requiresCorrectToolForDrops)");
    let pick = crate::minecraft_data::loot::HeldTool::new("wooden_pickaxe", true);
    let drops = crate::app::gameplay::resolve_block_drops_state_tool(
        ender,
        default_state(ender),
        None,
        pick,
        &mut rng,
    );
    assert_eq!(drops.len(), 1, "pioche sans soie : obsidienne");
    let obsidian = block_id("obsidian");
    assert_eq!(drops[0].block_id, obsidian);
    assert_eq!(drops[0].count, 8);
    const SILK: &[(&str, i32)] = &[("silk_touch", 1)];
    let silk = crate::minecraft_data::loot::HeldTool {
        item: Some("diamond_pickaxe"),
        enchantments: SILK,
        shears: false,
        correct_for_drops: true,
    };
    let drops = crate::app::gameplay::resolve_block_drops_state_tool(
        ender,
        default_state(ender),
        None,
        silk,
        &mut rng,
    );
    assert_eq!(drops.len(), 1);
    assert_eq!(drops[0].block_id, ender, "soie : le bloc ender_chest");
    assert_eq!(drops[0].count, 1);
}

/// Sons des boîtes de shulker (`sounds.json` 1.20.1).
#[test]
fn sons_des_boites_de_shulker() {
    let open = crate::audio::SoundEvent::ShulkerBoxOpen.spec();
    assert_eq!(open.name.to_string(), "block.shulker_box.open");
    assert_eq!(open.files, &["block/shulker_box/open"]);
    assert_eq!(open.volume, 0.5);
    assert_eq!(open.pitch_range, (0.9, 1.0));
    let close = crate::audio::SoundEvent::ShulkerBoxClose.spec();
    assert_eq!(close.name.to_string(), "block.shulker_box.close");
    assert_eq!(close.files, &["block/shulker_box/close"]);
    assert_eq!(close.volume, 0.5);
    assert_eq!(close.pitch_range, (0.9, 1.0));
}

/// Clic droit réel (`process_actions`) sur boîte de shulker et coffre de
/// l'Ender ; spectateur inerte.
#[test]
fn clic_droit_process_actions_shulker_et_ender() {
    data();
    let (mut app, _guard) = fresh_app();
    let shulker = block_id("red_shulker_box");
    let ender = block_id("ender_chest");
    let mut world = empty_world(&[(0, 0)]);
    // Regard vers le nord (-Z) depuis z=5.5 vers z=3.
    world.set_block_world(2, 92, 3, shulker);
    world.set_block_world(3, 92, 3, ender);
    app.world = Arc::new(Mutex::new(world));
    let mut player = crate::physics::PlayerPhysics::new(Point3::new(2.5, 91.0, 5.5));
    player.camera.yaw = 270.0;
    player.camera.pitch = 0.0;
    app.player = Some(player);

    app.input_state.pressed_mouse.insert(MouseButton::Right);
    app.process_actions(&[]);
    assert_eq!(
        app.container.as_ref().map(|c| c.kind),
        Some(ContainerKind::ShulkerBox),
        "clic droit : boîte de shulker ouverte"
    );
    app.close_container();
    app.right_click_delay = 0;

    // Déplace le joueur devant le coffre de l'Ender (x=3.5).
    app.player.as_mut().unwrap().position.x = 3.5;
    app.player.as_mut().unwrap().prev_position.x = 3.5;
    app.process_actions(&[]);
    assert!(app.container.as_ref().is_some_and(|c| c.ender.is_some()));
    app.close_container();

    // Spectateur : aucune ouverture.
    app.game_mode = crate::gamerules::GameMode::Spectator;
    app.right_click_delay = 0;
    app.container = None;
    app.process_actions(&[]);
    assert!(app.container.is_none(), "spectateur inerte");
    block_entity::clear_registry();
    crate::container::clear_all_block_entity_meta();
}

/// Persistance native `block_entities.json` d'une boîte de shulker (slots,
/// métadonnées, table de butin, nom) via `to_saved`/`import_all`.
#[test]
fn shulker_persistance_native_json() {
    data();
    let (_app, _guard) = fresh_app();
    let pos = (30, 100, 30);
    let mut state = ShulkerBoxState::new();
    state.slots[2] = ItemStack::new(BLOCK_STONE, 17);
    state.loot_table = crate::minecraft_data::loot::index_of("chests/desert_pyramid");
    state.custom_name = Some("Stock".to_string());
    block_entity::store(pos, BlockEntity::ShulkerBox(state));
    let mut meta = ItemMeta::new();
    meta.add("unbreaking", 2);
    meta.custom_name = Some("Bloc".to_string());
    let mut metas = vec![None; SHULKER_BOX_SLOTS];
    metas[2] = Some(meta.clone());
    crate::container::store_block_entity_meta(pos, metas);

    let exported = block_entity::export_all();
    let entry = exported
        .iter()
        .find(|e| e.pos == [30, 100, 30])
        .expect("entrée shulker");
    assert_eq!(entry.kind, "shulker_box");
    let json = serde_json::to_string(entry).unwrap();
    let back: crate::saves::SavedBlockEntity = serde_json::from_str(&json).unwrap();
    assert_eq!(back, *entry);
    block_entity::import_all(std::slice::from_ref(&back));
    let restored = match block_entity::get(pos) {
        Some(BlockEntity::ShulkerBox(s)) => s,
        other => panic!("shulker restauré attendu, obtenu {other:?}"),
    };
    assert_eq!(restored.slots[2], ItemStack::new(BLOCK_STONE, 17));
    assert_eq!(
        restored.loot_table,
        crate::minecraft_data::loot::index_of("chests/desert_pyramid")
    );
    assert_eq!(restored.custom_name.as_deref(), Some("Stock"));
    let restored_metas = crate::container::block_entity_meta_at(pos).expect("métas");
    assert_eq!(restored_metas[2].as_ref(), Some(&meta));
    block_entity::forget(pos);
    crate::container::clear_all_block_entity_meta();
}
