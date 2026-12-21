//! Authentification Microsoft : device code flow OAuth 2.0 complet.
//!
//! Chaîne officielle, sans secret en dur (le client ID est fourni par
//! l'utilisateur dans les réglages) :
//!
//! 1. `POST /consumers/oauth2/v2.0/devicecode` → code utilisateur à saisir sur
//!    `microsoft.com/link` ;
//! 2. `POST /consumers/oauth2/v2.0/token` (polling `authorization_pending`) ;
//! 3. Xbox Live (`user.auth.xboxlive.com`) → jeton XBL ;
//! 4. XSTS (`xsts.auth.xboxlive.com`) → jeton XSTS ;
//! 5. Minecraft (`api.minecraftservices.com/authentication/login_with_xbox`) ;
//! 6. Profil (`api.minecraftservices.com/minecraft/profile`) → UUID + pseudo.
//!
//! Le refresh token est stocké dans le trousseau système quand c'est possible
//! (feature `keyring`, backend Secret Service sous Linux), sinon dans
//! `<données>/accounts/microsoft.json` en permissions 0600, avec un
//! avertissement remonté à l'interface. Le mode hors ligne n'est jamais
//! affecté par ces opérations.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Endpoint device code (comptes personnels/consommateurs).
pub const DEVICE_CODE_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
/// Endpoint jeton OAuth.
pub const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
/// Portée OAuth demandée.
pub const SCOPE: &str = "XboxLive.signin offline_access";
/// Endpoint Xbox Live.
pub const XBL_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
/// Endpoint XSTS.
pub const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
/// Endpoint de connexion Minecraft.
pub const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
/// Endpoint du profil Minecraft.
pub const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";
/// Service utilisé dans le trousseau système.
pub const KEYRING_SERVICE: &str = "mcrs-launcher";
/// Entrée du refresh token dans le trousseau système.
pub const KEYRING_USER: &str = "microsoft-refresh-token";
/// Nom du fichier de compte (sous `<données>/accounts/`).
pub const ACCOUNT_FILE: &str = "microsoft.json";

/// Réponse de demande de device code.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    /// Code interne à utiliser pour le polling.
    pub device_code: String,
    /// Code à saisir par l'utilisateur (ex. `ABCD-EFGH`).
    pub user_code: String,
    /// Page de saisie (`https://microsoft.com/link`).
    pub verification_uri: String,
    /// URL avec code pré-rempli, si fournie.
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    /// Durée de validité en secondes.
    #[serde(default = "default_expires")]
    pub expires_in: u64,
    /// Intervalle de polling conseillé en secondes.
    #[serde(default = "default_interval")]
    pub interval: u64,
    /// Message d'instructions fourni par Microsoft.
    #[serde(default)]
    pub message: Option<String>,
}

fn default_interval() -> u64 {
    5
}
fn default_expires() -> u64 {
    900
}

/// Réponse de jeton OAuth (succès ou erreur).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OAuthToken {
    /// Jeton d'accès MSA.
    pub access_token: String,
    /// Refresh token (tourne à chaque rafraîchissement).
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Durée de vie du jeton d'accès.
    #[serde(default)]
    pub expires_in: Option<u64>,
    /// Type de jeton (`Bearer`).
    #[serde(default)]
    pub token_type: Option<String>,
}

/// Résultat d'un polling de jeton.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    /// Jeton obtenu.
    Token(OAuthToken),
    /// L'utilisateur n'a pas encore validé (`authorization_pending`).
    Pending,
    /// Il faut ralentir le polling (`slow_down`).
    SlowDown,
    /// Le device code a expiré.
    Expired,
    /// L'utilisateur a refusé.
    Denied,
    /// Autre erreur OAuth.
    Error {
        /// Code d'erreur OAuth.
        code: String,
        /// Description lisible.
        description: String,
    },
}

/// Interprète une réponse HTTP de l'endpoint jeton (pur, testable).
pub fn parse_token_response(status: u16, body: &str) -> PollOutcome {
    if status == 200 {
        if let Ok(token) = serde_json::from_str::<OAuthToken>(body) {
            return PollOutcome::Token(token);
        }
        return PollOutcome::Error {
            code: "invalid_response".into(),
            description: "réponse de jeton illisible".into(),
        };
    }
    #[derive(Deserialize)]
    struct OAuthError {
        #[serde(default)]
        error: String,
        #[serde(default)]
        error_description: String,
    }
    let parsed: OAuthError = serde_json::from_str(body).unwrap_or(OAuthError {
        error: format!("http_{status}"),
        error_description: String::new(),
    });
    match parsed.error.as_str() {
        "authorization_pending" => PollOutcome::Pending,
        "slow_down" => PollOutcome::SlowDown,
        "expired_token" | "bad_verification_code" => PollOutcome::Expired,
        "authorization_declined" | "access_denied" => PollOutcome::Denied,
        _ => PollOutcome::Error {
            code: parsed.error,
            description: parsed.error_description,
        },
    }
}

/// Réponse Xbox Live / XSTS.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct XblResponse {
    /// Jeton XBL ou XSTS.
    #[serde(rename = "Token")]
    pub token: String,
    /// Claims d'affichage.
    #[serde(rename = "DisplayClaims")]
    pub display_claims: DisplayClaims,
}

/// Claims d'affichage (`xui`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DisplayClaims {
    /// Utilisateurs Xbox.
    pub xui: Vec<Xui>,
}

/// Utilisateur Xbox (`uhs` = user hash).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Xui {
    /// Hash utilisateur nécessaire à XSTS.
    pub uhs: String,
}

/// Erreur XSTS (`IdentityErrorCode`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XstsError {
    /// Code d'erreur Xbox.
    pub code: u64,
    /// Message Microsoft.
    pub message: String,
}

impl XstsError {
    /// Message actionnable en français.
    pub fn friendly(&self) -> String {
        let hint = match self.code {
            2148916233 => {
                "aucun compte Xbox Live associé à ce compte Microsoft (créez-en un sur xbox.com)"
            }
            2148916235 => "Xbox Live n'est pas disponible dans votre pays ou région",
            2148916236 | 2148916237 => "compte nécessitant une vérification d'âge",
            2148916238 => {
                "compte enfant : un adulte doit l'ajouter à une famille Xbox (xbox.com/family)"
            }
            _ => "erreur Xbox Live inconnue",
        };
        format!("{hint} (code {}, {})", self.code, self.message)
    }
}

/// Analyse une erreur XSTS (`{"IdentityErrorCode":…,"Message":…}`).
pub fn parse_xsts_error(body: &str) -> Option<XstsError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Raw {
        identity_error_code: u64,
        #[serde(default)]
        message: String,
    }
    serde_json::from_str::<Raw>(body).ok().map(|raw| XstsError {
        code: raw.identity_error_code,
        message: raw.message,
    })
}

/// Réponse de connexion Minecraft.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McToken {
    /// Jeton d'accès Minecraft.
    pub access_token: String,
    /// Durée de vie en secondes.
    #[serde(default)]
    pub expires_in: Option<u64>,
}

/// Profil Minecraft.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McProfile {
    /// UUID sans tirets.
    pub id: String,
    /// Pseudo.
    pub name: String,
}

/// Compte Microsoft connecté.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicrosoftAccount {
    /// UUID Minecraft (sans tirets).
    pub uuid: String,
    /// Pseudo Minecraft.
    pub name: String,
    /// XUID Xbox Live, si connu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xuid: Option<String>,
    /// Refresh token MSA (jamais journalisé).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Jeton d'accès Minecraft en mémoire uniquement (non persisté).
    #[serde(skip)]
    pub mc_access_token: Option<String>,
}

/// Emplacement du refresh token persisté.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenLocation {
    /// Trousseau système.
    Keyring,
    /// Fichier `0600` (avertissement à afficher).
    File,
}

impl TokenLocation {
    /// Libellé pour l'interface.
    pub fn label(self) -> &'static str {
        match self {
            TokenLocation::Keyring => "trousseau système",
            TokenLocation::File => "fichier 0600",
        }
    }
}

/// Enregistrement disque du compte.
#[derive(Debug, Serialize, Deserialize)]
struct StoredAccount {
    uuid: String,
    name: String,
    #[serde(default)]
    xuid: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    keyring: bool,
}

/// Client d'authentification Microsoft.
#[derive(Debug, Clone)]
pub struct MicrosoftAuth {
    client_id: String,
    http: reqwest::Client,
}

impl MicrosoftAuth {
    /// Crée un client ; le client ID ne peut pas être vide.
    pub fn new(client_id: impl Into<String>) -> Result<Self> {
        let client_id = client_id.into();
        if client_id.trim().is_empty() {
            return Err(Error::msg(
                "client ID Microsoft vide : renseignez-le dans les réglages",
            ));
        }
        let http = crate::proxy::apply(
            reqwest::Client::builder()
                .user_agent(concat!("mcrs-launcher/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(60)),
        )
        .build()
        .map_err(|source| Error::Http {
            url: "client HTTP Microsoft".into(),
            source,
        })?;
        Ok(Self {
            client_id: client_id.trim().to_string(),
            http,
        })
    }

    /// Client ID utilisé.
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// Client HTTP sous-jacent (pour la chaîne Xbox/Minecraft).
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Demande un device code.
    pub async fn request_device_code(&self) -> Result<DeviceCode> {
        let response = self
            .http
            .post(DEVICE_CODE_URL)
            .form(&[("client_id", self.client_id.as_str()), ("scope", SCOPE)])
            .send()
            .await
            .map_err(|source| Error::Http {
                url: DEVICE_CODE_URL.into(),
                source,
            })?;
        let status = response.status();
        let body = response.text().await.map_err(|source| Error::Http {
            url: DEVICE_CODE_URL.into(),
            source,
        })?;
        if !status.is_success() {
            return Err(Error::msg(format!(
                "demande de device code refusée (HTTP {status}) : {body}"
            )));
        }
        parse_device_code(&body)
    }

    /// Effectue un polling unique.
    pub async fn poll_once(&self, device_code: &str) -> Result<PollOutcome> {
        let response = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", device_code),
            ])
            .send()
            .await
            .map_err(|source| Error::Http {
                url: TOKEN_URL.into(),
                source,
            })?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(|source| Error::Http {
            url: TOKEN_URL.into(),
            source,
        })?;
        Ok(parse_token_response(status, &body))
    }

    /// Attend la validation utilisateur (respecte `interval` et l'expiration).
    pub async fn wait_for_token(&self, code: &DeviceCode) -> Result<OAuthToken> {
        let deadline = Instant::now() + Duration::from_secs(code.expires_in.max(30));
        let mut interval = code.interval.max(1);
        loop {
            if Instant::now() >= deadline {
                return Err(Error::msg(
                    "le code a expiré avant validation : relancez la connexion",
                ));
            }
            tokio::time::sleep(Duration::from_secs(interval)).await;
            match self.poll_once(&code.device_code).await? {
                PollOutcome::Token(token) => return Ok(token),
                PollOutcome::Pending => {}
                PollOutcome::SlowDown => interval += 5,
                PollOutcome::Expired => {
                    return Err(Error::msg(
                        "le code a expiré avant validation : relancez la connexion",
                    ))
                }
                PollOutcome::Denied => {
                    return Err(Error::msg("connexion refusée par l'utilisateur"))
                }
                PollOutcome::Error { code, description } => {
                    return Err(Error::msg(format!(
                        "erreur OAuth « {code} » : {description}"
                    )))
                }
            }
        }
    }

    /// Rafraîchit un jeton MSA.
    pub async fn refresh(&self, refresh_token: &str) -> Result<OAuthToken> {
        let response = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("scope", SCOPE),
            ])
            .send()
            .await
            .map_err(|source| Error::Http {
                url: TOKEN_URL.into(),
                source,
            })?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(|source| Error::Http {
            url: TOKEN_URL.into(),
            source,
        })?;
        match parse_token_response(status, &body) {
            PollOutcome::Token(token) => Ok(token),
            PollOutcome::Error { code, description } => Err(Error::msg(format!(
                "rafraîchissement refusé « {code} » : {description}"
            ))),
            other => Err(Error::msg(format!(
                "rafraîchissement impossible : {other:?} (relancez la connexion)"
            ))),
        }
    }

    /// Flux complet : device code → profil Minecraft.
    pub async fn complete_login(&self, code: &DeviceCode) -> Result<MicrosoftAccount> {
        let oauth = self.wait_for_token(code).await?;
        complete_chain(&self.http, &oauth).await
    }

    /// Rafraîchit un compte complet (jeton MSA → jeton Minecraft frais).
    pub async fn refresh_account(&self, account: &MicrosoftAccount) -> Result<MicrosoftAccount> {
        let refresh_token = account
            .refresh_token
            .as_deref()
            .ok_or_else(|| Error::msg("refresh token absent : reconnectez le compte Microsoft"))?;
        let oauth = self.refresh(refresh_token).await?;
        let mut refreshed = complete_chain(&self.http, &oauth).await?;
        if refreshed.refresh_token.is_none() {
            refreshed.refresh_token = Some(refresh_token.to_string());
        }
        Ok(refreshed)
    }
}

/// Analyse une réponse de device code (pure, testable).
pub fn parse_device_code(body: &str) -> Result<DeviceCode> {
    serde_json::from_str(body).map_err(|source| Error::Json {
        path: std::path::PathBuf::from("devicecode"),
        source,
    })
}

/// Construit le corps Xbox Live.
pub fn xbl_request_body(msa_token: &str) -> serde_json::Value {
    serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={msa_token}")
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    })
}

/// Construit le corps XSTS.
pub fn xsts_request_body(xbl: &XblResponse) -> serde_json::Value {
    serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl.token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    })
}

/// Construit le corps de connexion Minecraft.
pub fn mc_login_request_body(uhs: &str, xsts_token: &str) -> serde_json::Value {
    serde_json::json!({
        "identityToken": format!("XBL3.0 x={uhs};{xsts_token}")
    })
}

/// Parse une réponse XBL/XSTS.
pub fn parse_xbl_response(body: &str) -> Result<XblResponse> {
    serde_json::from_str(body).map_err(|source| Error::Json {
        path: std::path::PathBuf::from("xbox-live"),
        source,
    })
}

/// Parse une réponse de connexion Minecraft.
pub fn parse_mc_token(body: &str) -> Result<McToken> {
    serde_json::from_str(body).map_err(|source| Error::Json {
        path: std::path::PathBuf::from("minecraft-login"),
        source,
    })
}

/// Parse un profil Minecraft.
pub fn parse_mc_profile(body: &str) -> Result<McProfile> {
    serde_json::from_str(body).map_err(|source| Error::Json {
        path: std::path::PathBuf::from("minecraft-profile"),
        source,
    })
}

async fn post_json(
    http: &reqwest::Client,
    url: &str,
    body: &serde_json::Value,
    label: &str,
) -> Result<(reqwest::StatusCode, String)> {
    let response = http
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|source| Error::Http {
            url: url.to_string(),
            source,
        })?;
    let status = response.status();
    let text = response.text().await.map_err(|source| Error::Http {
        url: url.to_string(),
        source,
    })?;
    if !status.is_success() {
        // Une erreur XSTS porte un corps JSON exploitable.
        if let Some(err) = parse_xsts_error(&text) {
            return Err(Error::msg(format!("{label} : {}", err.friendly())));
        }
        return Err(Error::HttpStatus {
            url: url.to_string(),
            status,
        });
    }
    Ok((status, text))
}

/// Étape Xbox Live.
pub async fn xbox_live(http: &reqwest::Client, msa_token: &str) -> Result<XblResponse> {
    let (_, body) = post_json(http, XBL_URL, &xbl_request_body(msa_token), "Xbox Live").await?;
    parse_xbl_response(&body)
}

/// Étape XSTS.
pub async fn xsts(http: &reqwest::Client, xbl: &XblResponse) -> Result<XblResponse> {
    let (_, body) = post_json(http, XSTS_URL, &xsts_request_body(xbl), "XSTS").await?;
    parse_xbl_response(&body)
}

/// Étape connexion Minecraft.
pub async fn minecraft_login(
    http: &reqwest::Client,
    xsts_response: &XblResponse,
) -> Result<McToken> {
    let uhs = xsts_response
        .display_claims
        .xui
        .first()
        .map(|x| x.uhs.as_str())
        .ok_or_else(|| Error::msg("réponse XSTS sans utilisateur (xui vide)"))?;
    let (_, body) = post_json(
        http,
        MC_LOGIN_URL,
        &mc_login_request_body(uhs, &xsts_response.token),
        "connexion Minecraft",
    )
    .await?;
    parse_mc_token(&body)
}

/// Étape profil Minecraft.
pub async fn minecraft_profile(http: &reqwest::Client, mc_token: &str) -> Result<McProfile> {
    let response = http
        .get(MC_PROFILE_URL)
        .bearer_auth(mc_token)
        .send()
        .await
        .map_err(|source| Error::Http {
            url: MC_PROFILE_URL.into(),
            source,
        })?;
    let status = response.status();
    let body = response.text().await.map_err(|source| Error::Http {
        url: MC_PROFILE_URL.into(),
        source,
    })?;
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(Error::msg(
            "ce compte Microsoft ne possède pas Minecraft: Java Edition",
        ));
    }
    if !status.is_success() {
        return Err(Error::HttpStatus {
            url: MC_PROFILE_URL.into(),
            status,
        });
    }
    parse_mc_profile(&body)
}

/// Chaîne complète à partir d'un jeton OAuth MSA.
pub async fn complete_chain(
    http: &reqwest::Client,
    oauth: &OAuthToken,
) -> Result<MicrosoftAccount> {
    let xbl = xbox_live(http, &oauth.access_token).await?;
    let xuid = xbl.display_claims.xui.first().map(|x| x.uhs.clone());
    let xsts_response = xsts(http, &xbl).await?;
    let mc = minecraft_login(http, &xsts_response).await?;
    let profile = minecraft_profile(http, &mc.access_token).await?;
    Ok(MicrosoftAccount {
        uuid: profile.id,
        name: profile.name,
        xuid,
        refresh_token: oauth.refresh_token.clone(),
        mc_access_token: Some(mc.access_token),
    })
}

/// Chemin du fichier de compte.
pub fn account_file(root: &Path) -> std::path::PathBuf {
    root.join("accounts").join(ACCOUNT_FILE)
}

#[cfg(feature = "keyring")]
fn keyring_set(token: &str) -> std::result::Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())?;
    entry.set_password(token).map_err(|e| e.to_string())
}

#[cfg(feature = "keyring")]
fn keyring_get() -> std::result::Result<String, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())?;
    entry.get_password().map_err(|e| e.to_string())
}

#[cfg(feature = "keyring")]
fn keyring_delete() -> std::result::Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(not(feature = "keyring"))]
fn keyring_set(_token: &str) -> std::result::Result<(), String> {
    Err("compilé sans support du trousseau (feature `keyring` désactivée)".into())
}

#[cfg(not(feature = "keyring"))]
fn keyring_get() -> std::result::Result<String, String> {
    Err("compilé sans support du trousseau (feature `keyring` désactivée)".into())
}

#[cfg(not(feature = "keyring"))]
fn keyring_delete() -> std::result::Result<(), String> {
    Ok(())
}

/// Enregistre le compte.
///
/// Le refresh token part d'abord dans le trousseau système ; en cas d'échec
/// (pas de Secret Service, session sans DBus…), il est écrit dans
/// `<root>/accounts/microsoft.json` en 0600 et un avertissement est renvoyé.
///
/// Fonction bloquante (DBus) : à appeler via `spawn_blocking` depuis async.
pub fn save_account(
    root: &Path,
    account: &MicrosoftAccount,
) -> Result<(TokenLocation, Option<String>)> {
    let mut warning = None;
    let mut location = TokenLocation::Keyring;
    let mut stored_token: Option<String> = None;

    match account.refresh_token.as_deref() {
        Some(token) => match keyring_set(token) {
            Ok(()) => {}
            Err(e) => {
                location = TokenLocation::File;
                stored_token = Some(token.to_string());
                warning = Some(format!(
                    "trousseau système indisponible ({e}) : refresh token stocké dans {} (permissions 0600)",
                    account_file(root).display()
                ));
            }
        },
        None => {
            location = TokenLocation::File;
            warning = Some(
                "aucun refresh token fourni : reconnectez le compte Microsoft pour \
                 pouvoir le rafraîchir"
                    .to_string(),
            );
        }
    }

    let stored = StoredAccount {
        uuid: account.uuid.clone(),
        name: account.name.clone(),
        xuid: account.xuid.clone(),
        refresh_token: stored_token,
        keyring: location == TokenLocation::Keyring,
    };
    let path = account_file(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }
    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| Error::msg(format!("sérialisation du compte impossible : {e}")))?;
    let tmp = crate::download::tmp_path(&path);
    crate::settings::write_private(&tmp, json.as_bytes())?;
    std::fs::rename(&tmp, &path).map_err(|e| Error::io(&path, e))?;
    Ok((location, warning))
}

/// Charge le compte enregistré, s'il existe.
///
/// Fonction bloquante (DBus) : à appeler via `spawn_blocking` depuis async.
pub fn load_account(root: &Path) -> Result<Option<(MicrosoftAccount, TokenLocation)>> {
    let path = account_file(root);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).map_err(|e| Error::io(&path, e))?;
    let stored: StoredAccount = serde_json::from_slice(&bytes).map_err(|source| Error::Json {
        path: path.clone(),
        source,
    })?;
    let (refresh_token, location) = if stored.keyring {
        match keyring_get() {
            Ok(token) => (Some(token), TokenLocation::Keyring),
            Err(_) => (stored.refresh_token.clone(), TokenLocation::File),
        }
    } else {
        (stored.refresh_token.clone(), TokenLocation::File)
    };
    Ok(Some((
        MicrosoftAccount {
            uuid: stored.uuid,
            name: stored.name,
            xuid: stored.xuid,
            refresh_token,
            mc_access_token: None,
        },
        location,
    )))
}

/// Supprime le compte (fichier + entrée du trousseau).
pub fn delete_account(root: &Path) -> Result<()> {
    let path = account_file(root);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
    }
    let _ = keyring_delete();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> String {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/msa")
            .join(name);
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn device_code_reel() {
        let code = parse_device_code(&fixture("device_code.json")).unwrap();
        assert_eq!(code.user_code, "ABCD-EFGH");
        assert_eq!(code.verification_uri, "https://microsoft.com/link");
        assert_eq!(code.expires_in, 900);
        assert_eq!(code.interval, 5);
        assert!(code.device_code.starts_with("DEVICECODE"));
        assert!(code.verification_uri_complete.is_some());
    }

    #[test]
    fn reponses_de_jeton() {
        let token = parse_token_response(200, &fixture("token_success.json"));
        match token {
            PollOutcome::Token(t) => {
                assert!(t.access_token.starts_with("MSA_ACCESS"));
                assert!(t
                    .refresh_token
                    .as_deref()
                    .unwrap()
                    .starts_with("MSA_REFRESH"));
                assert_eq!(t.expires_in, Some(3600));
            }
            other => panic!("attendu Token, obtenu {other:?}"),
        }
        assert_eq!(
            parse_token_response(400, &fixture("token_pending.json")),
            PollOutcome::Pending
        );
        assert_eq!(
            parse_token_response(400, r#"{"error":"slow_down"}"#),
            PollOutcome::SlowDown
        );
        assert_eq!(
            parse_token_response(400, r#"{"error":"expired_token"}"#),
            PollOutcome::Expired
        );
        assert_eq!(
            parse_token_response(400, r#"{"error":"authorization_declined"}"#),
            PollOutcome::Denied
        );
        assert!(matches!(
            parse_token_response(
                400,
                r#"{"error":"invalid_client","error_description":"nope"}"#
            ),
            PollOutcome::Error { .. }
        ));
        assert!(matches!(
            parse_token_response(200, "pas du json"),
            PollOutcome::Error { .. }
        ));
    }

    #[test]
    fn chaine_xbox_et_minecraft() {
        let xbl = parse_xbl_response(&fixture("xbl.json")).unwrap();
        assert_eq!(xbl.token, "XBL_TOKEN");
        assert_eq!(xbl.display_claims.xui[0].uhs, "UHASH123");
        let body = xsts_request_body(&xbl);
        assert_eq!(body["Properties"]["SandboxId"], "RETAIL");
        assert_eq!(body["Properties"]["UserTokens"][0], "XBL_TOKEN");
        assert_eq!(body["RelyingParty"], "rp://api.minecraftservices.com/");

        let xsts_response = parse_xbl_response(&fixture("xsts.json")).unwrap();
        assert_eq!(xsts_response.token, "XSTS_TOKEN");
        let login_body = mc_login_request_body("UHASH123", &xsts_response.token);
        assert_eq!(login_body["identityToken"], "XBL3.0 x=UHASH123;XSTS_TOKEN");

        let mc = parse_mc_token(&fixture("mc_login.json")).unwrap();
        assert_eq!(mc.access_token, "MC_ACCESS_TOKEN");
        assert_eq!(mc.expires_in, Some(86400));
        let profile = parse_mc_profile(&fixture("mc_profile.json")).unwrap();
        assert_eq!(profile.name, "Notch");
        assert_eq!(profile.id.len(), 32);
        assert!(!profile.id.contains('-'));
    }

    #[test]
    fn erreurs_xsts_actionnables() {
        let err = parse_xsts_error(&fixture("xsts_error.json")).unwrap();
        assert_eq!(err.code, 2148916233);
        assert!(err.friendly().contains("aucun compte Xbox Live"));
        assert!(parse_xsts_error("{}").is_none());
        assert!(parse_xsts_error("pas du json").is_none());
        assert!(XstsError {
            code: 2148916238,
            message: "child".into()
        }
        .friendly()
        .contains("enfant"));
    }

    #[test]
    fn corps_xbl_contient_le_jeton() {
        let body = xbl_request_body("MSA_TOKEN");
        assert_eq!(body["Properties"]["RpsTicket"], "d=MSA_TOKEN");
        assert_eq!(body["Properties"]["AuthMethod"], "RPS");
    }

    #[test]
    fn client_id_vide_refuse() {
        assert!(MicrosoftAuth::new("").is_err());
        assert!(MicrosoftAuth::new("   ").is_err());
        let auth = MicrosoftAuth::new("abc").unwrap();
        assert_eq!(auth.client_id(), "abc");
    }

    #[test]
    fn stockage_repli_fichier_0600() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let account = MicrosoftAccount {
            uuid: "0123456789abcdef0123456789abcdef".into(),
            name: "Steve".into(),
            xuid: Some("UHASH".into()),
            refresh_token: Some("REFRESH_SECRET".into()),
            mc_access_token: Some("JETON_EN_MEMOIRE".into()),
        };
        let (location, warning) = save_account(root, &account).unwrap();
        // En environnement de test (pas de Secret Service), repli fichier.
        assert!(matches!(
            location,
            TokenLocation::Keyring | TokenLocation::File
        ));
        if location == TokenLocation::File {
            assert!(warning.is_some());
        }

        let loaded = load_account(root).unwrap().unwrap();
        assert_eq!(loaded.0.uuid, account.uuid);
        assert_eq!(loaded.0.name, "Steve");
        assert_eq!(loaded.0.refresh_token.as_deref(), Some("REFRESH_SECRET"));
        // Le jeton Minecraft ne doit jamais être persisté.
        assert_eq!(loaded.0.mc_access_token, None);
        let text = std::fs::read_to_string(account_file(root)).unwrap();
        assert!(!text.contains("JETON_EN_MEMOIRE"));

        delete_account(root).unwrap();
        assert!(load_account(root).unwrap().is_none());
    }

    #[test]
    fn compte_sans_refresh_token_avertit() {
        let dir = tempfile::tempdir().unwrap();
        let account = MicrosoftAccount {
            uuid: "abcdef".into(),
            name: "Alex".into(),
            xuid: None,
            refresh_token: None,
            mc_access_token: None,
        };
        let (_, warning) = save_account(dir.path(), &account).unwrap();
        assert!(warning.is_some());
        let loaded = load_account(dir.path()).unwrap().unwrap();
        assert!(loaded.0.refresh_token.is_none());
    }
}
