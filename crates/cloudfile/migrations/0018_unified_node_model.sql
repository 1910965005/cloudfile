-- F2-A: unified canonical node model (expand/backfill transition step).
--
-- The single `node` table becomes the source of truth for file/folder metadata.
-- Legacy `file` and `folder` tables remain temporarily with bidirectional
-- synchronization triggers so intermediate F2 PRs keep main/CI green. The final
-- v0.6.0 contract migration (0020) removes the legacy tables and triggers.

CREATE TABLE node (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    parent_id UUID,
    parent_kind TEXT GENERATED ALWAYS AS ('folder') STORED,
    kind TEXT NOT NULL CHECK (kind IN ('file', 'folder')),
    name TEXT NOT NULL CHECK (
        length(name) BETWEEN 1 AND 255
        AND name !~ '[/\x00]'
        AND length(trim(name)) > 0
    ),
    size_bytes BIGINT CHECK (size_bytes IS NULL OR size_bytes >= 0),
    content_type TEXT,
    blob_id UUID,
    current_version_id UUID,
    current_version_no INTEGER,
    staging_job_id UUID,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at TIMESTAMPTZ,
    deleted_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    trash_batch UUID,
    CONSTRAINT node_kind_fields_check CHECK (
        (
            kind = 'file'
            AND size_bytes IS NOT NULL
            AND staging_job_id IS NULL
        )
        OR (
            kind = 'folder'
            AND size_bytes IS NULL
            AND content_type IS NULL
            AND blob_id IS NULL
            AND current_version_id IS NULL
            AND current_version_no IS NULL
        )
    ),
    CONSTRAINT node_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT node_blob_same_tenant
        FOREIGN KEY (tenant_id, blob_id) REFERENCES blob (tenant_id, id) ON DELETE SET NULL (blob_id),
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, space_id, id),
    UNIQUE (tenant_id, space_id, id, kind)
);

-- Preflight: legacy ids are independent UUID namespaces today. Refuse an
-- ambiguous overlap instead of silently merging unrelated rows.
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM folder f JOIN file fi ON fi.id = f.id
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: folder and file ids overlap';
    END IF;
    IF EXISTS (
        SELECT 1
        FROM (
            SELECT space_id, parent_id, lower(name) AS name_key
            FROM folder WHERE deleted_at IS NULL
            UNION ALL
            SELECT space_id, parent_id, lower(name) AS name_key
            FROM file WHERE deleted_at IS NULL
        ) names
        GROUP BY space_id, parent_id, name_key
        HAVING count(*) > 1
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: active file/folder name collision in the same directory; resolve duplicates before upgrading';
    END IF;
END
$$;

-- Backfill folders first, then files. Parent ids are folder ids, so both
-- parent and child rows exist once the folder insert completes.
INSERT INTO node (
    id, tenant_id, space_id, parent_id, kind, name,
    staging_job_id, created_by, created_at, updated_at,
    deleted_at, deleted_by, trash_batch
)
SELECT
    id, tenant_id, space_id, parent_id, 'folder', name,
    staging_job_id, created_by, created_at, updated_at,
    deleted_at, deleted_by, trash_batch
FROM folder;

INSERT INTO node (
    id, tenant_id, space_id, parent_id, kind, name,
    size_bytes, content_type, blob_id, current_version_id, current_version_no,
    created_by, created_at, updated_at, deleted_at, deleted_by, trash_batch
)
SELECT
    id, tenant_id, space_id, parent_id, 'file', name,
    size_bytes, content_type, blob_id, current_version_id, current_version_no,
    created_by, created_at, updated_at, deleted_at, deleted_by, trash_batch
FROM file;

-- Add the self-parent FK only after backfill so insertion order is simple.
ALTER TABLE node
    ADD CONSTRAINT node_parent_same_space_folder
    FOREIGN KEY (tenant_id, space_id, parent_id, parent_kind)
    REFERENCES node (tenant_id, space_id, id, kind) ON DELETE RESTRICT;

CREATE UNIQUE INDEX node_root_name_idx
    ON node (space_id, lower(name))
    WHERE parent_id IS NULL AND deleted_at IS NULL;
CREATE UNIQUE INDEX node_child_name_idx
    ON node (space_id, parent_id, lower(name))
    WHERE parent_id IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX node_space_parent_idx ON node (tenant_id, space_id, parent_id);
CREATE INDEX node_parent_idx ON node (parent_id) WHERE deleted_at IS NULL;
CREATE INDEX node_kind_space_idx ON node (kind, space_id) WHERE deleted_at IS NULL;
CREATE INDEX node_trash_batch_idx ON node (trash_batch) WHERE trash_batch IS NOT NULL;
CREATE INDEX node_deleted_at_idx ON node (deleted_at) WHERE deleted_at IS NOT NULL;
CREATE INDEX node_staging_job_idx ON node (staging_job_id) WHERE staging_job_id IS NOT NULL;
CREATE INDEX node_current_version_idx ON node (current_version_id)
    WHERE current_version_id IS NOT NULL;
CREATE INDEX node_name_trgm_idx ON node USING gin (lower(name) gin_trgm_ops)
    WHERE deleted_at IS NULL;

-- Temporary bidirectional synchronization. Old modules write file/folder;
-- new domain code writes node. The guard avoids trigger recursion.
CREATE OR REPLACE FUNCTION sync_node_from_folder() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF coalesce(current_setting('cloudfile.node_sync', true), '') = 'on' THEN
        IF TG_OP = 'DELETE' THEN RETURN OLD; ELSE RETURN NEW; END IF;
    END IF;
    IF TG_OP = 'DELETE' THEN
        DELETE FROM node WHERE id = OLD.id AND kind = 'folder';
        RETURN OLD;
    END IF;
    PERFORM set_config('cloudfile.node_sync', 'on', true);
    INSERT INTO node (
        id, tenant_id, space_id, parent_id, kind, name,
        size_bytes, content_type, blob_id, current_version_id, current_version_no,
        staging_job_id, created_by, created_at, updated_at,
        deleted_at, deleted_by, trash_batch
    ) VALUES (
        NEW.id, NEW.tenant_id, NEW.space_id, NEW.parent_id, 'folder', NEW.name,
        NULL, NULL, NULL, NULL, NULL,
        NEW.staging_job_id, NEW.created_by, NEW.created_at, NEW.updated_at,
        NEW.deleted_at, NEW.deleted_by, NEW.trash_batch
    )
    ON CONFLICT (id) DO UPDATE SET
        tenant_id = EXCLUDED.tenant_id,
        space_id = EXCLUDED.space_id,
        parent_id = EXCLUDED.parent_id,
        kind = 'folder',
        name = EXCLUDED.name,
        size_bytes = NULL,
        content_type = NULL,
        blob_id = NULL,
        current_version_id = NULL,
        current_version_no = NULL,
        staging_job_id = EXCLUDED.staging_job_id,
        created_by = EXCLUDED.created_by,
        created_at = EXCLUDED.created_at,
        updated_at = EXCLUDED.updated_at,
        deleted_at = EXCLUDED.deleted_at,
        deleted_by = EXCLUDED.deleted_by,
        trash_batch = EXCLUDED.trash_batch;
    PERFORM set_config('cloudfile.node_sync', 'off', true);
    RETURN NEW;
END
$$;

CREATE OR REPLACE FUNCTION sync_node_from_file() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF coalesce(current_setting('cloudfile.node_sync', true), '') = 'on' THEN
        IF TG_OP = 'DELETE' THEN RETURN OLD; ELSE RETURN NEW; END IF;
    END IF;
    IF TG_OP = 'DELETE' THEN
        DELETE FROM node WHERE id = OLD.id AND kind = 'file';
        RETURN OLD;
    END IF;
    PERFORM set_config('cloudfile.node_sync', 'on', true);
    INSERT INTO node (
        id, tenant_id, space_id, parent_id, kind, name,
        size_bytes, content_type, blob_id, current_version_id, current_version_no,
        staging_job_id, created_by, created_at, updated_at,
        deleted_at, deleted_by, trash_batch
    ) VALUES (
        NEW.id, NEW.tenant_id, NEW.space_id, NEW.parent_id, 'file', NEW.name,
        NEW.size_bytes, NEW.content_type, NEW.blob_id,
        NEW.current_version_id, NEW.current_version_no,
        NULL, NEW.created_by, NEW.created_at, NEW.updated_at,
        NEW.deleted_at, NEW.deleted_by, NEW.trash_batch
    )
    ON CONFLICT (id) DO UPDATE SET
        tenant_id = EXCLUDED.tenant_id,
        space_id = EXCLUDED.space_id,
        parent_id = EXCLUDED.parent_id,
        kind = 'file',
        name = EXCLUDED.name,
        size_bytes = EXCLUDED.size_bytes,
        content_type = EXCLUDED.content_type,
        blob_id = EXCLUDED.blob_id,
        current_version_id = EXCLUDED.current_version_id,
        current_version_no = EXCLUDED.current_version_no,
        staging_job_id = NULL,
        created_by = EXCLUDED.created_by,
        created_at = EXCLUDED.created_at,
        updated_at = EXCLUDED.updated_at,
        deleted_at = EXCLUDED.deleted_at,
        deleted_by = EXCLUDED.deleted_by,
        trash_batch = EXCLUDED.trash_batch;
    PERFORM set_config('cloudfile.node_sync', 'off', true);
    RETURN NEW;
END
$$;

CREATE OR REPLACE FUNCTION sync_legacy_from_node() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF coalesce(current_setting('cloudfile.node_sync', true), '') = 'on' THEN
        IF TG_OP = 'DELETE' THEN RETURN OLD; ELSE RETURN NEW; END IF;
    END IF;
    IF TG_OP = 'DELETE' THEN
        PERFORM set_config('cloudfile.node_sync', 'on', true);
        DELETE FROM file WHERE id = OLD.id;
        DELETE FROM folder WHERE id = OLD.id;
        PERFORM set_config('cloudfile.node_sync', 'off', true);
        RETURN OLD;
    END IF;
    PERFORM set_config('cloudfile.node_sync', 'on', true);
    IF NEW.kind = 'file' THEN
        DELETE FROM folder WHERE id = NEW.id;
        INSERT INTO file (
            id, tenant_id, space_id, parent_id, name,
            size_bytes, content_type, blob_id,
            created_by, created_at, updated_at,
            deleted_at, deleted_by, trash_batch,
            current_version_id, current_version_no
        ) VALUES (
            NEW.id, NEW.tenant_id, NEW.space_id, NEW.parent_id, NEW.name,
            NEW.size_bytes, NEW.content_type, NEW.blob_id,
            NEW.created_by, NEW.created_at, NEW.updated_at,
            NEW.deleted_at, NEW.deleted_by, NEW.trash_batch,
            NEW.current_version_id, NEW.current_version_no
        )
        ON CONFLICT (id) DO UPDATE SET
            tenant_id = EXCLUDED.tenant_id,
            space_id = EXCLUDED.space_id,
            parent_id = EXCLUDED.parent_id,
            name = EXCLUDED.name,
            size_bytes = EXCLUDED.size_bytes,
            content_type = EXCLUDED.content_type,
            blob_id = EXCLUDED.blob_id,
            created_by = EXCLUDED.created_by,
            created_at = EXCLUDED.created_at,
            updated_at = EXCLUDED.updated_at,
            deleted_at = EXCLUDED.deleted_at,
            deleted_by = EXCLUDED.deleted_by,
            trash_batch = EXCLUDED.trash_batch,
            current_version_id = EXCLUDED.current_version_id,
            current_version_no = EXCLUDED.current_version_no;
    ELSE
        DELETE FROM file WHERE id = NEW.id;
        INSERT INTO folder (
            id, tenant_id, space_id, parent_id, name,
            staging_job_id, created_by, created_at, updated_at,
            deleted_at, deleted_by, trash_batch
        ) VALUES (
            NEW.id, NEW.tenant_id, NEW.space_id, NEW.parent_id, NEW.name,
            NEW.staging_job_id, NEW.created_by, NEW.created_at, NEW.updated_at,
            NEW.deleted_at, NEW.deleted_by, NEW.trash_batch
        )
        ON CONFLICT (id) DO UPDATE SET
            tenant_id = EXCLUDED.tenant_id,
            space_id = EXCLUDED.space_id,
            parent_id = EXCLUDED.parent_id,
            name = EXCLUDED.name,
            staging_job_id = EXCLUDED.staging_job_id,
            created_by = EXCLUDED.created_by,
            created_at = EXCLUDED.created_at,
            updated_at = EXCLUDED.updated_at,
            deleted_at = EXCLUDED.deleted_at,
            deleted_by = EXCLUDED.deleted_by,
            trash_batch = EXCLUDED.trash_batch;
    END IF;
    PERFORM set_config('cloudfile.node_sync', 'off', true);
    RETURN NEW;
END
$$;

CREATE TRIGGER node_sync_folder_trigger
    AFTER INSERT OR UPDATE OR DELETE ON folder
    FOR EACH ROW EXECUTE FUNCTION sync_node_from_folder();
CREATE TRIGGER node_sync_file_trigger
    AFTER INSERT OR UPDATE OR DELETE ON file
    FOR EACH ROW EXECUTE FUNCTION sync_node_from_file();
CREATE TRIGGER node_sync_legacy_trigger
    AFTER INSERT OR UPDATE OR DELETE ON node
    FOR EACH ROW EXECUTE FUNCTION sync_legacy_from_node();
