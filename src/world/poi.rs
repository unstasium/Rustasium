// poi.rs - Points d'intérêt (POI) du monde
//
// Fondations pures et testables du système de POI Vanilla (villageois, lits,
// cloches, portails…). Aucune dépendance à l'IA, au rendu ou à l'UI : ce module
// ne gère qu'un registre de positions typées, la réservation de « tickets »
// (places disponibles dans un POI) et le déchargement par chunk.
//
// Différences assumées avec Vanilla :
//   - le monde est stocké dans une carte `Pos -> PoiRecord` à hachage rapide
//     (`ChunkHasher`, style FxHash) et un index `(cx, cz) -> {Pos}` par chunk ;
//     les recherches **bornées** (`nearest_within`/`nearest_free_within`,
//     `AcquirePoi.SCAN_RANGE` = 48, marchand errant…) ne parcourent que les
//     chunks du carré de rayon `⌊distance/16⌋ + 1` autour de l'origine
//     (équivalent exact du balayage global filtré, tie-break `Pos` compris) ;
//     les recherches **non bornées** (`nearest`/`nearest_free`) gardent le
//     balayage global pour rester exactes sans index par type ;
//   - les tickets sont de simples compteurs `u8` ; la sémantique Vanilla de
//     « ticket » (claim par un villageois) est représentée par
//     [`PoiManager::reserve`] / [`PoiManager::release`] ;
//   - le déchargement d'un chunk supprime ses POI (aucune sérialisation ici).
//
// Les coordonnées utilisent [`Pos`], le type de position de bloc du générateur.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;

use crate::world::gen::feature::Pos;
use crate::world::world::ChunkHasher;

/// Carte position → valeur à hachage déterministe rapide (`ChunkHasher`,
/// style FxHash) : le registre des POI est consulté à chaque acquisition de
/// villageois et à chaque changement de bloc voisin d'un POI.
type PoiMap<V> = HashMap<Pos, V, BuildHasherDefault<ChunkHasher>>;
/// Ensemble de positions à hachage rapide (index par chunk).
type PoiPosSet = HashSet<Pos, BuildHasherDefault<ChunkHasher>>;
/// Index `(cx, cz)` → positions du chunk (même hachage rapide).
type PoiChunkMap<V> = HashMap<(i32, i32), V, BuildHasherDefault<ChunkHasher>>;

/// Altitude minimale d'un bloc dans le monde Overworld (incluse).
pub const WORLD_MIN_Y: i32 = -64;
/// Altitude maximale d'un bloc dans le monde Overworld (exclue).
pub const WORLD_MAX_Y: i32 = 320;
/// Coordonnée horizontale maximale (comme `BlockPos`/`Level.MAX_LEVEL_SIZE`).
pub const MAX_HORIZONTAL: i32 = 30_000_000;

/// Type de point d'intérêt (`PoiTypes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PoiType {
    /// Lit / maison d'un villageois.
    Home,
    /// Cloche de village (point de rassemblement).
    Meeting,
    /// Bloc de travail (établi, four, etc.).
    JobSite,
    /// Lit (y compris hors village).
    Bed,
    /// Cloche.
    Bell,
    /// Portail du Nether.
    NetherPortal,
    /// Table de magnétite (lodestone).
    Lodestone,
    /// Ruche occupée.
    Beehive,
    /// Nid d'abeilles.
    BeeNest,
    /// Paratonnerre.
    LightningRod,
}

impl PoiType {
    /// Tous les types, dans l'ordre de l'énumération.
    pub const ALL: [PoiType; 10] = [
        PoiType::Home,
        PoiType::Meeting,
        PoiType::JobSite,
        PoiType::Bed,
        PoiType::Bell,
        PoiType::NetherPortal,
        PoiType::Lodestone,
        PoiType::Beehive,
        PoiType::BeeNest,
        PoiType::LightningRod,
    ];

    /// Identifiant stable de sauvegarde (JSON `poi.json`).
    ///
    /// Indépendant du `Debug`/de l'ordre de l'énumération : ajouter un type
    /// ne réinterprète jamais un fichier existant.
    pub fn id(self) -> &'static str {
        match self {
            PoiType::Home => "home",
            PoiType::Meeting => "meeting",
            PoiType::JobSite => "job_site",
            PoiType::Bed => "bed",
            PoiType::Bell => "bell",
            PoiType::NetherPortal => "nether_portal",
            PoiType::Lodestone => "lodestone",
            PoiType::Beehive => "beehive",
            PoiType::BeeNest => "bee_nest",
            PoiType::LightningRod => "lightning_rod",
        }
    }

    /// Inverse de [`PoiType::id`] (namespace `minecraft:` toléré).
    pub fn from_id(id: &str) -> Option<Self> {
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        Some(match id {
            "home" => PoiType::Home,
            "meeting" => PoiType::Meeting,
            "job_site" => PoiType::JobSite,
            "bed" => PoiType::Bed,
            "bell" => PoiType::Bell,
            "nether_portal" => PoiType::NetherPortal,
            "lodestone" => PoiType::Lodestone,
            "beehive" => PoiType::Beehive,
            "bee_nest" => PoiType::BeeNest,
            "lightning_rod" => PoiType::LightningRod,
            _ => return None,
        })
    }

    /// Nombre maximal de tickets simultanés (valeurs Vanilla).
    pub fn max_tickets(self) -> u8 {
        match self {
            PoiType::Home
            | PoiType::JobSite
            | PoiType::Bed
            | PoiType::NetherPortal
            | PoiType::Lodestone
            | PoiType::LightningRod => 1,
            PoiType::Meeting | PoiType::Bell => 32,
            PoiType::Beehive | PoiType::BeeNest => 3,
        }
    }
}

/// Un point d'intérêt chargé.
///
/// `free_tickets` est le nombre de places encore libres ; `max_tickets` la
/// capacité fixée à la création (permet de borner les libérations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoiRecord {
    pub pos: Pos,
    pub kind: PoiType,
    pub free_tickets: u8,
    pub max_tickets: u8,
}

impl PoiRecord {
    /// Crée un POI avec `tickets` places libres (et la même capacité).
    pub fn new(pos: Pos, kind: PoiType, tickets: u8) -> Self {
        Self {
            pos,
            kind,
            free_tickets: tickets,
            max_tickets: tickets,
        }
    }

    pub fn has_free_ticket(self) -> bool {
        self.free_tickets > 0
    }

    pub fn is_full(self) -> bool {
        self.free_tickets >= self.max_tickets
    }

    /// Distance au carré (en blocs) depuis `from`.
    pub fn distance_sq(self, from: Pos) -> i64 {
        let dx = (self.pos.x as i64) - (from.x as i64);
        let dy = (self.pos.y as i64) - (from.y as i64);
        let dz = (self.pos.z as i64) - (from.z as i64);
        dx * dx + dy * dy + dz * dz
    }
}

/// Erreurs des opérations du [`PoiManager`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoiError {
    /// Position hors des limites du monde.
    InvalidPosition(Pos),
    /// Un POI existe déjà à cette position.
    AlreadyExists(Pos),
    /// Aucun POI à cette position.
    UnknownPoi(Pos),
    /// Nombre de tickets supérieur au maximum du type.
    InvalidTicketCount { requested: u8, max: u8 },
    /// Plus aucun ticket libre.
    NoTickets(Pos),
    /// Tous les tickets sont déjà libres.
    TicketsFull(Pos),
}

/// `true` si `pos` est dans les limites du monde.
pub fn is_valid_position(pos: Pos) -> bool {
    (WORLD_MIN_Y..WORLD_MAX_Y).contains(&pos.y)
        && (pos.x as i64).abs() <= MAX_HORIZONTAL as i64
        && (pos.z as i64).abs() <= MAX_HORIZONTAL as i64
}

/// Registre des POI chargés, indexé par position et par chunk.
#[derive(Debug, Default, Clone)]
pub struct PoiManager {
    records: PoiMap<PoiRecord>,
    /// Positions par chunk `(cx, cz)` pour un déchargement en O(1) par chunk.
    chunks: PoiChunkMap<PoiPosSet>,
}

impl PoiManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Ajoute un POI avec `tickets` places libres (capacité = `tickets`).
    pub fn add(&mut self, pos: Pos, kind: PoiType, tickets: u8) -> Result<(), PoiError> {
        if !is_valid_position(pos) {
            return Err(PoiError::InvalidPosition(pos));
        }
        let max = kind.max_tickets();
        if tickets > max {
            return Err(PoiError::InvalidTicketCount {
                requested: tickets,
                max,
            });
        }
        if self.records.contains_key(&pos) {
            return Err(PoiError::AlreadyExists(pos));
        }
        self.records.insert(pos, PoiRecord::new(pos, kind, tickets));
        self.chunks.entry(pos.chunk()).or_default().insert(pos);
        Ok(())
    }

    /// Ajoute un POI avec toutes ses places libres (`PoiType::max_tickets`).
    pub fn add_default(&mut self, pos: Pos, kind: PoiType) -> Result<(), PoiError> {
        self.add(pos, kind, kind.max_tickets())
    }

    /// Retire le POI à `pos` (s'il existe).
    pub fn remove(&mut self, pos: Pos) -> Option<PoiRecord> {
        let record = self.records.remove(&pos)?;
        let key = pos.chunk();
        if let Some(set) = self.chunks.get_mut(&key) {
            set.remove(&pos);
            if set.is_empty() {
                self.chunks.remove(&key);
            }
        }
        Some(record)
    }

    pub fn get(&self, pos: Pos) -> Option<&PoiRecord> {
        self.records.get(&pos)
    }

    pub fn contains(&self, pos: Pos) -> bool {
        self.records.contains_key(&pos)
    }

    /// Itère sur tous les POI chargés (ordre non garanti).
    pub fn iter(&self) -> impl Iterator<Item = &PoiRecord> {
        self.records.values()
    }

    /// POI du type `kind` les plus proches de `from`. En cas d'égalité de
    /// distance, la position la plus petite (`Pos: Ord`) est choisie pour
    /// rester déterministe.
    pub fn nearest(&self, from: Pos, kind: PoiType) -> Option<&PoiRecord> {
        let mut best: Option<&PoiRecord> = None;
        let mut best_dist = i64::MAX;
        for record in self.records.values() {
            if record.kind != kind {
                continue;
            }
            let dist = record.distance_sq(from);
            let better = match best {
                None => true,
                Some(b) => dist < best_dist || (dist == best_dist && record.pos < b.pos),
            };
            if better {
                best = Some(record);
                best_dist = dist;
            }
        }
        best
    }

    /// Comme [`PoiManager::nearest`], mais ne retourne rien au-delà de
    /// `max_distance` blocs (distance euclidienne).
    pub fn nearest_within(
        &self,
        from: Pos,
        kind: PoiType,
        max_distance: f64,
    ) -> Option<&PoiRecord> {
        self.bounded_nearest(from, kind, max_distance, false)
    }

    /// POI `kind` le plus proche ayant encore un ticket libre.
    pub fn nearest_free(&self, from: Pos, kind: PoiType) -> Option<&PoiRecord> {
        let mut best: Option<&PoiRecord> = None;
        let mut best_dist = i64::MAX;
        for record in self.records.values() {
            if record.kind != kind || !record.has_free_ticket() {
                continue;
            }
            let dist = record.distance_sq(from);
            let better = match best {
                None => true,
                Some(b) => dist < best_dist || (dist == best_dist && record.pos < b.pos),
            };
            if better {
                best = Some(record);
                best_dist = dist;
            }
        }
        best
    }

    /// Comme [`PoiManager::nearest_free`], borné à `max_distance` blocs
    /// (distance euclidienne, `AcquirePoi.SCAN_RANGE` = 48 dans Vanilla).
    pub fn nearest_free_within(
        &self,
        from: Pos,
        kind: PoiType,
        max_distance: f64,
    ) -> Option<&PoiRecord> {
        self.bounded_nearest(from, kind, max_distance, true)
    }

    /// Recherche bornée partagée (`nearest_within` / `nearest_free_within`) :
    /// ne balaie que les chunks dont le carré englobe la sphère de rayon
    /// `max_distance`, car un POI à distance euclidienne ≤ D a forcément
    /// `|Δchunk| ≤ ⌊D/16⌋ + 1`. Résultat, ordre de tie-break (`distance²`
    /// puis `Pos`) et bornes identiques au balayage global filtré.
    fn bounded_nearest(
        &self,
        from: Pos,
        kind: PoiType,
        max_distance: f64,
        free_only: bool,
    ) -> Option<&PoiRecord> {
        if max_distance < 0.0 || max_distance.is_nan() {
            return None;
        }
        let max_sq = max_distance * max_distance;
        // Très grand rayon (ou infini) : le carré de chunks dépasserait le
        // monde ; on retombe sur le balayage global exact.
        let radius_chunks = if max_distance.is_finite() && max_distance < 1.0e9 {
            (max_distance / 16.0).floor() as i64 + 1
        } else {
            return self
                .global_nearest(from, kind, free_only)
                .filter(|r| (r.distance_sq(from) as f64) <= max_sq);
        };
        if radius_chunks > 4096 {
            return self
                .global_nearest(from, kind, free_only)
                .filter(|r| (r.distance_sq(from) as f64) <= max_sq);
        }
        let radius = radius_chunks as i32;
        let (fcx, fcz) = from.chunk();
        let mut best: Option<&PoiRecord> = None;
        let mut best_dist = i64::MAX;
        for dx in -radius..=radius {
            let Some(cx) = fcx.checked_add(dx) else {
                continue;
            };
            for dz in -radius..=radius {
                let Some(cz) = fcz.checked_add(dz) else {
                    continue;
                };
                let Some(positions) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                for &pos in positions {
                    let Some(record) = self.records.get(&pos) else {
                        continue;
                    };
                    if record.kind != kind || (free_only && !record.has_free_ticket()) {
                        continue;
                    }
                    let dist = record.distance_sq(from);
                    if (dist as f64) > max_sq {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some(b) => {
                            dist < best_dist || (dist == best_dist && record.pos < b.pos)
                        }
                    };
                    if better {
                        best = Some(record);
                        best_dist = dist;
                    }
                }
            }
        }
        best
    }

    /// Balayage global exact (repli des recherches bornées à très grand rayon).
    fn global_nearest(
        &self,
        from: Pos,
        kind: PoiType,
        free_only: bool,
    ) -> Option<&PoiRecord> {
        let mut best: Option<&PoiRecord> = None;
        let mut best_dist = i64::MAX;
        for record in self.records.values() {
            if record.kind != kind || (free_only && !record.has_free_ticket()) {
                continue;
            }
            let dist = record.distance_sq(from);
            let better = match best {
                None => true,
                Some(b) => dist < best_dist || (dist == best_dist && record.pos < b.pos),
            };
            if better {
                best = Some(record);
                best_dist = dist;
            }
        }
        best
    }

    /// Réserve une place (décrémente `free_tickets`).
    pub fn reserve(&mut self, pos: Pos) -> Result<(), PoiError> {
        let record = self
            .records
            .get_mut(&pos)
            .ok_or(PoiError::UnknownPoi(pos))?;
        if record.free_tickets == 0 {
            return Err(PoiError::NoTickets(pos));
        }
        record.free_tickets -= 1;
        Ok(())
    }

    /// Libère une place (incrémente `free_tickets`), sans dépasser la capacité.
    pub fn release(&mut self, pos: Pos) -> Result<(), PoiError> {
        let record = self
            .records
            .get_mut(&pos)
            .ok_or(PoiError::UnknownPoi(pos))?;
        if record.free_tickets >= record.max_tickets {
            return Err(PoiError::TicketsFull(pos));
        }
        record.free_tickets += 1;
        Ok(())
    }

    /// Positions des POI d'un chunk.
    pub fn positions_in_chunk(&self, cx: i32, cz: i32) -> Vec<Pos> {
        self.chunks
            .get(&(cx, cz))
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Décharge tous les POI du chunk `(cx, cz)`, retourne le nombre retiré.
    pub fn unload_chunk(&mut self, cx: i32, cz: i32) -> usize {
        let Some(positions) = self.chunks.remove(&(cx, cz)) else {
            return 0;
        };
        let mut removed = 0;
        for pos in positions {
            if self.records.remove(&pos).is_some() {
                removed += 1;
            }
        }
        removed
    }

    /// Réinsère un POI **avec son état exact** (`free_tickets`/`max_tickets`) :
    /// rechargement de `poi.json`. Idempotent : un enregistrement déjà présent
    /// à la même position est remplacé (jamais dupliqué).
    pub fn restore(&mut self, record: PoiRecord) -> Result<(), PoiError> {
        if !is_valid_position(record.pos) {
            return Err(PoiError::InvalidPosition(record.pos));
        }
        let max = record.kind.max_tickets();
        if record.free_tickets > max || record.max_tickets > max {
            return Err(PoiError::InvalidTicketCount {
                requested: record.free_tickets.max(record.max_tickets),
                max,
            });
        }
        self.records.insert(record.pos, record);
        self.chunks
            .entry(record.pos.chunk())
            .or_default()
            .insert(record.pos);
        Ok(())
    }

    /// `Level.sectionsToVillage` borné : distance de Manhattan en sections
    /// (plafonnée à 7) du POI de village **occupé** le plus proche
    /// (`Home`/`Meeting`/`JobSite` avec au moins un ticket réservé).
    ///
    /// Équivalent exact du balayage global filtré : un POI à moins de 7
    /// sections a forcément ses sections x/z à ±6 de la section cherchée
    /// (`|dx| + |dz| ≤ |dx| + |dy| + |dz| < 7`), donc l'index par chunk
    /// `(x >> 4, z >> 4)` suffit et aucune autre section ne peut améliorer le
    /// plafond 7.
    pub fn min_village_section_distance(&self, section: (i32, i32, i32)) -> i32 {
        let (sx, sy, sz) = section;
        let mut best = 7;
        'chunks: for dx in -6..=6i32 {
            let cx = sx.saturating_add(dx);
            for dz in -6..=6i32 {
                let cz = sz.saturating_add(dz);
                let Some(positions) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                for &pos in positions {
                    let Some(record) = self.records.get(&pos) else {
                        continue;
                    };
                    if !matches!(
                        record.kind,
                        PoiType::Home | PoiType::Meeting | PoiType::JobSite
                    ) || record.free_tickets == record.max_tickets
                    {
                        continue;
                    }
                    let d = ((record.pos.x >> 4) - sx).abs()
                        + ((record.pos.y >> 4) - sy).abs()
                        + ((record.pos.z >> 4) - sz).abs();
                    if d < best {
                        best = d;
                        if best == 0 {
                            break 'chunks;
                        }
                    }
                }
            }
        }
        best
    }

    /// Parcourt les POI dont le chunk `(x >> 4, z >> 4)` est dans le rectangle
    /// inclusif `[cx0, cx1] × [cz0, cz1]`. Ordre d'itération : chunks en
    /// `(cx, cz)` croissant puis ensemble du chunk.
    pub fn for_each_in_chunk_range(
        &self,
        cx0: i32,
        cx1: i32,
        cz0: i32,
        cz1: i32,
        mut f: impl FnMut(&PoiRecord),
    ) {
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                let Some(positions) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                for &pos in positions {
                    if let Some(record) = self.records.get(&pos) {
                        f(record);
                    }
                }
            }
        }
    }

    /// Retire tous les POI.
    pub fn clear(&mut self) {
        self.records.clear();
        self.chunks.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(x: i32, y: i32, z: i32) -> Pos {
        Pos::new(x, y, z)
    }

    #[test]
    fn add_get_remove_and_len() {
        let mut m = PoiManager::new();
        assert!(m.is_empty());
        m.add(pos(1, 64, 1), PoiType::JobSite, 1).unwrap();
        assert_eq!(m.len(), 1);
        assert!(m.contains(pos(1, 64, 1)));
        assert_eq!(m.get(pos(1, 64, 1)).unwrap().kind, PoiType::JobSite);

        let removed = m.remove(pos(1, 64, 1)).unwrap();
        assert_eq!(removed.kind, PoiType::JobSite);
        assert!(!m.contains(pos(1, 64, 1)));
        assert_eq!(m.remove(pos(1, 64, 1)), None);
        assert!(m.is_empty());
    }

    #[test]
    fn nearest_filters_by_kind_and_distance() {
        let mut m = PoiManager::new();
        m.add_default(pos(0, 64, 0), PoiType::Home).unwrap();
        m.add_default(pos(10, 64, 0), PoiType::Home).unwrap();
        m.add_default(pos(3, 64, 0), PoiType::JobSite).unwrap();

        assert_eq!(
            m.nearest(pos(7, 64, 0), PoiType::Home).unwrap().pos,
            pos(10, 64, 0)
        );
        assert_eq!(
            m.nearest(pos(3, 64, 0), PoiType::Home).unwrap().pos,
            pos(0, 64, 0)
        );
        assert_eq!(
            m.nearest(pos(0, 64, 0), PoiType::JobSite).unwrap().pos,
            pos(3, 64, 0)
        );
        assert_eq!(m.nearest(pos(0, 64, 0), PoiType::Bell), None);

        // Tie-break déterministe : position la plus petite.
        m.add_default(pos(-8, 64, 8), PoiType::Bed).unwrap();
        m.add_default(pos(8, 64, 8), PoiType::Bed).unwrap();
        assert_eq!(
            m.nearest(pos(0, 64, 0), PoiType::Bed).unwrap().pos,
            pos(-8, 64, 8)
        );
    }

    #[test]
    fn nearest_within_respects_radius() {
        let mut m = PoiManager::new();
        m.add_default(pos(0, 64, 0), PoiType::Bell).unwrap();
        m.add_default(pos(100, 64, 0), PoiType::Bell).unwrap();

        assert!(m
            .nearest_within(pos(50, 64, 0), PoiType::Bell, 49.0)
            .is_none());
        assert!(m
            .nearest_within(pos(50, 64, 0), PoiType::Bell, 50.0)
            .is_some());
        assert!(m
            .nearest_within(pos(50, 64, 0), PoiType::Bell, -1.0)
            .is_none());
        assert!(m
            .nearest_within(pos(50, 64, 0), PoiType::Bell, f64::NAN)
            .is_none());
    }

    #[test]
    fn reservations_and_releases_update_tickets() {
        let mut m = PoiManager::new();
        let p = pos(5, 64, 5);
        m.add(p, PoiType::Bell, 2).unwrap();
        assert_eq!(m.get(p).unwrap().free_tickets, 2);

        m.reserve(p).unwrap();
        m.reserve(p).unwrap();
        assert_eq!(m.get(p).unwrap().free_tickets, 0);
        assert_eq!(m.reserve(p), Err(PoiError::NoTickets(p)));

        m.release(p).unwrap();
        assert_eq!(m.get(p).unwrap().free_tickets, 1);
        m.release(p).unwrap();
        assert_eq!(m.get(p).unwrap().free_tickets, 2);
        assert_eq!(m.release(p), Err(PoiError::TicketsFull(p)));

        assert_eq!(
            m.reserve(pos(9, 9, 9)),
            Err(PoiError::UnknownPoi(pos(9, 9, 9)))
        );
        assert_eq!(
            m.release(pos(9, 9, 9)),
            Err(PoiError::UnknownPoi(pos(9, 9, 9)))
        );
    }

    #[test]
    fn nearest_free_skips_exhausted_pois() {
        let mut m = PoiManager::new();
        let near = pos(0, 64, 0);
        let far = pos(10, 64, 0);
        m.add(near, PoiType::JobSite, 1).unwrap();
        m.add(far, PoiType::JobSite, 1).unwrap();
        m.reserve(near).unwrap();

        assert_eq!(
            m.nearest_free(pos(0, 64, 0), PoiType::JobSite).unwrap().pos,
            far
        );
        m.reserve(far).unwrap();
        assert!(m.nearest_free(pos(0, 64, 0), PoiType::JobSite).is_none());

        // Variante bornée (`AcquirePoi.SCAN_RANGE`) : le POI réservé n'est
        // jamais retourné et la distance maximale est respectée.
        let mut bounded = PoiManager::new();
        let inside = pos(20, 64, 0);
        bounded.add(inside, PoiType::Home, 1).unwrap();
        assert!(bounded
            .nearest_free_within(pos(0, 64, 0), PoiType::Home, 19.0)
            .is_none());
        assert_eq!(
            bounded
                .nearest_free_within(pos(0, 64, 0), PoiType::Home, 20.0)
                .unwrap()
                .pos,
            inside
        );
        bounded.reserve(inside).unwrap();
        assert!(bounded
            .nearest_free_within(pos(0, 64, 0), PoiType::Home, 48.0)
            .is_none());
    }

    #[test]
    fn removal_hides_poi_from_queries() {
        let mut m = PoiManager::new();
        let p = pos(4, 70, -7);
        m.add_default(p, PoiType::Meeting).unwrap();
        assert!(m.nearest(pos(0, 64, 0), PoiType::Meeting).is_some());
        m.remove(p);
        assert!(m.nearest(pos(0, 64, 0), PoiType::Meeting).is_none());
        assert!(m.nearest_free(pos(0, 64, 0), PoiType::Meeting).is_none());
    }

    #[test]
    fn chunk_unload_removes_only_that_chunk() {
        let mut m = PoiManager::new();
        // Chunk (0,0) : x/z 0..15 ; chunk (1,0) : x 16..31.
        let a = pos(0, 64, 0);
        let b = pos(15, 80, 15);
        let c = pos(16, 64, 0);
        m.add_default(a, PoiType::Home).unwrap();
        m.add_default(b, PoiType::Bed).unwrap();
        m.add_default(c, PoiType::Home).unwrap();

        assert_eq!(m.positions_in_chunk(0, 0).len(), 2);
        assert_eq!(m.unload_chunk(0, 0), 2);
        assert_eq!(m.len(), 1);
        assert!(m.get(a).is_none() && m.get(b).is_none());
        assert!(m.get(c).is_some());
        assert_eq!(m.unload_chunk(0, 0), 0);
        assert_eq!(m.positions_in_chunk(0, 0), Vec::new());
    }

    #[test]
    fn invalid_positions_and_tickets_are_rejected() {
        let mut m = PoiManager::new();
        assert_eq!(
            m.add(pos(0, WORLD_MAX_Y, 0), PoiType::Home, 1),
            Err(PoiError::InvalidPosition(pos(0, WORLD_MAX_Y, 0)))
        );
        assert_eq!(
            m.add(pos(0, WORLD_MIN_Y - 1, 0), PoiType::Bed, 1),
            Err(PoiError::InvalidPosition(pos(0, WORLD_MIN_Y - 1, 0)))
        );
        assert_eq!(
            m.add(pos(MAX_HORIZONTAL + 1, 64, 0), PoiType::Home, 1),
            Err(PoiError::InvalidPosition(pos(MAX_HORIZONTAL + 1, 64, 0)))
        );
        assert!(!is_valid_position(pos(0, WORLD_MAX_Y, 0)));
        assert!(!is_valid_position(pos(0, WORLD_MIN_Y - 1, 0)));
        assert!(is_valid_position(pos(0, WORLD_MIN_Y, 0)));
        assert!(is_valid_position(pos(0, WORLD_MAX_Y - 1, 0)));

        let p = pos(1, 64, 1);
        m.add(p, PoiType::Home, 1).unwrap();
        assert_eq!(m.add(p, PoiType::Bed, 1), Err(PoiError::AlreadyExists(p)));
        assert_eq!(
            m.add(pos(2, 64, 2), PoiType::Home, 2),
            Err(PoiError::InvalidTicketCount {
                requested: 2,
                max: 1
            })
        );
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn type_capacities_match_vanilla() {
        assert_eq!(PoiType::Home.max_tickets(), 1);
        assert_eq!(PoiType::Meeting.max_tickets(), 32);
        assert_eq!(PoiType::JobSite.max_tickets(), 1);
        assert_eq!(PoiType::Beehive.max_tickets(), 3);
        assert_eq!(PoiType::ALL.len(), 10);
    }

    /// **Mesure reproductible** (`#[ignore]`) : `add` + `get` + `reserve` +
    /// `remove` sur 20 000 POI, ancienne table SipHash contre `PoiManager`
    /// à hachage rapide (`ChunkHasher`).
    /// `cargo test --bin minecraft_rs --profile test bench_poi_hachage_rapide -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_poi_hachage_rapide() {
        const N: i32 = 20_000;
        let positions: Vec<Pos> = (0..N)
            .map(|i| Pos::new(i % 100 * 7, 64 + (i % 20), i / 100 * 3 - 200))
            .collect();
        let slow_run = || -> usize {
            let mut m: HashMap<Pos, PoiRecord> = HashMap::new();
            let mut chunks: HashMap<(i32, i32), HashSet<Pos>> = HashMap::new();
            for &p in &positions {
                m.insert(p, PoiRecord::new(p, PoiType::JobSite, 1));
                chunks.entry(p.chunk()).or_default().insert(p);
            }
            let mut acc = 0usize;
            for &p in &positions {
                if let Some(r) = m.get_mut(&p) {
                    r.free_tickets = r.free_tickets.saturating_sub(1);
                    acc += r.free_tickets as usize;
                }
            }
            for &p in positions.iter().step_by(2) {
                chunks.get_mut(&p.chunk()).map(|s| s.remove(&p));
                if m.remove(&p).is_some() {
                    acc += 1;
                }
            }
            std::hint::black_box(acc)
        };
        let fast_run = || -> usize {
            let mut pm = PoiManager::new();
            for &p in &positions {
                pm.add(p, PoiType::JobSite, 1).unwrap();
            }
            let mut acc = 0usize;
            for &p in &positions {
                let _ = pm.reserve(p);
                if let Some(r) = pm.get(p) {
                    acc += r.free_tickets as usize;
                }
            }
            for &p in positions.iter().step_by(2) {
                if pm.remove(p).is_some() {
                    acc += 1;
                }
            }
            std::hint::black_box(acc)
        };
        let _ = (slow_run(), fast_run());
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let a = slow_run();
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = fast_run();
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "POI 20k add/reserve/remove : SipHash {old:.2} ms → ChunkHasher {new:.2} ms (×{:.2})",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// Les recherches bornées par index de chunks donnent exactement le même
    /// résultat que l'ancien balayage global filtré (y compris tie-break,
    /// distances limites, POI hors rayon et tickets épuisés).
    #[test]
    fn recherches_bornees_equivalentes_au_balayage_global() {
        let mut m = PoiManager::new();
        let mut seed = 0x1234_5678u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for i in 0..1200 {
            let x = (next() % 400) as i32 - 200;
            let y = 60 + (next() % 40) as i32;
            let z = (next() % 400) as i32 - 200;
            let kind = match (i * 7 + (next() as usize % 3)) % 4 {
                0 => PoiType::Home,
                1 => PoiType::JobSite,
                2 => PoiType::Bed,
                _ => PoiType::Bell,
            };
            let p = pos(x, y, z);
            if m.contains(p) {
                continue;
            }
            m.add(p, kind, kind.max_tickets()).unwrap();
            if next() % 3 == 0 {
                let _ = m.reserve(p);
            }
        }
        // Quelques exemples construits pour les égalités et les bords de chunk.
        m.add_default(pos(16, 64, 16), PoiType::Meeting).unwrap();
        m.add_default(pos(31, 64, 31), PoiType::Meeting).unwrap();
        m.add_default(pos(32, 64, 31), PoiType::Meeting).unwrap();
        let queries = [
            pos(0, 64, 0),
            pos(15, 64, 15),
            pos(16, 64, 16),
            pos(-17, 64, 33),
            pos(200, 64, -200),
            pos(-200, 64, 200),
        ];
        let distances = [0.0, 0.5, 15.9, 16.0, 16.1, 31.9, 48.0, 49.5, 80.0, 200.0];
        for &from in &queries {
            for &kind in &PoiType::ALL {
                for &d in &distances {
                    let max_sq = d * d;
                    let old = m
                        .nearest(from, kind)
                        .filter(|r| (r.distance_sq(from) as f64) <= max_sq);
                    let new = m.nearest_within(from, kind, d);
                    assert_eq!(old.map(|r| r.pos), new.map(|r| r.pos), "nearest {from:?} {kind:?} {d}");
                    let old_free = m
                        .nearest_free(from, kind)
                        .filter(|r| (r.distance_sq(from) as f64) <= max_sq);
                    let new_free = m.nearest_free_within(from, kind, d);
                    assert_eq!(
                        old_free.map(|r| r.pos),
                        new_free.map(|r| r.pos),
                        "nearest_free {from:?} {kind:?} {d}"
                    );
                }
                // Très grand rayon : repli global, résultat identique.
                assert_eq!(
                    m.nearest(from, kind).map(|r| r.pos),
                    m.nearest_within(from, kind, 1.0e12).map(|r| r.pos)
                );
            }
        }
    }

    /// `min_village_section_distance` (index par chunks borné ±6 sections) est
    /// strictement équivalent au balayage global filtré, pour toutes les
    /// positions et les POI non-village / non occupés.
    #[test]
    fn distance_section_village_bornee_equivaut_au_balayage_global() {
        // Générateur déterministe simple.
        let mut seed = 0x1234_5678u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut m = PoiManager::new();
        let kinds = [
            PoiType::Home,
            PoiType::Meeting,
            PoiType::JobSite,
            PoiType::Bed,
            PoiType::Bell,
        ];
        for i in 0..4000u32 {
            let cx = (next() % 80) as i32 - 40;
            let cz = (next() % 80) as i32 - 40;
            let x = cx * 16 + (next() % 16) as i32;
            let z = cz * 16 + (next() % 16) as i32;
            let y = (next() % 320) as i32 - 64;
            let kind = kinds[(i as usize) % kinds.len()];
            if m.add(pos(x, y, z), kind, kind.max_tickets()).is_ok() && next() % 3 == 0 {
                let _ = m.reserve(pos(x, y, z));
            }
        }
        let global = |sx: i32, sy: i32, sz: i32| -> i32 {
            let mut best = 7;
            for record in m.iter() {
                if !matches!(
                    record.kind,
                    PoiType::Home | PoiType::Meeting | PoiType::JobSite
                ) || record.free_tickets == record.max_tickets
                {
                    continue;
                }
                let d = ((record.pos.x >> 4) - sx).abs()
                    + ((record.pos.y >> 4) - sy).abs()
                    + ((record.pos.z >> 4) - sz).abs();
                if d < best {
                    best = d;
                }
            }
            best
        };
        for _ in 0..5000 {
            let sx = (next() % 120) as i32 - 60;
            let sy = (next() % 26) as i32 - 3;
            let sz = (next() % 120) as i32 - 60;
            assert_eq!(
                m.min_village_section_distance((sx, sy, sz)),
                global(sx, sy, sz),
                "section ({sx},{sy},{sz})"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : `min_village_section_distance`
    /// (souvent appelé par mob/tick via `is_close_to_village`) sur 20 000 POI
    /// et 50 000 requêtes : balayage global contre index borné par chunks.
    /// `cargo test --bin minecraft_rs --profile test bench_poi_sections_village -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_poi_sections_village() {
        let mut m = PoiManager::new();
        for i in 0..20_000u32 {
            let cx = (i % 100) as i32;
            let cz = (i / 100) as i32;
            let x = cx * 16 + ((i * 7) % 16) as i32;
            let y = 64 + (i % 7) as i32;
            let z = cz * 16 + ((i * 11) % 16) as i32;
            let kind = if i % 5 == 0 { PoiType::Home } else { PoiType::JobSite };
            m.add(pos(x, y, z), kind, kind.max_tickets()).unwrap();
            if i % 9 == 0 {
                let _ = m.reserve(pos(x, y, z));
            }
        }
        let queries: Vec<(i32, i32, i32)> = (0..50_000)
            .map(|i| {
                (
                    ((i * 37) % 1600) as i32 / 16 - 8,
                    4 + (i % 5) as i32,
                    ((i * 53) % 3200) as i32 / 16,
                )
            })
            .collect();
        let old_run = || {
            let mut acc = 0usize;
            for &(sx, sy, sz) in &queries {
                let mut best = 7;
                for record in m.iter() {
                    if !matches!(
                        record.kind,
                        PoiType::Home | PoiType::Meeting | PoiType::JobSite
                    ) || record.free_tickets == record.max_tickets
                    {
                        continue;
                    }
                    let d = ((record.pos.x >> 4) - sx).abs()
                        + ((record.pos.y >> 4) - sy).abs()
                        + ((record.pos.z >> 4) - sz).abs();
                    if d < best {
                        best = d;
                        if best == 0 {
                            break;
                        }
                    }
                }
                acc += best as usize;
            }
            acc
        };
        let new_run = || {
            let mut acc = 0usize;
            for &(sx, sy, sz) in &queries {
                acc += m.min_village_section_distance((sx, sy, sz)) as usize;
            }
            acc
        };
        assert_eq!(old_run(), new_run(), "mêmes résultats");
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            std::hint::black_box(old_run());
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            std::hint::black_box(new_run());
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "POI 20k, 50k sections village : balayage global {old:.3} ms → index chunks borné {new:.3} ms, gain ×{:.2}",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 recherches `nearest_free_within`
    /// (rayon 48, cas `AcquirePoi.SCAN_RANGE`) sur 20 000 POI répartis sur
    /// 100×200 chunks : ancien balayage global contre index de chunks.
    /// `cargo test --bin minecraft_rs --profile test bench_poi_recherche_bornee -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_poi_recherche_bornee() {
        let mut m = PoiManager::new();
        for i in 0..20_000u32 {
            let cx = (i % 100) as i32;
            let cz = (i / 100) as i32;
            let x = cx * 16 + ((i * 7) % 16) as i32;
            let y = 64 + (i % 7) as i32;
            let z = cz * 16 + ((i * 11) % 16) as i32;
            let kind = if i % 5 == 0 { PoiType::Home } else { PoiType::JobSite };
            m.add(pos(x, y, z), kind, kind.max_tickets()).unwrap();
            if i % 9 == 0 {
                let _ = m.reserve(pos(x, y, z));
            }
        }
        let queries: Vec<Pos> = (0..200)
            .map(|i| {
                pos(
                    ((i * 37) % 1600) as i32 - 8,
                    64 + (i % 5) as i32,
                    ((i * 53) % 3200) as i32,
                )
            })
            .collect();
        let old_run = || {
            let mut acc = 0usize;
            for &q in &queries {
                if let Some(r) = m
                    .nearest_free(q, PoiType::JobSite)
                    .filter(|r| (r.distance_sq(q) as f64) <= 48.0 * 48.0)
                {
                    acc += r.pos.x as usize + r.pos.y as usize + r.pos.z as usize;
                }
            }
            acc
        };
        let new_run = || {
            let mut acc = 0usize;
            for &q in &queries {
                if let Some(r) = m.nearest_free_within(q, PoiType::JobSite, 48.0) {
                    acc += r.pos.x as usize + r.pos.y as usize + r.pos.z as usize;
                }
            }
            acc
        };
        let a = old_run();
        let b = new_run();
        assert_eq!(a, b, "mêmes résultats");
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            std::hint::black_box(old_run());
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            std::hint::black_box(new_run());
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "POI 20k, 200 requêtes bornées (rayon 48) : balayage global {old:.3} ms → index chunks {new:.3} ms, gain ×{:.2}",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }
}
