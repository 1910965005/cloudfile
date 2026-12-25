-- v0.8 M9: asynchronous folder copy jobs, recycle-bin batches and staging
-- visibility for copy targets. Quota ledger reuses reserve/settle/release
-- kinds with upload_session_id NULL for copy jobs.

ALTER TABLE folder ADD COLUMN staging_job_id UUID;
CREATE INDEX folder_staging_job_idx ON folder (staging_job_id)
    WHERE staging_job_id IS NOT NULL;

CREATE TABLE copy_job (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    target_space_id UUID NOT NULL,
    source_folder_id UUID NOT NULL,
    target_parent_id UUID,
    target_name TEXT NOT NULL CHECK (
        length(target_name) BETWEEN 1 AND 255 AND length(trim(target_name)) > 0
    ),
    conflict_policy TEXT NOT NULL DEFAULT 'fail'
        CHECK (conflict_policy IN ('fail', 'rename')),
    staging_folder_id UUID,
    target_node_id UUID,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'running', 'succeeded', 'failed', 'cancelled', 'cleaning')),
    total_files BIGINT NOT NULL DEFAULT 0 CHECK (total_files >= 0),
    total_bytes BIGINT NOT NULL DEFAULT 0 CHECK (total_bytes >= 0),
    copied_files BIGINT NOT NULL DEFAULT 0 CHECK (copied_files >= 0),
    copied_bytes BIGINT NOT NULL DEFAULT 0 CHECK (copied_bytes >= 0),
    quota_reserved_bytes BIGINT NOT NULL DEFAULT 0 CHECK (quota_reserved_bytes >= 0),
    error TEXT,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    CONSTRAINT copy_job_source_space_fk
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT copy_job_target_space_fk
        FOREIGN KEY (tenant_id, target_space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX copy_job_actor_idx ON copy_job (tenant_id, created_by, created_at DESC);
CREATE INDEX copy_job_status_idx ON copy_job (status, created_at);

CREATE TABLE trash_batch (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    actor_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('purge', 'restore', 'clear')),
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'running', 'succeeded', 'partial', 'failed', 'cancelled')),
    total INTEGER NOT NULL DEFAULT 0 CHECK (total >= 0),
    processed INTEGER NOT NULL DEFAULT 0 CHECK (processed >= 0),
    succeeded INTEGER NOT NULL DEFAULT 0 CHECK (succeeded >= 0),
    failed INTEGER NOT NULL DEFAULT 0 CHECK (failed >= 0),
    released_bytes BIGINT NOT NULL DEFAULT 0 CHECK (released_bytes >= 0),
    error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ
);

CREATE INDEX trash_batch_actor_idx ON trash_batch (actor_id, created_at DESC);

CREATE TABLE trash_batch_item (
    batch_id UUID NOT NULL REFERENCES trash_batch(id) ON DELETE CASCADE,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    node_type TEXT NOT NULL CHECK (node_type IN ('file', 'folder')),
    node_id UUID NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'running', 'succeeded', 'failed', 'skipped')),
    error TEXT,
    released_bytes BIGINT NOT NULL DEFAULT 0 CHECK (released_bytes >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (batch_id, position)
);
