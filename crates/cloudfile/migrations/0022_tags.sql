-- F3-B: space-level tag dictionary and per-user personal tags.

CREATE TABLE tag (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID,
    owner_user_id UUID,
    name TEXT NOT NULL CHECK (
        length(trim(name)) BETWEEN 1 AND 64
        AND name !~ '[[:cntrl:]]'
    ),
    color TEXT CHECK (color IS NULL OR color ~ '^#[0-9a-fA-F]{6}$'),
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT tag_scope_consistent CHECK (
        (space_id IS NOT NULL AND owner_user_id IS NULL)
        OR (space_id IS NULL AND owner_user_id IS NOT NULL)
    ),
    CONSTRAINT tag_space_same_tenant
        FOREIGN KEY (tenant_id, space_id)
        REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT tag_owner_same_tenant
        FOREIGN KEY (tenant_id, owner_user_id)
        REFERENCES app_user (tenant_id, id) ON DELETE CASCADE,
    UNIQUE (tenant_id, id)
);

CREATE UNIQUE INDEX tag_space_name_idx
    ON tag (space_id, lower(name))
    WHERE space_id IS NOT NULL;
CREATE UNIQUE INDEX tag_personal_name_idx
    ON tag (owner_user_id, lower(name))
    WHERE owner_user_id IS NOT NULL;
CREATE INDEX tag_tenant_idx ON tag (tenant_id);

CREATE TABLE node_tag (
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    node_id UUID NOT NULL,
    tag_id UUID NOT NULL,
    assigned_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (node_id, tag_id),
    CONSTRAINT node_tag_node_same_tenant
        FOREIGN KEY (tenant_id, node_id)
        REFERENCES node (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT node_tag_tag_same_tenant
        FOREIGN KEY (tenant_id, tag_id)
        REFERENCES tag (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX node_tag_tag_idx ON node_tag (tag_id);
CREATE INDEX node_tag_tenant_node_idx ON node_tag (tenant_id, node_id);
