//! OIDC Authorization Code Flow with PKCE and ID Token verification (D7).
//!
//! The SPA is redirected to the provider through this backend (BFF pattern).
//! State, nonce and PKCE verifier are stored as a short-lived single-use flow;
//! the ID Token is verified against the provider's JWKS, issuer, audience,
//! expiry and nonce before a local user is projected and a session is issued.
//! Accounts are bound strictly by `(issuer, subject)` and never merged by
//! email.

use std::{
    sync::Arc,
    time::{Duration as StdDuration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use chrono::{Duration, Utc};
use http::{Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use tokio::sync::RwLock;
use url::Url;
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    identity::{
        self, IssuedSession, User, create_oidc_session, ensure_tenant, hash_token,
        provision_oidc_user as provision_oidc_identity,
    },
};

#[derive(Debug)]
pub enum OidcError {
    Config(String),
    Database(sqlx::Error),
    Http(String),
    ProviderNotFound,
    InvalidFlow,
    InvalidToken(String),
    Forbidden,
    Session(String),
}

impl From<sqlx::Error> for OidcError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl std::fmt::Display for OidcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(message) => write!(f, "OIDC configuration error: {message}"),
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Http(message) => write!(f, "OIDC HTTP error: {message}"),
            Self::ProviderNotFound => f.write_str("OIDC provider not found"),
            Self::InvalidFlow => f.write_str("invalid or expired OIDC login flow"),
            Self::InvalidToken(message) => write!(f, "invalid ID token: {message}"),
            Self::Forbidden => f.write_str("OIDC login is not permitted"),
            Self::Session(message) => write!(f, "session creation failed: {message}"),
        }
    }
}

impl std::error::Error for OidcError {}

#[derive(Debug, Clone)]
pub struct OidcConfig {
    pub slug: String,
    pub issuer: String,
    /// Optional base URL reachable from the API container, used for discovery,
    /// token exchange and JWKS requests while browser endpoints keep using
    /// the public issuer.
    pub internal_base: Option<String>,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub redirect_uri: String,
    pub web_base_url: String,
    pub scopes: Vec<String>,
    pub tenant_slug: String,
    pub auto_provision: bool,
    pub session_ttl: Duration,
}

impl OidcConfig {
    /// Read a single provider configuration from the environment. Returning
    /// `Ok(None)` means OIDC is not configured (local admin still works).
    pub fn from_env() -> Result<Option<Self>, OidcError> {
        let Some(issuer) = env_optional("CLOUDFILE_OIDC_ISSUER") else {
            return Ok(None);
        };
        let client_id = env_required("CLOUDFILE_OIDC_CLIENT_ID")?;
        let redirect_uri = env_required("CLOUDFILE_OIDC_REDIRECT_URI")?;
        validate_http_url(&issuer, "CLOUDFILE_OIDC_ISSUER")?;
        validate_http_url(&redirect_uri, "CLOUDFILE_OIDC_REDIRECT_URI")?;
        let internal_base = env_optional("CLOUDFILE_OIDC_INTERNAL_BASE");
        if let Some(base) = &internal_base {
            validate_http_url(base, "CLOUDFILE_OIDC_INTERNAL_BASE")?;
        }
        let slug = env_optional("CLOUDFILE_OIDC_PROVIDER_SLUG").unwrap_or_else(|| "dex".to_owned());
        if !is_valid_slug(&slug) {
            return Err(OidcError::Config(
                "CLOUDFILE_OIDC_PROVIDER_SLUG must be lowercase letters, digits or '-'".to_owned(),
            ));
        }
        let scopes = env_optional("CLOUDFILE_OIDC_SCOPES")
            .unwrap_or_else(|| "openid profile email".to_owned())
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if !scopes.iter().any(|scope| scope == "openid") {
            return Err(OidcError::Config(
                "OIDC scopes must include 'openid'".to_owned(),
            ));
        }
        let auto_provision = env_optional("CLOUDFILE_OIDC_AUTO_PROVISION")
            .map(|value| !matches!(value.as_str(), "false" | "0" | "no"))
            .unwrap_or(true);
        let session_hours = env_optional("CLOUDFILE_OIDC_SESSION_HOURS")
            .map(|value| {
                value.parse::<i64>().map_err(|_| {
                    OidcError::Config("CLOUDFILE_OIDC_SESSION_HOURS must be an integer".to_owned())
                })
            })
            .transpose()?
            .unwrap_or(12);
        if !(1..=24 * 30).contains(&session_hours) {
            return Err(OidcError::Config(
                "CLOUDFILE_OIDC_SESSION_HOURS must be between 1 and 720".to_owned(),
            ));
        }
        let web_base_url = env_optional("CLOUDFILE_WEB_BASE_URL")
            .unwrap_or_else(|| "http://127.0.0.1:5173".to_owned());
        validate_http_url(&web_base_url, "CLOUDFILE_WEB_BASE_URL")?;
        let tenant_slug =
            env_optional("CLOUDFILE_OIDC_TENANT_SLUG").unwrap_or_else(|| "default".to_owned());
        if !is_valid_slug(&tenant_slug) {
            return Err(OidcError::Config(
                "CLOUDFILE_OIDC_TENANT_SLUG must be lowercase letters, digits or '-'".to_owned(),
            ));
        }

        Ok(Some(Self {
            slug,
            issuer: issuer.trim_end_matches('/').to_owned(),
            internal_base: internal_base.map(|base| base.trim_end_matches('/').to_owned()),
            client_id,
            client_secret: env_optional("CLOUDFILE_OIDC_CLIENT_SECRET"),
            redirect_uri,
            web_base_url,
            scopes,
            tenant_slug,
            auto_provision,
            session_ttl: Duration::hours(session_hours),
        }))
    }
}

fn env_optional(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn env_required(name: &str) -> Result<String, OidcError> {
    env_optional(name).ok_or_else(|| OidcError::Config(format!("{name} is not configured")))
}

fn validate_http_url(value: &str, name: &str) -> Result<(), OidcError> {
    let parsed = Url::parse(value)
        .map_err(|error| OidcError::Config(format!("{name} is not a valid URL: {error}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(OidcError::Config(format!(
            "{name} must be an absolute http(s) URL"
        )));
    }
    Ok(())
}

fn is_valid_slug(value: &str) -> bool {
    (1..=63).contains(&value.len())
        && value
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

#[derive(Debug, Clone, FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OidcProviderRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub slug: String,
    pub issuer: String,
    pub client_id: String,
    pub scopes: String,
    pub enabled: bool,
    pub auto_provision: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicOidcProvider {
    pub slug: String,
    pub issuer: String,
}

#[derive(Debug, Clone)]
pub struct OidcLoginResult {
    pub user: User,
    pub session: IssuedSession,
    pub redirect_to: String,
}

#[derive(Debug, Clone, Deserialize)]
struct DiscoveryDoc {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

#[derive(Debug, Clone)]
struct ResolvedEndpoints {
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

#[derive(Debug, Clone, FromRow)]
struct LoginFlowRow {
    nonce: String,
    code_verifier: String,
    redirect_uri: String,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JwtHeader {
    alg: String,
    kid: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct IdTokenClaims {
    iss: Option<String>,
    sub: Option<String>,
    aud: Option<Value>,
    exp: Option<i64>,
    iat: Option<i64>,
    nbf: Option<i64>,
    nonce: Option<String>,
    azp: Option<String>,
    email: Option<String>,
    name: Option<String>,
    preferred_username: Option<String>,
}

#[derive(Debug, Clone)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    key_use: Option<String>,
    n: Option<String>,
    e: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedJwks {
    keys: Vec<Jwk>,
    fetched_at: Instant,
}

const JWKS_CACHE_TTL: StdDuration = StdDuration::from_secs(3600);
const DISCOVERY_CACHE_TTL: StdDuration = StdDuration::from_secs(3600);

type OidcHttpClient = Client<hyper_rustls::HttpsConnector<HttpConnector>, Full<Bytes>>;

/// Attach the configured OIDC provider to the database so it can be listed by
/// the login UI and referenced by login flows.
pub async fn configure_provider(
    pool: &PgPool,
    config: &OidcConfig,
) -> Result<OidcProviderRow, OidcError> {
    let tenant_id = ensure_tenant(pool, &config.tenant_slug, &config.tenant_slug)
        .await
        .map_err(|error| OidcError::Config(error.to_string()))?;
    let scopes = config.scopes.join(" ");
    let provider = sqlx::query_as::<_, OidcProviderRow>(
        "INSERT INTO oidc_provider \
         (id, tenant_id, slug, issuer, client_id, scopes, enabled, auto_provision) \
         VALUES ($1, $2, $3, $4, $5, $6, TRUE, $7) \
         ON CONFLICT (issuer) DO UPDATE SET \
             tenant_id = EXCLUDED.tenant_id, \
             slug = EXCLUDED.slug, \
             client_id = EXCLUDED.client_id, \
             scopes = EXCLUDED.scopes, \
             enabled = TRUE, \
             auto_provision = EXCLUDED.auto_provision, \
             updated_at = now() \
         RETURNING id, tenant_id, slug, issuer, client_id, scopes, enabled, auto_provision",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(&config.slug)
    .bind(&config.issuer)
    .bind(&config.client_id)
    .bind(&scopes)
    .bind(config.auto_provision)
    .fetch_one(pool)
    .await?;
    Ok(provider)
}

/// List enabled providers for the public auth configuration endpoint.
pub async fn list_enabled_providers(pool: &PgPool) -> Result<Vec<PublicOidcProvider>, OidcError> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT slug, issuer FROM oidc_provider WHERE enabled = TRUE ORDER BY slug",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(slug, issuer)| PublicOidcProvider { slug, issuer })
        .collect())
}

async fn fetch_provider(pool: &PgPool, slug: &str) -> Result<OidcProviderRow, OidcError> {
    sqlx::query_as::<_, OidcProviderRow>(
        "SELECT id, tenant_id, slug, issuer, client_id, scopes, enabled, auto_provision \
         FROM oidc_provider WHERE slug = $1 AND enabled = TRUE",
    )
    .bind(slug)
    .fetch_optional(pool)
    .await?
    .ok_or(OidcError::ProviderNotFound)
}

fn random_b64(bytes_len: usize) -> Result<String, OidcError> {
    let mut bytes = vec![0_u8; bytes_len];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| OidcError::Config(format!("random generation failed: {error}")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn base64url_sha256(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

/// Stateful OIDC client shared by the API handlers.
pub struct OidcService {
    config: OidcConfig,
    http: OidcHttpClient,
    discovery: RwLock<Option<(DiscoveryDoc, Instant)>>,
    jwks: RwLock<Option<CachedJwks>>,
}

impl OidcService {
    pub fn new(config: OidcConfig) -> Result<Self, OidcError> {
        #[allow(deprecated)]
        let connector = HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|error| OidcError::Config(format!("TLS roots unavailable: {error}")))?
            .https_or_http()
            .enable_http1()
            .build();
        let http = Client::builder(TokioExecutor::new()).build(connector);
        Ok(Self {
            config,
            http,
            discovery: RwLock::new(None),
            jwks: RwLock::new(None),
        })
    }

    pub fn config(&self) -> &OidcConfig {
        &self.config
    }

    fn issuer(&self) -> &str {
        self.config.issuer.trim_end_matches('/')
    }

    fn internalize(&self, url: &str) -> String {
        let Some(base) = &self.config.internal_base else {
            return url.to_owned();
        };
        let issuer = self.issuer();
        if let Some(rest) = url.strip_prefix(issuer) {
            format!("{}{rest}", base.trim_end_matches('/'))
        } else {
            url.to_owned()
        }
    }

    async fn send(&self, request: Request<Full<Bytes>>) -> Result<(StatusCode, Bytes), OidcError> {
        let response = tokio::time::timeout(StdDuration::from_secs(15), self.http.request(request))
            .await
            .map_err(|_| OidcError::Http("request timed out".to_owned()))?
            .map_err(|error| OidcError::Http(error.to_string()))?;
        let status = response.status();
        let body = tokio::time::timeout(StdDuration::from_secs(15), response.into_body().collect())
            .await
            .map_err(|_| OidcError::Http("response body timed out".to_owned()))?
            .map_err(|error| OidcError::Http(error.to_string()))?
            .to_bytes();
        Ok((status, body))
    }

    async fn http_get_json(&self, url: &str) -> Result<Value, OidcError> {
        let request = Request::builder()
            .method(Method::GET)
            .uri(url)
            .header(header::ACCEPT, "application/json")
            .body(Full::new(Bytes::new()))
            .map_err(|error| OidcError::Http(error.to_string()))?;
        let (status, body) = self.send(request).await?;
        if !status.is_success() {
            return Err(OidcError::Http(format!(
                "GET {url} returned {status}: {}",
                String::from_utf8_lossy(&body)
            )));
        }
        serde_json::from_slice(&body)
            .map_err(|error| OidcError::Http(format!("invalid JSON from {url}: {error}")))
    }

    async fn http_post_form_json(
        &self,
        url: &str,
        form: &[(&str, &str)],
    ) -> Result<Value, OidcError> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let request = Request::builder()
            .method(Method::POST)
            .uri(url)
            .header(header::ACCEPT, "application/json")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Full::new(Bytes::from(body)))
            .map_err(|error| OidcError::Http(error.to_string()))?;
        let (status, response_body) = self.send(request).await?;
        if !status.is_success() {
            return Err(OidcError::Http(format!(
                "POST {url} returned {status}: {}",
                String::from_utf8_lossy(&response_body)
            )));
        }
        serde_json::from_slice(&response_body)
            .map_err(|error| OidcError::Http(format!("invalid JSON from {url}: {error}")))
    }

    async fn endpoints(&self, force_refresh: bool) -> Result<ResolvedEndpoints, OidcError> {
        if !force_refresh {
            let cached = self.discovery.read().await;
            if let Some((document, fetched_at)) = cached.as_ref()
                && fetched_at.elapsed() < DISCOVERY_CACHE_TTL
            {
                return self.resolve(document);
            }
        }

        let discovery_url = format!("{}/.well-known/openid-configuration", self.internal_base());
        let value = self.http_get_json(&discovery_url).await?;
        let document: DiscoveryDoc = serde_json::from_value(value)
            .map_err(|error| OidcError::Http(format!("invalid discovery document: {error}")))?;
        if document.issuer.trim_end_matches('/') != self.issuer() {
            return Err(OidcError::Http(format!(
                "discovery issuer '{}' does not match configured issuer '{}'",
                document.issuer,
                self.issuer()
            )));
        }
        let resolved = self.resolve(&document)?;
        *self.discovery.write().await = Some((document, Instant::now()));
        Ok(resolved)
    }

    fn internal_base(&self) -> String {
        self.config
            .internal_base
            .clone()
            .unwrap_or_else(|| self.issuer().to_owned())
            .trim_end_matches('/')
            .to_owned()
    }

    fn resolve(&self, document: &DiscoveryDoc) -> Result<ResolvedEndpoints, OidcError> {
        validate_http_url(&document.authorization_endpoint, "authorization_endpoint")?;
        validate_http_url(&document.token_endpoint, "token_endpoint")?;
        validate_http_url(&document.jwks_uri, "jwks_uri")?;
        Ok(ResolvedEndpoints {
            authorization_endpoint: document.authorization_endpoint.clone(),
            token_endpoint: self.internalize(&document.token_endpoint),
            jwks_uri: self.internalize(&document.jwks_uri),
        })
    }

    /// Start a login flow and return the provider authorization URL.
    pub async fn start_login(&self, pool: &PgPool, slug: &str) -> Result<String, OidcError> {
        if slug != self.config.slug {
            return Err(OidcError::ProviderNotFound);
        }
        let provider = fetch_provider(pool, slug).await?;
        if provider.issuer.trim_end_matches('/') != self.issuer() {
            return Err(OidcError::Config(
                "database provider issuer does not match runtime configuration".to_owned(),
            ));
        }
        let endpoints = self.endpoints(false).await?;

        let state = random_b64(32)?;
        let nonce = random_b64(24)?;
        let code_verifier = random_b64(32)?;
        let code_challenge = base64url_sha256(&code_verifier);
        let expires_at = Utc::now() + Duration::minutes(10);

        sqlx::query(
            "INSERT INTO oidc_login_flow \
             (id, provider_id, state_hash, nonce, code_verifier, redirect_uri, expires_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(provider.id)
        .bind(hash_token(&state))
        .bind(&nonce)
        .bind(&code_verifier)
        .bind(&self.config.redirect_uri)
        .bind(expires_at)
        .execute(pool)
        .await?;

        let scopes = if provider.scopes.trim().is_empty() {
            self.config.scopes.join(" ")
        } else {
            provider.scopes.clone()
        };
        let mut url = Url::parse(&endpoints.authorization_endpoint)
            .map_err(|error| OidcError::Config(error.to_string()))?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &provider.client_id)
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .append_pair("scope", &scopes)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &code_challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.to_string())
    }

    async fn consume_flow(
        &self,
        pool: &PgPool,
        provider_id: Uuid,
        state: &str,
    ) -> Result<LoginFlowRow, OidcError> {
        let flow = sqlx::query_as::<_, LoginFlowRow>(
            "UPDATE oidc_login_flow SET consumed_at = now() \
             WHERE state_hash = $1 AND provider_id = $2 \
               AND consumed_at IS NULL AND expires_at > now() \
             RETURNING nonce, code_verifier, redirect_uri",
        )
        .bind(hash_token(state))
        .bind(provider_id)
        .fetch_optional(pool)
        .await?
        .ok_or(OidcError::InvalidFlow)?;
        Ok(flow)
    }

    /// Complete the callback: consume the flow, exchange the code, verify the
    /// ID Token, provision/bind the user and issue a session.
    pub async fn finish_login(
        &self,
        pool: &PgPool,
        slug: &str,
        code: &str,
        state: &str,
    ) -> Result<OidcLoginResult, OidcError> {
        if slug != self.config.slug {
            return Err(OidcError::ProviderNotFound);
        }
        let provider = fetch_provider(pool, slug).await?;
        if provider.issuer.trim_end_matches('/') != self.issuer() {
            return Err(OidcError::Config(
                "database provider issuer does not match runtime configuration".to_owned(),
            ));
        }
        let flow = self.consume_flow(pool, provider.id, state).await?;
        let endpoints = self.endpoints(false).await?;

        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", flow.redirect_uri.as_str()),
            ("client_id", provider.client_id.as_str()),
            ("code_verifier", flow.code_verifier.as_str()),
        ];
        if let Some(secret) = &self.config.client_secret {
            form.push(("client_secret", secret.as_str()));
        }
        let token_json = self
            .http_post_form_json(&endpoints.token_endpoint, &form)
            .await?;
        let token: TokenResponse = serde_json::from_value(token_json)
            .map_err(|error| OidcError::Http(format!("invalid token response: {error}")))?;
        let id_token = token
            .id_token
            .ok_or_else(|| OidcError::InvalidToken("token response has no id_token".to_owned()))?;

        let claims = self
            .verify_id_token(&provider, &id_token, &flow.nonce, &endpoints)
            .await?;
        let user = self.provision_user(pool, &provider, &claims).await?;
        let session = create_oidc_session(pool, user.id, self.config.session_ttl)
            .await
            .map_err(|error| match error {
                identity::IdentityError::Database(error) => OidcError::Database(error),
                other => OidcError::Session(other.to_string()),
            })?;

        let mut conn = pool.acquire().await?;
        audit::record(
            &mut conn,
            &AuditEntry::new("auth.oidc_login")
                .tenant(user.tenant_id)
                .actor(user.id)
                .target("session", session.session.id)
                .metadata(json!({ "provider": provider.slug, "issuer": provider.issuer })),
        )
        .await?;

        Ok(OidcLoginResult {
            user,
            session,
            redirect_to: self.config.web_base_url.clone(),
        })
    }

    async fn verify_id_token(
        &self,
        provider: &OidcProviderRow,
        token: &str,
        expected_nonce: &str,
        endpoints: &ResolvedEndpoints,
    ) -> Result<IdTokenClaims, OidcError> {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 3 {
            return Err(OidcError::InvalidToken(
                "compact JWT must have three segments".to_owned(),
            ));
        }
        let header_bytes = URL_SAFE_NO_PAD
            .decode(parts[0])
            .map_err(|_| OidcError::InvalidToken("invalid JWT header encoding".to_owned()))?;
        let payload_bytes = URL_SAFE_NO_PAD
            .decode(parts[1])
            .map_err(|_| OidcError::InvalidToken("invalid JWT payload encoding".to_owned()))?;
        let signature_bytes = URL_SAFE_NO_PAD
            .decode(parts[2])
            .map_err(|_| OidcError::InvalidToken("invalid JWT signature encoding".to_owned()))?;
        let header: JwtHeader = serde_json::from_slice(&header_bytes)
            .map_err(|error| OidcError::InvalidToken(format!("invalid JWT header: {error}")))?;
        let claims: IdTokenClaims = serde_json::from_slice(&payload_bytes)
            .map_err(|error| OidcError::InvalidToken(format!("invalid JWT payload: {error}")))?;

        let signing_input = format!("{}.{}", parts[0], parts[1]);
        let keys = self.fetch_jwks(&endpoints.jwks_uri, false).await?;
        let key = match select_jwk(&keys, &header) {
            Some(key) => key.clone(),
            None => {
                let refreshed = self.fetch_jwks(&endpoints.jwks_uri, true).await?;
                select_jwk(&refreshed, &header).cloned().ok_or_else(|| {
                    OidcError::InvalidToken(format!(
                        "no matching JWK for alg '{}' and kid '{}'",
                        header.alg,
                        header.kid.as_deref().unwrap_or("")
                    ))
                })?
            }
        };
        verify_jwk_signature(
            &key,
            &header.alg,
            signing_input.as_bytes(),
            &signature_bytes,
        )?;

        let expected_issuer = self.issuer();
        if !claims
            .iss
            .as_deref()
            .is_some_and(|iss| iss.trim_end_matches('/') == expected_issuer)
        {
            return Err(OidcError::InvalidToken(
                "issuer does not match configured provider".to_owned(),
            ));
        }
        let now = Utc::now().timestamp();
        let exp = claims
            .exp
            .ok_or_else(|| OidcError::InvalidToken("missing exp claim".to_owned()))?;
        if exp <= now - 60 {
            return Err(OidcError::InvalidToken("ID token has expired".to_owned()));
        }
        if claims.nbf.is_some_and(|nbf| nbf > now + 60) {
            return Err(OidcError::InvalidToken(
                "ID token is not valid yet".to_owned(),
            ));
        }
        if claims.iat.is_some_and(|iat| iat > now + 300) {
            return Err(OidcError::InvalidToken(
                "ID token issued-at is in the future".to_owned(),
            ));
        }
        if !audience_contains(&claims, &provider.client_id) {
            return Err(OidcError::InvalidToken(
                "audience does not include this client".to_owned(),
            ));
        }
        if claims.nonce.as_deref() != Some(expected_nonce) {
            return Err(OidcError::InvalidToken("nonce mismatch".to_owned()));
        }
        if claims
            .sub
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            return Err(OidcError::InvalidToken("missing sub claim".to_owned()));
        }
        Ok(claims)
    }

    async fn fetch_jwks(&self, jwks_uri: &str, force: bool) -> Result<Vec<Jwk>, OidcError> {
        if !force {
            let cached = self.jwks.read().await;
            if let Some(cache) = cached.as_ref()
                && cache.fetched_at.elapsed() < JWKS_CACHE_TTL
            {
                return Ok(cache.keys.clone());
            }
        }
        let value = self.http_get_json(jwks_uri).await?;
        let keys_value = value
            .get("keys")
            .and_then(Value::as_array)
            .ok_or_else(|| OidcError::Http("JWKS response has no 'keys' array".to_owned()))?;
        let mut keys = Vec::with_capacity(keys_value.len());
        for key in keys_value {
            if let Some(parsed) = parse_jwk(key) {
                keys.push(parsed);
            }
        }
        if keys.is_empty() {
            return Err(OidcError::Http("JWKS contains no usable keys".to_owned()));
        }
        *self.jwks.write().await = Some(CachedJwks {
            keys: keys.clone(),
            fetched_at: Instant::now(),
        });
        Ok(keys)
    }

    async fn provision_user(
        &self,
        pool: &PgPool,
        provider: &OidcProviderRow,
        claims: &IdTokenClaims,
    ) -> Result<User, OidcError> {
        let subject = claims
            .sub
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| OidcError::InvalidToken("missing sub claim".to_owned()))?;
        provision_oidc_identity(
            pool,
            provider.id,
            provider.tenant_id,
            &provider.issuer,
            subject,
            claims.email.as_deref(),
            claims.name.as_deref(),
            claims.preferred_username.as_deref(),
            provider.auto_provision,
        )
        .await
        .map_err(|error| match error {
            identity::IdentityError::Database(error) => OidcError::Database(error),
            identity::IdentityError::Forbidden => OidcError::Forbidden,
            other => OidcError::InvalidToken(other.to_string()),
        })
    }
}

fn parse_jwk(value: &Value) -> Option<Jwk> {
    let kty = value.get("kty")?.as_str()?.to_owned();
    let string_field = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
    Some(Jwk {
        kty,
        kid: string_field("kid"),
        alg: string_field("alg"),
        key_use: string_field("use"),
        n: string_field("n"),
        e: string_field("e"),
        crv: string_field("crv"),
        x: string_field("x"),
        y: string_field("y"),
    })
}

fn select_jwk<'a>(keys: &'a [Jwk], header: &JwtHeader) -> Option<&'a Jwk> {
    if let Some(kid) = &header.kid {
        return keys.iter().find(|key| {
            key.kid.as_deref() == Some(kid.as_str())
                && key.alg.as_deref().is_none_or(|alg| alg == header.alg)
        });
    }
    keys.iter().find(|key| {
        key.key_use.as_deref() != Some("enc")
            && key.alg.as_deref().is_none_or(|alg| alg == header.alg)
            && match header.alg.as_str() {
                "RS256" | "RS384" | "RS512" => key.kty == "RSA",
                "ES256" => key.kty == "EC" && key.crv.as_deref() == Some("P-256"),
                _ => false,
            }
    })
}

fn decode_jwk_component(value: Option<&str>, field: &str) -> Result<Vec<u8>, OidcError> {
    let value = value.ok_or_else(|| {
        OidcError::InvalidToken(format!("JWK is missing required '{field}' component"))
    })?;
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| OidcError::InvalidToken(format!("JWK '{field}' is not valid base64url")))
}

fn verify_jwk_signature(
    key: &Jwk,
    alg: &str,
    message: &[u8],
    signature: &[u8],
) -> Result<(), OidcError> {
    match alg {
        "RS256" | "RS384" | "RS512" => {
            if key.kty != "RSA" {
                return Err(OidcError::InvalidToken(
                    "RSA algorithm requires an RSA JWK".to_owned(),
                ));
            }
            let n = decode_jwk_component(key.n.as_deref(), "n")?;
            let e = decode_jwk_component(key.e.as_deref(), "e")?;
            let components = RsaPublicKeyComponents {
                n: n.as_slice(),
                e: e.as_slice(),
            };
            let parameters: &'static signature::RsaParameters = match alg {
                "RS256" => &signature::RSA_PKCS1_2048_8192_SHA256,
                "RS384" => &signature::RSA_PKCS1_2048_8192_SHA384,
                _ => &signature::RSA_PKCS1_2048_8192_SHA512,
            };
            components
                .verify(parameters, message, signature)
                .map_err(|_| OidcError::InvalidToken("JWT signature is invalid".to_owned()))
        }
        "ES256" => {
            if key.kty != "EC" || key.crv.as_deref() != Some("P-256") {
                return Err(OidcError::InvalidToken(
                    "ES256 requires an EC P-256 JWK".to_owned(),
                ));
            }
            let x = decode_jwk_component(key.x.as_deref(), "x")?;
            let y = decode_jwk_component(key.y.as_deref(), "y")?;
            if x.len() != 32 || y.len() != 32 {
                return Err(OidcError::InvalidToken(
                    "P-256 coordinates must be 32 bytes".to_owned(),
                ));
            }
            let mut point = Vec::with_capacity(65);
            point.push(0x04);
            point.extend_from_slice(&x);
            point.extend_from_slice(&y);
            UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                .verify(message, signature)
                .map_err(|_| OidcError::InvalidToken("JWT signature is invalid".to_owned()))
        }
        other => Err(OidcError::InvalidToken(format!(
            "unsupported ID token signing algorithm: {other}"
        ))),
    }
}

fn audience_contains(claims: &IdTokenClaims, client_id: &str) -> bool {
    let Some(audience) = &claims.aud else {
        return false;
    };
    let contains = match audience {
        Value::String(value) => value == client_id,
        Value::Array(values) => values.iter().any(|value| value.as_str() == Some(client_id)),
        _ => false,
    };
    if !contains {
        return false;
    }
    if let Some(values) = audience.as_array()
        && values.len() > 1
    {
        return claims.azp.as_deref() == Some(client_id);
    }
    true
}

/// Convenience wrapper for sharing the OIDC service in application state.
pub type SharedOidcService = Arc<OidcService>;
