-- WebDAV gateway (v0.8): persistent write locks shared by DAV processes.
-- Tokens are stored hashed; expired locks are ignored and lazily cleaned.

CREATE TABLE dav_lock (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL REFERENCES space(id) ON DELETE CASCADE,
    node_path TEXT NOT NULL,
    node_type TEXT NOT NULL DEFAULT 'unknown'
        CHECK (node_type IN ('file', 'folder', 'unknown')),
    node_id UUID,
    lock_token_hash TEXT NOT NULL UNIQUE,
    owner_user_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    owner_xml TEXT,
    scope TEXT NOT NULL CHECK (scope IN ('exclusive', 'shared')),
    depth TEXT NOT NULL CHECK (depth IN ('0', 'infinity')),
    timeout_seconds INTEGER NOT NULL CHECK (timeout_seconds > 0),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX dav_lock_space_path_idx ON dav_lock (space_id, node_path);
CREATE INDEX dav_lock_expires_idx ON dav_lock (space_id, expires_at);
