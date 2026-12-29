-- F3-D: flat hard-deleted comments on file/folder nodes.

CREATE TABLE node_comment (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    node_id UUID NOT NULL,
    author_id UUID NOT NULL,
    body TEXT NOT NULL CHECK (
        length(btrim(body)) BETWEEN 1 AND 4000
        AND position(chr(0) in body) = 0
    ),
    edited_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT node_comment_node_same_tenant
        FOREIGN KEY (tenant_id, node_id)
        REFERENCES node (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT node_comment_author_same_tenant
        FOREIGN KEY (tenant_id, author_id)
        REFERENCES app_user (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX node_comment_node_created_idx
    ON node_comment (tenant_id, node_id, created_at ASC, id ASC);
CREATE INDEX node_comment_author_idx ON node_comment (tenant_id, author_id);
