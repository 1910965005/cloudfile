//! Durable PostgreSQL task queue (architecture D9 / T4).
//!
//! * Enqueue inside the business transaction with [`enqueue`]; a unique
//!   `idempotency_key` makes retries of the caller safe.
//! * Workers claim with `FOR UPDATE SKIP LOCKED`, receive a lease and must
//!   renew it for long-running work.
//! * Failures are retried until `max_attempts`, then the task becomes `dead`
//!   and remains available for alerting and manual replay.

use std::{str::FromStr, time::Duration};

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{Executor, FromRow, PgPool, Postgres};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum TaskStatus {
    Available,
    Leased,
    Completed,
    Dead,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Leased => "leased",
            Self::Completed => "completed",
            Self::Dead => "dead",
            Self::Cancelled => "cancelled",
        }
    }
}

impl std::fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskStatus {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "available" => Ok(Self::Available),
            "leased" => Ok(Self::Leased),
            "completed" => Ok(Self::Completed),
            "dead" => Ok(Self::Dead),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(format!("unknown task status: {other}")),
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct Task {
    pub id: Uuid,
    pub kind: String,
    pub queue: String,
    pub payload: Value,
    pub reference_type: Option<String>,
    pub reference_id: Option<Uuid>,
    pub priority: i16,
    pub status: TaskStatus,
    pub idempotency_key: Option<String>,
    pub attempts: i32,
    pub max_attempts: i32,
    pub available_at: DateTime<Utc>,
    pub leased_by: Option<String>,
    pub lease_expires_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

/// Description of a task to enqueue.
#[derive(Debug, Clone)]
pub struct NewTask {
    pub kind: String,
    pub queue: String,
    pub payload: Value,
    pub reference_type: Option<String>,
    pub reference_id: Option<Uuid>,
    pub priority: i16,
    pub idempotency_key: Option<String>,
    pub max_attempts: i32,
    pub available_at: Option<DateTime<Utc>>,
}

impl NewTask {
    pub fn new(kind: impl Into<String>, payload: Value) -> Self {
        Self {
            kind: kind.into(),
            queue: "default".to_owned(),
            payload,
            reference_type: None,
            reference_id: None,
            priority: 0,
            idempotency_key: None,
            max_attempts: 8,
            available_at: None,
        }
    }

    pub fn queue(mut self, queue: impl Into<String>) -> Self {
        self.queue = queue.into();
        self
    }

    pub fn priority(mut self, priority: i16) -> Self {
        self.priority = priority;
        self
    }

    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    pub fn max_attempts(mut self, max_attempts: i32) -> Self {
        self.max_attempts = max_attempts;
        self
    }

    pub fn available_at(mut self, available_at: DateTime<Utc>) -> Self {
        self.available_at = Some(available_at);
        self
    }

    pub fn delay(mut self, delay: Duration) -> Self {
        let delay = chrono::Duration::from_std(delay).unwrap_or_else(|_| chrono::Duration::zero());
        self.available_at = Some(Utc::now() + delay);
        self
    }

    pub fn reference(mut self, reference_type: impl Into<String>, reference_id: Uuid) -> Self {
        self.reference_type = Some(reference_type.into());
        self.reference_id = Some(reference_id);
        self
    }
}

/// Enqueue a task using the caller's executor, so it can share a transaction
/// with the business state change that triggered it.
///
/// Returns `Ok(None)` when an active or historical task with the same
/// `idempotency_key` already exists.
pub async fn enqueue<'e, E>(executor: E, new: NewTask) -> Result<Option<Task>, sqlx::Error>
where
    E: Executor<'e, Database = Postgres>,
{
    sqlx::query_as::<Postgres, Task>(
        r#"
        INSERT INTO task (
            id, kind, queue, payload, reference_type, reference_id,
            priority, idempotency_key, max_attempts, available_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, COALESCE($10, now()))
        ON CONFLICT (idempotency_key) DO NOTHING
        RETURNING
            id, kind, queue, payload, reference_type, reference_id,
            priority, status, idempotency_key, attempts, max_attempts,
            available_at, leased_by, lease_expires_at, last_error,
            created_at, updated_at, completed_at
        "#,
    )
    .bind(Uuid::now_v7())
    .bind(new.kind)
    .bind(new.queue)
    .bind(new.payload)
    .bind(new.reference_type)
    .bind(new.reference_id)
    .bind(new.priority)
    .bind(new.idempotency_key)
    .bind(new.max_attempts)
    .bind(new.available_at)
    .fetch_optional(executor)
    .await
}

/// Lease-based queue operations backed by a PostgreSQL pool.
#[derive(Debug, Clone)]
pub struct TaskQueue {
    pool: PgPool,
}

impl TaskQueue {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Claim the next runnable task, optionally restricted to a set of queues.
    ///
    /// Higher priority first, then earliest availability, then UUIDv7 order.
    ///
    /// A worker that crashes on its final attempt never gets to call `fail`;
    /// expired leases that exhausted their attempts are marked `dead` here so
    /// they cannot stay `leased` forever.
    pub async fn claim(
        &self,
        worker_id: &str,
        lease: Duration,
    ) -> Result<Option<Task>, sqlx::Error> {
        self.claim_for_queues(worker_id, lease, None).await
    }

    pub async fn claim_for_queues(
        &self,
        worker_id: &str,
        lease: Duration,
        queues: Option<&[String]>,
    ) -> Result<Option<Task>, sqlx::Error> {
        let lease_ms = i64::try_from(lease.as_millis()).unwrap_or(i64::MAX).max(0);
        let queues = queues.map(|queues| queues.to_vec());

        let mut transaction = self.pool.begin().await?;

        // Reap expired leases that exhausted their attempts. Without this a
        // worker crash on its final attempt would leave the row leased forever.
        sqlx::query(
            r#"
            UPDATE task
            SET status = 'dead',
                leased_by = NULL,
                lease_expires_at = NULL,
                last_error = COALESCE(last_error, 'lease expired after final attempt'),
                completed_at = now(),
                updated_at = now()
            WHERE status = 'leased'
              AND lease_expires_at <= now()
              AND attempts >= max_attempts
            "#,
        )
        .execute(&mut *transaction)
        .await?;

        let task = sqlx::query_as::<Postgres, Task>(
            r#"
            WITH candidate AS (
                SELECT id
                FROM task
                WHERE (
                    (status = 'available' AND available_at <= now())
                    OR (
                        status = 'leased'
                        AND lease_expires_at <= now()
                        AND attempts < max_attempts
                    )
                )
                AND ($2::text[] IS NULL OR queue = ANY($2))
                ORDER BY priority DESC, available_at ASC, id ASC
                FOR UPDATE SKIP LOCKED
                LIMIT 1
            )
            UPDATE task AS t
            SET status = 'leased',
                leased_by = $1,
                lease_expires_at = now() + ($3::bigint * interval '1 millisecond'),
                attempts = t.attempts + 1,
                updated_at = now()
            FROM candidate
            WHERE t.id = candidate.id
            RETURNING
                t.id, t.kind, t.queue, t.payload, t.reference_type, t.reference_id,
                t.priority, t.status, t.idempotency_key, t.attempts, t.max_attempts,
                t.available_at, t.leased_by, t.lease_expires_at, t.last_error,
                t.created_at, t.updated_at, t.completed_at
            "#,
        )
        .bind(worker_id)
        .bind(queues)
        .bind(lease_ms)
        .fetch_optional(&mut *transaction)
        .await?;

        transaction.commit().await?;
        Ok(task)
    }

    /// Extend the lease of a task still owned by `worker_id`.
    pub async fn renew_lease(
        &self,
        task_id: Uuid,
        worker_id: &str,
        lease: Duration,
    ) -> Result<bool, sqlx::Error> {
        let lease_ms = i64::try_from(lease.as_millis()).unwrap_or(i64::MAX).max(0);
        let result = sqlx::query(
            r#"
            UPDATE task
            SET lease_expires_at = now() + ($3::bigint * interval '1 millisecond'),
                updated_at = now()
            WHERE id = $1
              AND status = 'leased'
              AND leased_by = $2
            "#,
        )
        .bind(task_id)
        .bind(worker_id)
        .bind(lease_ms)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Mark a leased task as completed. Returns `false` when the caller no
    /// longer holds the lease (for example, the lease expired and was retaken).
    pub async fn complete(&self, task_id: Uuid, worker_id: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            r#"
            UPDATE task
            SET status = 'completed',
                leased_by = NULL,
                lease_expires_at = NULL,
                last_error = NULL,
                completed_at = now(),
                updated_at = now()
            WHERE id = $1
              AND status = 'leased'
              AND leased_by = $2
            "#,
        )
        .bind(task_id)
        .bind(worker_id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Report a failed attempt. If attempts are exhausted the task becomes
    /// `dead`; otherwise it returns to `available` after `retry_delay`.
    pub async fn fail(
        &self,
        task_id: Uuid,
        worker_id: &str,
        error: &str,
        retry_delay: Duration,
    ) -> Result<Option<Task>, sqlx::Error> {
        let delay_ms = i64::try_from(retry_delay.as_millis())
            .unwrap_or(i64::MAX)
            .max(0);
        sqlx::query_as::<Postgres, Task>(
            r#"
            UPDATE task
            SET status = CASE WHEN attempts >= max_attempts THEN 'dead' ELSE 'available' END,
                available_at = CASE
                    WHEN attempts >= max_attempts THEN available_at
                    ELSE now() + ($4::bigint * interval '1 millisecond')
                END,
                leased_by = NULL,
                lease_expires_at = NULL,
                last_error = $3,
                completed_at = CASE WHEN attempts >= max_attempts THEN now() ELSE NULL END,
                updated_at = now()
            WHERE id = $1
              AND status = 'leased'
              AND leased_by = $2
            RETURNING
                id, kind, queue, payload, reference_type, reference_id,
                priority, status, idempotency_key, attempts, max_attempts,
                available_at, leased_by, lease_expires_at, last_error,
                created_at, updated_at, completed_at
            "#,
        )
        .bind(task_id)
        .bind(worker_id)
        .bind(error)
        .bind(delay_ms)
        .fetch_optional(&self.pool)
        .await
    }

    /// Replay a dead task manually: reset attempts, lease and availability.
    pub async fn replay_dead(&self, task_id: Uuid) -> Result<Option<Task>, sqlx::Error> {
        sqlx::query_as::<Postgres, Task>(
            r#"
            UPDATE task
            SET status = 'available',
                attempts = 0,
                available_at = now(),
                leased_by = NULL,
                lease_expires_at = NULL,
                completed_at = NULL,
                last_error = NULL,
                updated_at = now()
            WHERE id = $1
              AND status = 'dead'
            RETURNING
                id, kind, queue, payload, reference_type, reference_id,
                priority, status, idempotency_key, attempts, max_attempts,
                available_at, leased_by, lease_expires_at, last_error,
                created_at, updated_at, completed_at
            "#,
        )
        .bind(task_id)
        .fetch_optional(&self.pool)
        .await
    }

    /// Fetch dead tasks for alerting or an admin view.
    pub async fn dead_tasks(&self, limit: i64) -> Result<Vec<Task>, sqlx::Error> {
        sqlx::query_as::<Postgres, Task>(
            r#"
            SELECT
                id, kind, queue, payload, reference_type, reference_id,
                priority, status, idempotency_key, attempts, max_attempts,
                available_at, leased_by, lease_expires_at, last_error,
                created_at, updated_at, completed_at
            FROM task
            WHERE status = 'dead'
            ORDER BY completed_at DESC NULLS LAST, id DESC
            LIMIT $1
            "#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
    }
}
