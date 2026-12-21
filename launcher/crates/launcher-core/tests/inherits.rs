//! Tests de résolution `inheritsFrom` (JSON synthétiques, sans réseau).

use launcher_core::meta::resolve::{merge_chain, resolve_with};
use launcher_core::meta::VersionJson;

#[test]
fn doublon_de_lib_ecrase_par_l_enfant() {
    // Cas générique : le patch redéfinit une bibliothèque du parent.
    let parent: VersionJson = serde_json::from_str(
        r#"{"id":"parent","mainClass":"P","libraries":[{"name":"a:b:1","url":"https://x.invalid/","sha1":"aa"},{"name":"c:d:1"}]}"#,
    )
    .unwrap();
    let child: VersionJson = serde_json::from_str(
        r#"{"id":"enfant","inheritsFrom":"parent","libraries":[{"name":"a:b:2","url":"https://y.invalid/","sha1":"bb"}]}"#,
    )
    .unwrap();
    let merged = merge_chain(&[child, parent]).unwrap();
    assert_eq!(merged.libraries.len(), 2);
    let a = merged
        .libraries
        .iter()
        .find(|l| l.name.starts_with("a:b"))
        .unwrap();
    assert_eq!(a.name, "a:b:2", "la version de l'enfant gagne");
    assert_eq!(a.sha1.as_deref(), Some("bb"));
    // La position d'origine est conservée.
    assert_eq!(merged.libraries[0].name, "a:b:2");
    assert_eq!(merged.libraries[1].name, "c:d:1");
}

#[test]
fn chaine_a_trois_niveaux() {
    // patch → niveau intermédiaire → vanilla.
    let vanilla: VersionJson = serde_json::from_str(
        r#"{"id":"1.20.1","mainClass":"Main","assets":"5","libraries":[{"name":"v:1:1"}]}"#,
    )
    .unwrap();
    let middle: VersionJson = serde_json::from_str(
        r#"{"id":"mid","inheritsFrom":"1.20.1","libraries":[{"name":"l:1:1"}]}"#,
    )
    .unwrap();
    let patch: VersionJson = serde_json::from_str(
        r#"{"id":"patch","inheritsFrom":"mid","mainClass":"Bootstrap","libraries":[{"name":"p:1:1"}]}"#,
    )
    .unwrap();
    let merged = resolve_with(patch, |id| match id {
        "mid" => Ok(middle.clone()),
        "1.20.1" => Ok(vanilla.clone()),
        other => panic!("parent inattendu {other}"),
    })
    .unwrap();
    assert_eq!(merged.main_class.as_deref(), Some("Bootstrap"));
    assert_eq!(merged.assets.as_deref(), Some("5"));
    let names: Vec<&str> = merged.libraries.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["v:1:1", "l:1:1", "p:1:1"]);
}

#[test]
fn parent_manquant_erreur_claire() {
    let child: VersionJson =
        serde_json::from_str(r#"{"id":"x","inheritsFrom":"absent","mainClass":"M"}"#).unwrap();
    let err = resolve_with(child, |id| {
        Err(launcher_core::Error::UnknownVersion(id.to_string()))
    })
    .unwrap_err();
    assert!(err.to_string().contains("absent"));
}
