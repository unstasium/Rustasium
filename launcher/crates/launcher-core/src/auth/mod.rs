//! Authentification : UUID hors ligne et comptes Microsoft.
//!
//! Le mode hors ligne reproduit exactement `java.util.UUID.nameUUIDFromBytes`
//! utilisé par le launcher officiel : MD5 de `OfflinePlayer:<pseudo>`, version
//! forcée à 3 et variante IETF, puis formatage `8-4-4-4-12`.
//!
//! Le module [`microsoft`] implémente le flux « device code » OAuth complet
//! (Microsoft → Xbox Live → XSTS → jeton Minecraft → profil) et le stockage du
//! refresh token (trousseau système si disponible, sinon fichier 0600).

pub mod microsoft;

use md5::{Digest, Md5};

/// UUID hors ligne (avec tirets) dérivé du pseudo.
pub fn offline_uuid(username: &str) -> String {
    let compact = offline_uuid_compact(username);
    format!(
        "{}-{}-{}-{}-{}",
        &compact[0..8],
        &compact[8..12],
        &compact[12..16],
        &compact[16..20],
        &compact[20..32]
    )
}

/// UUID hors ligne sans tirets (format attendu par `${auth_uuid}`).
pub fn offline_uuid_compact(username: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{username}").as_bytes());
    let mut bytes: [u8; 16] = hasher.finalize().into();
    // Version 3 (MD5) et variante IETF, comme la JVM.
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_reference_java() {
        // Valeurs de référence calculées avec java.util.UUID.nameUUIDFromBytes
        // sur "OfflinePlayer:<pseudo>".
        assert_eq!(
            offline_uuid("Steve"),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        assert_eq!(
            offline_uuid("Notch"),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        assert_eq!(
            offline_uuid_compact("Steve"),
            "5627dd98e6be3c21b8a8e92344183641"
        );
        assert_eq!(offline_uuid("Steve").len(), 36);
    }
}
