## [Unreleased]

### Moteur blocs : classification dense des états traversés (`Entity.checkInsideBlocks`)
- **`world/block/environment.rs`** : nouvelle table dense `état → drapeaux`
  (`inside_state_flags`, `INSIDE_WATER/BUBBLE_COLUMN/LAVA/FIRE/CACTUS/
  POWDER_SNOW/*_CAULDRON/SWEET_BERRY_AGED/WITHER_ROSE/CAMPFIRE/
  BIG_DRIPLEAF_NONE`) construite une fois depuis le calcul direct
  exhaustif (`inside_state_flags_direct`). Les scans par cellule d'AABB du
  joueur (`app/gameplay.rs::update_environment`) et des mobs
  (`entity/mob.rs::refresh_inside_blocks` + escalade poudreuse) lisent ces
  drapeaux au lieu de refaire `block_name` + `match` + `property` par
  cellule et par tick ; la classification `sweet_berry_bush` tient compte de
  `age > 0` et `big_dripleaf` de `tilt=none`.
- **`world/block/bubble_column.rs`** : `effect_for_state_and_above` réutilise
  l'état déjà lu par le scan (plus de double lecture monde ni de second
  `block_of_state`/`block_name` par cellule de colonne de bulles).
- **Tests** : `drapeaux_etats_traverses_equivalents_au_calcul_direct`
  (exhaustif sur tous les états + hors registre),
  `drapeaux_etats_traverses_familles_vanilla` ; `bench_drapeaux_traverses`
  (`#[ignore]`, 2 000 000 d'appels sur 12 états courants, meilleur de 3
  passes) : **14,84 ms → 3,93 ms (×3,77)**. 258 tests `world::block::`, 302
  tests `entity::mob::tests` et tests ciblés `app::gameplay` verts.

