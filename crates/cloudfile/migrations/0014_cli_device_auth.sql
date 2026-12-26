-- CLI device authorization flow (RFC 8628) for `cloudfile-cli login`.
-- Only hashes of device_code/user_code are persisted; plaintext is returned
-- exactly once by the API.

CREATE TABLE cli_device_auth (
    id UUID PRIMARY KEY,
    device_code_hash TEXT NOT NULL UNIQUE,
    user_code_hash TEXT NOT NULL UNIQUE,
    client_name TEXT NOT NULL CHECK (length(trim(client_name)) BETWEEN 1 AND 128),
    scopes TEXT[] NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'denied', 'consumed')),
    user_id UUID REFERENCES app_user(id) ON DELETE CASCADE,
    interval_seconds INTEGER NOT NULL CHECK (interval_seconds BETWEEN 1 AND 60),
    last_polled_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ NOT NULL,
    decided_at TIMESTAMPTZ,
    consumed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX cli_device_auth_user_idx ON cli_device_auth (user_id)
    WHERE user_id IS NOT NULL;
CREATE INDEX cli_device_auth_expiry_idx ON cli_device_auth (expires_at);
