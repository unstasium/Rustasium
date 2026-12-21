// container/recipe.rs - Recherche de recettes (shaped/shapeless) depuis `recipes.json` (Prismarine)

/// Recherche une recette correspondant à une grille 3x3 d'ids de blocs.
/// Gère les recettes `shaped` (avec glissement et **miroir**, comme `ShapedRecipe`)
/// et `shapeless` (multiset), via `recipes.json` (Prismarine).
/// Retourne (id de bloc résultat, quantité).
pub fn find_recipe(grid: &[u16; 9]) -> Option<(u16, u32)> {
    use crate::minecraft_data::{self, Recipe};

    let block_to_item = |b: u16| -> Option<u32> {
        let name = minecraft_data::block_name(b);
        minecraft_data::item_id_by_name(name)
    };

    for result_item in minecraft_data::all_recipe_results() {
        let Some(recipes) = minecraft_data::recipes_for(result_item) else {
            continue;
        };
        for r in recipes {
            match r {
                Recipe::Shaped { shape, result } => {
                    let (h, w, cells) = normalize_shape(shape);
                    if h == 0 || h > 3 || w > 3 {
                        continue;
                    }
                    if shaped_matches(grid, &cells, h, w, false)
                        || shaped_matches(grid, &cells, h, w, true)
                    {
                        return to_block_result(&result);
                    }
                }
                Recipe::Shapeless {
                    ingredients,
                    result,
                } => {
                    let mut want: Vec<u32> = ingredients.clone();
                    let mut have: Vec<u32> = grid
                        .iter()
                        .filter(|&&g| g != 0)
                        .filter_map(|&g| block_to_item(g))
                        .collect();
                    if want.len() != have.len() {
                        continue;
                    }
                    want.sort();
                    have.sort();
                    if want == have {
                        return to_block_result(&result);
                    }
                }
            }
        }
    }
    None
}

fn to_block_result(result: &(u32, u32)) -> Option<(u16, u32)> {
    use crate::minecraft_data;
    let name = minecraft_data::item_name_by_id(result.0)?;
    let blk = minecraft_data::id_by_name(name).unwrap_or(0);
    if blk == 0 {
        None
    } else {
        Some((blk, result.1))
    }
}

/// Teste une forme normalisée contre la grille, avec glissement et miroir optionnel.
fn shaped_matches(grid: &[u16; 9], cells: &[Vec<u32>], h: usize, w: usize, mirror: bool) -> bool {
    use crate::minecraft_data;
    let block_to_item =
        |b: u16| -> Option<u32> { minecraft_data::item_id_by_name(minecraft_data::block_name(b)) };

    for oy in 0..=(3 - h) {
        for ox in 0..=(3 - w) {
            let mut ok = true;
            for gy in 0..3 {
                for gx in 0..3 {
                    let gid = grid[gy * 3 + gx];
                    let expected = if gy >= oy && gy < oy + h && gx >= ox && gx < ox + w {
                        let cx = if mirror { w - 1 - (gx - ox) } else { gx - ox };
                        cells[gy - oy][cx]
                    } else {
                        u32::MAX
                    };
                    let want_item = if expected == u32::MAX {
                        None
                    } else {
                        Some(expected)
                    };
                    let got_item = if gid == 0 { None } else { block_to_item(gid) };
                    if want_item != got_item {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    break;
                }
            }
            if ok {
                return true;
            }
        }
    }
    false
}

/// Retire les lignes/colonnes vides d'une forme de recette ; renvoie (h, w, cellules).
fn normalize_shape(shape: &[Vec<u32>]) -> (usize, usize, Vec<Vec<u32>>) {
    let rows = shape.len();
    if rows == 0 {
        return (0, 0, Vec::new());
    }
    let cols = shape.iter().map(|r| r.len()).max().unwrap_or(0);
    if cols == 0 {
        return (0, 0, Vec::new());
    }
    let empty = |v: &&Vec<u32>| v.iter().all(|&c| c == u32::MAX);
    let top = shape.iter().position(|r| !empty(&r)).unwrap_or(0);
    let bottom = shape
        .iter()
        .rposition(|r| !empty(&r))
        .map(|i| i + 1)
        .unwrap_or(rows);
    let col_empty = |c: usize| {
        shape
            .iter()
            .all(|r| r.get(c).copied().unwrap_or(u32::MAX) == u32::MAX)
    };
    let left = (0..cols).find(|&c| !col_empty(c)).unwrap_or(0);
    let right = (0..cols)
        .rev()
        .find(|&c| !col_empty(c))
        .map(|c| c + 1)
        .unwrap_or(cols);
    let h = bottom - top;
    let w = right - left;
    let mut out = Vec::with_capacity(h);
    for r in top..bottom {
        let mut row = Vec::with_capacity(w);
        for c in left..right {
            row.push(shape[r].get(c).copied().unwrap_or(u32::MAX));
        }
        out.push(row);
    }
    (h, w, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_CRAFTING_TABLE, BLOCK_OAK_PLANKS};

    #[test]
    fn recipe_2x2_planks_makes_crafting_table() {
        // Nécessite les données Prismarine locales (`./minecraft_data_json`).
        if !crate::minecraft_data::init() {
            return;
        }
        let mut grid = [0u16; 9];
        grid[0] = BLOCK_OAK_PLANKS;
        grid[1] = BLOCK_OAK_PLANKS;
        grid[3] = BLOCK_OAK_PLANKS;
        grid[4] = BLOCK_OAK_PLANKS;
        assert_eq!(
            find_recipe(&grid).map(|(id, _)| id),
            Some(BLOCK_CRAFTING_TABLE)
        );
    }

    #[test]
    fn shapeless_recipe_matches() {
        if !crate::minecraft_data::init() {
            return;
        }
        // 1 bûche -> 4 planches (shapeless) : la grille ne contient que la bûche.
        let mut grid = [0u16; 9];
        grid[0] = crate::world::chunk::BLOCK_OAK_LOG;
        assert_eq!(find_recipe(&grid).map(|(id, _)| id), Some(BLOCK_OAK_PLANKS));
    }
}
