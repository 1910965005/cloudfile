use cloudfile::integrity::{Severity, check_database};
use sqlx::PgPool;

const CURRENT_SEED: &str = include_str!("fixtures/current_seed.sql");

const CORRUPT_SEED: &str = r#"
SET session_replication_role = replica;
UPDATE share_link
SET node_id = '019b0000-0000-7000-8000-000000000999',
    pinned_version_id = '019b0000-0000-7000-8000-000000000072'
WHERE id = '019b0000-0000-7000-8000-000000000081';

UPDATE node_grant
SET node_id = '019b0000-0000-7000-8000-000000000999'
WHERE id = '019b0000-0000-7000-8000-000000000083';

UPDATE dav_lock
SET node_id = '019b0000-0000-7000-8000-000000000999'
WHERE id = '019b0000-0000-7000-8000-000000000097';
SET session_replication_role = origin;

UPDATE node
SET current_version_id = '019b0000-0000-7000-8000-000000000999'
WHERE id = '019b0000-0000-7000-8000-000000000061';

UPDATE blob
SET status = 'deleted'
WHERE id = '019b0000-0000-7000-8000-000000000051';

UPDATE space_quota
SET used_bytes = 18, reserved_bytes = 1
WHERE space_id = '019b0000-0000-7000-8000-000000000031';

UPDATE upload_session
SET created_at = now() - interval '2 hours',
    expires_at = now() - interval '1 hour',
    idle_expires_at = now() - interval '1 hour'
WHERE id = '019b0000-0000-7000-8000-000000000091';

UPDATE task
SET status = 'leased',
    leased_by = 'integrity-test',
    lease_expires_at = now() - interval '1 minute'
WHERE id = '019b0000-0000-7000-8000-000000000084';

INSERT INTO sync_change
  (space_id, seq, generation, tenant_id, kind, node_id, operation, payload)
VALUES
  ('019b0000-0000-7000-8000-000000000031', 2, 1,
   '019b0000-0000-7000-8000-000000000001', 'file',
   '019b0000-0000-7000-8000-000000000061', 'upsert', '{}');

UPDATE webhook_delivery
SET status = 'delivered', delivered_at = NULL
WHERE id = '019b0000-0000-7000-8000-000000000086';

UPDATE mfa_challenge
SET expires_at = now() - interval '1 minute'
WHERE id = '019b0000-0000-7000-8000-000000000104';

INSERT INTO blob
  (id, tenant_id, bucket, object_key, size_bytes, content_type, status, created_by)
VALUES
  ('019b0000-0000-7000-8000-000000000198',
   '019b0000-0000-7000-8000-000000000001', 'cloudfile-test',
   'blobs/019b0000-0000-7000-8000-000000000198', 1, 'text/plain', 'committed',
   '019b0000-0000-7000-8000-000000000011');
"#;

#[sqlx::test(migrations = "./migrations")]
async fn db_check_clean_empty_and_seeded_database(pool: PgPool) {
    let empty = check_database(&pool).await.expect("empty db check");
    assert!(empty.ok);
    assert_eq!(empty.error_findings, 0);
    assert_eq!(empty.warning_findings, 0);
    assert!(empty.findings.is_empty());

    sqlx::raw_sql(CURRENT_SEED)
        .execute(&pool)
        .await
        .expect("load v0.5.2 seed");
    let report = check_database(&pool).await.expect("seeded db check");
    assert!(
        report.ok,
        "clean seed should have no findings:\n{}",
        report.render_text()
    );
    assert_eq!(report.error_findings, 0);
    assert_eq!(report.warning_findings, 0);
    assert_eq!(report.findings.len(), 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn db_check_reports_injected_corruption(pool: PgPool) {
    sqlx::raw_sql(CURRENT_SEED)
        .execute(&pool)
        .await
        .expect("load v0.5.2 seed");
    sqlx::raw_sql(CORRUPT_SEED)
        .execute(&pool)
        .await
        .expect("inject corruption");

    let report = check_database(&pool).await.expect("corrupt db check");
    assert!(!report.ok);
    assert!(report.error_findings >= 8);
    assert!(report.warning_findings >= 4);

    let error_codes: Vec<&str> = report
        .findings
        .iter()
        .filter(|finding| finding.severity == Severity::Error)
        .map(|finding| finding.code.as_str())
        .collect();
    for expected in [
        "orphan_active_share_link_node",
        "orphan_node_grant_node",
        "orphan_active_dav_lock_node",
        "file_current_version_invalid",
        "file_blob_invalid",
        "file_version_blob_invalid",
        "quota_used_drift",
        "quota_reserved_drift",
        "sync_change_ahead_of_state",
        "share_link_pinned_version_invalid",
    ] {
        assert!(
            error_codes.contains(&expected),
            "missing error finding {expected}: {}",
            report.render_text()
        );
    }

    let warning_codes: Vec<&str> = report
        .findings
        .iter()
        .filter(|finding| finding.severity == Severity::Warning)
        .map(|finding| finding.code.as_str())
        .collect();
    for expected in [
        "orphan_committed_blob",
        "expired_active_upload_session",
        "expired_task_lease",
        "webhook_delivery_state_invalid",
        "expired_mfa_challenge",
    ] {
        assert!(
            warning_codes.contains(&expected),
            "missing warning finding {expected}: {}",
            report.render_text()
        );
    }

    assert!(
        report
            .render_text()
            .contains("database integrity check: failed")
    );
}
