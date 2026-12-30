-- Upload control-plane/data-plane separation, CAS/lease fields and preview
-- pack claim fields. Released migrations 0001-0027 remain untouched.

ALTER TABLE upload_session
    DROP CONSTRAINT upload_session_status_check;
ALTER TABLE upload_session
    ADD CONSTRAINT upload_session_status_check
    CHECK (status IN (
        'preparing', 'created', 'uploading', 'verifying', 'committing',
        'committed', 'failed', 'aborted', 'expired'
    ));

ALTER TABLE upload_session
    ADD COLUMN control_token UUID,
    ADD COLUMN control_lease_expires_at TIMESTAMPTZ,
    ADD COLUMN control_started_at TIMESTAMPTZ;

ALTER TABLE upload_session
    DROP CONSTRAINT upload_session_strategy_consistent;
ALTER TABLE upload_session
    ADD CONSTRAINT upload_session_strategy_consistent CHECK (
        (strategy = 'single' AND multipart_upload_id IS NULL AND part_count = 0)
        OR (
            strategy = 'multipart'
            AND part_count BETWEEN 1 AND 10000
            AND part_size_bytes >= 5242880
            AND (
                (status = 'preparing' AND multipart_upload_id IS NULL)
                OR (
                    status IN ('failed', 'aborted', 'expired')
                    AND multipart_upload_id IS NULL
                )
                OR (status <> 'preparing' AND multipart_upload_id IS NOT NULL)
            )
        )
    );

ALTER TABLE upload_session
    ADD CONSTRAINT upload_session_control_lease_consistent CHECK (
        (control_token IS NULL AND control_lease_expires_at IS NULL)
        OR (control_token IS NOT NULL AND control_lease_expires_at IS NOT NULL)
    );

CREATE INDEX upload_session_control_lease_idx
    ON upload_session (control_lease_expires_at)
    WHERE control_token IS NOT NULL;

ALTER TABLE preview_asset
    ADD COLUMN pack_claim_token UUID,
    ADD COLUMN pack_claim_lease_expires_at TIMESTAMPTZ;

ALTER TABLE preview_asset
    ADD CONSTRAINT preview_asset_pack_claim_consistent CHECK (
        (pack_claim_token IS NULL AND pack_claim_lease_expires_at IS NULL)
        OR (pack_claim_token IS NOT NULL AND pack_claim_lease_expires_at IS NOT NULL)
    );

CREATE INDEX preview_asset_pack_claim_lease_idx
    ON preview_asset (pack_claim_lease_expires_at)
    WHERE pack_claim_token IS NOT NULL;

ALTER TABLE preview_pack
    ADD COLUMN claim_token UUID,
    ADD COLUMN claim_lease_expires_at TIMESTAMPTZ;

ALTER TABLE preview_pack
    ADD CONSTRAINT preview_pack_claim_consistent CHECK (
        (claim_token IS NULL AND claim_lease_expires_at IS NULL)
        OR (claim_token IS NOT NULL AND claim_lease_expires_at IS NOT NULL)
    );

CREATE INDEX preview_pack_claim_lease_idx
    ON preview_pack (claim_lease_expires_at)
    WHERE claim_token IS NOT NULL;
