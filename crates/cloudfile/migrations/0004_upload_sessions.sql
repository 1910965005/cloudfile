-- Stage 2: unified upload sessions (proxy mode first), per-space quota
-- reservation/settlement and inspectable quota ledger.

CREATE TABLE space_quota (
    space_id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    quota_bytes BIGINT NOT NULL CHECK (quota_bytes >= 0),
    used_bytes BIGINT NOT NULL DEFAULT 0 CHECK (used_bytes >= 0),
    reserved_bytes BIGINT NOT NULL DEFAULT 0 CHECK (reserved_bytes >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT space_quota_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE
);

CREATE TABLE upload_session (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    parent_id UUID,
    name TEXT NOT NULL CHECK (
        length(name) BETWEEN 1 AND 255 AND name !~ '[/\x00]' AND length(trim(name)) > 0
    ),
    content_type TEXT,
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    mode TEXT NOT NULL CHECK (mode IN ('proxy', 'direct')),
    requested_mode TEXT CHECK (requested_mode IS NULL OR requested_mode IN ('proxy', 'direct')),
    fallback_used BOOLEAN NOT NULL DEFAULT FALSE,
    status TEXT NOT NULL DEFAULT 'created'
        CHECK (status IN (
            'created', 'uploading', 'verifying', 'committed',
            'failed', 'aborted', 'expired'
        )),
    strategy TEXT NOT NULL CHECK (strategy IN ('single', 'multipart')),
    blob_id UUID NOT NULL,
    bucket TEXT NOT NULL CHECK (length(trim(bucket)) > 0),
    object_key TEXT NOT NULL CHECK (length(trim(object_key)) > 0),
    multipart_upload_id TEXT,
    part_size_bytes BIGINT NOT NULL CHECK (part_size_bytes >= 0),
    part_count INTEGER NOT NULL CHECK (part_count BETWEEN 0 AND 10000),
    checksum_algorithm TEXT NOT NULL CHECK (length(trim(checksum_algorithm)) > 0),
    expires_at TIMESTAMPTZ NOT NULL,
    idle_expires_at TIMESTAMPTZ NOT NULL,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    completed_at TIMESTAMPTZ,
    last_error TEXT,
    CONSTRAINT upload_session_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT upload_session_parent_same_space
        FOREIGN KEY (tenant_id, space_id, parent_id)
        REFERENCES folder (tenant_id, space_id, id) ON DELETE RESTRICT,
    CONSTRAINT upload_session_blob_same_tenant
        FOREIGN KEY (tenant_id, blob_id) REFERENCES blob (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT upload_session_strategy_consistent CHECK (
        (strategy = 'single' AND multipart_upload_id IS NULL AND part_count = 0)
        OR (
            strategy = 'multipart'
            AND multipart_upload_id IS NOT NULL
            AND part_count BETWEEN 1 AND 10000
            AND part_size_bytes >= 5242880
        )
    ),
    CONSTRAINT upload_session_expiry_order CHECK (
        expires_at > created_at AND idle_expires_at <= expires_at
    ),
    CONSTRAINT upload_session_completed_consistent CHECK (
        (status = 'committed' AND completed_at IS NOT NULL)
        OR (status <> 'committed')
    ),
    UNIQUE (tenant_id, id),
    UNIQUE (bucket, object_key)
);

CREATE INDEX upload_session_space_idx
    ON upload_session (tenant_id, space_id, created_at DESC);

CREATE INDEX upload_session_creator_idx
    ON upload_session (created_by, created_at DESC);

CREATE INDEX upload_session_active_expiry_idx
    ON upload_session (expires_at)
    WHERE status IN ('created', 'uploading', 'verifying');

CREATE TABLE quota_ledger (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    upload_session_id UUID,
    kind TEXT NOT NULL CHECK (kind IN ('reserve', 'settle', 'release')),
    delta_bytes BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT quota_ledger_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT quota_ledger_upload_same_tenant
        FOREIGN KEY (tenant_id, upload_session_id)
        REFERENCES upload_session (tenant_id, id) ON DELETE SET NULL (upload_session_id),
    CONSTRAINT quota_ledger_delta_sign CHECK (
        (kind IN ('reserve', 'settle') AND delta_bytes >= 0)
        OR (kind = 'release' AND delta_bytes <= 0)
    )
);

CREATE INDEX quota_ledger_space_time_idx
    ON quota_ledger (tenant_id, space_id, created_at DESC);
