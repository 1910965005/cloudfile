-- M11: public share security (password, limits, pinned version, access stats)
-- and lookup indexes for directory / member management.

ALTER TABLE share_link
    ADD COLUMN password_hash TEXT,
    ADD COLUMN max_downloads BIGINT CHECK (max_downloads IS NULL OR max_downloads >= 1),
    ADD COLUMN download_count BIGINT NOT NULL DEFAULT 0 CHECK (download_count >= 0),
    ADD COLUMN max_views BIGINT CHECK (max_views IS NULL OR max_views >= 1),
    ADD COLUMN view_count BIGINT NOT NULL DEFAULT 0 CHECK (view_count >= 0),
    ADD COLUMN pinned_version_id UUID REFERENCES file_version(id) ON DELETE SET NULL;

CREATE INDEX share_link_pinned_version_idx ON share_link (pinned_version_id)
    WHERE pinned_version_id IS NOT NULL AND revoked_at IS NULL;

CREATE TABLE share_access_session (
    id UUID PRIMARY KEY,
    share_link_id UUID NOT NULL REFERENCES share_link(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX share_access_session_link_idx
    ON share_access_session (share_link_id, expires_at);
CREATE INDEX share_access_session_expiry_idx
    ON share_access_session (expires_at);

CREATE INDEX app_user_tenant_active_name_idx
    ON app_user (tenant_id, lower(display_name))
    WHERE status = 'active';
CREATE INDEX node_grant_created_by_idx ON node_grant (tenant_id, created_by, created_at DESC);
