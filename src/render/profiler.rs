// render/profiler.rs — Profileur hiérarchique continu + pie chart F3+Maj
// (Minecraft Java 1.20.1 : `ContinuousProfiler`, `ActiveProfiler`,
// `FilledProfileResults`, `ResultField`, `Minecraft.renderFpsMeter`,
// `Minecraft.debugFpsMeterKeyPress`).
//
// Le module est **pur** (hors le dessin via `GuiRenderer`) : il accumule des
// durées par chemin hiérarchique (`root\u{1e}tick`, `root\u{1e}render\u{1e}…`),
// exactement comme `ActiveProfiler` (`push`/`pop`/`count`/`accumulatedDuration`),
// et calcule les parts directes (`percentage`) et globales
// (`globalPercentage`) de `FilledProfileResults.getTimes(path)` avec l'aléa
// de tri et la couleur `ResultField.getColor` de Vanilla.
//
// ## Actif tant que F3+Maj est maintenu
// `Minecraft.shouldRenderFpsPie()` = `renderDebug && renderDebugCharts &&
// !hideGui` ; `renderDebugCharts` reflète `Screen.hasShiftDown()`. Tant que
// c'est actif, `ActiveProfiler` n'est pas réinitialisé (les entrées cumulent
// les frames) ; le graphe affiché est celui de la frame précédente
// (`fpsPieResults` mis à jour par `finishProfilers`), et les touches `0..9`
// naviguent dans les enfants directs (`debugFpsMeterKeyPress`).
//
// Écarts documentés :
//   · pas de `MetricsRecorder`/JFR ni de `SingleTickProfiler` : seul le
//     profileur du pie chart est porté ;
//   · `debugFpsMeterKeyPress` utilise les résultats cumulés courants comme
//     Vanilla ; une touche sans résultat chargé est sans effet ;
//   · le graphique est dessiné avec `GuiRenderer` (triangles/quads/textes) :
//     le fond rouge alpha 0 de Vanilla (`color(200,0,0,0)`) est omis (invisible),
//     les tranches/traits et textes suivent `Minecraft.renderFpsMeter` ;
//   · les compteurs `incrementCounter` (`ProfilerFiller.incrementCounter`) ne
//     sont pas exposés (aucun site d'appel du moteur).

use std::collections::BTreeMap;
use std::time::Instant;

use crate::render::gui::GuiRenderer;

/// `ProfileResults.PATH_SEPARATOR` (`'\u001e'`).
pub const PATH_SEPARATOR: char = '\u{1e}';

/// `ResultField` : part directe/globale et nombre d'appels d'un enfant direct.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultField {
    pub percentage: f64,
    pub global_percentage: f64,
    pub count: u64,
    pub name: String,
}

impl ResultField {
    /// `ResultField.getColor()` : `(name.hashCode() & 0xAAAAAA) + 0x444444`.
    pub fn color(&self) -> u32 {
        ((crate::saves::java_hash_code(&self.name) as u32) & 0x00AA_AAAA)
            .wrapping_add(0x0044_4444)
    }

    /// Couleur RGBA à partir de `color()`.
    pub fn color_rgba(&self) -> [f32; 4] {
        let c = self.color();
        [
            ((c >> 16) & 0xFF) as f32 / 255.0,
            ((c >> 8) & 0xFF) as f32 / 255.0,
            (c & 0xFF) as f32 / 255.0,
            1.0,
        ]
    }
}

/// `ActiveProfiler.PathEntry` : agrégat d'un chemin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathEntry {
    pub accumulated_duration: u64,
    pub count: u64,
    pub max_duration: u64,
    pub min_duration: u64,
}

/// `ProfileResults` (`FilledProfileResults`) : instantané des entrées d'un
/// profileur actif.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileResults {
    pub entries: BTreeMap<String, PathEntry>,
    pub start_time_nano: u64,
    pub start_time_ticks: i32,
    pub end_time_nano: u64,
    pub end_time_ticks: i32,
}

fn get_entry<'a>(entries: &'a BTreeMap<String, PathEntry>, name: &str) -> Option<&'a PathEntry> {
    entries.get(name).filter(|e| e.accumulated_duration > 0 || e.count > 0)
}

impl ProfileResults {
    /// `ProfileResults.demanglePath` : séparateur `\u{1e}` → `.`.
    pub fn demangle_path(path: &str) -> String {
        path.replace(PATH_SEPARATOR, ".")
    }

    /// `FilledProfileResults.getTimes(path)` : enfants directs triés par part
    /// décroissante puis nom, ligne `unspecified` si les enfants ne couvrent
    /// pas toute la durée du parent, ligne parent en tête (`[0]`).
    pub fn get_times(&self, path: &str) -> Vec<ResultField> {
        let root_duration = get_entry(&self.entries, "root")
            .map(|e| e.accumulated_duration)
            .unwrap_or(0);
        let parent = get_entry(&self.entries, path);
        let parent_duration = parent.map(|e| e.accumulated_duration).unwrap_or(0);
        let parent_count = parent.map(|e| e.count).unwrap_or(0);
        let mut prefix = path.to_string();
        if !path.is_empty() {
            prefix.push(PATH_SEPARATOR);
        }
        let is_direct_child = |candidate: &str| -> bool {
            candidate.len() > prefix.len()
                && candidate.starts_with(&prefix)
                && !candidate[prefix.len()..].contains(PATH_SEPARATOR)
        };
        let mut children_total: u64 = 0;
        for name in self.entries.keys() {
            if is_direct_child(name) {
                children_total += self
                    .entries
                    .get(name)
                    .map(|e| e.accumulated_duration)
                    .unwrap_or(0);
            }
        }
        // Parité `FilledProfileResults.getTimes` :
        //   f = (float) sommе des enfants ;
        //   l = max(somme, durée parent) ; i = max(durée root, l).
        // `unspecified` = l − f quand le parent (ou root) dépasse les enfants.
        let children_f32 = children_total as f32;
        let mut denominator_children = children_total;
        if denominator_children < parent_duration {
            denominator_children = parent_duration;
        }
        let mut denominator_root = root_duration;
        if denominator_root < denominator_children {
            denominator_root = denominator_children;
        }
        let mut list = Vec::new();
        for (name, entry) in &self.entries {
            if !is_direct_child(name) {
                continue;
            }
            let duration = entry.accumulated_duration;
            let percentage = if denominator_children > 0 {
                duration as f64 * 100.0 / denominator_children as f64
            } else {
                0.0
            };
            let global_percentage = if denominator_root > 0 {
                duration as f64 * 100.0 / denominator_root as f64
            } else {
                0.0
            };
            list.push(ResultField {
                percentage,
                global_percentage,
                count: entry.count,
                name: name[prefix.len()..].to_string(),
            });
        }
        let unspecified = (denominator_children as f32) - children_f32;
        if unspecified > 0.0 {
            list.push(ResultField {
                percentage: if denominator_children > 0 {
                    unspecified as f64 * 100.0 / denominator_children as f64
                } else {
                    0.0
                },
                global_percentage: if denominator_root > 0 {
                    unspecified as f64 * 100.0 / denominator_root as f64
                } else {
                    0.0
                },
                count: parent_count,
                name: "unspecified".to_string(),
            });
        }
        list.sort_by(|a, b| {
            b.percentage
                .partial_cmp(&a.percentage)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.name.cmp(&b.name))
        });
        list.insert(
            0,
            ResultField {
                percentage: 100.0,
                global_percentage: if denominator_root > 0 {
                    denominator_children as f64 * 100.0 / denominator_root as f64
                } else {
                    0.0
                },
                count: parent_count,
                name: path.to_string(),
            },
        );
        list
    }

    /// `Minecraft.debugFpsMeterKeyPress(cle)` : `0` remonte d'un niveau,
    /// `1..=9` entre dans l'enfant direct numéroté (`[n]` après la ligne
    /// parent). Les noms `unspecified` ne sont pas navigables.
    pub fn debug_key_press(&self, path: &mut String, key: u32) {
        let mut list = self.get_times(path);
        if list.is_empty() {
            return;
        }
        let field = list.remove(0);
        if key == 0 {
            if !field.name.is_empty() {
                if let Some(i) = path.rfind(PATH_SEPARATOR) {
                    path.truncate(i);
                }
            }
        } else {
            let index = (key - 1) as usize;
            if index < list.len() && list[index].name != "unspecified" {
                if !path.is_empty() {
                    path.push(PATH_SEPARATOR);
                }
                path.push_str(&list[index].name);
            }
        }
    }
}

/// `ActiveProfiler` : collecte par `push`/`pop` sur une horloge monotone.
#[derive(Clone, Debug)]
pub struct ActiveProfiler {
    paths: Vec<String>,
    start_times: Vec<u64>,
    entries: BTreeMap<String, PathEntry>,
    path: String,
    started: bool,
    origin: Instant,
    start_time_nano: u64,
    start_time_ticks: i32,
    tick_count: i32,
    /// Mode manuel (tests) : l'horloge est fournie à `push_at`/`pop_at`.
    manual_clock: bool,
}

impl Default for ActiveProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl ActiveProfiler {
    pub fn new() -> Self {
        Self {
            paths: Vec::new(),
            start_times: Vec::new(),
            entries: BTreeMap::new(),
            path: String::new(),
            started: false,
            origin: Instant::now(),
            start_time_nano: 0,
            start_time_ticks: 0,
            tick_count: 0,
            manual_clock: false,
        }
    }

    /// Profileur pour tests : horloge manuelle via `push_at`/`pop_at`.
    pub fn manual() -> Self {
        let mut p = Self::new();
        p.manual_clock = true;
        p
    }

    pub fn now_nanos(&self) -> u64 {
        if self.manual_clock {
            0
        } else {
            self.origin.elapsed().as_nanos() as u64
        }
    }

    /// `ActiveProfiler.startTick()` : remet le chemin à `root`.
    pub fn start_tick(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.path.clear();
        self.paths.clear();
        self.start_times.clear();
        self.push_at("root", self.now_nanos());
    }

    /// `ActiveProfiler.endTick()` : dépile `root`.
    pub fn end_tick(&mut self) {
        if !self.started {
            return;
        }
        if !self.start_times.is_empty() {
            self.pop_at(self.now_nanos());
        }
        self.started = false;
    }

    /// `ActiveProfiler.push(name)`.
    pub fn push(&mut self, name: &str) {
        let now = self.now_nanos();
        self.push_at(name, now);
    }

    /// `ActiveProfiler.pop()`.
    pub fn pop(&mut self) {
        let now = self.now_nanos();
        self.pop_at(now);
    }

    /// `push` avec horodatage explicite (nanosecondes).
    pub fn push_at(&mut self, name: &str, nanos: u64) {
        if !self.started {
            return;
        }
        if !self.path.is_empty() {
            self.path.push(PATH_SEPARATOR);
        }
        self.path.push_str(name);
        self.paths.push(self.path.clone());
        self.start_times.push(nanos);
    }

    /// `pop` avec horodatage explicite (nanosecondes).
    pub fn pop_at(&mut self, nanos: u64) {
        if !self.started || self.start_times.is_empty() {
            return;
        }
        let start = self.start_times.pop().unwrap_or(nanos);
        let duration = nanos.saturating_sub(start);
        self.paths.pop();
        let entry = self.entries.entry(self.path.clone()).or_insert_with(|| PathEntry {
            accumulated_duration: 0,
            count: 0,
            max_duration: 0,
            min_duration: u64::MAX,
        });
        entry.accumulated_duration += duration;
        entry.count += 1;
        entry.max_duration = entry.max_duration.max(duration);
        entry.min_duration = entry.min_duration.min(duration);
        self.path = self.paths.last().cloned().unwrap_or_default();
    }

    /// `popPush(name)` : ferme la section courante et en ouvre une autre.
    pub fn pop_push(&mut self, name: &str) {
        let now = self.now_nanos();
        self.pop_at(now);
        self.push_at(name, now);
    }

    /// `ActiveProfiler.getResults()`.
    pub fn results(&self) -> ProfileResults {
        let end = self.now_nanos();
        ProfileResults {
            entries: self.entries.clone(),
            start_time_nano: self.start_time_nano,
            start_time_ticks: self.start_time_ticks,
            end_time_nano: end,
            end_time_ticks: self.tick_count,
        }
    }

    /// Durée totale accumulée sous `root` (`None` si vide).
    pub fn root_count(&self) -> u64 {
        self.entries.get("root").map(|e| e.count).unwrap_or(0)
    }
}

/// `Minecraft.renderFpsMeter` (1.20.1) : pie chart 160 px + liste colorée à
/// droite/bas. Coordonnées en pixels physiques (comme Vanilla, qui pose une
/// ortho plein écran sans échelle GUI dans cette méthode).
pub fn draw_fps_pie(
    gui: &mut GuiRenderer,
    results: &ProfileResults,
    path: &str,
) {
    let mut list = results.get_times(path);
    if list.is_empty() {
        return;
    }
    let root_field = list.remove(0);
    let (win_w, win_h) = gui.screen;
    let j = win_w - 160.0 - 10.0;
    let k = win_h - 320.0;
    let mut angle0 = 0.0f64;
    let slices: Vec<(f64, u32)> = list
        .iter()
        .map(|f| (f.percentage, f.color()))
        .collect();
    for (percentage, color) in &slices {
        let color = *color;
        let r = ((color >> 16) & 0xFF) as f32 / 255.0;
        let g = ((color >> 8) & 0xFF) as f32 / 255.0;
        let b = (color & 0xFF) as f32 / 255.0;
        let rgba = [r, g, b, 1.0];
        let steps = ((percentage / 4.0).floor() as i32 + 1).max(1);
        let point = |i: i32| -> [f32; 2] {
            let angle = ((angle0 + percentage * i as f64 / steps as f64)
                * std::f64::consts::TAU
                / 100.0) as f32;
            [j + angle.sin() * 160.0, k - angle.cos() * 160.0 * 0.5]
        };
        for i in (1..=steps).rev() {
            let p1 = point(i);
            let p2 = point(i - 1);
            gui.draw_triangle([j, k], p1, p2, rgba);
        }
        // Tranche inférieure : bande verticale de 10 px, couleur / 2
        // (`TRIANGLE_STRIP` de `renderFpsMeter`, `f5 > 0` exclu).
        let shade = [r * 0.5, g * 0.5, b * 0.5, 1.0];
        for i in (1..=steps).rev() {
            let p1 = point(i);
            let p2 = point(i - 1);
            // `f5 = k - y > 0` correspond au bas du disque (côté caméra) :
            // Vanilla émet la bande de 10 px seulement quand `f5 <= 0`.
            let f5_1 = k - p1[1];
            let f5_2 = k - p2[1];
            if f5_1 <= 0.0 && f5_2 <= 0.0 {
                let b1 = [p1[0], p1[1] + 10.0];
                let b2 = [p2[0], p2[1] + 10.0];
                gui.draw_triangle(p1, p2, b2, shade);
                gui.draw_triangle(p1, b2, b1, shade);
            }
        }
        angle0 += percentage;
    }

    let white = [1.0, 1.0, 1.0, 1.0];
    let mut title = String::new();
    let demangled = ProfileResults::demangle_path(&root_field.name);
    if demangled != "unspecified" {
        title.push_str("[0] ");
    }
    if demangled.is_empty() {
        title.push_str("ROOT ");
    } else {
        title.push_str(&demangled);
        title.push(' ');
    }
    let tx = j - 160.0;
    let ty = k - 96.0;
    gui.draw_text_no_shadow(&title, tx, ty, 1.0, white);
    let global = format!("{:.2}%", root_field.global_percentage);
    let gw = gui.text_width(&global, 1.0);
    gui.draw_text_no_shadow(&global, j + 160.0 - gw, ty, 1.0, white);

    for (idx, field) in list.iter().enumerate() {
        let color = field.color_rgba();
        let mut label = String::new();
        if field.name == "unspecified" {
            label.push_str("[?] ");
        } else {
            label.push_str(&format!("[{}] ", idx + 1));
        }
        label.push_str(&field.name);
        let y = k + 80.0 + idx as f32 * 8.0 + 20.0;
        gui.draw_text_no_shadow(&label, tx, y, 1.0, color);
        let pct = format!("{:.2}%", field.percentage);
        let pw = gui.text_width(&pct, 1.0);
        gui.draw_text_no_shadow(&pct, j + 160.0 - 50.0 - pw, y, 1.0, color);
        let gpct = format!("{:.2}%", field.global_percentage);
        let gwp = gui.text_width(&gpct, 1.0);
        gui.draw_text_no_shadow(&gpct, j + 160.0 - gwp, y, 1.0, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Construit un échantillon déterministe :
    /// root 100 ms ; tick 60 ms (dont world 50 ms, mobs 10 ms, physique 20 ms
    /// non couverts => unspecified) ; render 30 ms (chunk 20) ; 10 ms hors
    /// enfants.
    fn sample_results() -> ProfileResults {
        let mut p = ActiveProfiler::manual();
        p.start_tick(); // root à 0
        p.push_at("tick", 0);
        p.push_at("world", 0);
        p.pop_at(50_000_000);
        p.push_at("physique", 50_000_000);
        p.pop_at(70_000_000);
        p.push_at("mobs", 70_000_000);
        p.pop_at(80_000_000);
        // tick jusqu'à 80 ms (world 50 + physique 20 + mobs 10 = 80).
        p.pop_at(80_000_000);
        p.push_at("render", 80_000_000);
        p.push_at("chunk", 80_000_000);
        p.pop_at(100_000_000);
        p.pop_at(110_000_000);
        p.pop_at(110_000_000); // root = 110 ms (10 ms hors enfants)
        p.create_results_for_test()
    }

    impl ActiveProfiler {
        fn create_results_for_test(&self) -> ProfileResults {
            self.results()
        }
    }

    #[test]
    fn get_times_parts_directes_globales_et_tri() {
        let r = sample_results();
        let list = r.get_times("root");
        assert_eq!(list[0].name, "root");
        assert_eq!(list[0].percentage, 100.0);
        assert!((list[0].global_percentage - 100.0).abs() < 1e-9);
        // Enfants : tick 80/110=72.7% global, render 30/110=27.3% global.
        let tick = list.iter().find(|f| f.name == "tick").unwrap();
        let render = list.iter().find(|f| f.name == "render").unwrap();
        assert!((tick.percentage - 100.0 * 80.0 / 110.0).abs() < 1e-9);
        assert!((render.percentage - 100.0 * 30.0 / 110.0).abs() < 1e-9);
        assert!(tick.percentage > render.percentage);
        // Sous « tick » : world 50, physique 20, mobs 10 ; enfants = 80,
        // parent tick = 80, pas d'unspecified.
        let tick_list = r.get_times("root\u{1e}tick");
        assert_eq!(tick_list[0].name, "root\u{1e}tick");
        let names: Vec<&str> = tick_list[1..].iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["world", "physique", "mobs"]);
        assert!((tick_list[1].percentage - 62.5).abs() < 1e-9);
        assert!((tick_list[1].global_percentage - 50.0 * 100.0 / 110.0).abs() < 1e-9);
        assert_eq!(tick_list[1].count, 1);
        // Sous « render » : chunk 20 sur parent 30 => 66.67 %.
        let render_list = r.get_times("root\u{1e}render");
        let chunk = render_list.iter().find(|f| f.name == "chunk").unwrap();
        assert!((chunk.percentage - 100.0 * 20.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn get_times_ajoute_unspecified_si_le_parent_depasse_ses_enfants() {
        let mut p = ActiveProfiler::manual();
        p.start_tick();
        p.push_at("section", 0);
        p.push_at("a", 0);
        p.pop_at(30);
        p.pop_at(80); // section 80 ns, enfant a 30 ns => unspecified 50 ns
        p.pop_at(80);
        let r = p.results();
        let list = r.get_times("root\u{1e}section");
        let unspecified = list.iter().find(|f| f.name == "unspecified").unwrap();
        assert!((unspecified.percentage - 62.5).abs() < 1e-9);
        let a = list.iter().find(|f| f.name == "a").unwrap();
        assert!((a.percentage - 37.5).abs() < 1e-9);
        assert!((list[0].global_percentage - 100.0).abs() < 1e-9);

        // Enfants > parent : pas d'unspecified, dénominateur = somme enfants.
        let mut p = ActiveProfiler::manual();
        p.start_tick();
        p.push_at("section", 0);
        p.push_at("a", 0);
        p.pop_at(100);
        p.pop_at(50);
        p.pop_at(100);
        let r = p.results();
        let list = r.get_times("root\u{1e}section");
        assert!(list.iter().all(|f| f.name != "unspecified"));
        let a = list.iter().find(|f| f.name == "a").unwrap();
        assert!((a.percentage - 100.0).abs() < 1e-9);
        assert!((list[0].global_percentage - 100.0).abs() < 1e-9);
    }

    #[test]
    fn couleur_result_field_et_demangle() {
        let f = ResultField {
            percentage: 10.0,
            global_percentage: 5.0,
            count: 2,
            name: "world".to_string(),
        };
        let expected = ((crate::saves::java_hash_code("world") as u32) & 0x00AA_AAAA) + 0x0044_4444;
        assert_eq!(f.color(), expected);
        assert_eq!(
            ProfileResults::demangle_path("root\u{1e}tick\u{1e}world"),
            "root.tick.world"
        );
    }

    #[test]
    fn debug_key_press_navigue_entre_enfants_et_remonte() {
        let mut p = ActiveProfiler::manual();
        p.start_tick();
        p.push_at("a", 0);
        p.push_at("x", 0);
        p.pop_at(10);
        p.pop_at(20);
        p.push_at("b", 20);
        p.pop_at(50);
        p.pop_at(60);
        let r = p.results();
        let mut path = "root".to_string();
        // Enfants triés : b (30) puis a (20) — [1] = b.
        r.debug_key_press(&mut path, 1);
        assert_eq!(path, "root\u{1e}b");
        // 0 remonte à root.
        r.debug_key_press(&mut path, 0);
        assert_eq!(path, "root");
        // 9 hors liste : no-op.
        r.debug_key_press(&mut path, 9);
        assert_eq!(path, "root");
    }

    #[test]
    fn profiler_cumule_plusieurs_ticks_sans_se_vider() {
        let mut p = ActiveProfiler::manual();
        for i in 0..3u64 {
            p.start_tick();
            p.push_at("work", i * 100);
            p.pop_at(i * 100 + 10);
            p.pop_at(i * 100 + 15);
            p.end_tick();
        }
        let r = p.results();
        assert_eq!(r.entries.get("root\u{1e}work").unwrap().count, 3);
        assert_eq!(r.entries.get("root").unwrap().count, 3);
    }
}
