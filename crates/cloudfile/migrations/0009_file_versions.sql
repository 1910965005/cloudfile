-- Stage 11: file version history. Every file has at least version 1; the file
-- row keeps the current blob/version pointers for fast read paths.

ALTER TABLE file
    ADD CONSTRAINT file_tenant_id_unique UNIQUE (tenant_id, id);

CREATE TABLE file_version (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    file_id UUID NOT NULL,
    version_no INTEGER NOT NULL CHECK (version_no > 0),
    blob_id UUID,
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    content_type TEXT,
    checksum_algorithm TEXT,
    checksum_value TEXT,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    source TEXT NOT NULL DEFAULT 'upload'
        CHECK (source IN ('upload', 'restore', 'import')),
    restored_from_version_id UUID,
    is_pinned BOOLEAN NOT NULL DEFAULT FALSE,
    label TEXT,
    CONSTRAINT file_version_file_same_tenant
        FOREIGN KEY (tenant_id, file_id) REFERENCES file (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT file_version_blob_same_tenant
        FOREIGN KEY (tenant_id, blob_id) REFERENCES blob (tenant_id, id) ON DELETE SET NULL (blob_id),
    UNIQUE (tenant_id, file_id, version_no),
    UNIQUE (tenant_id, id)
);

CREATE INDEX file_version_file_idx ON file_version (tenant_id, file_id, version_no DESC);
CREATE INDEX file_version_blob_idx ON file_version (blob_id) WHERE blob_id IS NOT NULL;
CREATE INDEX file_version_created_idx ON file_version (tenant_id, created_at);

ALTER TABLE file
    ADD COLUMN current_version_id UUID,
    ADD COLUMN current_version_no INTEGER;
CREATE INDEX file_current_version_idx ON file (current_version_id)
    WHERE current_version_id IS NOT NULL;

CREATE TABLE upload_version_target (
    upload_id UUID PRIMARY KEY REFERENCES upload_session(id) ON DELETE CASCADE,
    tenant_id UUID NOT NULL,
    file_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT upload_version_target_file_same_tenant
        FOREIGN KEY (tenant_id, file_id) REFERENCES file (tenant_id, id) ON DELETE CASCADE
);

-- Backfill version 1 for existing files (idempotent).
INSERT INTO file_version
    (id, tenant_id, file_id, version_no, blob_id, size_bytes, content_type,
     checksum_algorithm, checksum_value, created_by, created_at, source)
SELECT gen_random_uuid(), f.tenant_id, f.id, 1, f.blob_id, f.size_bytes,
       COALESCE(f.content_type, b.content_type),
       b.checksum_algorithm, b.checksum_value, f.created_by, f.created_at, 'upload'
FROM file f
LEFT JOIN blob b ON b.tenant_id = f.tenant_id AND b.id = f.blob_id
WHERE NOT EXISTS (
    SELECT 1 FROM file_version v WHERE v.file_id = f.id AND v.version_no = 1
);

UPDATE file f
SET current_version_id = v.id,
    current_version_no = 1
FROM file_version v
WHERE v.tenant_id = f.tenant_id
  AND v.file_id = f.id
  AND v.version_no = 1
  AND f.current_version_id IS NULL;
