-- Stage 7: derived preview/thumbnail metadata and future pack index. Preview
-- bytes live in object storage; PostgreSQL is the source of truth for state,
-- authorization and pack offsets.

CREATE TABLE preview_pack (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    bucket TEXT NOT NULL CHECK (length(trim(bucket)) > 0),
    object_key TEXT NOT NULL CHECK (length(trim(object_key)) > 0),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'sealed')),
    size_bytes BIGINT NOT NULL DEFAULT 0 CHECK (size_bytes >= 0),
    checksum_algorithm TEXT,
    checksum_value TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    sealed_at TIMESTAMPTZ,
    UNIQUE (tenant_id, id),
    UNIQUE (bucket, object_key),
    CONSTRAINT preview_pack_sealed_consistent CHECK (
        (status = 'sealed' AND sealed_at IS NOT NULL)
        OR (status = 'open' AND sealed_at IS NULL)
    )
);

CREATE TABLE preview_asset (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    source_blob_id UUID NOT NULL,
    variant TEXT NOT NULL CHECK (variant IN ('sm', 'md')),
    spec_version INTEGER NOT NULL CHECK (spec_version > 0),
    generator_version INTEGER NOT NULL CHECK (generator_version > 0),
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'generating', 'ready', 'failed', 'stale')),
    content_type TEXT,
    width INTEGER CHECK (width IS NULL OR width > 0),
    height INTEGER CHECK (height IS NULL OR height > 0),
    byte_length BIGINT CHECK (byte_length IS NULL OR byte_length >= 0),
    checksum_algorithm TEXT,
    checksum_value TEXT,
    storage_bucket TEXT,
    storage_key TEXT,
    pack_id UUID,
    pack_offset BIGINT CHECK (pack_offset IS NULL OR pack_offset >= 0),
    pack_length BIGINT CHECK (pack_length IS NULL OR pack_length >= 0),
    error TEXT,
    revision INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    generated_at TIMESTAMPTZ,
    CONSTRAINT preview_asset_blob_same_tenant
        FOREIGN KEY (tenant_id, source_blob_id)
        REFERENCES blob (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT preview_asset_pack_same_tenant
        FOREIGN KEY (tenant_id, pack_id)
        REFERENCES preview_pack (tenant_id, id) ON DELETE SET NULL (pack_id),
    CONSTRAINT preview_asset_location_consistent CHECK (
        status <> 'ready'
        OR storage_key IS NOT NULL
        OR (pack_id IS NOT NULL AND pack_offset IS NOT NULL AND pack_length IS NOT NULL)
    ),
    UNIQUE (source_blob_id, variant, spec_version, generator_version),
    UNIQUE (tenant_id, id)
);

CREATE INDEX preview_asset_blob_idx ON preview_asset (source_blob_id);
CREATE INDEX preview_asset_status_idx ON preview_asset (status);
CREATE INDEX preview_asset_pack_idx ON preview_asset (pack_id) WHERE pack_id IS NOT NULL;
