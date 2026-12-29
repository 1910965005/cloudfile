-- F3-E: unified search indexes for tag names, comment bodies and tag filters.

CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE INDEX tag_name_trgm_idx ON tag USING gin (lower(name) gin_trgm_ops);
CREATE INDEX node_comment_body_trgm_idx
    ON node_comment USING gin (lower(body) gin_trgm_ops);
CREATE INDEX node_tag_tenant_tag_node_idx
    ON node_tag (tenant_id, tag_id, node_id);
CREATE INDEX node_search_updated_idx
    ON node (tenant_id, updated_at DESC, id DESC)
    WHERE deleted_at IS NULL;
