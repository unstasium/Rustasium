// advancements/tree.rs — Arbre d'onglet + layout Vanilla des nœuds.
//
// Portage fidèle de `net.minecraft.advancements.TreeNodePosition` (1.20.1),
// l'algorithme de Walker/Reingold–Tilford utilisé par le serveur pour placer
// les advancements (`ServerAdvancementManager.apply` → `TreeNodePosition.run`
// sur chaque racine avec display) :
//
//   run(racine) :
//     n = new TreeNodePosition(racine, parent=null, prevSibling=null, 1, 0)
//     n.firstWalk()                       // y par sous-arbre + apportion/moveSubtree
//     min = n.secondWalk(0, 0, n.y)       // y final (mod accumulés) + profondeur x
//     if min < 0: n.thirdWalk(-min)       // renormalise au-dessus de 0
//     n.finalizePosition()                // display.setLocation(x = profondeur, y)
//
//   AdvancementWidget lit ensuite `display.getX()/getY()` :
//     pixel_x = floor(x * 28), pixel_y = floor(y * 27)
//
// Différences assumées :
//   * l'ordre des enfants (itération `HashMap` côté Vanilla) est trié par id
//     dans `minecraft_data::advancements` — déterministe ;
//   * les advancements sans `display` traversés (ex. `recipes/*`) ne créent pas
//     de nœud mais transmettent leurs enfants au parent visible (comme
//     `TreeNodePosition.addChild`) ;
//   * les nœuds `hidden` occupent leur place (Vanilla) mais ne sont ni dessinés
//     ni survolables tant que non obtenus — sans progression, ils restent
//     invisibles (documenté dans `advancements.rs`).

use crate::minecraft_data::AdvancementRegistry;
use std::collections::HashMap;

/// `AdvancementWidget.y` (colonne) : `Mth.floor(display.x * 28)`.
pub fn pixel_x(x: i32) -> i32 {
    (x as f32 * 28.0).floor() as i32
}

/// `AdvancementWidget.z` (ordonnée) : `Mth.floor(display.y * 27)`.
pub fn pixel_y(y: f32) -> i32 {
    (y * 27.0).floor() as i32
}

/// Un nœud affichable (advancement avec `display`).
#[derive(Debug, Clone)]
pub struct WidgetNode {
    pub id: String,
    /// Parent visible (index dans `nodes`).
    pub parent: Option<usize>,
    /// Profondeur (`DisplayInfo.x`, entier ≥ 0).
    pub x: i32,
    /// Position flottante (`DisplayInfo.y`).
    pub y: f32,
    /// Enfants visibles (indices).
    pub children: Vec<usize>,
}

impl WidgetNode {
    /// `AdvancementWidget.y` en pixels (colonne).
    pub fn px(&self) -> i32 {
        pixel_x(self.x)
    }

    /// `AdvancementWidget.z` en pixels (ordonnée).
    pub fn py(&self) -> i32 {
        pixel_y(self.y)
    }
}

/// Lien de connectivité parent → enfant (indices de `nodes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub parent: usize,
    pub child: usize,
}

/// Arbre d'un onglet (une racine avec `display`).
pub struct TabTree {
    pub root: String,
    pub nodes: Vec<WidgetNode>,
    by_id: HashMap<String, usize>,
    /// `(min_x, min_y, max_x, max_y)` — mêmes bornes que `AdvancementTab.addWidget`
    /// (nœuds 28×27 à partir de leur position pixel).
    bounds: (i32, i32, i32, i32),
}

impl TabTree {
    /// Construit l'arbre d'un onglet : nœuds visibles + positions calculées.
    pub fn build(reg: &AdvancementRegistry, root: &str) -> TabTree {
        let mut layout = LayoutTree::new();
        let mut ids: Vec<String> = Vec::new();
        layout.push_visible(None, None, 1, root.to_string(), &mut ids);
        add_children(reg, &mut layout, &mut ids, root, 0, None);
        layout.run();

        let nodes: Vec<WidgetNode> = (0..layout.nodes.len())
            .map(|i| WidgetNode {
                id: ids[i].clone(),
                parent: layout.nodes[i].parent,
                x: layout.nodes[i].x,
                y: layout.nodes[i].y,
                children: layout.nodes[i].children.clone(),
            })
            .collect();

        let mut by_id = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            by_id.insert(node.id.clone(), i);
        }

        // Bornes `AdvancementTab.addWidget` : min/max des nœuds 28×27.
        let mut bounds = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for node in &nodes {
            let (px, py) = (node.px(), node.py());
            bounds.0 = bounds.0.min(px);
            bounds.1 = bounds.1.min(py);
            bounds.2 = bounds.2.max(px + 28);
            bounds.3 = bounds.3.max(py + 27);
        }
        if nodes.is_empty() {
            bounds = (0, 0, 0, 0);
        }

        TabTree {
            root: root.to_string(),
            nodes,
            by_id,
            bounds,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn node(&self, id: &str) -> Option<&WidgetNode> {
        self.by_id.get(id).map(|i| &self.nodes[*i])
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// Bornes du contenu `(min_x, min_y, max_x, max_y)` en pixels.
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        self.bounds
    }

    /// Liens de connectivité (un par nœud à parent visible).
    pub fn links(&self) -> Vec<Link> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                n.parent.map(|p| Link {
                    parent: p,
                    child: i,
                })
            })
            .collect()
    }

    /// `AdvancementWidget.isMouseOver` (bornes inclusives, nœud 26×26) sur le
    /// contenu décalé de `(scroll_x, scroll_y)`. Ordre d'itération = ordre
    /// d'insertion Vanilla (`LinkedHashMap`), racine d'abord.
    pub fn widget_at(&self, scroll_x: i32, scroll_y: i32, mx: i32, my: i32) -> Option<usize> {
        self.nodes.iter().enumerate().position(|(_, n)| {
            let x = scroll_x + n.px();
            let y = scroll_y + n.py();
            mx >= x && mx <= x + 26 && my >= y && my <= y + 26
        })
    }

    /// Défilement borné (`AdvancementTab.scroll`) : `(scroll_x, scroll_y)`.
    /// Vanilla : ne bouge un axe que si le contenu dépasse la fenêtre
    /// (234×113) ; bornes `[-(max - 234), 0]` et `[-(max - 113), 0]`.
    pub fn scroll(&self, scroll_x: f64, scroll_y: f64, dx: f64, dy: f64) -> (f64, f64) {
        let (min_x, min_y, max_x, max_y) = self.bounds;
        let mut sx = scroll_x;
        let mut sy = scroll_y;
        if max_x - min_x > 234 {
            sx = (sx + dx).clamp(-((max_x - 234) as f64), 0.0);
        }
        if max_y - min_y > 113 {
            sy = (sy + dy).clamp(-((max_y - 113) as f64), 0.0);
        }
        (sx, sy)
    }

    /// Défilement centré initial (`AdvancementTab.drawContents`) :
    /// `117 - (max_x + min_x) / 2`, `56 - (max_y + min_y) / 2` (division entière).
    pub fn centered_scroll(&self) -> (f64, f64) {
        let (min_x, min_y, max_x, max_y) = self.bounds;
        (
            (117 - (max_x + min_x) / 2) as f64,
            (56 - (max_y + min_y) / 2) as f64,
        )
    }
}

/// Descend les enfants d'un advancement : les nœuds avec `display` sont
/// ajoutés, les invisibles transmettent leurs enfants (comme
/// `TreeNodePosition.addChild`).
fn add_children(
    reg: &AdvancementRegistry,
    layout: &mut LayoutTree,
    ids: &mut Vec<String>,
    parent_id: &str,
    parent_idx: usize,
    mut prev_sibling: Option<usize>,
) -> Option<usize> {
    let Some(def) = reg.get(parent_id) else {
        return prev_sibling;
    };
    for child_id in &def.children {
        let Some(child) = reg.get(child_id) else {
            continue;
        };
        if child.display.is_some() {
            // `TreeNodePosition.addChild` : childIndex = taille des enfants + 1.
            let child_index = layout.nodes[parent_idx].children.len() as i32 + 1;
            let idx = layout.push_visible(
                Some(parent_idx),
                prev_sibling,
                child_index,
                child_id.clone(),
                ids,
            );
            layout.nodes[parent_idx].children.push(idx);
            prev_sibling = Some(idx);
            // Le constructeur `TreeNodePosition` traite les enfants du nouveau
            // nœud (visible) : récursion avec le nœud enfant comme parent.
            add_children(reg, layout, ids, child_id, idx, None);
        } else {
            prev_sibling = add_children(reg, layout, ids, child_id, parent_idx, prev_sibling);
        }
    }
    prev_sibling
}

// ───────────────────── Portage de `TreeNodePosition` ────────────────────────

/// Nœud interne du layout (`TreeNodePosition`).
struct LayoutNode {
    parent: Option<usize>,
    previous_sibling: Option<usize>,
    child_index: i32,
    children: Vec<usize>,
    ancestor: Option<usize>,
    thread: Option<usize>,
    x: i32,
    y: f32,
    mod_: f32,
    change: f32,
    shift: f32,
}

struct LayoutTree {
    nodes: Vec<LayoutNode>,
}

impl LayoutTree {
    fn new() -> Self {
        LayoutTree { nodes: Vec::new() }
    }

    fn push_visible(
        &mut self,
        parent: Option<usize>,
        previous_sibling: Option<usize>,
        child_index: i32,
        id: String,
        ids: &mut Vec<String>,
    ) -> usize {
        let idx = self.nodes.len();
        self.nodes.push(LayoutNode {
            parent,
            previous_sibling,
            child_index,
            children: Vec::new(),
            ancestor: None,
            thread: None,
            x: 0,
            y: -1.0,
            mod_: 0.0,
            change: 0.0,
            shift: 0.0,
        });
        ids.push(id);
        idx
    }

    /// `TreeNodePosition.run(racine)`.
    fn run(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        self.first_walk(0);
        let min = self.second_walk(0, 0.0, 0, self.nodes[0].y);
        if min < 0.0 {
            self.third_walk(0, -min);
        }
    }

    /// `firstWalk` : position initiale par sous-arbre.
    fn first_walk(&mut self, i: usize) {
        if self.nodes[i].children.is_empty() {
            self.nodes[i].y = match self.nodes[i].previous_sibling {
                Some(s) => self.nodes[s].y + 1.0,
                None => 0.0,
            };
            return;
        }
        let children = self.nodes[i].children.clone();
        let mut prev: Option<usize> = None;
        for c in children {
            self.first_walk(c);
            let default_ancestor = prev.unwrap_or(c);
            prev = Some(self.apportion(c, default_ancestor));
        }
        self.execute_shifts(i);
        let first = self.nodes[i].children[0];
        let last = *self.nodes[i].children.last().unwrap();
        let mid = (self.nodes[first].y + self.nodes[last].y) / 2.0;
        if let Some(s) = self.nodes[i].previous_sibling {
            self.nodes[i].y = self.nodes[s].y + 1.0;
            self.nodes[i].mod_ = self.nodes[i].y - mid;
        } else {
            self.nodes[i].y = mid;
        }
    }

    /// `secondWalk` : `y += mod`, `x = profondeur`, renvoie le minimum.
    fn second_walk(&mut self, i: usize, mod_: f32, depth: i32, mut min: f32) -> f32 {
        self.nodes[i].y += mod_;
        self.nodes[i].x = depth;
        if self.nodes[i].y < min {
            min = self.nodes[i].y;
        }
        let children = self.nodes[i].children.clone();
        for c in children {
            let child_mod = mod_ + self.nodes[i].mod_;
            min = self.second_walk(c, child_mod, depth + 1, min);
        }
        min
    }

    /// `thirdWalk` : renormalise si un `y` est négatif.
    fn third_walk(&mut self, i: usize, delta: f32) {
        self.nodes[i].y += delta;
        let children = self.nodes[i].children.clone();
        for c in children {
            self.third_walk(c, delta);
        }
    }

    /// `executeShifts` : applique `change`/`shift` de droite à gauche.
    fn execute_shifts(&mut self, i: usize) {
        let mut shift = 0.0;
        let mut change = 0.0;
        let children = self.nodes[i].children.clone();
        for c in children.into_iter().rev() {
            self.nodes[c].y += shift;
            self.nodes[c].mod_ += shift;
            change += self.nodes[c].change;
            shift += self.nodes[c].shift + change;
        }
    }

    /// `previousOrThread`.
    fn previous_or_thread(&self, i: usize) -> Option<usize> {
        self.nodes[i]
            .thread
            .or_else(|| self.nodes[i].children.first().copied())
    }

    /// `nextOrThread`.
    fn next_or_thread(&self, i: usize) -> Option<usize> {
        self.nodes[i]
            .thread
            .or_else(|| self.nodes[i].children.last().copied())
    }

    /// `apportion(v)` : répartit les sous-arbres et renvoie l'ancêtre par défaut.
    fn apportion(&mut self, v: usize, mut default_ancestor: usize) -> usize {
        let Some(prev) = self.nodes[v].previous_sibling else {
            return default_ancestor;
        };
        let parent = match self.nodes[v].parent {
            Some(p) => p,
            None => return default_ancestor,
        };
        let mut vip = v;
        let mut vop = v;
        let mut vim = prev;
        let mut vom = self.nodes[parent].children[0];
        let mut sip = self.nodes[vip].mod_;
        let mut sop = self.nodes[vop].mod_;
        let mut sim = self.nodes[vim].mod_;
        let mut som = self.nodes[vom].mod_;

        while self.next_or_thread(vim).is_some() && self.previous_or_thread(vip).is_some() {
            vim = self.next_or_thread(vim).unwrap();
            vip = self.previous_or_thread(vip).unwrap();
            vom = self.previous_or_thread(vom).unwrap();
            vop = self.next_or_thread(vop).unwrap();
            self.nodes[vop].ancestor = Some(v);
            let shift = self.nodes[vim].y + sim - (self.nodes[vip].y + sip) + 1.0;
            if shift > 0.0 {
                let ancestor = self.get_ancestor(vim, v, default_ancestor);
                self.move_subtree(ancestor, v, shift);
                sip += shift;
                sop += shift;
            }
            sim += self.nodes[vim].mod_;
            sip += self.nodes[vip].mod_;
            som += self.nodes[vom].mod_;
            sop += self.nodes[vop].mod_;
        }

        if self.next_or_thread(vim).is_some() && self.next_or_thread(vop).is_none() {
            self.nodes[vop].thread = self.next_or_thread(vim);
            self.nodes[vop].mod_ += sim - sop;
        } else {
            if self.previous_or_thread(vip).is_some() && self.previous_or_thread(vom).is_none() {
                self.nodes[vom].thread = self.previous_or_thread(vip);
                self.nodes[vom].mod_ += sip - som;
            }
            default_ancestor = v;
        }
        default_ancestor
    }

    /// `moveSubtree(wm, wp, shift)` — `wp` = nœud courant (`this`).
    fn move_subtree(&mut self, wm: usize, wp: usize, shift: f32) {
        let subtrees = (self.nodes[wm].child_index - self.nodes[wp].child_index) as f32;
        if subtrees != 0.0 {
            self.nodes[wm].change -= shift / subtrees;
            self.nodes[wp].change += shift / subtrees;
        }
        self.nodes[wm].shift += shift;
        self.nodes[wm].y += shift;
        self.nodes[wm].mod_ += shift;
    }

    /// `getAncestor(ancestor, defaultAncestor)` — `node` = nœud appelant.
    fn get_ancestor(&self, node: usize, ancestor: usize, default_ancestor: usize) -> usize {
        if let Some(a) = self.nodes[node].ancestor {
            if let Some(p) = self.nodes[ancestor].parent {
                if self.nodes[p].children.contains(&a) {
                    return a;
                }
            }
        }
        default_ancestor
    }
}

// ──────────────────────────────── Tests ─────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::advancement_registry;

    fn tree(root: &str) -> TabTree {
        TabTree::build(advancement_registry(), root)
    }

    /// Chaque onglet a un arbre non vide, racine en colonne 0 (`x = 0`) et
    /// reliée à des enfants.
    #[test]
    fn arbres_des_cinq_onglets() {
        for root in [
            "story/root",
            "adventure/root",
            "husbandry/root",
            "nether/root",
            "end/root",
        ] {
            let t = tree(root);
            assert!(!t.is_empty(), "{root} vide");
            let r = t.node(root).expect("racine absente");
            assert_eq!(r.px(), 0, "racine {root} pas en colonne 0");
            // `AdvancementWidget` : py = floor(y·27) ≥ 0 (y renormalisé ≥ 0).
            assert!(r.py() >= 0, "racine {root} au-dessus de 0");
            assert!(t.nodes.len() > 1, "{root} sans enfant");
        }
    }

    /// Un parent et son enfant sont à des positions distinctes et reliés.
    #[test]
    fn parent_enfant_positions_distinctes_et_lies() {
        let t = tree("story/root");
        let child_id = "story/mine_stone";
        let child = t.node(child_id).expect("mine_stone absent");
        let parent_idx = child.parent.expect("mine_stone sans parent visible");
        let parent = &t.nodes[parent_idx];
        assert_eq!(parent.id, "story/root");
        // L'enfant est un cran à droite (x + 1) et à une position distincte.
        assert_eq!(child.x, parent.x + 1);
        assert_ne!((child.px(), child.py()), (parent.px(), parent.py()));
        // Tous les liens référencent des nœuds existants et sont réciproques.
        for link in t.links() {
            assert!(t.nodes[link.child].parent == Some(link.parent));
            assert!(t.nodes[link.parent].children.contains(&link.child));
        }
        // Le nombre de liens = nombre de nœuds sauf la racine (arbre connexe).
        assert_eq!(t.links().len(), t.nodes.len() - 1);
    }

    /// Positions épinglées (port Python indépendant de `TreeNodePosition`) :
    /// garantit que le portage Rust ne dérive pas.
    #[test]
    fn positions_story_epinglees() {
        let t = tree("story/root");
        let at = |id: &str| {
            let n = t.node(id).unwrap();
            (n.px(), n.py())
        };
        assert_eq!(at("story/root"), (0, 40));
        assert_eq!(at("story/mine_stone"), (28, 40));
        assert_eq!(at("story/upgrade_tools"), (56, 40));
        assert_eq!(at("story/enchant_item"), (168, 0));
        assert_eq!(at("story/enter_the_end"), (224, 54));
        assert_eq!(at("story/obtain_armor"), (112, 67));
        assert_eq!(t.bounds(), (0, 0, 252, 94));
    }

    /// Le layout est déterministe (mêmes entrées → mêmes positions).
    #[test]
    fn layout_deterministe() {
        let a = tree("adventure/root");
        let b = tree("adventure/root");
        assert_eq!(a.nodes.len(), b.nodes.len());
        for (x, y) in a.nodes.iter().zip(b.nodes.iter()) {
            assert_eq!(x.id, y.id);
            assert_eq!((x.x, x.y), (y.x, y.y));
        }
    }

    /// Toutes les positions sont dans les bornes, et les bornes couvrent les
    /// nœuds 28×27 (comme `AdvancementTab.addWidget`).
    #[test]
    fn bornes_couvrent_les_noeuds() {
        let t = tree("nether/root");
        let (min_x, min_y, max_x, max_y) = t.bounds();
        for n in &t.nodes {
            assert!(n.px() >= min_x && n.px() + 28 <= max_x);
            assert!(n.py() >= min_y && n.py() + 27 <= max_y);
        }
    }

    /// Défilement borné (`AdvancementTab.scroll`) : jamais hors de
    /// `[-(max − fenêtre), 0]`, et stable si le contenu tient dans la fenêtre.
    #[test]
    fn defilement_borne() {
        let t = tree("adventure/root");
        let (min_x, min_y, max_x, max_y) = t.bounds();
        // Centrage initial.
        let (cx, cy) = t.centered_scroll();
        assert_eq!(cx, (117 - (max_x + min_x) / 2) as f64);
        assert_eq!(cy, (56 - (max_y + min_y) / 2) as f64);
        // Un cran énorme vers la gauche/bas → bornes minimales exactes.
        let (sx, sy) = t.scroll(cx, cy, -10_000.0, -10_000.0);
        // L'arbre adventure (112×351) tient en largeur (234) mais pas en hauteur (113).
        assert_eq!(sx, cx, "l'axe X ne bouge pas si le contenu est plus étroit");
        assert_eq!(sy, -((max_y - 113) as f64));
        // Vers la droite/haut → 0 (ou la valeur centrée pour l'axe non défilable).
        let (sx, sy) = t.scroll(sx, sy, 10_000.0, 10_000.0);
        assert_eq!((sx, sy), (cx, 0.0));
        // Un axe non défilable n'est jamais modifié par `scroll`.
        let (sx, _) = t.scroll(cx, cy, -1e9, -1e9);
        assert_eq!(sx, cx);
    }

    /// Un contenu plus petit que la fenêtre ne défile pas (Vanilla).
    #[test]
    fn defilement_nul_si_contenu_petit() {
        let t = tree("end/root");
        let (min_x, min_y, max_x, max_y) = t.bounds();
        if max_x - min_x <= 234 && max_y - min_y <= 113 {
            let (sx, sy) = t.scroll(0.0, 0.0, -50.0, -50.0);
            assert_eq!((sx, sy), (0.0, 0.0));
        }
    }

    /// Le survol suit le décalage de défilement (bornes inclusives).
    #[test]
    fn survol_avec_defilement() {
        let t = tree("story/root");
        let root = t.node("story/root").unwrap();
        // Sans défilement : le centre de la racine est survolé.
        assert_eq!(t.widget_at(0, 0, root.px() + 13, root.py() + 13), Some(0));
        // Décalé de 100 px : la racine n'est plus sous l'ancien point (un autre
        // nœud dense peut y être, comme dans le jeu).
        assert_ne!(
            t.widget_at(-100, 0, root.px() + 13, root.py() + 13),
            Some(0)
        );
        // Bornes inclusives (comme `isMouseOver`).
        assert_eq!(t.widget_at(0, 0, root.px(), root.py()), Some(0));
        assert_eq!(t.widget_at(0, 0, root.px() + 26, root.py() + 26), Some(0));
        assert_eq!(t.widget_at(0, 0, root.px() - 1, root.py()), None);
    }

    /// Conversion pixel fidèle à `AdvancementWidget` (`floor(x*28)`, `floor(y*27)`).
    #[test]
    fn conversion_pixels() {
        assert_eq!(pixel_x(0), 0);
        assert_eq!(pixel_x(3), 84);
        assert_eq!(pixel_y(0.0), 0);
        assert_eq!(pixel_y(1.0), 27);
        assert_eq!(pixel_y(1.5), 40); // floor(40.5)
        assert_eq!(pixel_y(2.75), 74); // floor(74.25)
    }
}
