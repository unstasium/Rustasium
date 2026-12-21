//! Tests de vérification SHA-1 (fichier temporaire, sans réseau).

use launcher_core::download::{sha1_file, verify_sha1};

/// SHA-1 connus (vecteurs de référence).
const SHA1_ABC: &str = "a9993e364706816aba3e25717850c26c9cd0d89d";
const SHA1_EMPTY: &str = "da39a3ee5e6b4b0d3255bfef95601890afd80709";

#[tokio::test]
async fn sha1_fichier_temporaire() {
    let dir = tempfile::tempdir().unwrap();

    // Fichier vide.
    let empty = dir.path().join("vide");
    std::fs::write(&empty, b"").unwrap();
    assert_eq!(sha1_file(&empty).await.unwrap(), SHA1_EMPTY);

    // "abc".
    let abc = dir.path().join("abc");
    std::fs::write(&abc, b"abc").unwrap();
    assert_eq!(sha1_file(&abc).await.unwrap(), SHA1_ABC);

    // Vérification positive (insensible à la casse).
    assert!(verify_sha1(&abc, SHA1_ABC).await.unwrap());
    assert!(verify_sha1(&abc, &SHA1_ABC.to_uppercase()).await.unwrap());

    // Vérification négative.
    assert!(!verify_sha1(&abc, SHA1_EMPTY).await.unwrap());
}

#[tokio::test]
async fn sha1_gros_fichier_par_flux() {
    // 3 Mio de données déterministes, pour exercer la lecture en streaming.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gros.bin");
    let data: Vec<u8> = (0..3 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &data).unwrap();

    let hash = sha1_file(&path).await.unwrap();
    assert_eq!(hash.len(), 40);
    assert!(verify_sha1(&path, &hash).await.unwrap());
    assert!(!verify_sha1(&path, SHA1_ABC).await.unwrap());
}

#[tokio::test]
async fn fichier_absent_erreur_actionnable() {
    let err = sha1_file(std::path::Path::new("/inexistant/xyz.bin"))
        .await
        .unwrap_err();
    let message = err.to_string();
    assert!(
        message.contains("/inexistant/xyz.bin"),
        "message : {message}"
    );
}

#[test]
fn message_hash_mismatch_contient_attendu_et_obtenu() {
    let err = launcher_core::Error::HashMismatch {
        path: std::path::PathBuf::from("/data/assets/objects/ab/abcdef"),
        expected: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        actual: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
        url: "https://resources.download.minecraft.net/ab/abcdef".into(),
    };
    let message = err.to_string();
    assert!(message.contains("aaaaaaaa"), "{message}");
    assert!(message.contains("bbbbbbbb"), "{message}");
    assert!(
        message.contains("https://resources.download.minecraft.net"),
        "{message}"
    );
}
