//! Tests d'intégration de la CLI `mcrs-java`.
//!
//! Les tests utilisent le corpus local `test_worlds/Minecraft_Rust` s'il est
//! présent, et sont ignorés (skip) sinon. Aucun test n'écrit dans le corpus.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use mc_anvil::nbt;
use tempfile::TempDir;
use zip::write::FileOptions;
use zip::ZipWriter;

fn source_world() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test_worlds/Minecraft_Rust")
        .canonicalize()
        .ok()?;
    dir.join("level.dat").is_file().then_some(dir)
}

fn run<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new(env!("CARGO_BIN_EXE_mcrs-java"))
        .args(args)
        .output()
        .expect("exécution de mcrs-java")
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "échec de mcrs-java\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn stdout_path(output: &Output) -> PathBuf {
    let text = String::from_utf8(output.stdout.clone()).expect("stdout UTF-8");
    PathBuf::from(text.trim())
}

fn assert_writable(path: &Path) {
    let meta = fs::metadata(path).expect("métadonnées");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            meta.permissions().mode() & 0o200,
            0,
            "{} devrait être inscriptible",
            path.display()
        );
    }
    #[cfg(not(unix))]
    {
        assert!(
            !meta.permissions().readonly(),
            "{} devrait être inscriptible",
            path.display()
        );
    }
}

/// Crée un petit monde valide à partir du `level.dat` du corpus.
fn make_min_world(dir: &Path, source: &Path) {
    fs::create_dir_all(dir.join("data")).expect("data/");
    fs::copy(source.join("level.dat"), dir.join("level.dat")).expect("level.dat");
    fs::write(dir.join("data/example.dat"), b"example").expect("example.dat");
    fs::write(dir.join("session.lock"), b"lock").expect("session.lock");
}

fn zip_dir(src: &Path, zip_path: &Path, root: &str) {
    let file = File::create(zip_path).expect("création ZIP");
    let mut writer = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    add_zip_entries(&mut writer, src, src, root, options);
    writer.finish().expect("finalisation ZIP");
}

fn add_zip_entries(
    writer: &mut ZipWriter<File>,
    base: &Path,
    current: &Path,
    root: &str,
    options: FileOptions,
) {
    let mut entries: Vec<_> = fs::read_dir(current)
        .expect("read_dir")
        .map(|entry| entry.expect("entrée"))
        .collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let relative = path.strip_prefix(base).expect("chemin relatif");
        let relative = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let name = if root.is_empty() {
            relative
        } else {
            format!("{root}/{relative}")
        };

        let file_type = entry.file_type().expect("type de fichier");
        if file_type.is_dir() {
            writer
                .add_directory(format!("{name}/"), options)
                .expect("dossier ZIP");
            add_zip_entries(writer, base, &path, root, options);
        } else if file_type.is_file() {
            writer.start_file(name, options).expect("fichier ZIP");
            let mut input = File::open(&path).expect("ouverture source");
            io::copy(&mut input, writer).expect("copie dans ZIP");
        }
    }
}

fn level_data_version(path: &Path) -> i32 {
    let bytes = fs::read(path).expect("level.dat");
    let root = nbt::read_gzip(&bytes).expect("NBT level.dat");
    let data = root.tag.get("Data").unwrap_or(&root.tag);
    data.get("DataVersion")
        .and_then(|tag| tag.as_i32())
        .expect("DataVersion")
}

#[test]
fn info_reads_level_dat() {
    let Some(world) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };

    let output = run([OsString::from("info"), world.into_os_string()]);
    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("World           : Minecraft_Rust"),
        "{stdout}"
    );
    assert!(stdout.contains("DataVersion     : 3465"), "{stdout}");
    assert!(stdout.contains("minecraft:overworld"), "{stdout}");
    assert!(stdout.contains("overworld:"), "{stdout}");
}

#[test]
fn imports_zip_with_nested_root_and_skips_lock() {
    let Some(source) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };
    let temp = TempDir::new().expect("tempdir");
    let world = temp.path().join("src-world");
    make_min_world(&world, &source);

    let archive = temp.path().join("world.zip");
    zip_dir(&world, &archive, "NestedRoot");

    let saves = temp.path().join("saves");
    let output = run([
        OsString::from("import"),
        archive.clone().into_os_string(),
        OsString::from("--saves"),
        saves.clone().into_os_string(),
    ]);
    assert_success(&output);
    let destination = stdout_path(&output);

    assert_eq!(
        destination.file_name(),
        Some(OsStr::new("Minecraft_Rust")),
        "nom dérivé de LevelName"
    );
    assert!(destination.join("level.dat").is_file());
    assert_eq!(level_data_version(&destination.join("level.dat")), 3465);
    assert!(destination.join("data/example.dat").is_file());
    assert!(
        !destination.join("session.lock").exists(),
        "session.lock ne doit jamais être importé"
    );
    assert_writable(&destination);
    assert_writable(&destination.join("level.dat"));
    assert_writable(&destination.join("data/example.dat"));

    // Une deuxième importation ne doit jamais écraser la première.
    let output = run([
        OsString::from("import"),
        archive.clone().into_os_string(),
        OsString::from("--saves"),
        saves.into_os_string(),
    ]);
    assert_success(&output);
    let second = stdout_path(&output);
    assert_ne!(second, destination);
    assert_eq!(second.file_name(), Some(OsStr::new("Minecraft_Rust (1)")));
    assert!(destination.join("level.dat").is_file());
}

#[test]
fn rejects_zip_entry_with_parent_traversal() {
    let Some(source) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };
    let temp = TempDir::new().expect("tempdir");
    let archive = temp.path().join("evil.zip");

    let file = File::create(&archive).expect("création ZIP");
    let mut writer = ZipWriter::new(file);
    let options = FileOptions::default();

    let level = fs::read(source.join("level.dat")).expect("level.dat");
    writer
        .start_file("NestedRoot/level.dat", options)
        .expect("level.dat ZIP");
    writer.write_all(&level).expect("écriture level.dat");
    writer
        .start_file("../escape.txt", options)
        .expect("entrée malveillante");
    writer.write_all(b"escaped").expect("écriture escape");
    writer.finish().expect("finalisation ZIP");

    let saves = temp.path().join("saves");
    let output = run([
        OsString::from("import"),
        archive.into_os_string(),
        OsString::from("--saves"),
        saves.clone().into_os_string(),
    ]);

    assert!(!output.status.success(), "l'import doit échouer");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(".."), "stderr: {stderr}");
    assert!(!saves.exists(), "aucune destination ne doit être créée");
    assert!(
        !temp.path().join("escape.txt").exists(),
        "aucune écriture hors destination"
    );
}

#[test]
fn rejects_symlink_zip_entry() {
    let Some(source) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };
    let temp = TempDir::new().expect("tempdir");
    let archive = temp.path().join("symlink.zip");

    let file = File::create(&archive).expect("création ZIP");
    let mut writer = ZipWriter::new(file);
    let options = FileOptions::default();

    let level = fs::read(source.join("level.dat")).expect("level.dat");
    writer
        .start_file("NestedRoot/level.dat", options)
        .expect("level.dat ZIP");
    writer.write_all(&level).expect("écriture level.dat");
    writer
        .add_symlink("NestedRoot/link", "../outside", FileOptions::default())
        .expect("lien symbolique ZIP");
    writer.finish().expect("finalisation ZIP");

    let saves = temp.path().join("saves");
    let output = run([
        OsString::from("import"),
        archive.into_os_string(),
        OsString::from("--saves"),
        saves.clone().into_os_string(),
    ]);

    assert!(!output.status.success(), "l'import doit échouer");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("lien symbolique"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!saves.exists());
}

#[test]
fn exports_to_new_directory_without_overwrite() {
    let Some(world) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };
    let temp = TempDir::new().expect("tempdir");
    let dest_dir = temp.path().join("exports");
    let original_level = fs::read(world.join("level.dat")).expect("level.dat source");

    let output = run([
        OsString::from("export"),
        world.clone().into_os_string(),
        dest_dir.clone().into_os_string(),
    ]);
    assert_success(&output);
    let first = stdout_path(&output);
    assert_eq!(
        first.file_name(),
        Some(OsStr::new("Minecraft_Rust_rustexport"))
    );
    assert!(first.is_dir());
    assert!(first.join("level.dat").is_file());
    assert!(first.join("region/r.0.0.mca").is_file());
    assert!(!first.join("session.lock").exists());
    assert_eq!(level_data_version(&first.join("level.dat")), 3465);
    assert_writable(&first);
    assert_writable(&first.join("level.dat"));

    let output = run([
        OsString::from("export"),
        world.clone().into_os_string(),
        dest_dir.into_os_string(),
    ]);
    assert_success(&output);
    let second = stdout_path(&output);
    assert_ne!(second, first);
    assert_eq!(
        second.file_name(),
        Some(OsStr::new("Minecraft_Rust_rustexport_1"))
    );
    assert!(first.join("level.dat").is_file());
    assert!(second.join("level.dat").is_file());

    // La source est restée intacte (lecture seule, jamais modifiée).
    assert!(world.join("session.lock").exists());
    assert_eq!(
        fs::read(world.join("level.dat")).expect("level.dat après export"),
        original_level
    );
}

#[test]
fn imports_directory_and_skips_lock() {
    let Some(source) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };
    let temp = TempDir::new().expect("tempdir");
    let world = temp.path().join("src-world");
    make_min_world(&world, &source);
    let original_level = fs::read(world.join("level.dat")).expect("level.dat source");

    let saves = temp.path().join("saves");
    let output = run([
        OsString::from("import"),
        world.clone().into_os_string(),
        OsString::from("--saves"),
        saves.into_os_string(),
    ]);
    assert_success(&output);
    let destination = stdout_path(&output);
    assert_eq!(destination.file_name(), Some(OsStr::new("Minecraft_Rust")));
    assert_eq!(level_data_version(&destination.join("level.dat")), 3465);
    assert!(destination.join("data/example.dat").is_file());
    assert!(!destination.join("session.lock").exists());
    assert_writable(&destination.join("level.dat"));

    // La source n'a pas été modifiée.
    assert!(world.join("session.lock").exists());
    assert_eq!(
        fs::read(world.join("level.dat")).expect("level.dat après import"),
        original_level
    );
}

#[test]
fn rejects_wrong_data_version() {
    use mc_anvil::nbt::Tag;

    let Some(source) = source_world() else {
        eprintln!("test_worlds/Minecraft_Rust absent : test ignoré");
        return;
    };
    let temp = TempDir::new().expect("tempdir");
    let world = temp.path().join("old-world");
    fs::create_dir_all(&world).expect("dossier monde");

    let bytes = fs::read(source.join("level.dat")).expect("level.dat");
    let mut root = nbt::read_gzip(&bytes).expect("NBT level.dat");
    let data = root.tag.get_mut("Data").expect("Data");
    let fields = data.as_compound_mut().expect("Data compound");
    let version = fields
        .iter_mut()
        .find(|(name, _)| name == "DataVersion")
        .map(|(_, tag)| tag)
        .expect("DataVersion");
    *version = Tag::Int(1);
    let bytes = nbt::write_gzip(&root).expect("écriture level.dat");
    fs::write(world.join("level.dat"), bytes).expect("level.dat version 1");

    let output = run([OsString::from("info"), world.into_os_string()]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("DataVersion 1"), "stderr: {stderr}");
    assert!(stderr.contains("3465"), "stderr: {stderr}");
}

#[test]
fn help_and_version() {
    let help = run(["--help"]);
    assert_success(&help);
    assert!(String::from_utf8_lossy(&help.stdout).contains("mcrs-java info"));

    let version = run(["--version"]);
    assert_success(&version);
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("mcrs-java "));
}
