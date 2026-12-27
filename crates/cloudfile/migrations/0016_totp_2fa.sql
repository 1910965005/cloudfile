-- v0.5.0 M20: TOTP two-factor authentication, recovery codes and MFA challenges.

CREATE TABLE user_totp (
    user_id UUID PRIMARY KEY REFERENCES app_user(id) ON DELETE CASCADE,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    secret_ciphertext TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    setup_started_at TIMESTAMPTZ,
    enabled_at TIMESTAMPTZ,
    last_used_step BIGINT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT user_totp_tenant_user_fk FOREIGN KEY (tenant_id, user_id)
        REFERENCES app_user (tenant_id, id) ON DELETE CASCADE
);

CREATE TABLE user_totp_recovery_code (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    code_hash TEXT NOT NULL,
    used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX user_totp_recovery_user_idx
    ON user_totp_recovery_code (user_id)
    WHERE used_at IS NULL;

CREATE TABLE mfa_challenge (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    auth_method TEXT NOT NULL CHECK (auth_method IN ('local_admin', 'oidc')),
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX mfa_challenge_user_idx ON mfa_challenge (user_id);
CREATE INDEX mfa_challenge_expiry_idx ON mfa_challenge (expires_at);
