-- F3-A: permission enhancements.
-- Grants now support explicit deny and optional expiration. Existing grants
-- remain allow without expiry.

ALTER TABLE node_grant
    ADD COLUMN effect TEXT NOT NULL DEFAULT 'allow'
        CHECK (effect IN ('allow', 'deny')),
    ADD COLUMN expires_at TIMESTAMPTZ;

CREATE INDEX node_grant_lookup_idx
    ON node_grant (tenant_id, grantee_type, grantee_id, node_id);
CREATE INDEX node_grant_expiry_idx
    ON node_grant (expires_at)
    WHERE expires_at IS NOT NULL;
