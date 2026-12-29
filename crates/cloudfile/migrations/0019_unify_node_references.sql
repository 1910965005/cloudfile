-- F2-C: unify all node references on node.id and remove polymorphic node_type
-- columns from active domain tables. Historical sync/trash/copy audit rows keep
-- kind metadata but intentionally do not carry hard foreign keys so tombstones
-- and completed jobs survive permanent purge.

-- Preflight all active references before changing any schema. Abort with a
-- descriptive error rather than silently dropping/mis-associating data.
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM node_grant g
        LEFT JOIN node n ON n.id = g.node_id AND n.tenant_id = g.tenant_id
        WHERE n.id IS NULL OR n.kind <> g.node_type
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: node_grant has missing, cross-tenant or kind-mismatched node reference';
    END IF;

    IF EXISTS (
        SELECT 1 FROM share_link s
        LEFT JOIN node n ON n.id = s.node_id AND n.tenant_id = s.tenant_id
        WHERE n.id IS NULL OR n.kind <> s.node_type
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: share_link has missing, cross-tenant or kind-mismatched node reference';
    END IF;

    IF EXISTS (
        SELECT 1 FROM dav_lock d
        LEFT JOIN node n ON n.id = d.node_id AND n.tenant_id = d.tenant_id
        WHERE (d.node_type = 'unknown' AND d.node_id IS NOT NULL)
           OR (d.node_type <> 'unknown' AND (
               n.id IS NULL OR n.kind <> d.node_type
               OR (d.space_id IS NOT NULL AND n.space_id <> d.space_id)
           ))
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: dav_lock has missing, cross-tenant, space-mismatched or kind-mismatched node reference';
    END IF;

    IF EXISTS (
        SELECT 1 FROM file_version v
        LEFT JOIN node n ON n.id = v.file_id AND n.tenant_id = v.tenant_id
        WHERE n.id IS NULL OR n.kind <> 'file'
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: file_version references a missing, cross-tenant or non-file node';
    END IF;

    IF EXISTS (
        SELECT 1 FROM upload_version_target t
        LEFT JOIN node n ON n.id = t.file_id AND n.tenant_id = t.tenant_id
        WHERE n.id IS NULL OR n.kind <> 'file'
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: upload_version_target references a missing, cross-tenant or non-file node';
    END IF;

    IF EXISTS (
        SELECT 1 FROM file_request r
        LEFT JOIN node n ON n.id = r.folder_id AND n.tenant_id = r.tenant_id AND n.space_id = r.space_id
        WHERE n.id IS NULL OR n.kind <> 'folder'
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: file_request references a missing, cross-tenant, space-mismatched or non-folder node';
    END IF;

    IF EXISTS (
        SELECT 1 FROM upload_session u
        LEFT JOIN node n ON n.id = u.parent_id AND n.tenant_id = u.tenant_id AND n.space_id = u.space_id
        WHERE u.parent_id IS NOT NULL AND (n.id IS NULL OR n.kind <> 'folder')
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: upload_session references a missing, cross-tenant, space-mismatched or non-folder parent node';
    END IF;

    IF EXISTS (
        SELECT 1 FROM copy_job c
        LEFT JOIN node s ON s.id = c.source_folder_id AND s.tenant_id = c.tenant_id
        LEFT JOIN node t ON t.id = c.staging_folder_id AND t.tenant_id = c.tenant_id
        LEFT JOIN node p ON p.id = c.target_parent_id AND p.tenant_id = c.tenant_id AND p.space_id = c.target_space_id
        LEFT JOIN node o ON o.id = c.target_node_id AND o.tenant_id = c.tenant_id
        WHERE (s.id IS NOT NULL AND s.kind <> 'folder')
           OR (t.id IS NOT NULL AND t.kind <> 'folder')
           OR (p.id IS NOT NULL AND p.kind <> 'folder')
           OR (o.id IS NOT NULL AND o.kind <> 'folder')
           OR (c.staging_folder_id IS NOT NULL AND t.id IS NULL)
    ) THEN
        RAISE EXCEPTION 'unified node migration blocked: copy_job has a kind-mismatched or cross-tenant node reference';
    END IF;
END
$$;

-- Shared parent kind for node self-referential foreign keys.
ALTER TABLE node
    ADD CONSTRAINT node_tenant_id_kind_key UNIQUE (tenant_id, id, kind);

-- node_grant: drop polymorphic type, keep one FK to canonical node.
ALTER TABLE node_grant
    DROP CONSTRAINT node_grant_node_type_node_id_grantee_type_grantee_id_key;
ALTER TABLE node_grant DROP COLUMN node_type;
ALTER TABLE node_grant
    ADD CONSTRAINT node_grant_node_id_key UNIQUE (node_id, grantee_type, grantee_id),
    ADD CONSTRAINT node_grant_node_same_tenant
        FOREIGN KEY (tenant_id, node_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE;

-- share_link: node kind is derived from node.kind; active links cascade away
-- when a node is permanently purged.
ALTER TABLE share_link DROP COLUMN node_type;
ALTER TABLE share_link
    ADD CONSTRAINT share_link_node_same_tenant
        FOREIGN KEY (tenant_id, node_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE;
DROP INDEX IF EXISTS share_link_node_idx;
CREATE INDEX share_link_node_idx ON share_link (node_id) WHERE revoked_at IS NULL;

-- file_version: only file nodes may own versions.
ALTER TABLE file_version DROP CONSTRAINT file_version_file_same_tenant;
ALTER TABLE file_version RENAME COLUMN file_id TO node_id;
ALTER TABLE file_version
    ADD COLUMN node_kind TEXT GENERATED ALWAYS AS (
        CASE WHEN node_id IS NULL THEN NULL ELSE 'file' END
    ) STORED,
    ADD CONSTRAINT file_version_node_same_tenant
        FOREIGN KEY (tenant_id, node_id, node_kind)
        REFERENCES node (tenant_id, id, kind) ON DELETE CASCADE;
ALTER INDEX file_version_file_idx RENAME TO file_version_node_idx;

-- upload_version_target: only file nodes may be upload targets.
ALTER TABLE upload_version_target DROP CONSTRAINT upload_version_target_file_same_tenant;
ALTER TABLE upload_version_target RENAME COLUMN file_id TO node_id;
ALTER TABLE upload_version_target
    ADD COLUMN node_kind TEXT GENERATED ALWAYS AS (
        CASE WHEN node_id IS NULL THEN NULL ELSE 'file' END
    ) STORED,
    ADD CONSTRAINT upload_version_target_node_same_tenant
        FOREIGN KEY (tenant_id, node_id, node_kind)
        REFERENCES node (tenant_id, id, kind) ON DELETE CASCADE;

-- upload_session parent points at a folder node; purging the folder detaches
-- sessions while preserving upload history. ON DELETE SET NULL cannot include
-- generated columns, so a trigger enforces the folder kind.
ALTER TABLE upload_session DROP CONSTRAINT upload_session_parent_same_space;
ALTER TABLE upload_session
    ADD CONSTRAINT upload_session_parent_same_space
        FOREIGN KEY (tenant_id, space_id, parent_id)
        REFERENCES node (tenant_id, space_id, id) ON DELETE SET NULL (parent_id);

CREATE OR REPLACE FUNCTION validate_upload_session_parent_kind() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.parent_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM node
        WHERE id = NEW.parent_id AND tenant_id = NEW.tenant_id
          AND space_id = NEW.space_id AND kind = 'folder'
    ) THEN
        RAISE EXCEPTION 'upload_session parent must reference a folder node';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER upload_session_parent_kind_trigger
    BEFORE INSERT OR UPDATE OF parent_id, tenant_id, space_id ON upload_session
    FOR EACH ROW EXECUTE FUNCTION validate_upload_session_parent_kind();

-- file_request targets a folder node. Purging the folder revokes the request
-- in application code and detaches the node reference without deleting history.
ALTER TABLE file_request DROP CONSTRAINT file_request_folder_fk;
ALTER TABLE file_request ALTER COLUMN folder_id DROP NOT NULL;
ALTER TABLE file_request RENAME COLUMN folder_id TO node_id;
ALTER TABLE file_request
    ADD CONSTRAINT file_request_node_same_tenant
        FOREIGN KEY (tenant_id, space_id, node_id)
        REFERENCES node (tenant_id, space_id, id) ON DELETE SET NULL (node_id);

CREATE OR REPLACE FUNCTION validate_file_request_node_kind() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.node_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM node
        WHERE id = NEW.node_id AND tenant_id = NEW.tenant_id
          AND space_id = NEW.space_id AND kind = 'folder'
    ) THEN
        RAISE EXCEPTION 'file_request node must reference a folder node';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER file_request_node_kind_trigger
    BEFORE INSERT OR UPDATE OF node_id, tenant_id, space_id ON file_request
    FOR EACH ROW EXECUTE FUNCTION validate_file_request_node_kind();
ALTER INDEX file_request_folder_idx RENAME TO file_request_node_idx;

-- copy_job references are historical and intentionally unconstrained; rename
-- columns to node terminology.
ALTER TABLE copy_job RENAME COLUMN source_folder_id TO source_node_id;
ALTER TABLE copy_job RENAME COLUMN staging_folder_id TO staging_node_id;

-- dav_lock: known-node locks cascade on purge; path-only locks keep NULL node.
ALTER TABLE dav_lock DROP COLUMN node_type;
ALTER TABLE dav_lock
    ADD CONSTRAINT dav_lock_node_same_tenant
        FOREIGN KEY (tenant_id, node_id) REFERENCES node (tenant_id, id) ON DELETE CASCADE;

-- Event/audit history keeps kind for tombstones after node purge.
ALTER TABLE sync_change RENAME COLUMN node_type TO kind;
ALTER TABLE trash_batch_item RENAME COLUMN node_type TO kind;
