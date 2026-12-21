//! Résolution de la chaîne `inheritsFrom` (JSON dérivés, patchs).
//!
//! Règle de fusion, du plus lointain ancêtre vers l'enfant :
//! * les scalaires (`mainClass`, `assets`, `downloads`, `javaVersion`…)
//!   sont hérités si l'enfant ne les redéfinit pas ;
//! * les bibliothèques sont concaténées, parent d'abord, dédoublonnées par
//!   `name` (la définition la plus proche de l'enfant gagne) ;
//! * les arguments `jvm` et `game` sont concaténés, parent d'abord ;
//! * `minecraftArguments` est converti en arguments `game` dès qu'une des
//!   versions de la chaîne utilise le format moderne.

use std::collections::HashMap;

use crate::error::{Error, Result};

use super::{Argument, Arguments, DownloadInfo, Library, VersionJson};

/// Fusionne une chaîne de versions, `chain[0]` étant l'enfant.
///
/// Renvoie le JSON fusionné, prêt à l'emploi (y compris pour une chaîne à un
/// seul élément : l'ancien `minecraftArguments` est alors converti).
pub fn merge_chain(chain: &[VersionJson]) -> Result<VersionJson> {
    let mut iter = chain.iter().rev();
    let mut merged = iter
        .next()
        .cloned()
        .ok_or_else(|| Error::Inheritance("chaîne de versions vide".into()))?;
    for child in iter {
        merged = merge_parent_child(&merged, child)?;
    }
    // Normalisation finale : une version legacy seule n'a pas traversé
    // `merge_parent_child`.
    if merged.minecraft_arguments.is_some() {
        if merged.arguments.is_none() {
            merged.arguments = Some(normalized_arguments(&merged));
        }
        merged.minecraft_arguments = None;
    }
    Ok(merged)
}

/// Fusionne un parent et un enfant.
pub fn merge_parent_child(parent: &VersionJson, child: &VersionJson) -> Result<VersionJson> {
    let mut out = child.clone();

    // --- Scalaires : l'enfant gagne s'il est défini, sinon héritage ---
    if out.main_class.is_none() {
        out.main_class = parent.main_class.clone();
    }
    if out.assets.is_none() {
        out.assets = parent.assets.clone();
    }
    if out.asset_index.is_none() {
        out.asset_index = parent.asset_index.clone();
    }
    if out.downloads.is_none() {
        out.downloads = parent.downloads.clone();
    } else if let (Some(child_dl), Some(parent_dl)) = (&mut out.downloads, &parent.downloads) {
        // Fusion champ par champ (le JSON dérivé peut ne pas redéfinir `client`).
        if child_dl.client.is_none() {
            child_dl.client = parent_dl.client.clone();
        }
        if child_dl.server.is_none() {
            child_dl.server = parent_dl.server.clone();
        }
        if child_dl.client_mappings.is_none() {
            child_dl.client_mappings = parent_dl.client_mappings.clone();
        }
        if child_dl.server_mappings.is_none() {
            child_dl.server_mappings = parent_dl.server_mappings.clone();
        }
    }
    if out.java_version.is_none() {
        out.java_version = parent.java_version.clone();
    }
    if out.logging.is_none() {
        out.logging = parent.logging.clone();
    }
    if out.version_type.is_none() {
        out.version_type = parent.version_type.clone();
    }
    if out.release_time.is_none() {
        out.release_time = parent.release_time.clone();
    }
    if out.time.is_none() {
        out.time = parent.time.clone();
    }
    if out.compliance_level.is_none() {
        out.compliance_level = parent.compliance_level;
    }
    if out.minimum_launcher_version.is_none() {
        out.minimum_launcher_version = parent.minimum_launcher_version;
    }

    // --- Bibliothèques : parent d'abord, dédoublonnage par artifact ---
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut libraries: Vec<Library> =
        Vec::with_capacity(parent.libraries.len() + child.libraries.len());
    for lib in parent.libraries.iter().chain(child.libraries.iter()) {
        let key = library_dedup_key(&lib.name);
        if let Some(&idx) = seen.get(&key) {
            // La définition la plus proche de l'enfant remplace la précédente
            // sans changer sa position (ordre de chargement du classpath).
            libraries[idx] = lib.clone();
        } else {
            seen.insert(key, libraries.len());
            libraries.push(lib.clone());
        }
    }
    out.libraries = libraries;

    // --- Arguments : concaténation parent puis enfant ---
    let parent_args = normalized_arguments(parent);
    let child_args = normalized_arguments(child);
    let jvm = [parent_args.jvm, child_args.jvm].concat();
    let game = [parent_args.game, child_args.game].concat();
    if jvm.is_empty() && game.is_empty() {
        out.arguments = None;
    } else {
        out.arguments = Some(Arguments { jvm, game });
    }
    // Une fois fusionné, l'ancien champ n'a plus lieu d'être : tout est
    // dans `arguments`.
    out.minecraft_arguments = None;

    // `inheritsFrom` est résolu : on l'efface du résultat.
    out.inherits_from = None;

    if out.main_class.is_none() {
        return Err(Error::Inheritance(format!(
            "aucun mainClass après fusion (version « {} »)",
            out.id.as_deref().unwrap_or("?")
        )));
    }
    Ok(out)
}

/// Représentation unifiée des arguments d'un JSON (moderne ou legacy).
fn normalized_arguments(json: &VersionJson) -> Arguments {
    if let Some(args) = &json.arguments {
        return args.clone();
    }
    if let Some(legacy) = &json.minecraft_arguments {
        let game = legacy
            .split_whitespace()
            .map(|s| Argument::Plain(s.to_string()))
            .collect();
        return Arguments {
            jvm: Vec::new(),
            game,
        };
    }
    Arguments::default()
}

/// Clé d'unicité d'une bibliothèque : `group:artifact[:classifier]`, sans la
/// version.
///
/// Un patch qui remplace `g:a:1.0` par `g:a:1.1` écrase ainsi la
/// définition du parent, tout en gardant les artefacts natifs classifiés
/// (`org.lwjgl:lwjgl:3.3.1:natives-linux`) distincts de l'artefact principal.
pub fn library_dedup_key(name: &str) -> String {
    let parts: Vec<&str> = name.split(':').collect();
    match parts.len() {
        // g:a:v → g:a
        3 => format!("{}:{}", parts[0], parts[1]),
        // g:a:v:classifier → g:a:classifier
        4 => format!("{}:{}:{}", parts[0], parts[1], parts[3]),
        _ => name.to_string(),
    }
}

/// Résout une chaîne d'héritage en chargeant les parents via `load_parent`.
///
/// `load_parent` reçoit l'identifiant du parent et renvoie son JSON. Les cycles
/// sont détectés.
pub fn resolve_with<F>(leaf: VersionJson, mut load_parent: F) -> Result<VersionJson>
where
    F: FnMut(&str) -> Result<VersionJson>,
{
    let mut chain = vec![leaf];
    let mut seen: Vec<String> = Vec::new();
    while let Some(parent_id) = chain.last().and_then(|v| v.inherits_from.clone()) {
        if seen.iter().any(|s| s == &parent_id)
            || chain
                .iter()
                .any(|v| v.id.as_deref() == Some(parent_id.as_str()))
        {
            return Err(Error::Inheritance(format!(
                "cycle détecté sur « {parent_id} »"
            )));
        }
        seen.push(parent_id.clone());
        let parent = load_parent(&parent_id)?;
        chain.push(parent);
    }
    merge_chain(&chain)
}

/// Sélectionne le `DownloadInfo` du jar client dans un JSON résolu.
pub fn client_download(json: &VersionJson) -> Option<&DownloadInfo> {
    json.downloads.as_ref().and_then(|d| d.client.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(s: &str) -> VersionJson {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn heritage_scalaires_et_libs() {
        let parent = json(
            r#"{
                "id":"1.20.1","mainClass":"net.minecraft.client.main.Main","assets":"5",
                "downloads":{"client":{"sha1":"aa","size":1,"url":"u"}},
                "libraries":[{"name":"a:b:1"},{"name":"c:d:1"}]}"#,
        );
        let child = json(
            r#"{
                "id":"patch","inheritsFrom":"1.20.1",
                "mainClass":"knot.KnotClient",
                "libraries":[{"name":"c:d:2"},{"name":"e:f:1"}]}"#,
        );
        let merged = merge_parent_child(&parent, &child).unwrap();
        assert_eq!(merged.main_class.as_deref(), Some("knot.KnotClient"));
        assert_eq!(merged.assets.as_deref(), Some("5"));
        assert!(merged.downloads.is_some());
        let names: Vec<&str> = merged.libraries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["a:b:1", "c:d:2", "e:f:1"]);
    }

    #[test]
    fn cle_dedoublonnage() {
        assert_eq!(library_dedup_key("g:a:1.0"), "g:a");
        assert_eq!(library_dedup_key("g:a:2.0"), "g:a");
        assert_eq!(
            library_dedup_key("org.lwjgl:lwjgl:3.3.1:natives-linux"),
            "org.lwjgl:lwjgl:natives-linux"
        );
        assert_ne!(
            library_dedup_key("org.lwjgl:lwjgl:3.3.1"),
            library_dedup_key("org.lwjgl:lwjgl:3.3.1:natives-linux")
        );
    }

    #[test]
    fn cycle_detecte() {
        let a = json(r#"{"id":"a","inheritsFrom":"b","mainClass":"X"}"#);
        let b = json(r#"{"id":"b","inheritsFrom":"a","mainClass":"Y"}"#);
        let res = resolve_with(a, |id| {
            if id == "b" {
                Ok(b.clone())
            } else {
                Err(Error::UnknownVersion(id.to_string()))
            }
        });
        assert!(matches!(res, Err(Error::Inheritance(_))));
    }
}
