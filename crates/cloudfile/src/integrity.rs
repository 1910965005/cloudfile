//! Read-only database integrity checks for operational diagnostics.
//!
//! The checks intentionally do not mutate data. Repairs remain the
//! responsibility of domain/worker code with audit logging (for example quota
//! reconciliation).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityFinding {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    pub count: i64,
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityReport {
    pub checked_at: DateTime<Utc>,
    pub checked_invariants: usize,
    pub ok: bool,
    pub error_findings: usize,
    pub warning_findings: usize,
    pub findings: Vec<IntegrityFinding>,
}

impl IntegrityReport {
    pub fn render_text(&self) -> String {
        let mut output = String::new();
        output.push_str(&format!(
            "database integrity check: {}\n",
            if self.ok { "ok" } else { "failed" }
        ));
        output.push_str(&format!(
            "checked {} invariants; {} error finding(s), {} warning finding(s)\n",
            self.checked_invariants, self.error_findings, self.warning_findings
        ));
        for finding in &self.findings {
            output.push_str(&format!(
                "[{}] {} ({}): {}\n",
                finding.severity.as_str(),
                finding.code,
                finding.count,
                finding.message
            ));
            if !finding.samples.is_empty() {
                output.push_str(&format!("  samples: {}\n", finding.samples.join(", ")));
            }
        }
        output
    }
}

struct Checker<'a> {
    pool: &'a PgPool,
    findings: Vec<IntegrityFinding>,
    checked: usize,
}

impl<'a> Checker<'a> {
    async fn check(
        &mut self,
        code: &str,
        severity: Severity,
        message: &str,
        sql: &'static str,
    ) -> Result<(), sqlx::Error> {
        self.checked += 1;
        let rows: Vec<(String, i64)> = sqlx::query_as(sql).fetch_all(self.pool).await?;
        if let Some((_, total)) = rows.first() {
            self.findings.push(IntegrityFinding {
                code: code.to_owned(),
                severity,
                message: message.to_owned(),
                count: *total,
                samples: rows.into_iter().map(|(sample, _)| sample).collect(),
            });
        }
        Ok(())
    }
}

/// Run all read-only integrity checks against the database.
pub async fn check_database(pool: &PgPool) -> Result<IntegrityReport, sqlx::Error> {
    let mut checker = Checker {
        pool,
        findings: Vec::new(),
        checked: 0,
    };

    checker
        .check(
            "node_legacy_sync_drift",
            Severity::Error,
            "unified node rows differ from or are missing legacy file/folder sync rows",
            "SELECT id::text, count(*) OVER() AS total FROM ( \
               SELECT f.id FROM file f \
               LEFT JOIN node n ON n.id = f.id AND n.kind = 'file' \
               WHERE n.id IS NULL \
                  OR n.tenant_id IS DISTINCT FROM f.tenant_id \
                  OR n.space_id IS DISTINCT FROM f.space_id \
                  OR n.parent_id IS DISTINCT FROM f.parent_id \
                  OR n.name IS DISTINCT FROM f.name \
                  OR n.size_bytes IS DISTINCT FROM f.size_bytes \
                  OR n.content_type IS DISTINCT FROM f.content_type \
                  OR n.blob_id IS DISTINCT FROM f.blob_id \
                  OR n.current_version_id IS DISTINCT FROM f.current_version_id \
                  OR n.current_version_no IS DISTINCT FROM f.current_version_no \
                  OR n.staging_job_id IS NOT NULL \
                  OR n.created_by IS DISTINCT FROM f.created_by \
                  OR n.created_at IS DISTINCT FROM f.created_at \
                  OR n.updated_at IS DISTINCT FROM f.updated_at \
                  OR n.deleted_at IS DISTINCT FROM f.deleted_at \
                  OR n.deleted_by IS DISTINCT FROM f.deleted_by \
                  OR n.trash_batch IS DISTINCT FROM f.trash_batch \
               UNION ALL \
               SELECT fo.id FROM folder fo \
               LEFT JOIN node n ON n.id = fo.id AND n.kind = 'folder' \
               WHERE n.id IS NULL \
                  OR n.tenant_id IS DISTINCT FROM fo.tenant_id \
                  OR n.space_id IS DISTINCT FROM fo.space_id \
                  OR n.parent_id IS DISTINCT FROM fo.parent_id \
                  OR n.name IS DISTINCT FROM fo.name \
                  OR n.size_bytes IS NOT NULL \
                  OR n.content_type IS NOT NULL \
                  OR n.blob_id IS NOT NULL \
                  OR n.current_version_id IS NOT NULL \
                  OR n.current_version_no IS NOT NULL \
                  OR n.staging_job_id IS DISTINCT FROM fo.staging_job_id \
                  OR n.created_by IS DISTINCT FROM fo.created_by \
                  OR n.created_at IS DISTINCT FROM fo.created_at \
                  OR n.updated_at IS DISTINCT FROM fo.updated_at \
                  OR n.deleted_at IS DISTINCT FROM fo.deleted_at \
                  OR n.deleted_by IS DISTINCT FROM fo.deleted_by \
                  OR n.trash_batch IS DISTINCT FROM fo.trash_batch \
               UNION ALL \
               SELECT n.id FROM node n \
               WHERE (n.kind = 'file' AND NOT EXISTS (SELECT 1 FROM file f WHERE f.id = n.id)) \
                  OR (n.kind = 'folder' AND NOT EXISTS (SELECT 1 FROM folder fo WHERE fo.id = n.id)) \
             ) drift ORDER BY id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "orphan_active_share_link_node",
            Severity::Error,
            "active public share links reference a missing file or folder",
            "SELECT sl.id::text, count(*) OVER() AS total \
             FROM share_link sl \
             WHERE sl.revoked_at IS NULL \
               AND (sl.expires_at IS NULL OR sl.expires_at > now()) \
               AND ( \
                 (sl.node_type = 'file' AND NOT EXISTS ( \
                   SELECT 1 FROM file f WHERE f.id = sl.node_id AND f.tenant_id = sl.tenant_id)) \
                 OR (sl.node_type = 'folder' AND NOT EXISTS ( \
                   SELECT 1 FROM folder fo WHERE fo.id = sl.node_id AND fo.tenant_id = sl.tenant_id)) \
               ) \
             ORDER BY sl.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "orphan_node_grant_node",
            Severity::Error,
            "node grants reference a missing file or folder",
            "SELECT ng.id::text, count(*) OVER() AS total \
             FROM node_grant ng \
             WHERE (ng.node_type = 'file' AND NOT EXISTS ( \
                      SELECT 1 FROM file f WHERE f.id = ng.node_id AND f.tenant_id = ng.tenant_id)) \
                OR (ng.node_type = 'folder' AND NOT EXISTS ( \
                      SELECT 1 FROM folder fo WHERE fo.id = ng.node_id AND fo.tenant_id = ng.tenant_id)) \
             ORDER BY ng.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "orphan_node_grant_grantee",
            Severity::Error,
            "node grants reference a missing or cross-tenant user/team",
            "SELECT ng.id::text, count(*) OVER() AS total \
             FROM node_grant ng \
             WHERE (ng.grantee_type = 'user' AND NOT EXISTS ( \
                      SELECT 1 FROM app_user u WHERE u.id = ng.grantee_id AND u.tenant_id = ng.tenant_id)) \
                OR (ng.grantee_type = 'team' AND NOT EXISTS ( \
                      SELECT 1 FROM team t WHERE t.id = ng.grantee_id AND t.tenant_id = ng.tenant_id)) \
             ORDER BY ng.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "orphan_active_dav_lock_node",
            Severity::Error,
            "unexpired WebDAV locks reference a missing file or folder",
            "SELECT dl.id::text, count(*) OVER() AS total \
             FROM dav_lock dl \
             WHERE dl.expires_at > now() AND dl.node_type IN ('file', 'folder') \
               AND ( \
                 (dl.node_type = 'file' AND NOT EXISTS ( \
                   SELECT 1 FROM file f WHERE f.id = dl.node_id AND f.tenant_id = dl.tenant_id)) \
                 OR (dl.node_type = 'folder' AND NOT EXISTS ( \
                   SELECT 1 FROM folder fo WHERE fo.id = dl.node_id AND fo.tenant_id = dl.tenant_id)) \
               ) \
             ORDER BY dl.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "file_current_version_invalid",
            Severity::Error,
            "files have a missing/inconsistent current version pointer or size/blob mismatch",
            "SELECT f.id::text, count(*) OVER() AS total \
             FROM file f \
             LEFT JOIN file_version v ON v.id = f.current_version_id AND v.tenant_id = f.tenant_id \
             WHERE f.current_version_id IS NULL \
                OR v.id IS NULL \
                OR v.file_id <> f.id \
                OR f.current_version_no IS DISTINCT FROM v.version_no \
                OR f.size_bytes <> v.size_bytes \
                OR f.blob_id IS DISTINCT FROM v.blob_id \
             ORDER BY f.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "file_blob_invalid",
            Severity::Error,
            "files with bytes are missing a committed blob or use a cross-tenant/deleted blob",
            "SELECT f.id::text, count(*) OVER() AS total \
             FROM file f \
             LEFT JOIN blob b ON b.id = f.blob_id AND b.tenant_id = f.tenant_id \
             WHERE (f.size_bytes > 0 AND f.blob_id IS NULL) \
                OR (f.blob_id IS NOT NULL AND (b.id IS NULL OR b.status <> 'committed')) \
             ORDER BY f.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "file_version_blob_invalid",
            Severity::Error,
            "file versions with bytes are missing a committed blob or use a deleted blob",
            "SELECT v.id::text, count(*) OVER() AS total \
             FROM file_version v \
             LEFT JOIN blob b ON b.id = v.blob_id AND b.tenant_id = v.tenant_id \
             WHERE (v.size_bytes > 0 AND v.blob_id IS NULL) \
                OR (v.blob_id IS NOT NULL AND (b.id IS NULL OR b.status <> 'committed')) \
             ORDER BY v.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "orphan_committed_blob",
            Severity::Warning,
            "committed blobs have no file, version or upload session reference",
            "SELECT b.id::text, count(*) OVER() AS total \
             FROM blob b \
             WHERE b.status = 'committed' \
               AND NOT EXISTS ( \
                 SELECT 1 FROM file f WHERE f.tenant_id = b.tenant_id AND f.blob_id = b.id) \
               AND NOT EXISTS ( \
                 SELECT 1 FROM file_version v WHERE v.tenant_id = b.tenant_id AND v.blob_id = b.id) \
               AND NOT EXISTS ( \
                 SELECT 1 FROM upload_session u WHERE u.tenant_id = b.tenant_id AND u.blob_id = b.id) \
             ORDER BY b.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "quota_used_drift",
            Severity::Error,
            "space_quota.used_bytes differs from active/trashed file-version totals",
            "SELECT q.space_id::text, count(*) OVER() AS total \
             FROM space_quota q \
             WHERE q.used_bytes <> ( \
               SELECT COALESCE(SUM(COALESCE(( \
                 SELECT SUM(v.size_bytes) FROM file_version v \
                 WHERE v.tenant_id = f.tenant_id AND v.file_id = f.id), f.size_bytes)), 0)::bigint \
               FROM file f \
               WHERE f.tenant_id = q.tenant_id AND f.space_id = q.space_id \
                 AND (f.deleted_at IS NULL OR f.trash_batch IS NOT NULL) \
             ) \
             ORDER BY q.space_id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "quota_reserved_drift",
            Severity::Error,
            "space_quota.reserved_bytes differs from active uploads and copy jobs",
            "SELECT q.space_id::text, count(*) OVER() AS total \
             FROM space_quota q \
             WHERE q.reserved_bytes <> ( \
               COALESCE(( \
                 SELECT SUM(size_bytes) FROM upload_session \
                 WHERE tenant_id = q.tenant_id AND space_id = q.space_id \
                   AND status IN ('created', 'uploading', 'verifying')), 0) \
               + COALESCE(( \
                 SELECT SUM(quota_reserved_bytes) FROM copy_job \
                 WHERE tenant_id = q.tenant_id AND target_space_id = q.space_id), 0) \
             )::bigint \
             ORDER BY q.space_id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "expired_active_upload_session",
            Severity::Warning,
            "active upload sessions are past their expiry/idle deadline and await cleanup",
            "SELECT u.id::text, count(*) OVER() AS total \
             FROM upload_session u \
             WHERE u.status IN ('created', 'uploading', 'verifying') \
               AND (u.expires_at <= now() OR u.idle_expires_at <= now()) \
             ORDER BY u.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "expired_task_lease",
            Severity::Warning,
            "leased tasks have expired leases awaiting worker recovery",
            "SELECT t.id::text, count(*) OVER() AS total \
             FROM task t \
             WHERE t.status = 'leased' AND t.lease_expires_at <= now() \
             ORDER BY t.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "sync_change_ahead_of_state",
            Severity::Error,
            "sync_change contains rows ahead of space_sync_state last_seq/generation",
            "SELECT s.space_id::text, count(*) OVER() AS total \
             FROM space_sync_state s \
             WHERE EXISTS ( \
               SELECT 1 FROM sync_change c \
               WHERE c.space_id = s.space_id \
                 AND (c.seq > s.last_seq OR c.generation > s.generation) \
             ) \
             ORDER BY s.space_id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "share_link_pinned_version_invalid",
            Severity::Error,
            "share links pin a missing, cross-file, or cross-tenant version",
            "SELECT sl.id::text, count(*) OVER() AS total \
             FROM share_link sl \
             LEFT JOIN file_version v ON v.id = sl.pinned_version_id \
             WHERE sl.pinned_version_id IS NOT NULL \
               AND (v.id IS NULL OR v.tenant_id <> sl.tenant_id \
                    OR sl.node_type <> 'file' OR v.file_id <> sl.node_id) \
             ORDER BY sl.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "webhook_delivery_state_invalid",
            Severity::Warning,
            "webhook deliveries have status/timestamp combinations that need inspection",
            "SELECT wd.id::text, count(*) OVER() AS total \
             FROM webhook_delivery wd \
             WHERE (wd.status = 'delivered' AND wd.delivered_at IS NULL) \
                OR (wd.status = 'dead' AND wd.delivered_at IS NOT NULL) \
             ORDER BY wd.id LIMIT 5",
        )
        .await?;

    checker
        .check(
            "expired_mfa_challenge",
            Severity::Warning,
            "expired MFA challenges remain in the table awaiting cleanup",
            "SELECT c.id::text, count(*) OVER() AS total \
             FROM mfa_challenge c \
             WHERE c.expires_at <= now() \
             ORDER BY c.id LIMIT 5",
        )
        .await?;

    let error_findings = checker
        .findings
        .iter()
        .filter(|finding| finding.severity == Severity::Error)
        .count();
    let warning_findings = checker
        .findings
        .iter()
        .filter(|finding| finding.severity == Severity::Warning)
        .count();

    Ok(IntegrityReport {
        checked_at: Utc::now(),
        checked_invariants: checker.checked,
        ok: error_findings == 0,
        error_findings,
        warning_findings,
        findings: checker.findings,
    })
}
