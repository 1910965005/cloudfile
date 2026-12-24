-- D9 durable task queue: transactional enqueue, lease-based claim, retry and
-- terminal failure state. Business tables will join this schema in later
-- migrations.

CREATE TABLE task (
    id UUID PRIMARY KEY,
    kind TEXT NOT NULL,
    queue TEXT NOT NULL DEFAULT 'default',
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    reference_type TEXT,
    reference_id UUID,
    priority SMALLINT NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'available'
        CHECK (status IN ('available', 'leased', 'completed', 'dead', 'cancelled')),
    idempotency_key TEXT UNIQUE,
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    max_attempts INTEGER NOT NULL DEFAULT 8 CHECK (max_attempts > 0),
    available_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    leased_by TEXT,
    lease_expires_at TIMESTAMPTZ,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    completed_at TIMESTAMPTZ,
    CONSTRAINT task_lease_consistent CHECK (
        status <> 'leased' OR (leased_by IS NOT NULL AND lease_expires_at IS NOT NULL)
    ),
    CONSTRAINT task_attempts_within_limit CHECK (attempts <= max_attempts)
);

CREATE INDEX task_claim_idx
    ON task (queue, priority DESC, available_at, id)
    WHERE status = 'available';

CREATE INDEX task_lease_expiry_idx
    ON task (lease_expires_at)
    WHERE status = 'leased';

CREATE INDEX task_kind_status_idx
    ON task (kind, status);
