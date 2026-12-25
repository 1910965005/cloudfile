-- v0.8 M10: file requests, search indexes, activity visibility and webhooks.

CREATE TABLE file_request (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    folder_id UUID NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    token_prefix TEXT NOT NULL,
    title TEXT NOT NULL CHECK (length(trim(title)) BETWEEN 1 AND 200),
    description TEXT NOT NULL DEFAULT '',
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    max_files INTEGER NOT NULL DEFAULT 100 CHECK (max_files > 0),
    max_total_bytes BIGINT NOT NULL DEFAULT 1073741824 CHECK (max_total_bytes > 0),
    max_file_bytes BIGINT NOT NULL DEFAULT 104857600 CHECK (max_file_bytes > 0),
    allowed_content_types TEXT[],
    uploaded_files INTEGER NOT NULL DEFAULT 0 CHECK (uploaded_files >= 0),
    uploaded_bytes BIGINT NOT NULL DEFAULT 0 CHECK (uploaded_bytes >= 0),
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ,
    CONSTRAINT file_request_space_fk
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT file_request_folder_fk
        FOREIGN KEY (tenant_id, space_id, folder_id)
        REFERENCES folder (tenant_id, space_id, id) ON DELETE CASCADE
);

CREATE INDEX file_request_space_idx ON file_request (tenant_id, space_id, created_at DESC);
CREATE INDEX file_request_folder_idx ON file_request (tenant_id, folder_id);

CREATE TABLE file_request_upload (
    upload_id UUID PRIMARY KEY REFERENCES upload_session(id) ON DELETE CASCADE,
    request_id UUID NOT NULL REFERENCES file_request(id) ON DELETE CASCADE,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    file_name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX file_request_upload_request_idx ON file_request_upload (request_id, created_at);

-- Prefix-friendly metadata search indexes (case-insensitive name matching).
CREATE INDEX file_search_name_idx ON file (tenant_id, space_id, lower(name));
CREATE INDEX folder_search_name_idx ON folder (tenant_id, space_id, lower(name));

CREATE TABLE webhook (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    url TEXT NOT NULL CHECK (length(url) BETWEEN 8 AND 2048),
    secret TEXT NOT NULL CHECK (length(secret) >= 8),
    events TEXT[] NOT NULL DEFAULT ARRAY['*']::text[],
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX webhook_tenant_idx ON webhook (tenant_id, enabled, created_at DESC);

CREATE TABLE webhook_delivery (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    webhook_id UUID NOT NULL REFERENCES webhook(id) ON DELETE CASCADE,
    event_id UUID NOT NULL,
    event_action TEXT NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'delivered', 'failed', 'dead')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_status_code INTEGER,
    last_error TEXT,
    next_attempt_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered_at TIMESTAMPTZ
);

CREATE INDEX webhook_delivery_webhook_idx
    ON webhook_delivery (webhook_id, created_at DESC);
CREATE INDEX webhook_delivery_status_idx
    ON webhook_delivery (status, created_at);
