//! End-to-end OIDC Authorization Code + PKCE test against an in-process fake
//! provider. The provider signs ES256 ID tokens with a freshly generated
//! P-256 key and enforces the PKCE code verifier, redirect URI, client
//! credentials, code and nonce.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use cloudfile::{
    identity::{AuthMethod, authenticate_session, bootstrap_local_admin},
    oidc::{OidcConfig, OidcError, OidcService, configure_provider},
    spaces::list_spaces,
};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use url::Url;

const CLIENT_ID: &str = "cloudfile-web";
const CLIENT_SECRET: &str = "fake-client-secret";
const REDIRECT_URI: &str = "http://127.0.0.1:5173/api/v1/auth/oidc/dex/callback";
const WEB_BASE_URL: &str = "http://127.0.0.1:5173";

#[derive(Clone)]
struct ExpectedToken {
    code: String,
    nonce: String,
    challenge: String,
    redirect_uri: String,
    client_id: String,
    sub: String,
    email: Option<String>,
    name: Option<String>,
}

struct FakeOidc {
    issuer: String,
    kid: String,
    pkcs8: Vec<u8>,
    x: String,
    y: String,
    expected: Mutex<Option<ExpectedToken>>,
    nonce_override: Mutex<Option<String>>,
    token_requests: Mutex<usize>,
}

async fn discovery(State(fake): State<Arc<FakeOidc>>) -> Json<Value> {
    Json(json!({
        "issuer": fake.issuer,
        "authorization_endpoint": format!("{}/authorize", fake.issuer),
        "token_endpoint": format!("{}/token", fake.issuer),
        "jwks_uri": format!("{}/jwks", fake.issuer),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["ES256"]
    }))
}

async fn jwks(State(fake): State<Arc<FakeOidc>>) -> Json<Value> {
    Json(json!({
        "keys": [{
            "kty": "EC",
            "crv": "P-256",
            "kid": fake.kid,
            "alg": "ES256",
            "use": "sig",
            "x": fake.x,
            "y": fake.y
        }]
    }))
}

fn sign_id_token(fake: &FakeOidc, claims: &Value) -> String {
    let rng = SystemRandom::new();
    let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &fake.pkcs8, &rng)
        .expect("fake key pair loads");
    let header = URL_SAFE_NO_PAD
        .encode(json!({ "alg": "ES256", "typ": "JWT", "kid": fake.kid }).to_string());
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    let signing_input = format!("{header}.{payload}");
    let signature = key_pair
        .sign(&rng, signing_input.as_bytes())
        .expect("signing succeeds");
    format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature.as_ref())
    )
}

async fn token(State(fake): State<Arc<FakeOidc>>, body: String) -> Response {
    *fake.token_requests.lock().expect("lock") += 1;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    let Some(expected) = fake.expected.lock().expect("lock").clone() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_request" })),
        )
            .into_response();
    };

    let verifier = form.get("code_verifier").map(String::as_str).unwrap_or("");
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let valid = form.get("grant_type").map(String::as_str) == Some("authorization_code")
        && form.get("code").map(String::as_str) == Some(expected.code.as_str())
        && form.get("redirect_uri").map(String::as_str) == Some(expected.redirect_uri.as_str())
        && form.get("client_id").map(String::as_str) == Some(expected.client_id.as_str())
        && form.get("client_secret").map(String::as_str) == Some(CLIENT_SECRET)
        && challenge == expected.challenge;
    if !valid {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant", "error_description": "PKCE or request mismatch" })),
        )
            .into_response();
    }

    let nonce = fake
        .nonce_override
        .lock()
        .expect("lock")
        .clone()
        .unwrap_or_else(|| expected.nonce.clone());
    let now = Utc::now().timestamp();
    let claims = json!({
        "iss": fake.issuer,
        "sub": expected.sub,
        "aud": expected.client_id,
        "exp": now + 600,
        "iat": now,
        "nonce": nonce,
        "email": expected.email,
        "name": expected.name,
        "preferred_username": expected.name
    });
    let id_token = sign_id_token(&fake, &claims);
    Json(json!({
        "access_token": "fake-access-token",
        "token_type": "Bearer",
        "expires_in": 600,
        "id_token": id_token
    }))
    .into_response()
}

async fn start_fake_provider() -> (Arc<FakeOidc>, String) {
    let rng = SystemRandom::new();
    let pkcs8 =
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).expect("generate key");
    let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
        .expect("load key");
    let public = key_pair.public_key().as_ref();
    assert_eq!(public.len(), 65);
    assert_eq!(public[0], 0x04);
    let x = URL_SAFE_NO_PAD.encode(&public[1..33]);
    let y = URL_SAFE_NO_PAD.encode(&public[33..65]);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake provider");
    let issuer = format!("http://{}", listener.local_addr().expect("local addr"));
    let fake = Arc::new(FakeOidc {
        issuer: issuer.clone(),
        kid: "test-key-1".to_owned(),
        pkcs8: pkcs8.as_ref().to_vec(),
        x,
        y,
        expected: Mutex::new(None),
        nonce_override: Mutex::new(None),
        token_requests: Mutex::new(0),
    });
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/token", post(token))
        .with_state(fake.clone());
    tokio::spawn(async move {
        axum::serve(listener, app)
            .await
            .expect("fake provider serves");
    });
    (fake, issuer)
}

fn config(issuer: String) -> OidcConfig {
    OidcConfig {
        slug: "dex".to_owned(),
        issuer,
        internal_base: None,
        client_id: CLIENT_ID.to_owned(),
        client_secret: Some(CLIENT_SECRET.to_owned()),
        redirect_uri: REDIRECT_URI.to_owned(),
        web_base_url: WEB_BASE_URL.to_owned(),
        scopes: vec![
            "openid".to_owned(),
            "profile".to_owned(),
            "email".to_owned(),
        ],
        tenant_slug: "default".to_owned(),
        auto_provision: true,
        session_ttl: Duration::hours(1),
    }
}

struct StartedLogin {
    state: String,
    nonce: String,
    challenge: String,
    redirect_uri: String,
    client_id: String,
}

async fn start_login(service: &OidcService, pool: &PgPool) -> StartedLogin {
    let url = service
        .start_login(pool, "dex")
        .await
        .expect("login starts");
    let parsed = Url::parse(&url).expect("authorization URL parses");
    assert_eq!(
        format!("{}{}", parsed.origin().ascii_serialization(), parsed.path()),
        format!("{}/authorize", service.config().issuer)
    );
    let query: HashMap<String, String> = parsed
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
    assert_eq!(
        query.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert_eq!(
        query.get("scope").map(String::as_str),
        Some("openid profile email")
    );
    assert_eq!(query.get("client_id").map(String::as_str), Some(CLIENT_ID));
    StartedLogin {
        state: query.get("state").expect("state present").clone(),
        nonce: query.get("nonce").expect("nonce present").clone(),
        challenge: query
            .get("code_challenge")
            .expect("PKCE challenge present")
            .clone(),
        redirect_uri: query
            .get("redirect_uri")
            .expect("redirect_uri present")
            .clone(),
        client_id: query.get("client_id").expect("client_id present").clone(),
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn oidc_pkce_login_projects_user_and_rejects_replay(pool: PgPool) {
    bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let (fake, issuer) = start_fake_provider().await;
    let oidc_config = config(issuer);
    let provider = configure_provider(&pool, &oidc_config)
        .await
        .expect("provider configures");
    assert_eq!(provider.slug, "dex");
    let service = OidcService::new(oidc_config).expect("service builds");

    let started = start_login(&service, &pool).await;
    *fake.expected.lock().expect("lock") = Some(ExpectedToken {
        code: "auth-code-1".to_owned(),
        nonce: started.nonce.clone(),
        challenge: started.challenge.clone(),
        redirect_uri: started.redirect_uri.clone(),
        client_id: started.client_id.clone(),
        sub: "dex-user-1".to_owned(),
        email: Some("admin@cloudfile.local".to_owned()),
        name: Some("Dex Admin".to_owned()),
    });

    let result = service
        .finish_login(&pool, "dex", "auth-code-1", &started.state)
        .await
        .expect("login completes");
    assert_eq!(result.user.display_name, "Dex Admin");
    assert_eq!(result.user.email.as_deref(), Some("admin@cloudfile.local"));
    assert!(!result.user.is_platform_admin);
    assert_eq!(result.redirect_to, WEB_BASE_URL);

    // The issued session authenticates as an OIDC browser session.
    let context = authenticate_session(&pool, &result.session.token)
        .await
        .expect("session lookup")
        .expect("session is valid");
    assert_eq!(context.method, AuthMethod::Oidc);
    assert_eq!(context.user.id, result.user.id);

    // Projection creates a personal space and an audit event.
    let spaces = list_spaces(&pool, result.user.id)
        .await
        .expect("spaces list");
    assert_eq!(spaces.len(), 1);
    assert!(spaces[0].0.is_personal());
    let audit_actions =
        sqlx::query_scalar::<_, String>("SELECT action FROM audit_log WHERE actor_user_id = $1")
            .bind(result.user.id)
            .fetch_all(&pool)
            .await
            .expect("audit events exist");
    assert!(
        audit_actions
            .iter()
            .any(|action| action == "user.oidc_provisioned")
    );
    assert!(
        audit_actions
            .iter()
            .any(|action| action == "auth.oidc_login")
    );
    let identity_issuer =
        sqlx::query_scalar::<_, String>("SELECT issuer FROM external_identity WHERE user_id = $1")
            .bind(result.user.id)
            .fetch_one(&pool)
            .await
            .expect("external identity exists");
    assert_eq!(identity_issuer, service.config().issuer.as_str());

    // Replaying a consumed state is rejected before any provider call.
    let requests_before = *fake.token_requests.lock().expect("lock");
    let replay = service
        .finish_login(&pool, "dex", "auth-code-1", &started.state)
        .await;
    assert!(matches!(replay, Err(OidcError::InvalidFlow)));
    assert_eq!(*fake.token_requests.lock().expect("lock"), requests_before);

    // Same email with a different subject creates a separate projection:
    // accounts are never merged by email.
    let second = start_login(&service, &pool).await;
    *fake.expected.lock().expect("lock") = Some(ExpectedToken {
        code: "auth-code-2".to_owned(),
        nonce: second.nonce.clone(),
        challenge: second.challenge.clone(),
        redirect_uri: second.redirect_uri.clone(),
        client_id: second.client_id.clone(),
        sub: "dex-user-2".to_owned(),
        email: Some("admin@cloudfile.local".to_owned()),
        name: Some("Second Identity".to_owned()),
    });
    let second_result = service
        .finish_login(&pool, "dex", "auth-code-2", &second.state)
        .await
        .expect("second login completes");
    assert_ne!(second_result.user.id, result.user.id);
    assert_eq!(second_result.user.email, result.user.email);
    let identity_count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM external_identity")
        .fetch_one(&pool)
        .await
        .expect("count identities");
    assert_eq!(identity_count, 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn oidc_rejects_bad_nonce_pkce_and_disabled_auto_provision(pool: PgPool) {
    bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let (fake, issuer) = start_fake_provider().await;
    let oidc_config = config(issuer);
    configure_provider(&pool, &oidc_config)
        .await
        .expect("provider configures");
    let service = OidcService::new(oidc_config).expect("service builds");

    // Wrong nonce: the token signature is valid but the ID token is rejected.
    let first = start_login(&service, &pool).await;
    *fake.expected.lock().expect("lock") = Some(ExpectedToken {
        code: "auth-code-bad-nonce".to_owned(),
        nonce: first.nonce.clone(),
        challenge: first.challenge.clone(),
        redirect_uri: first.redirect_uri.clone(),
        client_id: first.client_id.clone(),
        sub: "dex-user-bad-nonce".to_owned(),
        email: Some("bad@cloudfile.local".to_owned()),
        name: Some("Bad Nonce".to_owned()),
    });
    *fake.nonce_override.lock().expect("lock") = Some("wrong-nonce".to_owned());
    let result = service
        .finish_login(&pool, "dex", "auth-code-bad-nonce", &first.state)
        .await;
    assert!(matches!(result, Err(OidcError::InvalidToken(_))));
    *fake.nonce_override.lock().expect("lock") = None;

    // A mismatched PKCE verifier is rejected by the provider's token endpoint.
    let second = start_login(&service, &pool).await;
    *fake.expected.lock().expect("lock") = Some(ExpectedToken {
        code: "auth-code-bad-pkce".to_owned(),
        nonce: second.nonce.clone(),
        challenge: "definitely-not-the-verifier-challenge".to_owned(),
        redirect_uri: second.redirect_uri.clone(),
        client_id: second.client_id.clone(),
        sub: "dex-user-bad-pkce".to_owned(),
        email: Some("badpkce@cloudfile.local".to_owned()),
        name: Some("Bad PKCE".to_owned()),
    });
    let result = service
        .finish_login(&pool, "dex", "auth-code-bad-pkce", &second.state)
        .await;
    assert!(matches!(result, Err(OidcError::Http(_))));

    // No user was projected by the rejected attempts.
    let identity_count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM external_identity")
        .fetch_one(&pool)
        .await
        .expect("count identities");
    assert_eq!(identity_count, 0);

    // Disabling auto-provisioning blocks unknown subjects without creating a
    // user; existing local admin stays untouched.
    sqlx::query("UPDATE oidc_provider SET auto_provision = FALSE WHERE slug = 'dex'")
        .execute(&pool)
        .await
        .expect("update provider");
    let third = start_login(&service, &pool).await;
    *fake.expected.lock().expect("lock") = Some(ExpectedToken {
        code: "auth-code-blocked".to_owned(),
        nonce: third.nonce.clone(),
        challenge: third.challenge.clone(),
        redirect_uri: third.redirect_uri.clone(),
        client_id: third.client_id.clone(),
        sub: "dex-user-blocked".to_owned(),
        email: None,
        name: Some("Blocked".to_owned()),
    });
    let result = service
        .finish_login(&pool, "dex", "auth-code-blocked", &third.state)
        .await;
    assert!(matches!(result, Err(OidcError::Forbidden)));
    let identity_count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM external_identity")
        .fetch_one(&pool)
        .await
        .expect("count identities");
    assert_eq!(identity_count, 0);
}
