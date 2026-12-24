-- Stage 11: read-only public share links. Only a SHA-256 hash of the high-entropy
-- token is stored; plaintext is returned once at creation time.

CREATE TABLE share_link (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    node_type TEXT NOT NULL CHECK (node_type IN ('file', 'folder')),
    node_id UUID NOT NULL,
    token_hash TEXT NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    token_prefix TEXT NOT NULL CHECK (length(trim(token_prefix)) > 0),
    permission TEXT NOT NULL DEFAULT 'read' CHECK (permission IN ('read')),
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_accessed_at TIMESTAMPTZ
);

CREATE INDEX share_link_node_idx ON share_link (node_type, node_id)
    WHERE revoked_at IS NULL;
CREATE INDEX share_link_tenant_idx ON share_link (tenant_id, created_at DESC);
