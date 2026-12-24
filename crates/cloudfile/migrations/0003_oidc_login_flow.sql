-- Short-lived, single-use OIDC Authorization Code + PKCE transactions.
-- State is looked up by hash; the PKCE verifier and nonce live only for the
-- duration of the login flow and are consumed atomically at callback time.

CREATE TABLE oidc_login_flow (
    id UUID PRIMARY KEY,
    provider_id UUID NOT NULL REFERENCES oidc_provider(id) ON DELETE CASCADE,
    state_hash TEXT NOT NULL UNIQUE,
    nonce TEXT NOT NULL CHECK (length(nonce) > 0),
    code_verifier TEXT NOT NULL CHECK (length(code_verifier) >= 43),
    redirect_uri TEXT NOT NULL CHECK (length(trim(redirect_uri)) > 0),
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX oidc_login_flow_expiry_idx
    ON oidc_login_flow (expires_at)
    WHERE consumed_at IS NULL;
