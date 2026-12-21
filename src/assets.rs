use image::{Rgba, RgbaImage};
use serde_json::Value;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

/// Préfixes du client JAR dont le chemin est déjà celui lu par le moteur :
/// `assets/minecraft/textures/block/dirt.png` → `./assets/minecraft/textures/block/dirt.png`.
/// Les noms `models`, `blockstates`, `font`… sont volontairement exhaustifs :
/// un JAR récent peut en contenir certains et pas d'autres, l'absence est
/// simplement ignorée.
const JAR_PREFIXES: [&str; 11] = [
    "assets/minecraft/textures/",
    "assets/minecraft/models/",
    "assets/minecraft/blockstates/",
    "assets/minecraft/font/",
    "assets/minecraft/texts/",
    "assets/minecraft/shaders/",
    "assets/minecraft/particles/",
    "assets/minecraft/atlases/",
    "assets/minecraft/lang/",
    "assets/minecraft/sounds/",
    "assets/minecraft/icons/",
];

/// Index d'assets Mojang connus pour 1.20.1 (le même index sert 1.20).
const ASSET_INDEX_NAMES: [&str; 2] = ["1.20.1.json", "1.20.json"];

/// Préfixes d'objets récupérés depuis l'index (les sons/langues ne sont plus
/// dans le client JAR depuis 1.19, de même que l'unifont, les panoramas du
/// menu et les icônes de fenêtre).
const INDEX_PREFIXES: [&str; 6] = [
    "minecraft/sounds/",
    "minecraft/lang/",
    "minecraft/texts/",
    "minecraft/textures/gui/title/background/panorama_",
    "minecraft/icons/",
    "minecraft/font/",
];

/// Taille maximale (octets) d'un placeholder 1×1 de panorama livré dans le JAR
/// 1.20.1 : les vraies faces de l'index pèsent ~500 Ko. `panorama_overlay.png`
/// (86 o réel) n'est pas concerné par ce seuil.
const PANORAMA_PLACEHOLDER_MAX: u64 = 512;

/// Logo « Minecraft Rust Edition » embarqué dans le binaire : écrit dans
/// `./assets/minecraft/textures/gui/title/minecraft_rust.png` à chaque
/// extraction pour être disponible même sans aucun asset Mojang.
static RUST_LOGO_PNG: &[u8] = include_bytes!("../packaging/minecraft_rust_logo.png");

/// Vrai pour une face de panorama (`.../panorama_0.png` … `panorama_5.png`),
/// faux pour `panorama_overlay.png`.
fn is_panorama_face(name: &str) -> bool {
    let Some(file) = name.rsplit('/').next() else {
        return false;
    };
    file.strip_prefix("panorama_")
        .and_then(|rest| rest.strip_suffix(".png"))
        .is_some_and(|digit| {
            digit.len() == 1 && matches!(digit, "0" | "1" | "2" | "3" | "4" | "5")
        })
}

/// Racines candidates d'une installation Minecraft : `~/.minecraft` (client
/// officiel) puis le dossier de données du launcher Rustasium
/// (`$MCRS_LAUNCHER_DIR` s'il est défini, sinon `$XDG_DATA_HOME/mcrs-launcher`
/// via `dirs::data_dir()`), où `launcher install` dépose
/// `versions/1.20.1/1.20.1.jar` et `assets/{indexes,objects}`.
pub fn vanilla_asset_roots(home_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![home_dir.join(".minecraft")];
    let launcher_dir = std::env::var("MCRS_LAUNCHER_DIR")
        .ok()
        .filter(|dir| !dir.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::data_dir().map(|data| data.join("mcrs-launcher")));
    if let Some(dir) = launcher_dir {
        if !roots.contains(&dir) {
            roots.push(dir);
        }
    }
    roots
}

/// Extrait les ressources Vanilla vers les chemins **exacts** lus par le
/// moteur : `./assets/minecraft/textures/…`, `models/`, `blockstates/`… Les
/// sons et les langues viennent de l'index d'assets de l'installation
/// (`~/.minecraft/assets`), car ils ne sont plus dans le JAR depuis 1.19.
///
/// Sans JAR ni index, seules des textures de secours sont générées ; le moteur
/// audio synthétise alors ses sons (`audio::synth`). Cette fonction ne panique
/// jamais pour un asset manquant : elle affiche un message et continue.
pub fn extract_vanilla_assets() {
    let extract_dir = Path::new("./assets");
    // Logo du projet toujours disponible, même sans aucun asset Mojang.
    write_bundled_logo(extract_dir);
    let Some(home_dir) = dirs::home_dir() else {
        crate::vlog!("assets : répertoire personnel introuvable, textures de secours seulement");
        generate_fallback_textures(extract_dir);
        return;
    };

    // Installations candidates : `~/.minecraft` (client officiel) puis le
    // dossier de données du launcher (`$MCRS_LAUNCHER_DIR` ou
    // `$XDG_DATA_HOME/mcrs-launcher`), où `launcher install` télécharge le
    // client 1.20.1 et les objets d'assets (panoramas, langues, sons…).
    let roots = vanilla_asset_roots(&home_dir);
    let jar_path = roots.iter().find_map(|root| {
        ["versions/1.20.1/1.20.1.jar", "versions/1.20/1.20.jar"]
            .iter()
            .map(|rel| root.join(rel))
            .find(|path| path.exists())
    });

    let tried = roots
        .iter()
        .map(|root| root.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    match &jar_path {
        Some(jar_path) => match extract_jar_assets(jar_path, extract_dir) {
            Ok(0) => crate::vlog!(
                "assets : {} déjà extrait ou sans fichier utile",
                jar_path.display()
            ),
            Ok(_) => {}
            Err(err) => crate::vlog!("assets : impossible de lire {} ({err})", jar_path.display()),
        },
        None => {
            crate::vlog!(
                "assets : client JAR 1.20.1/1.20 introuvable sous {tried} ; \
                 utilisation des textures de secours (installez Minecraft ou lancez le launcher)"
            );
        }
    }

    let index_count: usize = roots
        .iter()
        .map(|root| extract_index_assets(root, extract_dir))
        .sum();
    if index_count > 0 {
        crate::vlog!("assets : {index_count} objet(s) extrait(s) de l'index Mojang");
    }

    // Message explicite (toujours affiché) si le panorama du menu n'a pas pu
    // être extrait : c'est lui qui donne le fond animé de l'écran-titre. Un
    // placeholder 1×1 du JAR ne compte pas comme un vrai panorama.
    let background_dir = extract_dir.join("minecraft/textures/gui/title/background");
    let panorama = background_dir.join("panorama_0.png");
    if !panorama_is_present(&panorama) {
        let placeholders_removed = remove_placeholder_panoramas(&background_dir);
        let mut details = String::new();
        for root in &roots {
            let jar = root.join("versions/1.20.1/1.20.1.jar").exists()
                || root.join("versions/1.20/1.20.jar").exists();
            let indexes_dir = root.join("assets/indexes");
            let objects_dir = root.join("assets/objects");
            let json_count = fs::read_dir(&indexes_dir)
                .map(|e| {
                    e.filter_map(|x| x.ok())
                        .filter(|x| x.path().extension().is_some_and(|ext| ext == "json"))
                        .count()
                })
                .unwrap_or(0);
            details.push_str(&format!(
                "\n  - {} : jar={} index_assets={} ({} json) objets={}",
                root.display(),
                if jar { "oui" } else { "non" },
                if indexes_dir.is_dir() { "oui" } else { "non" },
                json_count,
                if objects_dir.is_dir() { "oui" } else { "non" },
            ));
        }
        let placeholder_note = if placeholders_removed {
            "\n  Placeholders 1×1 du JAR présents — index d'assets Minecraft 1.20.1 manquant ou incomplet."
        } else {
            ""
        };
        eprintln!(
            "assets : panorama du menu introuvable — fichier attendu : {}{details}{placeholder_note}\n  \
             Installez Minecraft 1.20.1 dans « Rustasium » (le launcher télécharge le client \
             et les assets) ou vérifiez ~/.minecraft ; l'écran-titre utilise un fond uni en attendant.",
            panorama.display()
        );
    }

    // Les textures de secours ne complètent que les fichiers absents : un
    // asset légitime déjà présent (dépôt ou JAR) n'est jamais écrasé.
    if !extract_dir
        .join("minecraft/textures/block/dirt.png")
        .exists()
    {
        generate_fallback_textures(extract_dir);
    }
}

/// Écrit le logo embarqué dans `./assets/minecraft/textures/gui/title/` s'il
/// est absent ou de taille différente (jamais de réécriture inutile).
fn write_bundled_logo(extract_dir: &Path) {
    let dest = extract_dir.join("minecraft/textures/gui/title/minecraft_rust.png");
    let same_size = dest
        .metadata()
        .map(|meta| meta.len() == RUST_LOGO_PNG.len() as u64)
        .unwrap_or(false);
    if same_size {
        return;
    }
    if let Some(parent) = dest.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            crate::vlog!(
                "assets : impossible de créer {} ({err})",
                parent.display()
            );
            return;
        }
    }
    match fs::write(&dest, RUST_LOGO_PNG) {
        Ok(()) => crate::vlog!(
            "assets : logo Rustasium embarqué écrit dans {}",
            dest.display()
        ),
        Err(err) => crate::vlog!(
            "assets : écriture du logo {} impossible ({err})",
            dest.display()
        ),
    }
}

/// Un panorama est considéré présent s'il existe et n'est pas un placeholder
/// 1×1 (< `PANORAMA_PLACEHOLDER_MAX`).
fn panorama_is_present(path: &Path) -> bool {
    path.metadata()
        .map(|meta| meta.len() >= PANORAMA_PLACEHOLDER_MAX)
        .unwrap_or(false)
}

/// Supprime les faces de panorama factices (< `PANORAMA_PLACEHOLDER_MAX`) d'un
/// dossier d'extraction ; les vraies faces et `panorama_overlay.png` ne sont
/// jamais touchés. Retourne `true` si au moins un placeholder a été supprimé.
fn remove_placeholder_panoramas(background_dir: &Path) -> bool {
    let mut removed = false;
    for index in 0..6 {
        let path = background_dir.join(format!("panorama_{index}.png"));
        if let Ok(meta) = path.metadata() {
            if meta.len() < PANORAMA_PLACEHOLDER_MAX && fs::remove_file(&path).is_ok() {
                removed = true;
            }
        }
    }
    removed
}

/// Extrait les préfixes utiles du JAR vers `extract_dir`. Retourne le nombre de
/// fichiers écrits ; une entrée invalide (chemin absolu, `..`) est refusée sans
/// interrompre les autres.
fn extract_jar_assets(jar_path: &Path, extract_dir: &Path) -> Result<usize, String> {
    let file = File::open(jar_path).map_err(|e| format!("ouverture : {e}"))?;
    let reader = BufReader::new(file);
    let mut archive = ZipArchive::new(reader).map_err(|e| format!("archive ZIP : {e}"))?;

    fs::create_dir_all(extract_dir).map_err(|e| format!("dossier assets : {e}"))?;

    let mut extracted_count = 0;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("entrée ZIP {i} : {e}"))?;
        let name = file.name().to_string();
        if name.ends_with('/') || !JAR_PREFIXES.iter().any(|p| name.starts_with(p)) {
            continue;
        }

        let Some(relative) = name.strip_prefix("assets/") else {
            continue;
        };
        let Some(dest_path) = safe_join(extract_dir, relative) else {
            crate::vlog!("assets : chemin ZIP refusé (traversée) : {name}");
            continue;
        };

        // Le JAR 1.20.1 contient des placeholders 1×1 pour les faces de
        // panorama : ne jamais écraser une vraie face déjà extraite (>= seuil),
        // ni un vrai fichier plus gros par une petite entrée.
        if let Ok(meta) = dest_path.metadata() {
            if meta.len() == file.size() {
                continue;
            }
            if meta.len() > file.size() && file.size() < PANORAMA_PLACEHOLDER_MAX {
                continue;
            }
            if is_panorama_face(&name) && meta.len() >= PANORAMA_PLACEHOLDER_MAX {
                continue;
            }
        }

        if let Some(parent) = dest_path.parent() {
            if fs::create_dir_all(parent).is_err() {
                continue;
            }
        }

        let Ok(mut outfile) = File::create(&dest_path) else {
            crate::vlog!("assets : impossible de créer {}", dest_path.display());
            continue;
        };
        if std::io::copy(&mut file, &mut outfile).is_err() {
            crate::vlog!("assets : écriture incomplète {}", dest_path.display());
            continue;
        }
        extracted_count += 1;
    }

    // `sounds.json` vit hors du dossier `sounds/` : table des événements
    // sonores Vanilla, miroir de `audio::footsteps`.
    if let Ok(mut sound_list) = archive.by_name("assets/minecraft/sounds.json") {
        let dest = extract_dir.join("minecraft/sounds.json");
        let same_size = dest
            .metadata()
            .map(|m| m.len() == sound_list.size())
            .unwrap_or(false);
        if !same_size {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).ok();
            }
            if let Ok(mut out) = File::create(dest) {
                std::io::copy(&mut sound_list, &mut out).ok();
                extracted_count += 1;
            }
        }
    }

    Ok(extracted_count)
}

/// Candidats d'index, du plus explicite au plus générique : noms `1.20.1`/`1.20`
/// puis l'identifiant réel (`assetIndex.id`, par exemple `5.json`) déclaré
/// dans le manifeste de version de l'installation officielle.
fn asset_index_candidates(minecraft_dir: &Path, indexes_dir: &Path) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = ASSET_INDEX_NAMES
        .iter()
        .map(|name| indexes_dir.join(name))
        .collect();
    for version in ["1.20.1", "1.20"] {
        // Client officiel : `versions/<v>/<v>.json` ; launcher Rustasium :
        // `meta/versions/<v>.json` (métadonnées séparées du JAR).
        let metadata_paths = [
            minecraft_dir
                .join("versions")
                .join(version)
                .join(format!("{version}.json")),
            minecraft_dir
                .join("meta")
                .join("versions")
                .join(format!("{version}.json")),
        ];
        for metadata in metadata_paths {
            let Ok(text) = fs::read_to_string(metadata) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if let Some(id) = value
                .get("assetIndex")
                .and_then(|index| index.get("id"))
                .and_then(Value::as_str)
            {
                let candidate = indexes_dir.join(format!("{id}.json"));
                if !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
    }
    // Dernier recours : n'importe quel index présent dans `assets/indexes/`
    // (installation dont les métadonnées de version sont absentes ou
    // renommées) — ordre déterministe.
    if let Ok(entries) = fs::read_dir(indexes_dir) {
        let mut extras: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
            .collect();
        extras.sort();
        for extra in extras {
            if !candidates.contains(&extra) {
                candidates.push(extra);
            }
        }
    }
    candidates
}

/// Extrait les objets de l'index Mojang (`~/.minecraft/assets/indexes/1.20*.json`).
/// Tous les index candidats existants sont essayés dans l'ordre : un index
/// invalide ou incomplet ne bloque pas les suivants. Chaque objet est vérifié
/// par SHA-1 avant copie ; un objet absent ou corrompu est ignoré (l'utilisateur
/// peut avoir une installation partielle).
fn extract_index_assets(minecraft_dir: &Path, extract_dir: &Path) -> usize {
    let assets_dir = minecraft_dir.join("assets");
    let indexes_dir = assets_dir.join("indexes");
    let mut extracted = 0;
    for index_path in asset_index_candidates(minecraft_dir, &indexes_dir) {
        if !index_path.exists() {
            continue;
        }
        extracted += extract_index_file(&assets_dir, &index_path, extract_dir);
    }
    extracted
}

/// Extrait les objets d'un unique fichier d'index. Retourne le nombre de
/// fichiers écrits (0 si l'index est illisible ou invalide).
fn extract_index_file(assets_dir: &Path, index_path: &Path, extract_dir: &Path) -> usize {
    let index_text = match fs::read_to_string(index_path) {
        Ok(text) => text,
        Err(err) => {
            crate::vlog!(
                "assets : lecture de {} impossible ({err})",
                index_path.display()
            );
            return 0;
        }
    };
    let index: Value = match serde_json::from_str(&index_text) {
        Ok(value) => value,
        Err(err) => {
            crate::vlog!("assets : index invalide {} ({err})", index_path.display());
            return 0;
        }
    };
    let Some(objects) = index.get("objects").and_then(Value::as_object) else {
        return 0;
    };

    let mut extracted = 0;
    for (name, object) in objects {
        if !INDEX_PREFIXES.iter().any(|p| name.starts_with(p)) && name != "minecraft/sounds.json" {
            continue;
        }
        let Some(hash) = object.get("hash").and_then(Value::as_str) else {
            continue;
        };
        let Some(size) = object.get("size").and_then(Value::as_u64) else {
            continue;
        };
        // Un hash SHA-1 valide fait 40 caractères hexadécimaux ; le préfixe de
        // deux caractères sert d'arborescence dans `objects/`.
        if hash.len() != 40 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let source = assets_dir.join("objects").join(&hash[..2]).join(hash);
        if !source.exists() {
            continue;
        }
        let Some(dest_path) = safe_join(extract_dir, name) else {
            crate::vlog!("assets : objet d'index refusé (traversée) : {name}");
            continue;
        };
        if let Ok(meta) = dest_path.metadata() {
            if meta.len() == size {
                continue;
            }
            if meta.len() > size && size < PANORAMA_PLACEHOLDER_MAX {
                continue;
            }
        }
        let Ok(bytes) = fs::read(&source) else {
            continue;
        };
        if bytes.len() as u64 != size || !sha1_hex(&bytes).eq_ignore_ascii_case(hash) {
            crate::vlog!("assets : SHA-1 invalide pour {name}, objet ignoré");
            continue;
        }
        if let Some(parent) = dest_path.parent() {
            if fs::create_dir_all(parent).is_err() {
                continue;
            }
        }
        if fs::write(&dest_path, &bytes).is_ok() {
            extracted += 1;
        }
    }
    extracted
}

/// Joint un chemin relatif sous `base` en refusant tout composant qui
/// permettrait de sortir de l'arborescence (absolu, `..`, préfixe Windows).
fn safe_join(base: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains('\0') {
        return None;
    }
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return None;
    }
    let mut out = base.to_path_buf();
    for component in rel.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir => return None,
            _ => return None,
        }
    }
    // Ceinture et bretelles : le résultat doit rester sous `base`.
    out.starts_with(base).then_some(out)
}

/// Petit SHA-1 local (pas de dépendance supplémentaire) pour vérifier les
/// objets de l'index avant de les copier.
fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks_exact(4).take(16).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, word) in w.iter().enumerate() {
            let (f, k) = if i < 20 {
                ((b & c) | ((!b) & d), 0x5A82_7999)
            } else if i < 40 {
                (b ^ c ^ d, 0x6ED9_EBA1)
            } else if i < 60 {
                ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC)
            } else {
                (b ^ c ^ d, 0xCA62_C1D6)
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    h.iter().map(|word| format!("{word:08x}")).collect()
}

fn generate_fallback_textures(extract_dir: &Path) {
    // Chemin lu par le moteur. L'ancien chemin plat `assets/block/` est
    // conservé pour les intégrations existantes, mais uniquement complété.
    generate_block_fallbacks(&extract_dir.join("minecraft/textures/block"));
    generate_block_fallbacks(&extract_dir.join("block"));
}

fn generate_block_fallbacks(block_dir: &Path) {
    if fs::create_dir_all(block_dir).is_err() {
        crate::vlog!("assets : impossible de créer {}", block_dir.display());
        return;
    }

    write_if_missing(&block_dir.join("dirt.png"), create_dirt_texture);
    write_if_missing(
        &block_dir.join("grass_block_top.png"),
        create_grass_top_texture,
    );
    write_if_missing(
        &block_dir.join("grass_block_side.png"),
        create_grass_side_texture,
    );
    write_if_missing(&block_dir.join("stone.png"), create_stone_texture);
    // Overlay de minage : les 10 stades de fissures (destroy_stage_0..9), pour
    // que les cracks restent visibles même sans JAR Vanilla.
    create_destroy_stage_textures(block_dir);
}

fn write_if_missing(path: &Path, create: fn(&Path)) {
    if !path.exists() {
        create(path);
    }
}

/// Texture Minecraft Dirt classique 16x16
fn create_dirt_texture(path: &Path) {
    let mut img = RgbaImage::new(16, 16);
    // Palette dirt Minecraft classique (brun foncé, moyen, clair)
    let palette = [
        Rgba([134, 96, 67, 255]),
        Rgba([121, 85, 58, 255]),
        Rgba([148, 106, 74, 255]),
        Rgba([110, 78, 53, 255]),
        Rgba([97, 67, 44, 255]),
    ];
    for y in 0..16 {
        for x in 0..16 {
            let seed = (x * 37 + y * 59 + (x ^ y) * 17) % palette.len();
            img.put_pixel(x as u32, y as u32, palette[seed]);
        }
    }
    img.save(path).expect("Impossible d'enregistrer dirt.png");
}

/// Texture Minecraft Grass Top classique 16x16
fn create_grass_top_texture(path: &Path) {
    let mut img = RgbaImage::new(16, 16);
    // Palette vert herbe vive Minecraft
    let palette = [
        Rgba([89, 155, 45, 255]),
        Rgba([100, 168, 52, 255]),
        Rgba([79, 142, 39, 255]),
        Rgba([115, 185, 60, 255]),
        Rgba([71, 130, 34, 255]),
    ];
    for y in 0..16 {
        for x in 0..16 {
            let seed = (x * 43 + y * 67 + (x ^ y) * 23) % palette.len();
            img.put_pixel(x as u32, y as u32, palette[seed]);
        }
    }
    img.save(path)
        .expect("Impossible d'enregistrer grass_block_top.png");
}

/// Texture Minecraft Grass Side classique 16x16 (herbe au-dessus avec frange qui descend sur la terre)
fn create_grass_side_texture(path: &Path) {
    let mut img = RgbaImage::new(16, 16);
    let dirt_palette = [
        Rgba([134, 96, 67, 255]),
        Rgba([121, 85, 58, 255]),
        Rgba([148, 106, 74, 255]),
        Rgba([110, 78, 53, 255]),
    ];
    let grass_palette = [
        Rgba([89, 155, 45, 255]),
        Rgba([100, 168, 52, 255]),
        Rgba([79, 142, 39, 255]),
        Rgba([115, 185, 60, 255]),
    ];

    // Hauteur de l'herbe sur le côté par colonne x (forme de frange en zigzag Minecraft)
    let fringe_depth = [3, 4, 3, 5, 4, 3, 4, 5, 3, 4, 5, 4, 3, 4, 5, 3];

    for y in 0..16 {
        for x in 0..16 {
            let is_grass = y < fringe_depth[x];
            let color = if is_grass {
                let seed = (x * 43 + y * 67 + (x ^ y) * 23) % grass_palette.len();
                grass_palette[seed]
            } else {
                let seed = (x * 37 + y * 59 + (x ^ y) * 17) % dirt_palette.len();
                dirt_palette[seed]
            };
            img.put_pixel(x as u32, y as u32, color);
        }
    }
    img.save(path)
        .expect("Impossible d'enregistrer grass_block_side.png");
}

/// Texture Minecraft Stone classique 16x16
fn create_stone_texture(path: &Path) {
    let mut img = RgbaImage::new(16, 16);
    // Palette roche grise avec du grain Minecraft
    let palette = [
        Rgba([128, 128, 128, 255]),
        Rgba([112, 112, 112, 255]),
        Rgba([140, 140, 140, 255]),
        Rgba([100, 100, 100, 255]),
        Rgba([155, 155, 155, 255]),
        Rgba([88, 88, 88, 255]),
    ];
    for y in 0..16 {
        for x in 0..16 {
            let seed = (x * 29 + y * 71 + (x ^ y) * 31) % palette.len();
            img.put_pixel(x as u32, y as u32, palette[seed]);
        }
    }
    img.save(path).expect("Impossible d'enregistrer stone.png");
}

/// Textures de secours des 10 stades de fissures (`destroy_stage_0..9`) :
/// motif craquelé gris avec alpha, de plus en plus dense quand le stade avance.
/// Utilisées uniquement si le JAR Vanilla est absent (`assets.rs`) ; l'overlay
/// lui-même ne panique jamais si un PNG manque (`render::destroy`).
fn create_destroy_stage_textures(block_dir: &Path) {
    for stage in 0..10u32 {
        let path = block_dir.join(format!("destroy_stage_{}.png", stage));
        if path.exists() {
            continue;
        }
        let mut img = RgbaImage::new(16, 16);
        let cracks = 3 + stage * 3;
        for i in 0..cracks {
            // Pseudo-aléatoire déterministe (LCG) : motif reproductible.
            let seed = i
                .wrapping_mul(2_654_435_761)
                .wrapping_add(stage.wrapping_mul(97));
            let x0 = (seed % 16) as i32;
            let y0 = ((seed >> 4) % 16) as i32;
            let dx = ((seed >> 8) % 3) as i32 - 1;
            let dy = ((seed >> 12) % 3) as i32 - 1;
            let len = 4 + ((seed >> 16) % 6) as i32;
            for t in 0..len {
                let x = x0 + dx * t;
                let y = y0 + dy * t;
                if (0..16).contains(&x) && (0..16).contains(&y) {
                    let alpha = (160 + stage * 10) as u8;
                    img.put_pixel(x as u32, y as u32, Rgba([40, 40, 40, alpha]));
                }
            }
        }
        img.save(block_dir.join(format!("destroy_stage_{}.png", stage)))
            .expect("Impossible d'enregistrer une texture destroy_stage");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("mcrs-assets-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("dossier temporaire");
        root
    }

    fn write_jar(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).expect("création JAR");
        let mut zip = zip::ZipWriter::new(file);
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, bytes) in entries {
            zip.start_file(*name, options).expect("entrée ZIP");
            zip.write_all(bytes).expect("écriture ZIP");
        }
        zip.finish().expect("finalisation ZIP");
    }

    fn write_index_object(objects: &Path, bytes: &[u8]) -> (String, u64) {
        let hash = sha1_hex(bytes);
        let dir = objects.join(&hash[..2]);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(&hash), bytes).unwrap();
        (hash, bytes.len() as u64)
    }

    #[test]
    fn sha1_matches_known_vector() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn launcher_meta_versions_index_objects_are_extracted() {
        // Disposition du launcher Rustasium : métadonnées dans
        // `meta/versions/1.20.1.json` (assetIndex.id = « 5 ») et objets dans
        // `assets/{indexes,objects}` — le panorama doit être extrait.
        let root = temp_root("launcher-index");
        fs::create_dir_all(root.join("meta/versions")).unwrap();
        fs::create_dir_all(root.join("assets/indexes")).unwrap();
        let objects = root.join("assets/objects");
        let panorama = b"PNG-PANORAMA";
        let hash = sha1_hex(panorama);
        fs::create_dir_all(objects.join(&hash[..2])).unwrap();
        fs::write(objects.join(&hash[..2]).join(&hash), panorama).unwrap();
        let index = serde_json::json!({
            "objects": {
                "minecraft/textures/gui/title/background/panorama_0.png": {
                    "hash": hash,
                    "size": panorama.len()
                }
            }
        });
        fs::write(
            root.join("assets/indexes/5.json"),
            serde_json::to_string(&index).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join("meta/versions/1.20.1.json"),
            r#"{"assetIndex":{"id":"5"}}"#,
        )
        .unwrap();

        let out = root.join("out");
        let count = extract_index_assets(&root, &out);
        assert_eq!(count, 1);
        assert_eq!(
            fs::read(out.join("minecraft/textures/gui/title/background/panorama_0.png")).unwrap(),
            panorama
        );
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn vanilla_asset_roots_incluent_le_dossier_du_launcher() {
        let home = temp_root("roots");
        let roots = vanilla_asset_roots(&home);
        assert_eq!(roots[0], home.join(".minecraft"));
        if std::env::var_os("MCRS_LAUNCHER_DIR").is_none() {
            assert!(
                roots.iter().any(|r| r.ends_with("mcrs-launcher")),
                "le dossier du launcher doit être une racine candidate : {roots:?}"
            );
        }
        fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn jar_entries_go_to_namespaced_engine_paths() {
        let root = temp_root("jar");
        let jar = root.join("fake.jar");
        write_jar(
            &jar,
            &[
                ("assets/minecraft/textures/block/dirt.png", b"PNG-DIRT"),
                ("assets/minecraft/models/block/stone.json", b"{}"),
                ("assets/minecraft/lang/en_us.json", b"{\"a\":\"b\"}"),
                ("assets/minecraft/sounds/random/click.ogg", b"OggS"),
                ("assets/minecraft/ignored.txt", b"nope"),
            ],
        );
        let out = root.join("assets");
        let count = extract_jar_assets(&jar, &out).expect("extraction JAR");
        assert_eq!(count, 4);

        assert_eq!(
            fs::read(out.join("minecraft/textures/block/dirt.png")).unwrap(),
            b"PNG-DIRT"
        );
        assert_eq!(
            fs::read(out.join("minecraft/models/block/stone.json")).unwrap(),
            b"{}"
        );
        assert!(out.join("minecraft/lang/en_us.json").exists());
        assert!(out.join("minecraft/sounds/random/click.ogg").exists());
        assert!(!out.join("minecraft/ignored.txt").exists());
        // Plus d'écriture dans l'ancien chemin plat pour les textures du JAR.
        assert!(!out.join("block/dirt.png").exists());

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn missing_jar_does_not_panic_and_fallback_is_namespaced() {
        let root = temp_root("missing");
        let out = root.join("assets");
        assert!(extract_jar_assets(&root.join("absent.jar"), &out).is_err());

        generate_fallback_textures(&out);
        assert!(out.join("minecraft/textures/block/dirt.png").exists());
        assert!(out.join("minecraft/textures/block/stone.png").exists());
        assert!(out
            .join("minecraft/textures/block/destroy_stage_9.png")
            .exists());
        // Compatibilité de l'ancien chemin plat.
        assert!(out.join("block/dirt.png").exists());

        // Un fallback ne remplace pas un fichier existant.
        let custom = b"custom";
        fs::write(out.join("minecraft/textures/block/dirt.png"), custom).unwrap();
        generate_fallback_textures(&out);
        assert_eq!(
            fs::read(out.join("minecraft/textures/block/dirt.png")).unwrap(),
            custom
        );

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn index_objects_are_verified_and_extracted() {
        let root = temp_root("index");
        let minecraft = root.join(".minecraft");
        let objects = minecraft.join("assets/objects");
        fs::create_dir_all(minecraft.join("assets/indexes")).unwrap();

        let sound = b"OggS-fake-sound";
        let lang = b"{\"key\":\"value\"}";
        let bad = b"corrupted";
        let sound_hash = sha1_hex(sound);
        let lang_hash = sha1_hex(lang);

        for (hash, bytes) in [(&sound_hash, sound.as_slice()), (&lang_hash, lang)] {
            let dir = objects.join(&hash[..2]);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(hash), bytes).unwrap();
        }
        let bad_hash = sha1_hex(b"expected");
        fs::create_dir_all(objects.join(&bad_hash[..2])).unwrap();
        fs::write(objects.join(&bad_hash[..2]).join(&bad_hash), bad).unwrap();

        let index = serde_json::json!({
            "objects": {
                "minecraft/sounds/random/click.ogg": {
                    "hash": sound_hash,
                    "size": sound.len()
                },
                "minecraft/lang/en_us.json": {
                    "hash": lang_hash,
                    "size": lang.len()
                },
                // Hash qui ne correspond pas au contenu : doit être ignoré.
                "minecraft/lang/bad.json": {
                    "hash": bad_hash,
                    "size": bad.len()
                },
                // Absent de objects/ : ignoré sans panique.
                "minecraft/sounds/missing.ogg": {
                    "hash": "0000000000000000000000000000000000000000",
                    "size": 1
                },
                // Hors des préfixes indexés : ignoré.
                "minecraft/textures/block/dirt.png": {
                    "hash": sound_hash,
                    "size": sound.len()
                }
            }
        });
        fs::write(
            minecraft.join("assets/indexes/1.20.json"),
            serde_json::to_vec(&index).unwrap(),
        )
        .unwrap();

        let out = root.join("assets");
        let count = extract_index_assets(&minecraft, &out);
        assert_eq!(count, 2);
        assert_eq!(
            fs::read(out.join("minecraft/sounds/random/click.ogg")).unwrap(),
            sound
        );
        assert_eq!(
            fs::read(out.join("minecraft/lang/en_us.json")).unwrap(),
            lang
        );
        assert!(!out.join("minecraft/lang/bad.json").exists());
        assert!(!out.join("minecraft/sounds/missing.ogg").exists());
        assert!(!out.join("minecraft/textures/block/dirt.png").exists());

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn index_panorama_overwrites_jar_placeholder() {
        let root = temp_root("panorama-placeholder");
        let minecraft = root.join(".minecraft");
        let objects = minecraft.join("assets/objects");
        fs::create_dir_all(minecraft.join("assets/indexes")).unwrap();

        // Le JAR 1.20.1 livre d'abord un placeholder 1×1 pour chaque face.
        let placeholder = b"PNG-PLACEHOLDER";
        let jar = root.join("client.jar");
        write_jar(
            &jar,
            &[(
                "assets/minecraft/textures/gui/title/background/panorama_0.png",
                placeholder,
            )],
        );
        let out = root.join("assets");
        assert_eq!(extract_jar_assets(&jar, &out).unwrap(), 1);
        let dest = out.join("minecraft/textures/gui/title/background/panorama_0.png");
        assert_eq!(fs::read(&dest).unwrap(), placeholder);

        // L'index contient la vraie face (~500 Ko dans la réalité).
        let real: Vec<u8> = b"REAL-PANORAMA-DATA"
            .iter()
            .copied()
            .cycle()
            .take(4096)
            .collect();
        let (hash, size) = write_index_object(&objects, &real);
        let index = serde_json::json!({
            "objects": {
                "minecraft/textures/gui/title/background/panorama_0.png": {
                    "hash": hash,
                    "size": size
                }
            }
        });
        fs::write(
            minecraft.join("assets/indexes/1.20.1.json"),
            serde_json::to_vec(&index).unwrap(),
        )
        .unwrap();

        assert_eq!(extract_index_assets(&minecraft, &out), 1);
        assert_eq!(fs::read(&dest).unwrap(), real);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn jar_placeholder_never_overwrites_real_panorama() {
        let root = temp_root("panorama-real");
        let out = root.join("assets");
        let dest = out.join("minecraft/textures/gui/title/background/panorama_0.png");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let real: Vec<u8> = b"REAL-PANORAMA"
            .iter()
            .copied()
            .cycle()
            .take(4096)
            .collect();
        fs::write(&dest, &real).unwrap();

        let jar = root.join("client.jar");
        write_jar(
            &jar,
            &[(
                "assets/minecraft/textures/gui/title/background/panorama_0.png",
                b"PNG-PLACEHOLDER",
            )],
        );
        assert_eq!(extract_jar_assets(&jar, &out).unwrap(), 0);
        assert_eq!(fs::read(&dest).unwrap(), real);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn all_existing_index_candidates_are_tried() {
        let root = temp_root("index-multi");
        let minecraft = root.join(".minecraft");
        let indexes = minecraft.join("assets/indexes");
        let objects = minecraft.join("assets/objects");
        fs::create_dir_all(&indexes).unwrap();

        // Premier candidat présent mais invalide : ne doit pas bloquer.
        fs::write(indexes.join("1.20.1.json"), b"{not json").unwrap();

        let panorama = b"REAL-PANORAMA-4096".repeat(256);
        let (hash, size) = write_index_object(&objects, &panorama);
        let index = serde_json::json!({
            "objects": {
                "minecraft/textures/gui/title/background/panorama_3.png": {
                    "hash": hash,
                    "size": size
                }
            }
        });
        fs::write(
            indexes.join("1.20.json"),
            serde_json::to_vec(&index).unwrap(),
        )
        .unwrap();

        let out = root.join("assets-out");
        assert_eq!(extract_index_assets(&minecraft, &out), 1);
        assert_eq!(
            fs::read(out.join("minecraft/textures/gui/title/background/panorama_3.png")).unwrap(),
            panorama
        );

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn panorama_placeholders_are_detected_and_removed() {
        let root = temp_root("panorama-detect");
        let dir = root.join("background");
        fs::create_dir_all(&dir).unwrap();

        // Un placeholder 1×1 n'est pas un panorama présent.
        fs::write(dir.join("panorama_0.png"), b"PNG-PLACEHOLDER").unwrap();
        fs::write(dir.join("panorama_1.png"), b"PNG-PLACEHOLDER").unwrap();
        fs::write(dir.join("panorama_overlay.png"), b"OVERLAY").unwrap();
        assert!(!panorama_is_present(&dir.join("panorama_0.png")));
        assert!(remove_placeholder_panoramas(&dir));
        assert!(!dir.join("panorama_0.png").exists());
        assert!(!dir.join("panorama_1.png").exists());
        // L'overlay réel (86 o) n'est jamais concerné par le seuil.
        assert!(dir.join("panorama_overlay.png").exists());
        assert!(!remove_placeholder_panoramas(&dir));

        // Une vraie face (>= seuil) est présente et n'est jamais supprimée.
        let real = vec![1u8; PANORAMA_PLACEHOLDER_MAX as usize];
        fs::write(dir.join("panorama_0.png"), &real).unwrap();
        assert!(panorama_is_present(&dir.join("panorama_0.png")));
        assert!(!remove_placeholder_panoramas(&dir));
        assert_eq!(fs::read(dir.join("panorama_0.png")).unwrap(), real);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn path_traversal_is_refused() {
        let root = temp_root("traversal");
        assert!(safe_join(&root, "../evil.png").is_none());
        assert!(safe_join(&root, "minecraft/../../evil.png").is_none());
        assert!(safe_join(&root, "/tmp/evil.png").is_none());
        assert_eq!(
            safe_join(&root, "minecraft/textures/block/dirt.png"),
            Some(root.join("minecraft/textures/block/dirt.png"))
        );

        let jar = root.join("bad.jar");
        write_jar(
            &jar,
            &[
                ("assets/minecraft/textures/../../../evil.png", b"malicious"),
                ("assets/minecraft/textures/block/dirt.png", b"PNG"),
            ],
        );
        let out = root.join("assets");
        let count = extract_jar_assets(&jar, &out).expect("extraction JAR");
        assert_eq!(count, 1);
        assert!(!root.join("evil.png").exists());
        assert!(!out.join("evil.png").exists());
        assert!(out.join("minecraft/textures/block/dirt.png").exists());

        fs::remove_dir_all(&root).ok();
    }
}
