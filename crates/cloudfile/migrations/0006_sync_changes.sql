-- Stage 10: persistent per-space change log and sync state for incremental
-- client synchronization, opaque cursors, generation checkpoints and SSE hints.

CREATE TABLE space_sync_state (
    space_id UUID PRIMARY KEY REFERENCES space(id) ON DELETE CASCADE,
    generation BIGINT NOT NULL DEFAULT 1 CHECK (generation > 0),
    base_seq BIGINT NOT NULL DEFAULT 0 CHECK (base_seq >= 0),
    last_seq BIGINT NOT NULL DEFAULT 0 CHECK (last_seq >= 0),
    pruned_through_seq BIGINT NOT NULL DEFAULT 0 CHECK (pruned_through_seq >= 0),
    snapshot_ready_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT space_sync_state_base_seq_order_check CHECK (base_seq <= last_seq),
    CONSTRAINT space_sync_state_pruned_seq_order_check CHECK (pruned_through_seq <= last_seq)
);

CREATE TABLE sync_change (
    space_id UUID NOT NULL,
    seq BIGINT NOT NULL CHECK (seq > 0),
    generation BIGINT NOT NULL CHECK (generation > 0),
    tenant_id UUID NOT NULL,
    node_type TEXT NOT NULL CHECK (node_type IN ('file', 'folder')),
    node_id UUID NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('upsert', 'delete')),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, seq),
    CONSTRAINT sync_change_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX sync_change_created_idx ON sync_change (created_at);
CREATE INDEX sync_change_generation_idx ON sync_change (space_id, generation, seq);
