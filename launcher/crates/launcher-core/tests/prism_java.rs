//! Tests d'intégration de la découverte et sélection des JRE locaux Prism.
//!
//! Aucun réseau ni vrai Java n'est requis : les arborescences Prism sont
//! simulées dans des dossiers temporaires avec des binaires factices et des
//! fichiers `release`.

use std::fs;
use std::path::{Path, PathBuf};

use launcher_core::jre::jre_binary;
use launcher_core::prism_java::{
    parse_prism_java_config, read_instance_java_path, resolve_instance_java, scan_prism_java,
    select_java_for_major, DetectedJava, PrismJavaSource,
};

fn write_bin(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn make_runtime(base: &Path, name: &str, version: &str, implementor: &str, arch: &str) -> PathBuf {
    let dir = base.join(name);
    write_bin(&jre_binary(&dir));
    fs::write(
        dir.join("release"),
        format!("JAVA_VERSION=\"{version}\"\nIMPLEMENTOR=\"{implementor}\"\nOS_ARCH=\"{arch}\"\n"),
    )
    .unwrap();
    dir
}

fn entry_for<'a>(jres: &'a [DetectedJava], component: &str) -> &'a DetectedJava {
    jres.iter()
        .find(|java| java.component.as_deref() == Some(component))
        .unwrap_or_else(|| panic!("composant absent : {component}"))
}

#[test]
fn scan_prism_multi_runtimes_tri_et_java_path_global() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let java_dir = root.join("java");

    let legacy = make_runtime(
        &java_dir,
        "jre-legacy",
        "1.8.0_202",
        "Oracle Corporation",
        "amd64",
    );
    let gamma = make_runtime(
        &java_dir,
        "java-runtime-gamma",
        "17.0.15",
        "Microsoft",
        "amd64",
    );
    let ancien = make_runtime(
        &java_dir,
        "java-runtime-17-ancien",
        "17.0.9",
        "Microsoft",
        "amd64",
    );
    let delta = make_runtime(
        &java_dir,
        "java-runtime-delta",
        "21.0.7",
        "Microsoft",
        "amd64",
    );
    let epsilon = make_runtime(
        &java_dir,
        "java-runtime-epsilon",
        "25.0.1",
        "Microsoft",
        "amd64",
    );

    // JavaPath global hors du dossier JavaDir.
    let externe = make_runtime(
        &root.join("external"),
        "custom-jre",
        "21.0.0",
        "Eclipse Adoptium",
        "amd64",
    );
    let externe_bin = jre_binary(&externe);
    fs::write(
        root.join("prismlauncher.cfg"),
        format!(
            "[General]\n\
             JavaDir=java\n\
             JavaPath={}\n\
             JavaVersion=21.0.7\n\
             JavaVendor=Microsoft\n\
             JavaArchitecture=64\n",
            externe_bin.display()
        ),
    )
    .unwrap();

    // Dossier sans binaire (release seul) : ignoré.
    let vide = java_dir.join("runtime-vide");
    fs::create_dir_all(&vide).unwrap();
    fs::write(vide.join("release"), "JAVA_VERSION=\"17.0.15\"\n").unwrap();

    // Lien symbolique cassé et binaire non exécutable : ignorés (Unix).
    #[cfg(unix)]
    let casse = {
        let casse = java_dir.join("runtime-casse");
        fs::create_dir_all(casse.join("bin")).unwrap();
        std::os::unix::fs::symlink(root.join("absent"), casse.join("bin/java")).unwrap();
        casse
    };
    #[cfg(unix)]
    let non_exec = {
        use std::os::unix::fs::PermissionsExt;
        let non_exec = make_runtime(
            &java_dir,
            "runtime-non-exec",
            "17.0.15",
            "Microsoft",
            "amd64",
        );
        fs::set_permissions(jre_binary(&non_exec), fs::Permissions::from_mode(0o644)).unwrap();
        non_exec
    };

    let cfg = parse_prism_java_config(root).unwrap();
    assert_eq!(cfg.java_dir, java_dir);
    assert_eq!(cfg.java_path, Some(externe_bin.clone()));
    assert_eq!(cfg.java_version.as_deref(), Some("21.0.7"));
    assert_eq!(cfg.java_vendor.as_deref(), Some("Microsoft"));
    assert_eq!(cfg.java_architecture.as_deref(), Some("64"));

    let jres = scan_prism_java(root).unwrap();
    assert_eq!(jres.len(), 6, "runtimes détectés : {jres:#?}");

    // Tri par majeur, puis version texte numérique, puis chemin.
    let majors: Vec<_> = jres.iter().map(|java| java.major).collect();
    assert_eq!(
        majors,
        vec![Some(8), Some(17), Some(17), Some(21), Some(21), Some(25)]
    );
    let versions_17: Vec<_> = jres
        .iter()
        .filter(|java| java.major == Some(17))
        .map(|java| java.version.as_deref().unwrap())
        .collect();
    assert_eq!(versions_17, vec!["17.0.9", "17.0.15"]);
    let versions_21: Vec<_> = jres
        .iter()
        .filter(|java| java.major == Some(21))
        .map(|java| java.version.as_deref().unwrap())
        .collect();
    assert_eq!(versions_21, vec!["21.0.0", "21.0.7"]);

    // Métadonnées et chemins des runtimes du dossier JavaDir.
    for (runtime, component, version, major, implementor) in [
        (
            &legacy,
            "jre-legacy",
            "1.8.0_202",
            8u32,
            "Oracle Corporation",
        ),
        (&gamma, "java-runtime-gamma", "17.0.15", 17, "Microsoft"),
        (&ancien, "java-runtime-17-ancien", "17.0.9", 17, "Microsoft"),
        (&delta, "java-runtime-delta", "21.0.7", 21, "Microsoft"),
        (&epsilon, "java-runtime-epsilon", "25.0.1", 25, "Microsoft"),
    ] {
        let entry = entry_for(&jres, component);
        assert_eq!(entry.path, fs::canonicalize(jre_binary(runtime)).unwrap());
        assert_eq!(entry.version.as_deref(), Some(version));
        assert_eq!(entry.major, Some(major));
        assert_eq!(entry.implementor.as_deref(), Some(implementor));
        assert_eq!(entry.arch.as_deref(), Some("amd64"));
        assert_eq!(entry.source, PrismJavaSource::PrismJavaDir);
    }

    // Le JavaPath global est inclus avec sa source dédiée.
    let externe_entry = entry_for(&jres, "custom-jre");
    assert_eq!(externe_entry.path, fs::canonicalize(&externe_bin).unwrap());
    assert_eq!(externe_entry.major, Some(21));
    assert_eq!(externe_entry.version.as_deref(), Some("21.0.0"));
    assert_eq!(externe_entry.source, PrismJavaSource::ConfigJavaPath);
    assert_eq!(
        externe_entry.implementor.as_deref(),
        Some("Eclipse Adoptium")
    );

    // Aucun dossier invalide retenu.
    for nom in ["runtime-vide", "runtime-casse", "runtime-non-exec"] {
        assert!(
            jres.iter()
                .all(|java| java.component.as_deref() != Some(nom)),
            "dossier invalide retenu : {nom}"
        );
    }
    #[cfg(unix)]
    {
        assert!(jres.iter().all(|java| !java.path.starts_with(&casse)));
        assert!(jres.iter().all(|java| !java.path.starts_with(&non_exec)));
    }

    // Sélection cohérente avec le scan trié.
    assert_eq!(
        select_java_for_major(&jres, 17).unwrap().path,
        fs::canonicalize(jre_binary(&gamma)).unwrap()
    );
    assert_eq!(select_java_for_major(&jres, 20).unwrap().major, Some(21));
    assert_eq!(select_java_for_major(&jres, 30).unwrap().major, Some(25));
}

#[test]
fn scan_dedoublonne_java_path_global_et_normalise_un_dossier() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let gamma = make_runtime(
        &root.join("java"),
        "java-runtime-gamma",
        "17.0.15",
        "Microsoft",
        "amd64",
    );
    let gamma_bin = jre_binary(&gamma);

    // JavaPath global pointe vers le dossier du runtime déjà scanné.
    fs::write(
        root.join("prismlauncher.cfg"),
        format!("[General]\nJavaDir=java\nJavaPath={}\n", gamma.display()),
    )
    .unwrap();
    let cfg = parse_prism_java_config(root).unwrap();
    assert_eq!(cfg.java_path, Some(gamma.clone()));
    let jres = scan_prism_java(root).unwrap();
    assert_eq!(jres.len(), 1);
    assert_eq!(jres[0].source, PrismJavaSource::PrismJavaDir);
    assert_eq!(jres[0].component.as_deref(), Some("java-runtime-gamma"));
    assert_eq!(jres[0].path, fs::canonicalize(&gamma_bin).unwrap());

    // JavaPath global pointe vers le binaire exact déjà scanné.
    fs::write(
        root.join("prismlauncher.cfg"),
        format!(
            "[General]\nJavaDir=java\nJavaPath={}\n",
            gamma_bin.display()
        ),
    )
    .unwrap();
    let jres = scan_prism_java(root).unwrap();
    assert_eq!(jres.len(), 1);
    assert_eq!(jres[0].source, PrismJavaSource::PrismJavaDir);
}

#[test]
fn scan_java_dir_direct_et_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    // Racine vide sans cfg : liste vide, pas d'erreur.
    assert!(scan_prism_java(root).unwrap().is_empty());

    // JavaDir pointe directement sur un JRE (racine de runtime).
    let direct = make_runtime(root, "jre-direct", "17.0.15", "Microsoft", "amd64");
    fs::write(
        root.join("prismlauncher.cfg"),
        "[General]\nJavaDir=jre-direct\n",
    )
    .unwrap();
    let jres = scan_prism_java(root).unwrap();
    assert_eq!(jres.len(), 1);
    assert_eq!(jres[0].component.as_deref(), Some("jre-direct"));
    assert_eq!(jres[0].major, Some(17));
    assert_eq!(jres[0].source, PrismJavaSource::PrismJavaDir);
    assert_eq!(jres[0].path, fs::canonicalize(jre_binary(&direct)).unwrap());

    // JavaDir absent : liste vide, pas d'erreur.
    fs::write(
        root.join("prismlauncher.cfg"),
        "[General]\nJavaDir=absent\n",
    )
    .unwrap();
    assert!(scan_prism_java(root).unwrap().is_empty());
}

#[test]
fn resolution_instance_prioritaire_puis_repli_prism() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let java_dir = root.join("java");
    make_runtime(
        &java_dir,
        "java-runtime-gamma",
        "17.0.15",
        "Microsoft",
        "amd64",
    );
    make_runtime(
        &java_dir,
        "java-runtime-delta",
        "21.0.7",
        "Microsoft",
        "amd64",
    );
    fs::write(
        root.join("prismlauncher.cfg"),
        "[General]\nJavaDir=java\nJavaPath=\n",
    )
    .unwrap();

    let runtime_25 = make_runtime(
        &root.join("external"),
        "runtime-25",
        "25.0.1",
        "Microsoft",
        "amd64",
    );
    let bin_25 = jre_binary(&runtime_25);
    let runtime_8 = make_runtime(
        &root.join("external"),
        "runtime-8",
        "1.8.0_202",
        "Oracle Corporation",
        "amd64",
    );
    let bin_8 = jre_binary(&runtime_8);

    let instances = root.join("instances");

    // 1. Surcharge d'instance valide : prioritaire, source PrismOverride.
    let avec_override = instances.join("avec-override");
    fs::create_dir_all(&avec_override).unwrap();
    fs::write(
        avec_override.join("instance.cfg"),
        format!(
            "OverrideJavaLocation=true\nJavaPath={}\nJavaVersion=25.0.1\n",
            bin_25.display()
        ),
    )
    .unwrap();
    assert_eq!(
        read_instance_java_path(&avec_override).unwrap(),
        Some(bin_25.clone())
    );
    let java = resolve_instance_java(root, &avec_override, 17)
        .unwrap()
        .unwrap();
    assert_eq!(java.major, Some(25));
    assert_eq!(java.version.as_deref(), Some("25.0.1"));
    assert_eq!(java.component.as_deref(), Some("runtime-25"));
    assert_eq!(java.source, PrismJavaSource::PrismOverride);
    assert_eq!(java.path, fs::canonicalize(&bin_25).unwrap());

    // 2. OverrideJavaLocation=false : JavaPath ignoré, repli scan Prism.
    let sans_override = instances.join("sans-override");
    fs::create_dir_all(&sans_override).unwrap();
    fs::write(
        sans_override.join("instance.cfg"),
        format!(
            "OverrideJavaLocation=false\nJavaPath={}\n",
            bin_25.display()
        ),
    )
    .unwrap();
    assert_eq!(read_instance_java_path(&sans_override).unwrap(), None);
    let java = resolve_instance_java(root, &sans_override, 17)
        .unwrap()
        .unwrap();
    assert_eq!(java.major, Some(17));
    assert_eq!(java.version.as_deref(), Some("17.0.15"));
    assert_eq!(java.source, PrismJavaSource::PrismJavaDir);

    // 3. Pas d'instance.cfg : repli scan Prism pour le majeur demandé.
    let sans_cfg = instances.join("sans-cfg");
    fs::create_dir_all(&sans_cfg).unwrap();
    assert_eq!(read_instance_java_path(&sans_cfg).unwrap(), None);
    let java = resolve_instance_java(root, &sans_cfg, 21).unwrap().unwrap();
    assert_eq!(java.major, Some(21));
    assert_eq!(java.version.as_deref(), Some("21.0.7"));
    assert_eq!(java.component.as_deref(), Some("java-runtime-delta"));
    assert_eq!(java.source, PrismJavaSource::PrismJavaDir);

    // 4. Surcharge invalide : repli scan Prism.
    let override_invalide = instances.join("override-invalide");
    fs::create_dir_all(&override_invalide).unwrap();
    let absent = root.join("absent/bin/java");
    fs::write(
        override_invalide.join("instance.cfg"),
        format!("OverrideJavaLocation=true\nJavaPath={}\n", absent.display()),
    )
    .unwrap();
    assert_eq!(
        read_instance_java_path(&override_invalide).unwrap(),
        Some(absent)
    );
    let java = resolve_instance_java(root, &override_invalide, 17)
        .unwrap()
        .unwrap();
    assert_eq!(java.major, Some(17));
    assert_eq!(java.source, PrismJavaSource::PrismJavaDir);

    // 5. Surcharge valide mais plus basse : reste prioritaire (sémantique Prism).
    let override_plus_bas = instances.join("override-plus-bas");
    fs::create_dir_all(&override_plus_bas).unwrap();
    fs::write(
        override_plus_bas.join("instance.cfg"),
        format!("OverrideJavaLocation=true\nJavaPath={}\n", bin_8.display()),
    )
    .unwrap();
    let java = resolve_instance_java(root, &override_plus_bas, 17)
        .unwrap()
        .unwrap();
    assert_eq!(java.major, Some(8));
    assert_eq!(java.source, PrismJavaSource::PrismOverride);
}
