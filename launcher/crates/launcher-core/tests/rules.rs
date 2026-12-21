//! Tests des règles `rules` sur les fixtures réelles (OS + features).

use std::collections::HashMap;

use launcher_core::meta::resolve::merge_chain;
use launcher_core::meta::rules::{rules_allow, Features, OsEnv};
use launcher_core::meta::{Argument, VersionJson};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn parse(name: &str) -> VersionJson {
    VersionJson::from_json_str(&fixture(name), std::path::Path::new(name)).unwrap()
}

/// Extrait les arguments JVM conditionnels d'une version pour un OS donné.
fn jvm_args_for(
    version: &VersionJson,
    env: &OsEnv,
    features: &HashMap<String, bool>,
) -> Vec<String> {
    let mut out = Vec::new();
    for arg in &version.arguments.as_ref().unwrap().jvm {
        if let Argument::Conditional { rules, value } = arg {
            if rules_allow(Some(rules), env, features) {
                out.extend(value.as_slice().iter().map(|s| s.to_string()));
            }
        }
    }
    out
}

#[test]
fn jvm_args_par_os_1_20_1() {
    let v = parse("1.20.1.json");
    let f = Features::default().to_map();

    let linux = jvm_args_for(&v, &OsEnv::new("linux", "x86_64", None), &f);
    let osx = jvm_args_for(&v, &OsEnv::new("osx", "x86_64", None), &f);
    let windows = jvm_args_for(&v, &OsEnv::new("windows", "x86_64", None), &f);

    assert!(osx.contains(&"-XstartOnFirstThread".to_string()));
    assert!(!linux.contains(&"-XstartOnFirstThread".to_string()));
    assert!(!windows.contains(&"-XstartOnFirstThread".to_string()));

    assert!(windows
        .iter()
        .any(|a| a.contains("HeapDumpPath=MojangTricksIntelDriversForPerformance")));
    assert!(!linux.iter().any(|a| a.contains("HeapDumpPath")));

    // Règle sur l'architecture : -Xss1M uniquement en 32 bits.
    assert!(
        jvm_args_for(&v, &OsEnv::new("windows", "x86", None), &f).contains(&"-Xss1M".to_string())
    );
    assert!(
        !jvm_args_for(&v, &OsEnv::new("windows", "x86_64", None), &f)
            .contains(&"-Xss1M".to_string())
    );
}

#[test]
fn natives_osx_disallow_1_12_2() {
    let v = parse("1.12.2.json");
    let f = Features::default().to_map();

    // 1.12.2 contient deux lwjgl-platform : une disallow osx (règles
    // allow inconditionnelle + disallow osx) et une allow osx uniquement.
    let allowed = |name_version: &str, env: &OsEnv| {
        v.libraries
            .iter()
            .find(|l| l.name.contains(name_version))
            .map(|l| rules_allow(l.rules.as_deref(), env, &f))
            .unwrap_or_else(|| panic!("lib {name_version} absente"))
    };

    let win = OsEnv::new("windows", "x86_64", None);
    let linux = OsEnv::new("linux", "x86_64", None);
    let osx = OsEnv::new("osx", "x86_64", Some("11.6.0"));

    assert!(allowed("lwjgl-platform:2.9.4-nightly-20150209", &win));
    assert!(allowed("lwjgl-platform:2.9.4-nightly-20150209", &linux));
    assert!(!allowed("lwjgl-platform:2.9.4-nightly-20150209", &osx));

    assert!(!allowed("lwjgl-platform:2.9.2-nightly-20140822", &linux));
    assert!(!allowed("lwjgl-platform:2.9.2-nightly-20140822", &win));
    assert!(allowed("lwjgl-platform:2.9.2-nightly-20140822", &osx));
}

#[test]
fn os_version_regex_1_6_4() {
    let v = parse("1.6.4.json");
    let f = Features::default().to_map();
    let platform = v
        .libraries
        .iter()
        .find(|l| l.name.contains("lwjgl-platform:2.9.0"))
        .unwrap();
    let rules = platform.rules.as_deref();

    // Rules : allow (inconditionnelle) puis disallow osx version ^10\.5\.\d$.
    assert!(rules_allow(rules, &OsEnv::new("linux", "x86_64", None), &f));
    assert!(rules_allow(
        rules,
        &OsEnv::new("osx", "x86_64", Some("11.6.0")),
        &f
    ));
    assert!(!rules_allow(
        rules,
        &OsEnv::new("osx", "x86_64", Some("10.5.8")),
        &f
    ));
    // Sans version système connue, la règle disallow ne correspond pas.
    assert!(rules_allow(rules, &OsEnv::new("osx", "x86_64", None), &f));
}

#[test]
fn features_demo_et_resolution_1_20_1() {
    let v = parse("1.20.1.json");
    let env = OsEnv::new("linux", "x86_64", None);
    let game = &v.arguments.as_ref().unwrap().game;

    let valeurs = |features: &HashMap<String, bool>| -> Vec<String> {
        let mut out = Vec::new();
        for arg in game {
            if let Argument::Conditional { rules, value } = arg {
                if rules_allow(Some(rules), &env, features) {
                    out.extend(value.as_slice().iter().map(|s| s.to_string()));
                }
            }
        }
        out
    };

    // Par défaut : ni démo, ni résolution personnalisée, ni quick play.
    let defaut = valeurs(&Features::default().to_map());
    assert!(!defaut.contains(&"--demo".to_string()));
    assert!(!defaut.contains(&"--width".to_string()));
    assert!(!defaut.iter().any(|a| a.contains("quickPlay")));

    let custom = Features {
        has_custom_resolution: true,
        ..Features::default()
    };
    let avec_resolution = valeurs(&custom.to_map());
    assert!(avec_resolution.contains(&"--width".to_string()));
    assert!(avec_resolution.contains(&"--height".to_string()));

    let demo = Features {
        is_demo_user: true,
        ..Features::default()
    };
    assert!(valeurs(&demo.to_map()).contains(&"--demo".to_string()));
}

#[test]
fn features_avec_heritage() {
    // Les features restent évaluées après fusion enfant + parent.
    let parent: VersionJson = serde_json::from_str(
        r#"{"id":"1.20.1","mainClass":"Main","assets":"5",
            "arguments":{"game":[{"rules":[{"action":"allow","features":{"has_custom_resolution":true}}],"value":["--width","1280","--height","720"]}]}}"#,
    )
    .unwrap();
    let child: VersionJson = serde_json::from_str(
        r#"{"id":"patch","inheritsFrom":"1.20.1","arguments":{"jvm":["-Dpatch=true"]}}"#,
    )
    .unwrap();
    let merged = merge_chain(&[child, parent]).unwrap();
    let features = Features {
        has_custom_resolution: true,
        ..Features::default()
    };
    let game = &merged.arguments.as_ref().unwrap().game;
    let mut count_width = 0;
    for arg in game {
        if let Argument::Conditional { rules, value } = arg {
            if rules_allow(
                Some(rules),
                &OsEnv::new("linux", "x86_64", None),
                &features.to_map(),
            ) {
                count_width += value.as_slice().iter().filter(|s| **s == "--width").count();
            }
        }
    }
    assert_eq!(
        count_width, 1,
        "une seule occurrence de --width après fusion"
    );
}
