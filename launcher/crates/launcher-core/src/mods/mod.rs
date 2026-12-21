//! Gestion des mods, packs de ressources et shaderpacks.
//!
//! Le module est volontairement **pur** : aucune dépendance à l'interface.
//! [`ModsManager`] travaille sur un dossier de jeu explicite (par exemple
//! `instances/1.20.1/game`) et expose :
//!
//! * le scan et l'activation/désactivation des mods locaux (`.disabled`) ;
//! * la lecture best-effort de `fabric.mod.json` / `mods.toml` ;
//! * la détection des conflits (identifiants dupliqués, dépendances
//!   manquantes, incompatibilités déclarées) ;
//! * l'installation Modrinth vérifiée SHA-512, avec résolution des
//!   dépendances obligatoires et optionnelles ;
//! * les mises à jour et suppressions suivies dans
//!   `<game>/.mcrs/mods.lock.json` ;
//! * le scan et l'activation des resourcepacks/shaderpacks.
//!
//! Les clients HTTP [`ModrinthClient`] et [`CurseForgeClient`] peuvent être
//! pointés vers un serveur local pour les tests (aucun accès réseau dans la
//! suite de tests).

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::error::Result;

use self::errors::{io, msg};

pub mod curseforge;
mod download;
mod errors;
pub mod local;
pub mod lock;
pub mod model;
pub mod modrinth;

pub use curseforge::{
    CurseFile, CurseForgeClient, CurseMod, CurseSearchQuery, CurseVersionFilter,
    CURSEFORGE_DISABLED_MESSAGE,
};
pub use download::VerifiedDownload;
pub use local::{
    detect_conflicts, scan_mods, scan_packs, ConflictKind, LocalMod, LocalModKind, LocalPack,
    ModConflict, ModMetadata, PackKind,
};
pub use lock::{LockedMod, ModsLockfile, LOCKFILE_VERSION};
pub use model::{DependencyKind, HashAlgorithm, Loader, ModSource, ProjectKind, ReleaseChannel};
pub use modrinth::{
    ModrinthClient, ModrinthDependency, ModrinthFile, ModrinthHashes, ModrinthProject,
    ModrinthSearchHit, ModrinthSearchQuery, ModrinthSearchResults, ModrinthVersion,
    ModrinthVersionFilter, MODRINTH_API_URL,
};

/// Dossier du lockfile, relatif à la racine du jeu.
pub const LOCKFILE_DIR: &str = ".mcrs";

/// Nom du fichier de lockfile.
pub const LOCKFILE_NAME: &str = "mods.lock.json";

/// Options d'installation Modrinth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInstallOptions {
    /// Version de Minecraft ciblée.
    pub game_version: String,
    /// Chargeur ciblé.
    pub loader: Loader,
    /// Canal maximal accepté.
    pub channel: ReleaseChannel,
    /// Installe aussi les dépendances optionnelles.
    pub install_optional_dependencies: bool,
}

impl Default for ModInstallOptions {
    fn default() -> Self {
        Self {
            game_version: crate::SUPPORTED_VERSION.to_string(),
            loader: Loader::Fabric,
            channel: ReleaseChannel::Release,
            install_optional_dependencies: false,
        }
    }
}

impl ModInstallOptions {
    /// Filtre de versions correspondant aux options.
    pub fn version_filter(&self) -> ModrinthVersionFilter {
        ModrinthVersionFilter {
            game_versions: vec![self.game_version.clone()],
            loaders: vec![self.loader],
            channel: Some(self.channel),
        }
    }
}

/// Résultat d'une installation individuelle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Nouveau fichier installé.
    Installed,
    /// Version différente remplaçant une entrée du lockfile.
    Updated,
    /// Fichier déjà présent et valide.
    AlreadyPresent,
    /// Fichier présent mais corrompu, réparé.
    Repaired,
}

/// Mod installé ou déjà présent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledMod {
    /// Projet d'origine.
    pub project_id: String,
    /// Version installée.
    pub version_id: String,
    /// Nom de fichier final.
    pub file_name: String,
    /// Chemin final.
    pub path: PathBuf,
    /// Empreinte enregistrée.
    pub hash: String,
    /// Algorithme de l'empreinte.
    pub hash_algorithm: HashAlgorithm,
    /// Résultat.
    pub outcome: InstallOutcome,
}

/// Bilan d'une installation avec dépendances.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModInstallReport {
    /// Mods installés, dépendances incluses.
    pub installed: Vec<InstalledMod>,
    /// Avertissements (dépendances optionnelles ignorées, etc.).
    pub warnings: Vec<String>,
}

/// Résultat d'une mise à jour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// Nouvelle version installée.
    Updated,
    /// Déjà à jour.
    UpToDate,
    /// Échec pour ce projet (les autres continuent).
    Failed,
}

/// État de mise à jour d'un projet suivi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModUpdate {
    /// Projet concerné.
    pub project_id: String,
    /// Titre, si connu.
    pub title: Option<String>,
    /// Ancienne version.
    pub from_version: String,
    /// Nouvelle version, si trouvée.
    pub to_version: Option<String>,
    /// Nom de fichier final.
    pub file_name: String,
    /// Résultat.
    pub outcome: UpdateOutcome,
    /// Détail lisible en cas d'échec.
    pub message: Option<String>,
}

/// Bilan d'une mise à jour globale (best-effort projet par projet).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModUpdateReport {
    /// Un état par projet suivi.
    pub updates: Vec<ModUpdate>,
}

impl ModUpdateReport {
    /// Nombre de projets effectivement mis à jour.
    pub fn updated_count(&self) -> usize {
        self.updates
            .iter()
            .filter(|u| u.outcome == UpdateOutcome::Updated)
            .count()
    }

    /// Messages d'erreur des projets en échec.
    pub fn failures(&self) -> Vec<&str> {
        self.updates
            .iter()
            .filter(|u| u.outcome == UpdateOutcome::Failed)
            .filter_map(|u| u.message.as_deref())
            .collect()
    }
}

/// Gestionnaire de mods/packs pour un dossier de jeu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsManager {
    game_dir: PathBuf,
}

impl ModsManager {
    /// Crée un gestionnaire pour `<game_dir>` (le dossier qui contient
    /// `mods/`, `resourcepacks/`, `shaderpacks/` et `.mcrs/`).
    pub fn new(game_dir: impl Into<PathBuf>) -> Self {
        Self {
            game_dir: game_dir.into(),
        }
    }

    /// Dossier de jeu géré.
    pub fn game_dir(&self) -> &Path {
        &self.game_dir
    }

    /// Dossier `mods/`.
    pub fn mods_dir(&self) -> PathBuf {
        self.game_dir.join("mods")
    }

    /// Dossier `resourcepacks/`.
    pub fn resourcepacks_dir(&self) -> PathBuf {
        self.game_dir.join("resourcepacks")
    }

    /// Dossier `shaderpacks/`.
    pub fn shaderpacks_dir(&self) -> PathBuf {
        self.game_dir.join("shaderpacks")
    }

    /// Chemin du lockfile `.mcrs/mods.lock.json`.
    pub fn lockfile_path(&self) -> PathBuf {
        self.game_dir.join(LOCKFILE_DIR).join(LOCKFILE_NAME)
    }

    /// Crée les dossiers nécessaires.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            self.mods_dir(),
            self.resourcepacks_dir(),
            self.shaderpacks_dir(),
            self.game_dir.join(LOCKFILE_DIR),
        ] {
            std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        }
        Ok(())
    }

    /// Scanne `mods/`.
    pub fn scan_mods(&self) -> Result<Vec<LocalMod>> {
        local::scan_mods(&self.mods_dir())
    }

    /// Scanne `resourcepacks/`.
    pub fn scan_resourcepacks(&self) -> Result<Vec<LocalPack>> {
        local::scan_packs(&self.resourcepacks_dir(), PackKind::ResourcePack)
    }

    /// Scanne `shaderpacks/`.
    pub fn scan_shaderpacks(&self) -> Result<Vec<LocalPack>> {
        local::scan_packs(&self.shaderpacks_dir(), PackKind::ShaderPack)
    }

    /// Active ou désactive un mod (suffixe `.disabled`).
    pub fn set_mod_enabled(&self, file_name: &str, enabled: bool) -> Result<bool> {
        local::set_enabled(&self.mods_dir(), file_name, enabled)
    }

    /// Active ou désactive un resourcepack.
    pub fn set_resourcepack_enabled(&self, file_name: &str, enabled: bool) -> Result<bool> {
        local::set_enabled(&self.resourcepacks_dir(), file_name, enabled)
    }

    /// Active ou désactive un shaderpack.
    pub fn set_shaderpack_enabled(&self, file_name: &str, enabled: bool) -> Result<bool> {
        local::set_enabled(&self.shaderpacks_dir(), file_name, enabled)
    }

    /// Supprime un mod local (fichier ou dossier, variante `.disabled`
    /// incluse).
    pub fn delete_local_mod(&self, file_name: &str) -> Result<bool> {
        local::delete_entry(&self.mods_dir(), file_name)
    }

    /// Supprime un pack local.
    pub fn delete_pack(&self, kind: PackKind, name: &str) -> Result<bool> {
        local::delete_entry(&self.pack_dir(kind), name)
    }

    /// Conflits entre mods actifs.
    pub fn conflicts(&self) -> Result<Vec<ModConflict>> {
        Ok(detect_conflicts(&self.scan_mods()?))
    }

    /// Charge le lockfile.
    pub fn load_lockfile(&self) -> Result<ModsLockfile> {
        ModsLockfile::load(&self.lockfile_path())
    }

    /// Enregistre le lockfile.
    pub fn save_lockfile(&self, lockfile: &ModsLockfile) -> Result<()> {
        lockfile.save(&self.lockfile_path())
    }

    /// Entrées actuellement suivies.
    pub fn locked_mods(&self) -> Result<Vec<LockedMod>> {
        Ok(self.load_lockfile()?.mods)
    }

    /// Vrai si un projet est suivi par le lockfile.
    pub fn is_locked(&self, project_id: &str) -> Result<bool> {
        Ok(self.load_lockfile()?.contains(project_id))
    }

    /// Installe la dernière version compatible d'un projet Modrinth, avec ses
    /// dépendances obligatoires (et optionnelles si demandé).
    pub async fn install_modrinth_project(
        &self,
        client: &ModrinthClient,
        project_id_or_slug: &str,
        options: &ModInstallOptions,
    ) -> Result<ModInstallReport> {
        let project = client.project(project_id_or_slug).await?;
        let versions = client
            .versions(&project.id, &options.version_filter())
            .await?;
        let version = client
            .latest_version(&versions, options.channel)
            .ok_or_else(|| {
                msg(format!(
                    "aucune version compatible de « {} » pour Minecraft {} / {} (canal {})",
                    project.title, options.game_version, options.loader, options.channel
                ))
            })?;
        self.install_modrinth_queue(
            client,
            vec![(version, Some(project.title), Some(project.slug))],
            options,
        )
        .await
    }

    /// Installe une version Modrinth précise et ses dépendances.
    pub async fn install_modrinth_version(
        &self,
        client: &ModrinthClient,
        version: &ModrinthVersion,
        options: &ModInstallOptions,
    ) -> Result<ModInstallReport> {
        self.install_modrinth_queue(client, vec![(version.clone(), None, None)], options)
            .await
    }

    async fn install_modrinth_queue(
        &self,
        client: &ModrinthClient,
        queue: Vec<(ModrinthVersion, Option<String>, Option<String>)>,
        options: &ModInstallOptions,
    ) -> Result<ModInstallReport> {
        self.ensure_dirs()?;
        let mut lock = self.load_lockfile()?;
        let mut report = ModInstallReport::default();
        let mut queue: VecDeque<_> = queue.into();
        let mut visited: HashSet<String> = HashSet::new();

        while let Some((version, title, slug)) = queue.pop_front() {
            if version.project_id.trim().is_empty() {
                return Err(msg(
                    "version Modrinth sans project_id : installation impossible",
                ));
            }
            if !visited.insert(version.project_id.clone()) {
                continue;
            }
            let installed = self
                .install_modrinth_file(client, &version, title, slug, &mut lock)
                .await?;
            report.installed.push(installed);

            for dependency in &version.dependencies {
                let label = dependency
                    .project_id
                    .as_deref()
                    .or(dependency.file_name.as_deref())
                    .unwrap_or("inconnue");
                match dependency.dependency_type {
                    DependencyKind::Required => {
                        let resolved = self
                            .resolve_modrinth_dependency(client, dependency, options)
                            .await?;
                        queue.push_back((resolved, None, None));
                    }
                    DependencyKind::Optional => {
                        if options.install_optional_dependencies {
                            match self
                                .resolve_modrinth_dependency(client, dependency, options)
                                .await
                            {
                                Ok(resolved) => queue.push_back((resolved, None, None)),
                                Err(error) => report.warnings.push(format!(
                                    "dépendance optionnelle « {label} » ignorée : {error}"
                                )),
                            }
                        } else {
                            report
                                .warnings
                                .push(format!("dépendance optionnelle « {label} » non installée"));
                        }
                    }
                    DependencyKind::Incompatible => {
                        report.warnings.push(format!(
                            "la version déclare « {label} » incompatible ; vérifiez vos mods"
                        ));
                    }
                    DependencyKind::Embedded => {}
                    DependencyKind::Unknown => report.warnings.push(format!(
                        "type de dépendance inconnu pour « {label} » : ignoré"
                    )),
                }
            }
        }
        Ok(report)
    }

    async fn install_modrinth_file(
        &self,
        client: &ModrinthClient,
        version: &ModrinthVersion,
        title: Option<String>,
        slug: Option<String>,
        lock: &mut ModsLockfile,
    ) -> Result<InstalledMod> {
        let file = version.primary_file().ok_or_else(|| {
            msg(format!(
                "la version {} de {} ne contient aucun fichier",
                version.id, version.project_id
            ))
        })?;
        let sha512 = file.hashes.sha512.as_deref().ok_or_else(|| {
            msg(format!(
                "SHA-512 absent pour {} : installation refusée",
                file.filename
            ))
        })?;
        let dest = safe_join(&self.mods_dir(), &file.filename)?;
        let expected = download::ExpectedHash::Sha512(sha512.to_string());
        let size = (file.size > 0).then_some(file.size);
        let result =
            download::download_verified(client.http(), &file.url, &dest, &expected, size).await?;

        let previous = lock.get(&version.project_id).cloned();
        if let Some(previous) = &previous {
            if previous.file_name != file.filename {
                let _ = local::delete_entry(&self.mods_dir(), &previous.file_name);
            }
        }
        let outcome = match &previous {
            None => InstallOutcome::Installed,
            Some(previous) if previous.version_id != version.id => InstallOutcome::Updated,
            Some(_) if result.already_present => InstallOutcome::AlreadyPresent,
            Some(_) => InstallOutcome::Repaired,
        };

        let entry = LockedMod {
            source: ModSource::Modrinth,
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            file_name: file.filename.clone(),
            hash: sha512.to_string(),
            hash_algorithm: HashAlgorithm::Sha512,
            size: (file.size > 0).then_some(file.size),
            title,
            slug,
        };
        lock.upsert(entry);
        lock.save(&self.lockfile_path())?;

        Ok(InstalledMod {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            file_name: file.filename.clone(),
            path: dest,
            hash: sha512.to_string(),
            hash_algorithm: HashAlgorithm::Sha512,
            outcome,
        })
    }

    async fn resolve_modrinth_dependency(
        &self,
        client: &ModrinthClient,
        dependency: &ModrinthDependency,
        options: &ModInstallOptions,
    ) -> Result<ModrinthVersion> {
        let filter = options.version_filter();
        if let Some(version_id) = &dependency.version_id {
            if let Ok(version) = client.version(version_id).await {
                if filter.accepts(&version) {
                    return Ok(version);
                }
            }
        }
        let project_id = dependency.project_id.as_deref().ok_or_else(|| {
            msg(format!(
                "dépendance sans project_id (fichier : {}) : résolution impossible",
                dependency.file_name.as_deref().unwrap_or("inconnu")
            ))
        })?;
        let versions = client.versions(project_id, &filter).await?;
        client
            .latest_version(&versions, options.channel)
            .ok_or_else(|| {
                msg(format!(
                    "aucune version compatible de la dépendance {project_id} \
                     pour Minecraft {} / {}",
                    options.game_version, options.loader
                ))
            })
    }

    /// Met à jour tous les projets Modrinth suivis par le lockfile.
    ///
    /// Les erreurs sont consignées projet par projet : les autres mises à jour
    /// continuent.
    pub async fn update_modrinth(
        &self,
        client: &ModrinthClient,
        options: &ModInstallOptions,
    ) -> Result<ModUpdateReport> {
        self.ensure_dirs()?;
        let mut lock = self.load_lockfile()?;
        let entries: Vec<LockedMod> = lock
            .mods
            .iter()
            .filter(|m| m.source == ModSource::Modrinth)
            .cloned()
            .collect();
        let mut report = ModUpdateReport::default();

        for entry in entries {
            match self
                .update_modrinth_entry(client, &entry, options, &mut lock)
                .await
            {
                Ok(update) => report.updates.push(update),
                Err(error) => report.updates.push(ModUpdate {
                    project_id: entry.project_id.clone(),
                    title: entry.title.clone(),
                    from_version: entry.version_id.clone(),
                    to_version: None,
                    file_name: entry.file_name.clone(),
                    outcome: UpdateOutcome::Failed,
                    message: Some(error.to_string()),
                }),
            }
        }
        Ok(report)
    }

    async fn update_modrinth_entry(
        &self,
        client: &ModrinthClient,
        entry: &LockedMod,
        options: &ModInstallOptions,
        lock: &mut ModsLockfile,
    ) -> Result<ModUpdate> {
        let versions = client
            .versions(&entry.project_id, &options.version_filter())
            .await?;
        let latest = client
            .latest_version(&versions, options.channel)
            .ok_or_else(|| {
                msg(format!(
                    "aucune version compatible de {} pour Minecraft {} / {}",
                    entry.project_id, options.game_version, options.loader
                ))
            })?;
        if latest.id == entry.version_id {
            return Ok(ModUpdate {
                project_id: entry.project_id.clone(),
                title: entry.title.clone(),
                from_version: entry.version_id.clone(),
                to_version: Some(latest.id),
                file_name: entry.file_name.clone(),
                outcome: UpdateOutcome::UpToDate,
                message: None,
            });
        }
        let installed = self
            .install_modrinth_file(
                client,
                &latest,
                entry.title.clone(),
                entry.slug.clone(),
                lock,
            )
            .await?;
        Ok(ModUpdate {
            project_id: entry.project_id.clone(),
            title: entry.title.clone(),
            from_version: entry.version_id.clone(),
            to_version: Some(installed.version_id),
            file_name: installed.file_name,
            outcome: UpdateOutcome::Updated,
            message: None,
        })
    }

    /// Installe un fichier CurseForge précis et l'enregistre dans le lockfile.
    pub async fn install_curseforge_file(
        &self,
        client: &CurseForgeClient,
        title: Option<String>,
        file: &CurseFile,
    ) -> Result<InstalledMod> {
        self.ensure_dirs()?;
        let expected = file.expected_hash().ok_or_else(|| {
            msg(format!(
                "CurseForge ne fournit aucun hash pour {} : installation refusée",
                file.file_name
            ))
        })?;
        let dest = safe_join(&self.mods_dir(), &file.file_name)?;
        let size = (file.file_length > 0).then_some(file.file_length);
        let result = client.download(file, &dest).await?;

        let project_id = file.mod_id.to_string();
        let version_id = file.id.to_string();
        let mut lock = self.load_lockfile()?;
        let previous = lock.get(&project_id).cloned();
        if let Some(previous) = &previous {
            if previous.file_name != file.file_name {
                let _ = local::delete_entry(&self.mods_dir(), &previous.file_name);
            }
        }
        let outcome = match &previous {
            None => InstallOutcome::Installed,
            Some(previous) if previous.version_id != version_id => InstallOutcome::Updated,
            Some(_) if result.already_present => InstallOutcome::AlreadyPresent,
            Some(_) => InstallOutcome::Repaired,
        };
        let hash = expected.value().to_string();
        let hash_algorithm = expected.algorithm();
        lock.upsert(LockedMod {
            source: ModSource::CurseForge,
            project_id,
            version_id,
            file_name: file.file_name.clone(),
            hash: hash.clone(),
            hash_algorithm,
            size,
            title,
            slug: None,
        });
        lock.save(&self.lockfile_path())?;

        Ok(InstalledMod {
            project_id: file.mod_id.to_string(),
            version_id: file.id.to_string(),
            file_name: file.file_name.clone(),
            path: dest,
            hash,
            hash_algorithm,
            outcome,
        })
    }

    /// Installe le dernier fichier CurseForge compatible d'un projet.
    pub async fn install_curseforge_latest(
        &self,
        client: &CurseForgeClient,
        project: &CurseMod,
        filter: &CurseVersionFilter,
    ) -> Result<InstalledMod> {
        let files = client.versions(project.id, filter).await?;
        let channel = filter.channel.unwrap_or(ReleaseChannel::Release);
        let file = client.latest_file(&files, channel).ok_or_else(|| {
            msg(format!(
                "aucun fichier CurseForge compatible pour « {} »",
                project.name
            ))
        })?;
        self.install_curseforge_file(client, Some(project.name.clone()), &file)
            .await
    }

    /// Installe une version Modrinth de resourcepack/shaderpack dans le
    /// dossier correspondant du jeu.
    pub async fn install_modrinth_pack(
        &self,
        client: &ModrinthClient,
        version: &ModrinthVersion,
        kind: PackKind,
    ) -> Result<PathBuf> {
        self.ensure_dirs()?;
        let file = version.primary_file().ok_or_else(|| {
            msg(format!(
                "la version {} de {} ne contient aucun fichier",
                version.id, version.project_id
            ))
        })?;
        let dir = self.pack_dir(kind);
        let dest = safe_join(&dir, &file.filename)?;
        client.download(file, &dest).await?;
        Ok(dest)
    }

    /// Installe un fichier CurseForge de resourcepack/shaderpack dans le
    /// dossier correspondant du jeu.
    pub async fn install_curseforge_pack(
        &self,
        client: &CurseForgeClient,
        file: &CurseFile,
        kind: PackKind,
    ) -> Result<PathBuf> {
        self.ensure_dirs()?;
        let dir = self.pack_dir(kind);
        let dest = safe_join(&dir, &file.file_name)?;
        client.download(file, &dest).await?;
        Ok(dest)
    }

    /// Supprime un mod suivi par le lockfile (fichier + entrée).
    pub fn remove_mod(&self, project_id: &str) -> Result<bool> {
        let mut lock = self.load_lockfile()?;
        let Some(entry) = lock.remove(project_id) else {
            return Ok(false);
        };
        let _ = local::delete_entry(&self.mods_dir(), &entry.file_name);
        lock.save(&self.lockfile_path())?;
        Ok(true)
    }

    fn pack_dir(&self, kind: PackKind) -> PathBuf {
        match kind {
            PackKind::ResourcePack => self.resourcepacks_dir(),
            PackKind::ShaderPack => self.shaderpacks_dir(),
        }
    }
}

/// Résout `<dir>/<file_name>` en refusant tout chemin relatif ou absolu
/// sortant du dossier.
fn safe_join(dir: &Path, file_name: &str) -> Result<PathBuf> {
    local::validate_entry_name(file_name)?;
    let path = dir.join(file_name);
    if path.parent() != Some(dir) {
        return Err(msg(format!("nom de fichier invalide « {file_name} »")));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemins_du_gestionnaire() {
        let manager = ModsManager::new("/jeu");
        assert_eq!(manager.mods_dir(), PathBuf::from("/jeu/mods"));
        assert_eq!(
            manager.resourcepacks_dir(),
            PathBuf::from("/jeu/resourcepacks")
        );
        assert_eq!(manager.shaderpacks_dir(), PathBuf::from("/jeu/shaderpacks"));
        assert_eq!(
            manager.lockfile_path(),
            PathBuf::from("/jeu/.mcrs/mods.lock.json")
        );
    }

    #[test]
    fn safe_join_refuse_traversee() {
        let dir = Path::new("/jeu/mods");
        assert_eq!(
            safe_join(dir, "ok.jar").unwrap(),
            PathBuf::from("/jeu/mods/ok.jar")
        );
        assert!(safe_join(dir, "../evil.jar").is_err());
        assert!(safe_join(dir, "/etc/passwd").is_err());
        assert!(safe_join(dir, "a/b.jar").is_err());
        assert!(safe_join(dir, "").is_err());
    }

    #[test]
    fn options_par_defaut() {
        let options = ModInstallOptions::default();
        assert_eq!(options.game_version, crate::SUPPORTED_VERSION);
        assert_eq!(options.loader, Loader::Fabric);
        assert_eq!(options.channel, ReleaseChannel::Release);
        assert!(!options.install_optional_dependencies);
    }
}
