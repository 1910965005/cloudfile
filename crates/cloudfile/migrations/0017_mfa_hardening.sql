-- v0.5.0 M20 hardening: per-challenge failed-attempt tracking.

ALTER TABLE mfa_challenge
    ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0
        CHECK (failed_attempts >= 0),
    ADD COLUMN last_failed_at TIMESTAMPTZ;
