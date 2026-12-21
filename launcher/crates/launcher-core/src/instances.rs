//! Gestion multi-instances compatible Prism Launcher / MultiMC.
//!
//! Une instance vit dans `instances/<id>/` et contient :
//!
//! ```text
//! instances/<id>/instance.json   # configuration (format MCRS)
//! instances/<id>/game/           # mods/, config/, saves/, resourcepacks/…
//! instances/<id>/natives/        # natives extraites (≤ 1.12)
//! ```
//!
//! L'instance historique `instances/1.20.1/` reste lue et écrite à
//! l'identique : [`InstanceManager`] la liste comme n'importe quelle autre
//! instance.
//!
//! Fonctionnalités : création, renommage, duplication, suppression,
//! import/export ZIP portable, import Prism/MultiMC (`instance.cfg` +
//! `mmc-pack.json`) et import `.minecraft` vanilla. Les credentials ne sont
//! jamais exportés ni importés.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::instance::{now_unix, slugify, validate_instance_id, Instance, INSTANCE_FILE};
use crate::paths::LauncherPaths;
use crate::prism::{
    read_import_instance, PrismBulkReport, PrismBulkSkip, PrismInstallation, PrismInstanceInfo,
};

/// Version du manifeste d'instances exposé à l'interface.
pub const MANIFEST_FORMAT: u32 = 1;

/// Résumé d'une instance (manifeste consommé par l'interface).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceSummary {
    /// Identifiant / nom du dossier.
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Version Minecraft.
    pub mc_version: String,
    /// Loader (`vanilla`, `fabric 0.16.9`…).
    pub loader: String,
    /// Groupe d'organisation (vide = aucun).
    pub group: String,
    /// Icône (champ libre).
    pub icon: Option<String>,
    /// Mémoire maximale en Mo.
    pub memory_mb: u32,
    /// Dernière utilisation (secondes Unix, 0 = jamais).
    pub last_used: u64,
    /// Temps de jeu cumulé (secondes).
    #[serde(default)]
    pub play_seconds: u64,
    /// Dernier lancement (secondes Unix, 0 = jamais).
    #[serde(default)]
    pub last_played: u64,
    /// Durée de la dernière session (secondes).
    #[serde(default)]
    pub last_session_seconds: u64,
    /// Dossier de jeu absolu.
    pub game_dir: PathBuf,
}

impl InstanceSummary {
    fn from_instance(instance: &Instance, paths: &LauncherPaths) -> Self {
        Self {
            id: instance.effective_id(),
            name: instance.name.clone(),
            mc_version: instance.mc_version.clone(),
            loader: instance.loader.clone(),
            group: instance.group.clone(),
            icon: instance.icon.clone(),
            memory_mb: instance.memory_mb,
            last_used: instance.last_used,
            play_seconds: instance.play_seconds,
            last_played: instance.last_played,
            last_session_seconds: instance.last_session_seconds,
            game_dir: instance.game_dir(paths),
        }
    }
}

/// Manifeste complet des instances (liste ordonnée par dernière utilisation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstancesManifest {
    /// Version du format (`MANIFEST_FORMAT`).
    pub format: u32,
    /// Instances connues.
    pub instances: Vec<InstanceSummary>,
}

/// Demande de création d'instance (tous les champs sont optionnels).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewInstance {
    /// Identifiant explicite (validé et unique) ; sinon dérivé du nom.
    pub id: Option<String>,
    /// Nom affiché.
    pub name: Option<String>,
    /// Version Minecraft (défaut : [`crate::SUPPORTED_VERSION`]).
    pub mc_version: Option<String>,
    /// Loader (défaut : `vanilla`).
    pub loader: Option<String>,
    /// Mémoire maximale en Mo (défaut : 2048).
    pub memory_mb: Option<u32>,
    /// Groupe d'organisation.
    pub group: Option<String>,
    /// Icône.
    pub icon: Option<String>,
    /// Notes libres.
    pub notes: Option<String>,
    /// Dossier de jeu relatif (défaut : `game`).
    pub dir: Option<String>,
}

impl NewInstance {
    /// Crée une demande minimale à partir d'un nom.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }
}

/// Gestionnaire d'instances lié à une racine de données.
#[derive(Debug, Clone)]
pub struct InstanceManager {
    paths: LauncherPaths,
}

impl InstanceManager {
    /// Crée un gestionnaire pour cette installation.
    pub fn new(paths: LauncherPaths) -> Self {
        Self { paths }
    }

    /// Chemins de données sous-jacents.
    pub fn paths(&self) -> &LauncherPaths {
        &self.paths
    }

    /// Dossier `instances/`.
    pub fn base_dir(&self) -> PathBuf {
        self.paths.instances_dir()
    }

    /// Liste les instances valides, de la plus récemment utilisée à la plus
    /// ancienne.
    ///
    /// Les dossiers sans `instance.json` lisible sont ignorés (ils peuvent
    /// être des imports interrompus).
    pub fn list(&self) -> Result<Vec<InstanceSummary>> {
        let base = self.base_dir();
        if !base.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let entries = std::fs::read_dir(&base).map_err(|e| Error::io(&base, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| Error::io(&base, e))?;
            let file_type = entry.file_type().map_err(|e| Error::io(entry.path(), e))?;
            if !file_type.is_dir() {
                continue;
            }
            let dir = entry.path();
            if !dir.join(INSTANCE_FILE).is_file() {
                continue;
            }
            if let Ok(instance) = Instance::load_from_dir(&dir) {
                if validate_instance_id(&instance.effective_id()).is_ok() {
                    out.push(InstanceSummary::from_instance(&instance, &self.paths));
                }
            }
        }
        out.sort_by(|a, b| {
            b.last_used
                .cmp(&a.last_used)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// Manifeste sérialisable (format stable pour l'interface).
    pub fn manifest(&self) -> Result<InstancesManifest> {
        Ok(InstancesManifest {
            format: MANIFEST_FORMAT,
            instances: self.list()?,
        })
    }

    /// Charge une instance par identifiant.
    pub fn load(&self, id: &str) -> Result<Instance> {
        validate_instance_id(id)?;
        let dir = self.paths.instance_dir_for(id);
        let mut instance = Instance::load_from_dir(&dir)?;
        // Le dossier fait foi : un ancien fichier sans `id` est rattaché ici.
        if instance.id.trim().is_empty() {
            instance.id = id.to_string();
        }
        Ok(instance)
    }

    /// Vrai si l'instance existe.
    pub fn exists(&self, id: &str) -> bool {
        validate_instance_id(id).is_ok() && self.paths.instance_json_for(id).is_file()
    }

    /// Crée une instance (dossier + `instance.json` + arborescence `game/`).
    pub fn create(&self, request: NewInstance) -> Result<Instance> {
        let name = request
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| match &request.mc_version {
                Some(version) => format!("Minecraft {version}"),
                None => format!("Minecraft {}", crate::SUPPORTED_VERSION),
            });
        let id = match request
            .id
            .as_deref()
            .map(str::trim)
            .filter(|i| !i.is_empty())
        {
            Some(id) => {
                validate_instance_id(id)?;
                if self.exists(id) || self.paths.instance_dir_for(id).exists() {
                    return Err(Error::msg(format!(
                        "une instance avec l'identifiant « {id} » existe déjà"
                    )));
                }
                id.to_string()
            }
            None => self.unique_id(&slugify(&name)),
        };
        let mc_version = request
            .mc_version
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| crate::SUPPORTED_VERSION.to_string());
        let loader = request
            .loader
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "vanilla".to_string());
        let instance = Instance {
            id: id.clone(),
            name,
            icon: request.icon.filter(|i| !i.trim().is_empty()),
            group: request.group.unwrap_or_default(),
            notes: request.notes.unwrap_or_default(),
            mc_version,
            loader,
            memory_mb: request.memory_mb.unwrap_or(2048),
            dir: request.dir.unwrap_or_else(|| "game".to_string()),
            created_at: now_unix(),
            last_used: 0,
            ..Instance::default()
        };
        instance.save_to_dir(&self.paths.instance_dir_for(&id))?;
        instance.ensure_game_dirs(&self.paths)?;
        Ok(instance)
    }

    /// Applique une modification arbitraire à une instance puis l'enregistre.
    pub fn update<F>(&self, id: &str, edit: F) -> Result<Instance>
    where
        F: FnOnce(&mut Instance),
    {
        let mut instance = self.load(id)?;
        edit(&mut instance);
        instance.id = id.to_string();
        instance.save_to_dir(&self.paths.instance_dir_for(id))?;
        Ok(instance)
    }

    /// Renomme le nom affiché (l'identifiant et le dossier ne changent pas).
    pub fn rename(&self, id: &str, new_name: &str) -> Result<Instance> {
        let name = new_name.trim();
        if name.is_empty() {
            return Err(Error::msg("le nom d'instance ne peut pas être vide"));
        }
        self.update(id, |instance| instance.name = name.to_string())
    }

    /// Duplique une instance (dossier de jeu compris).
    ///
    /// `new_name` par défaut : « <nom> copie ». L'identifiant est dérivé du
    /// nom et rendu unique.
    pub fn duplicate(&self, id: &str, new_name: Option<&str>) -> Result<Instance> {
        let source = self.load(id)?;
        let name = new_name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} copie", source.name));
        let new_id = self.unique_id(&slugify(&name));
        let mut copy = source.clone();
        copy.id = new_id.clone();
        copy.name = name;
        copy.created_at = now_unix();
        copy.last_used = 0;
        copy.play_seconds = 0;
        copy.last_played = 0;
        copy.last_session_seconds = 0;

        let dest_dir = self.paths.instance_dir_for(&new_id);
        if dest_dir.exists() {
            return Err(Error::msg(format!(
                "le dossier {} existe déjà",
                dest_dir.display()
            )));
        }
        std::fs::create_dir_all(&dest_dir).map_err(|e| Error::io(&dest_dir, e))?;
        let source_game = source.game_dir(&self.paths);
        let dest_game = dest_dir.join("game");
        let result = (|| {
            if source_game.is_dir() {
                copy_dir_filtered(&source_game, &dest_game, &default_exclusions)?;
            }
            copy.save_to_dir(&dest_dir)?;
            copy.ensure_game_dirs(&self.paths)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&dest_dir);
        }
        result?;
        Ok(copy)
    }

    /// Supprime définitivement une instance (dossier complet).
    pub fn delete(&self, id: &str) -> Result<()> {
        validate_instance_id(id)?;
        let dir = self.paths.instance_dir_for(id);
        if !dir.exists() {
            return Err(Error::msg(format!(
                "instance « {id} » introuvable dans {}",
                self.base_dir().display()
            )));
        }
        std::fs::remove_dir_all(&dir).map_err(|e| Error::io(&dir, e))
    }

    /// Marque une instance comme utilisée maintenant.
    pub fn touch(&self, id: &str) -> Result<Instance> {
        self.update(id, |instance| instance.last_used = now_unix())
    }

    /// Exporte une instance dans une archive ZIP portable (sans credentials).
    ///
    /// `dest` peut être un fichier `.zip` ou un dossier (l'archive est alors
    /// nommée `<id>.zip`). Renvoie le chemin de l'archive écrite.
    pub fn export_zip(&self, id: &str, dest: &Path) -> Result<PathBuf> {
        let instance = self.load(id)?;
        let dest = resolve_zip_dest(dest, id);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let file = std::fs::File::create(&dest).map_err(|e| Error::io(&dest, e))?;
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o644);

        let result = (|| -> Result<()> {
            // Toujours réécrire une configuration canonique (aucun secret).
            let json = serde_json::to_vec_pretty(&instance)
                .map_err(|e| Error::msg(format!("sérialisation de l'instance impossible : {e}")))?;
            writer
                .start_file(INSTANCE_FILE, options)
                .map_err(|source| Error::Zip {
                    path: dest.clone(),
                    source,
                })?;
            writer.write_all(&json).map_err(|e| Error::io(&dest, e))?;

            let instance_dir = instance.dir(&self.paths);
            let exclude = |relative: &Path| {
                relative == Path::new(INSTANCE_FILE) || default_exclusions(relative)
            };
            zip_add_tree(&mut writer, &instance_dir, &instance_dir, &dest, &exclude)?;
            writer.finish().map_err(|source| Error::Zip {
                path: dest.clone(),
                source,
            })?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&dest);
        }
        result?;
        Ok(dest)
    }

    /// Importe une archive ZIP exportée par ce launcher (ou compatible).
    pub fn import_zip(&self, archive: &Path, new_name: Option<&str>) -> Result<Instance> {
        let staging = self.staging_dir("import")?;
        let result = (|| {
            extract_zip_safe(archive, &staging)?;
            let root = find_instance_root(&staging)?;
            let mut instance = Instance::load_from_dir(&root)?;
            let source_game = root.join(instance.dir_name_for_import());
            let source_game = if source_game.is_dir() {
                source_game
            } else if root.join("game").is_dir() {
                root.join("game")
            } else {
                root.clone()
            };
            let base_name = new_name
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if instance.name.trim().is_empty() {
                        instance.effective_id()
                    } else {
                        instance.name.clone()
                    }
                });
            instance.id = self.unique_id(&slugify(&base_name));
            instance.name = base_name;
            instance.created_at = now_unix();
            instance.last_used = 0;
            instance.dir = "game".to_string();
            self.install_imported(&instance, &source_game, &root)
        })();
        let _ = std::fs::remove_dir_all(&staging);
        result
    }

    /// Importe une instance Prism Launcher / MultiMC.
    ///
    /// Lit `instance.cfg` (nom, mémoire, arguments, notes, largeur/hauteur,
    /// `JavaPath`, modpack géré, `lastLaunchTime`, `iconKey`) et
    /// `mmc-pack.json` (version Minecraft + loader). Si le parent est une
    /// installation Prism, applique le groupe `instgroups.json` et l'icône
    /// `icons/`, puis copie le contenu de `.minecraft/` ou `minecraft/` dans
    /// la nouvelle instance.
    pub fn import_prism(&self, source: &Path, new_name: Option<&str>) -> Result<Instance> {
        if !source.is_dir() {
            return Err(Error::msg(format!(
                "dossier d'instance Prism introuvable : {}",
                source.display()
            )));
        }
        let info = read_import_instance(source)?;
        self.import_prism_info(&info, new_name)
    }

    /// Importe toutes les instances d'une installation Prism Launcher / MultiMC
    /// en une opération.
    ///
    /// `source` peut être la racine de l'installation (dossier contenant
    /// `instances/`) ou son dossier parent contenant `PrismLauncher/instances`.
    /// Chaque instance valide est importée une par une dans le format MCRS
    /// (`instances/<id>/instance.json` + `game/`) avec ses métadonnées, son
    /// groupe, son icône et le contenu de `minecraft/` ou `.minecraft/` (hors
    /// secrets, logs et rapports de crash). Un échec sur une instance est
    /// signalé dans `skipped` sans interrompre les autres.
    pub fn import_prism_installation(&self, source: &Path) -> Result<PrismBulkReport> {
        let installation = PrismInstallation::detect(source)?;
        let (infos, mut skipped) = installation.scan_instances()?;
        let mut imported = Vec::new();
        for info in infos {
            match self.import_prism_info(&info, None) {
                Ok(instance) => {
                    imported.push(InstanceSummary::from_instance(&instance, &self.paths));
                }
                Err(error) => skipped.push(PrismBulkSkip {
                    source: info.source.clone(),
                    name: info.folder_name.clone(),
                    reason: format!("{error}"),
                }),
            }
        }
        Ok(PrismBulkReport { imported, skipped })
    }

    /// Construit et installe une instance MCRS depuis des métadonnées Prism.
    fn import_prism_info(
        &self,
        info: &PrismInstanceInfo,
        new_name: Option<&str>,
    ) -> Result<Instance> {
        let name = new_name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .or_else(|| {
                let trimmed = info.name.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            })
            .or_else(|| {
                let folder = info.folder_name.trim();
                (!folder.is_empty()).then(|| folder.to_string())
            })
            .unwrap_or_else(|| "instance Prism".to_string());
        let (icon_field, icon_source) = prism_icon_selection(info);
        let mc_version = if info.mc_version.trim().is_empty() {
            crate::SUPPORTED_VERSION.to_string()
        } else {
            info.mc_version.trim().to_string()
        };
        let loader = if info.loader.trim().is_empty() {
            "vanilla".to_string()
        } else {
            info.loader.trim().to_string()
        };
        let mut instance = Instance {
            id: String::new(),
            name,
            mc_version,
            loader,
            memory_mb: info.memory_mb,
            width: info.width,
            height: info.height,
            jvm_args: info.jvm_args.clone(),
            game_args: info.game_args.clone(),
            icon: icon_field,
            group: info.group.clone(),
            notes: info.notes.clone(),
            created_at: now_unix(),
            last_used: info.last_used,
            java_path: info.java_path.clone(),
            managed_pack: info.managed_pack.clone(),
            ..Instance::default()
        };
        instance.id = self.unique_id(&slugify(&instance.name));

        let game_source = info.game_source();
        let icon = icon_source
            .as_ref()
            .map(|(path, target)| (path.as_path(), target.as_str()));
        self.install_imported_with_icon(&instance, &game_source, &info.source, icon)
    }

    /// Importe un dossier `.minecraft` vanilla.
    pub fn import_vanilla(
        &self,
        source: &Path,
        new_name: Option<&str>,
        mc_version: Option<&str>,
    ) -> Result<Instance> {
        if !source.is_dir() {
            return Err(Error::msg(format!(
                "dossier .minecraft introuvable : {}",
                source.display()
            )));
        }
        let game_source = if source.join(".minecraft").is_dir() {
            source.join(".minecraft")
        } else {
            source.to_path_buf()
        };
        let mc_version = mc_version
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(crate::SUPPORTED_VERSION)
            .to_string();
        let name = new_name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .or_else(|| {
                source
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| *n != ".minecraft")
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("Minecraft {mc_version}"));
        let mut instance = Instance {
            id: String::new(),
            name,
            mc_version,
            created_at: now_unix(),
            ..Instance::default()
        };
        instance.id = self.unique_id(&slugify(&instance.name));
        self.install_imported(&instance, &game_source, source)
    }

    /// Écrit une instance importée et copie son contenu de jeu.
    fn install_imported(
        &self,
        instance: &Instance,
        game_source: &Path,
        exclude_root: &Path,
    ) -> Result<Instance> {
        self.install_imported_with_icon(instance, game_source, exclude_root, None)
    }

    /// Écrit une instance importée, copie son contenu de jeu et son icône.
    ///
    /// `icon` explicite (fichier régulier + nom cible simple `icon.<ext>`) a
    /// priorité ; sinon l'ancien comportement cherche `instance.icon` relatif à
    /// `exclude_root` et le copie en `icon.png`.
    fn install_imported_with_icon(
        &self,
        instance: &Instance,
        game_source: &Path,
        exclude_root: &Path,
        icon: Option<(&Path, &str)>,
    ) -> Result<Instance> {
        let dest_dir = self.paths.instance_dir_for(&instance.id);
        if dest_dir.exists() {
            return Err(Error::msg(format!(
                "le dossier {} existe déjà",
                dest_dir.display()
            )));
        }
        std::fs::create_dir_all(&dest_dir).map_err(|e| Error::io(&dest_dir, e))?;
        let result = (|| {
            if game_source.is_dir() && game_source != exclude_root {
                copy_dir_filtered(game_source, &dest_dir.join("game"), &import_exclusions)?;
            } else if game_source.is_dir() {
                copy_dir_filtered(game_source, &dest_dir.join("game"), &prism_exclusions)?;
            }
            if let Some((icon_src, target_name)) = icon {
                if is_simple_file_name(target_name) && is_regular_file(icon_src) {
                    let target = dest_dir.join(target_name);
                    std::fs::copy(icon_src, &target).map_err(|e| Error::io(icon_src, e))?;
                }
            } else if let Some(icon) = &instance.icon {
                let relative = Path::new(icon);
                let safe = !relative.is_absolute()
                    && !relative
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir));
                let icon_path = exclude_root.join(relative);
                if safe && is_regular_file(&icon_path) {
                    let target = dest_dir.join("icon.png");
                    if !target.exists() {
                        std::fs::copy(&icon_path, &target).map_err(|e| Error::io(&icon_path, e))?;
                    }
                }
            }
            instance.save_to_dir(&dest_dir)?;
            instance.ensure_game_dirs(&self.paths)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&dest_dir);
        }
        result?;
        Ok(instance.clone())
    }

    /// Dossier de travail temporaire sous `instances/.tmp-<genre>-<pid>-<n>`.
    fn staging_dir(&self, kind: &str) -> Result<PathBuf> {
        let base = self.base_dir();
        std::fs::create_dir_all(&base).map_err(|e| Error::io(&base, e))?;
        let pid = std::process::id();
        for attempt in 0..100u32 {
            let dir = base.join(format!(".tmp-{kind}-{pid}-{}-{attempt}", now_unix()));
            if !dir.exists() {
                std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
                return Ok(dir);
            }
        }
        Err(Error::msg(
            "impossible de créer un dossier de travail temporaire",
        ))
    }

    /// Renvoie un identifiant libre dérivé de `base`.
    fn unique_id(&self, base: &str) -> String {
        let base = {
            let candidate = validate_instance_id(base)
                .map(|()| base.to_string())
                .unwrap_or_else(|_| slugify(base));
            if candidate.is_empty() {
                "instance".to_string()
            } else {
                candidate
            }
        };
        if !self.paths.instance_dir_for(&base).exists() {
            return base;
        }
        for n in 2..10_000u32 {
            let candidate = format!("{base}-{n}");
            if !self.paths.instance_dir_for(&candidate).exists() {
                return candidate;
            }
        }
        format!("{base}-{}", now_unix())
    }
}

/// Nom du dossier de jeu à utiliser lors d'un import ZIP.
trait InstanceImportDir {
    fn dir_name_for_import(&self) -> String;
}

impl InstanceImportDir for Instance {
    fn dir_name_for_import(&self) -> String {
        if self.dir.trim().is_empty() {
            "game".to_string()
        } else {
            self.dir.clone()
        }
    }
}

/// Sélectionne l'icône à copier pour une instance Prism et le nom relatif à
/// inscrire dans `Instance::icon`.
///
/// Priorité : fichier `icons/` ou `icon.png` local résolu (copié en
/// `icon.<ext>`), sinon `iconKey` conservé comme champ libre.
fn prism_icon_selection(info: &PrismInstanceInfo) -> (Option<String>, Option<(PathBuf, String)>) {
    if let Some(path) = &info.icon_path {
        if let Some(ext) = allowed_icon_extension(path) {
            if is_regular_file(path) {
                let target = format!("icon.{ext}");
                return (Some(target.clone()), Some((path.clone(), target)));
            }
        }
    }
    let key = info
        .icon_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string);
    (key, None)
}

/// Extension d'icône autorisée en minuscules (`png`, `webp`, `jpg`, `jpeg`).
fn allowed_icon_extension(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "webp" | "jpg" | "jpeg").then_some(ext)
}

/// Vrai si `path` est un fichier régulier (les liens symboliques sont refusés).
fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

/// Vrai si `name` est un nom de fichier simple (sans séparateur ni `..`).
fn is_simple_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && name != "."
        && name != ".."
        && Path::new(name).components().count() == 1
}

/// Le fichier est-il un secret de compte à ne jamais copier ?
fn is_credential_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("launcher_")
        || lower.contains("credential")
        || lower == "usercache.json"
        || lower == "usercount"
        || lower == "authlib-injector.jar"
}

/// Exclusions communes aux exports/duplications (portabilité + secrets).
fn default_exclusions(relative: &Path) -> bool {
    let name = relative
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if is_credential_file(name) {
        return true;
    }
    let mut components = relative.components();
    if let Some(first) = components.next() {
        let first = first.as_os_str().to_string_lossy().to_ascii_lowercase();
        if matches!(
            first.as_str(),
            "natives" | "logs" | "crash-reports" | ".cache" | "temp" | "webcache"
        ) {
            return true;
        }
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "latest.log" | "debug.log"
    )
}

/// Exclusions lors de l'import d'un `.minecraft` (le launcher gère ces
/// dossiers globalement ; ils ne doivent pas être copiés dans `game/`).
fn import_exclusions(relative: &Path) -> bool {
    if default_exclusions(relative) {
        return true;
    }
    let first = relative
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        first.as_str(),
        "libraries" | "versions" | "assets" | "runtime" | ".fabric" | ".mixin"
    )
}

/// Exclusions pour un dossier d'instance Prism copié en bloc.
fn prism_exclusions(relative: &Path) -> bool {
    if import_exclusions(relative) {
        return true;
    }
    let first = relative
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    first == INSTANCE_FILE
        || matches!(
            first.as_str(),
            ".minecraft" | "minecraft" | "instance.cfg" | "mmc-pack.json" | "mrpack" | "icon.png"
        )
}

/// Copie récursivement `src` dans `dst` en ignorant les entrées filtrées et
/// les liens symboliques.
fn copy_dir_filtered<F>(src: &Path, dst: &Path, exclude: &F) -> Result<u64>
where
    F: Fn(&Path) -> bool,
{
    std::fs::create_dir_all(dst).map_err(|e| Error::io(dst, e))?;
    let mut copied = 0u64;
    let entries = std::fs::read_dir(src).map_err(|e| Error::io(src, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(src, e))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(src)
            .map_err(|e| Error::msg(format!("chemin relatif impossible : {e}")))?;
        if exclude(relative) {
            continue;
        }
        let file_type = entry.file_type().map_err(|e| Error::io(&path, e))?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(relative);
        if file_type.is_dir() {
            copied += copy_dir_filtered(&path, &target, exclude)?;
        } else if file_type.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
            }
            std::fs::copy(&path, &target).map_err(|e| Error::io(&path, e))?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Ajoute une arborescence à une archive ZIP (chemins relatifs à `root`).
fn zip_add_tree<W, F>(
    writer: &mut zip::ZipWriter<W>,
    root: &Path,
    dir: &Path,
    archive: &Path,
    exclude: &F,
) -> Result<()>
where
    W: Write + std::io::Seek,
    F: Fn(&Path) -> bool,
{
    let entries = std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|e| Error::msg(format!("chemin relatif impossible : {e}")))?;
        if exclude(relative) {
            continue;
        }
        let file_type = entry.file_type().map_err(|e| Error::io(&path, e))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let name = format!("{}/", relative.to_string_lossy().replace('\\', "/"));
            writer
                .add_directory(name, zip::write::SimpleFileOptions::default())
                .map_err(|source| Error::Zip {
                    path: archive.to_path_buf(),
                    source,
                })?;
            zip_add_tree(writer, root, &path, archive, exclude)?;
        } else if file_type.is_file() {
            let name = relative.to_string_lossy().replace('\\', "/");
            writer
                .start_file(
                    name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated)
                        .unix_permissions(0o644),
                )
                .map_err(|source| Error::Zip {
                    path: archive.to_path_buf(),
                    source,
                })?;
            let mut file = std::fs::File::open(&path).map_err(|e| Error::io(&path, e))?;
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let read = file.read(&mut buffer).map_err(|e| Error::io(&path, e))?;
                if read == 0 {
                    break;
                }
                writer
                    .write_all(&buffer[..read])
                    .map_err(|e| Error::io(archive, e))?;
            }
        }
    }
    Ok(())
}

/// Extrait une archive ZIP en ignorant toute entrée qui sortirait de `dest`.
fn extract_zip_safe(archive: &Path, dest: &Path) -> Result<()> {
    let file = std::fs::File::open(archive).map_err(|e| Error::io(archive, e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|source| Error::Zip {
        path: archive.to_path_buf(),
        source,
    })?;
    std::fs::create_dir_all(dest).map_err(|e| Error::io(dest, e))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|source| Error::Zip {
            path: archive.to_path_buf(),
            source,
        })?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let target = dest.join(&relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| Error::io(&target, e))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| Error::io(&target, e))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| Error::io(&target, e))?;
    }
    Ok(())
}

/// Trouve la racine contenant `instance.json` dans une extraction ZIP.
fn find_instance_root(staging: &Path) -> Result<PathBuf> {
    if staging.join(INSTANCE_FILE).is_file() {
        return Ok(staging.to_path_buf());
    }
    let entries = std::fs::read_dir(staging).map_err(|e| Error::io(staging, e))?;
    let mut candidates = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(staging, e))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.join(INSTANCE_FILE).is_file() {
            candidates.push(path);
        } else if let Ok(children) = std::fs::read_dir(&path) {
            for child in children.flatten() {
                let child_path = child.path();
                if child_path.is_dir() && child_path.join(INSTANCE_FILE).is_file() {
                    candidates.push(child_path);
                }
            }
        }
    }
    match candidates.len() {
        0 => Err(Error::msg(format!(
            "archive sans instance.json : {}",
            staging.display()
        ))),
        1 => Ok(candidates.remove(0)),
        _ => Err(Error::msg(
            "archive ambiguë : plusieurs instance.json trouvés",
        )),
    }
}

/// Résout la destination d'un export (`fichier.zip` ou dossier).
fn resolve_zip_dest(dest: &Path, id: &str) -> PathBuf {
    let is_zip = dest
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("zip"))
        .unwrap_or(false);
    if is_zip || dest.is_file() {
        dest.to_path_buf()
    } else {
        dest.join(format!("{id}.zip"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::validate_instance_id;

    fn manager() -> (tempfile::TempDir, InstanceManager) {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        (dir, InstanceManager::new(paths))
    }

    #[test]
    fn creation_liste_renommage_duplication_suppression() {
        let (dir, manager) = manager();
        let a = manager
            .create(NewInstance {
                name: Some("Mon Pack".into()),
                mc_version: Some("1.21.4".into()),
                loader: Some("fabric 0.16.9".into()),
                memory_mb: Some(4096),
                group: Some("Survie".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(a.id, "mon-pack");
        assert!(dir
            .path()
            .join("instances/mon-pack/instance.json")
            .is_file());
        assert!(dir.path().join("instances/mon-pack/game/mods").is_dir());

        let b = manager.create(NewInstance::named("Mon Pack")).unwrap();
        assert_eq!(b.id, "mon-pack-2");

        let list = manager.list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Mon Pack");

        manager.rename("mon-pack", "Pack renommé").unwrap();
        assert_eq!(manager.load("mon-pack").unwrap().name, "Pack renommé");

        std::fs::write(
            dir.path().join("instances/mon-pack/game/mods/test.jar"),
            b"mod",
        )
        .unwrap();
        let copy = manager.duplicate("mon-pack", Some("Copie")).unwrap();
        assert_eq!(copy.id, "copie");
        assert!(dir
            .path()
            .join("instances/copie/game/mods/test.jar")
            .is_file());

        manager.delete("copie").unwrap();
        assert!(!dir.path().join("instances/copie").exists());
        assert!(manager.delete("../evil").is_err());
    }

    #[test]
    fn notes_persistees_et_copiees() {
        let (_dir, manager) = manager();
        let created = manager
            .create(NewInstance {
                name: Some("Avec notes".into()),
                notes: Some("notes initiales".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(created.notes, "notes initiales");
        assert_eq!(manager.load("avec-notes").unwrap().notes, "notes initiales");

        manager
            .update("avec-notes", |instance| {
                instance.notes = "notes modifiées".into()
            })
            .unwrap();
        assert_eq!(manager.load("avec-notes").unwrap().notes, "notes modifiées");

        let copy = manager
            .duplicate("avec-notes", Some("Avec notes copie"))
            .unwrap();
        assert_eq!(copy.notes, "notes modifiées");
        assert_eq!(manager.load(&copy.id).unwrap().notes, "notes modifiées");
    }

    #[test]
    fn manifeste_et_compat_single() {
        let (dir, manager) = manager();
        // Instance historique écrite à la main, sans champs multi-instances.
        let legacy = dir.path().join("instances/1.20.1");
        std::fs::create_dir_all(legacy.join("game")).unwrap();
        std::fs::write(
            legacy.join(INSTANCE_FILE),
            r#"{"memory_mb":3072,"width":1280,"height":720,"jvm_args":[],"game_args":[],"offline_username":"Alex","dir":"game"}"#,
        )
        .unwrap();
        let manifest = manager.manifest().unwrap();
        assert_eq!(manifest.format, MANIFEST_FORMAT);
        assert_eq!(manifest.instances.len(), 1);
        assert_eq!(manifest.instances[0].id, "1.20.1");
        assert_eq!(manifest.instances[0].memory_mb, 3072);
        assert_eq!(manifest.instances[0].play_seconds, 0);
        assert_eq!(manifest.instances[0].last_played, 0);
        assert_eq!(manifest.instances[0].last_session_seconds, 0);
        let json = serde_json::to_string(&manifest).unwrap();
        assert!(json.contains("\"format\":1"));
        let loaded: InstancesManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded, manifest);
    }

    #[test]
    fn import_prism_instance_cfg_et_mmc_pack() {
        let (_dir, manager) = manager();
        let prism = tempfile::tempdir().unwrap();
        std::fs::write(
            prism.path().join("instance.cfg"),
            "[General]\nname=Pack Fabric\nMaxMemAlloc=6144\ngroup=Moddé\niconKey=default\nJvmArgs=-XX:+UseG1GC -Dfoo=bar\n",
        )
        .unwrap();
        std::fs::write(
            prism.path().join("mmc-pack.json"),
            r#"{"formatVersion":1,"components":[
                {"uid":"net.minecraft","version":"1.21.1"},
                {"uid":"net.fabricmc.fabric-loader","version":"0.16.9"}
            ]}"#,
        )
        .unwrap();
        std::fs::create_dir_all(prism.path().join(".minecraft/mods")).unwrap();
        std::fs::write(prism.path().join(".minecraft/mods/sodium.jar"), b"jar").unwrap();
        std::fs::create_dir_all(prism.path().join(".minecraft/config")).unwrap();
        std::fs::write(prism.path().join(".minecraft/config/a.toml"), b"cfg").unwrap();
        // Ces fichiers ne doivent jamais être importés.
        std::fs::write(
            prism.path().join(".minecraft/launcher_accounts.json"),
            b"secret",
        )
        .unwrap();

        let instance = manager.import_prism(prism.path(), None).unwrap();
        assert_eq!(instance.name, "Pack Fabric");
        assert_eq!(instance.mc_version, "1.21.1");
        assert_eq!(instance.loader, "fabric 0.16.9");
        assert_eq!(instance.memory_mb, 6144);
        assert_eq!(instance.group, "Moddé");
        assert_eq!(instance.jvm_args, vec!["-XX:+UseG1GC", "-Dfoo=bar"]);
        let game = instance.game_dir(manager.paths());
        assert!(game.join("mods/sodium.jar").is_file());
        assert!(game.join("config/a.toml").is_file());
        assert!(!game.join("launcher_accounts.json").exists());
    }

    #[test]
    fn import_vanilla_dossier_minecraft() {
        let (_dir, manager) = manager();
        let vanilla = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(vanilla.path().join("mods")).unwrap();
        std::fs::write(vanilla.path().join("mods/x.jar"), b"x").unwrap();
        std::fs::create_dir_all(vanilla.path().join("versions/1.21")).unwrap();
        std::fs::write(vanilla.path().join("versions/1.21/1.21.jar"), b"jar").unwrap();
        let instance = manager
            .import_vanilla(vanilla.path(), Some("Vanilla"), Some("1.21.4"))
            .unwrap();
        assert_eq!(instance.id, "vanilla");
        assert_eq!(instance.mc_version, "1.21.4");
        assert!(instance
            .game_dir(manager.paths())
            .join("mods/x.jar")
            .is_file());
        assert!(!instance.game_dir(manager.paths()).join("versions").exists());
    }

    #[test]
    fn export_zip_portable_puis_import() {
        let (_dir, manager) = manager();
        let instance = manager.create(NewInstance::named("Pack ZIP")).unwrap();
        let game = instance.game_dir(manager.paths());
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/a.jar"), b"mod").unwrap();
        std::fs::write(game.join("options.txt"), b"opt").unwrap();
        std::fs::write(game.join("launcher_accounts.json"), b"secret").unwrap();

        let out = tempfile::tempdir().unwrap();
        let zip = manager.export_zip("pack-zip", out.path()).unwrap();
        assert!(zip.is_file());

        // L'archive ne contient aucun credential.
        let file = std::fs::File::open(&zip).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.iter().any(|n| n == INSTANCE_FILE));
        assert!(names.iter().any(|n| n == "game/mods/a.jar"));
        assert!(!names.iter().any(|n| n.contains("launcher_accounts")));

        // Import : nouvelle instance, même contenu.
        let imported = manager.import_zip(&zip, Some("Import ZIP")).unwrap();
        assert_eq!(imported.id, "import-zip");
        assert!(imported
            .game_dir(manager.paths())
            .join("mods/a.jar")
            .is_file());
        assert!(!imported
            .game_dir(manager.paths())
            .join("launcher_accounts.json")
            .exists());
    }

    #[test]
    fn zip_slip_ignore() {
        let (_dir, manager) = manager();
        let out = tempfile::tempdir().unwrap();
        let zip_path = out.path().join("evil.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file(
                    "../evil/instance.json",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.write_all(b"{}").unwrap();
            writer.finish().unwrap();
        }
        assert!(manager.import_zip(&zip_path, None).is_err());
        assert!(!out.path().join("evil/instance.json").exists());
    }

    #[test]
    fn identifiants_explicites_valides() {
        let (_dir, manager) = manager();
        assert!(manager
            .create(NewInstance {
                id: Some("custom".into()),
                ..Default::default()
            })
            .is_ok());
        assert!(manager
            .create(NewInstance {
                id: Some("custom".into()),
                ..Default::default()
            })
            .is_err());
        assert!(manager
            .create(NewInstance {
                id: Some("../evil".into()),
                ..Default::default()
            })
            .is_err());
        assert!(validate_instance_id("custom").is_ok());
    }
}
