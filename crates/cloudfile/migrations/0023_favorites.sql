-- F3-C: personal favorites for active file/folder nodes.

CREATE TABLE favorite (
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    user_id UUID NOT NULL,
    node_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, node_id),
    CONSTRAINT favorite_user_same_tenant
        FOREIGN KEY (tenant_id, user_id)
        REFERENCES app_user (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT favorite_node_same_tenant
        FOREIGN KEY (tenant_id, node_id)
        REFERENCES node (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX favorite_user_created_idx
    ON favorite (tenant_id, user_id, created_at DESC, node_id DESC);
CREATE INDEX favorite_node_idx ON favorite (tenant_id, node_id);
