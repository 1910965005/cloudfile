use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use cloudfile::task::{NewTask, Task, TaskQueue, TaskStatus, enqueue};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

async fn enqueue_one(pool: &PgPool, new: NewTask) -> Task {
    enqueue(pool, new)
        .await
        .expect("enqueue succeeds")
        .expect("task is inserted")
}

async fn fetch_task(pool: &PgPool, id: Uuid) -> Task {
    sqlx::query_as::<_, Task>(
        r#"
        SELECT
            id, kind, queue, payload, reference_type, reference_id,
            priority, status, idempotency_key, attempts, max_attempts,
            available_at, leased_by, lease_expires_at, last_error,
            created_at, updated_at, completed_at
        FROM task
        WHERE id = $1
        "#,
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .expect("task exists")
}

async fn task_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM task")
        .fetch_one(pool)
        .await
        .expect("count succeeds")
}

#[sqlx::test(migrations = "./migrations")]
async fn enqueue_shares_transaction_and_is_idempotent(pool: PgPool) {
    let mut tx = pool.begin().await.expect("begin");

    let first = enqueue(
        &mut *tx,
        NewTask::new("thumbnail.generate", json!({"blob":"a"})).idempotency_key("thumb:a"),
    )
    .await
    .expect("first enqueue");
    assert!(first.is_some());

    let duplicate = enqueue(
        &mut *tx,
        NewTask::new("thumbnail.generate", json!({"blob":"a"})).idempotency_key("thumb:a"),
    )
    .await
    .expect("duplicate enqueue");
    assert!(duplicate.is_none());

    let rolled_back = enqueue(&mut *tx, NewTask::new("cleanup.expired_uploads", json!({})))
        .await
        .expect("third enqueue");
    assert!(rolled_back.is_some());
    tx.rollback().await.expect("rollback");

    assert_eq!(task_count(&pool).await, 0, "rolled back work is invisible");

    let committed = enqueue_one(
        &pool,
        NewTask::new("thumbnail.generate", json!({"blob":"b"})).idempotency_key("thumb:b"),
    )
    .await;
    assert_eq!(committed.status, TaskStatus::Available);
    assert_eq!(committed.attempts, 0);

    let duplicate = enqueue(
        &pool,
        NewTask::new("thumbnail.generate", json!({"blob":"b"})).idempotency_key("thumb:b"),
    )
    .await
    .expect("duplicate enqueue");
    assert!(duplicate.is_none());
    assert_eq!(task_count(&pool).await, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn concurrent_claims_are_exclusive_and_completion_checks_owner(pool: PgPool) {
    let queue = TaskQueue::new(pool.clone());
    for index in 0..3 {
        enqueue_one(&pool, NewTask::new("reconcile", json!({"index": index}))).await;
    }

    let lease = Duration::from_secs(60);
    let (first, second) = tokio::join!(
        queue.claim("worker-a", lease),
        queue.claim("worker-b", lease)
    );
    let first = first.expect("claim a").expect("task for worker a");
    let second = second.expect("claim b").expect("task for worker b");
    assert_ne!(first.id, second.id, "SKIP LOCKED prevents double claim");
    assert_eq!(first.attempts, 1);
    assert_eq!(first.status, TaskStatus::Leased);
    assert!(first.lease_expires_at.is_some());

    let third = queue
        .claim("worker-c", lease)
        .await
        .expect("claim c")
        .expect("third task");
    assert_ne!(third.id, first.id);
    assert_ne!(third.id, second.id);
    assert!(
        queue
            .claim("worker-d", lease)
            .await
            .expect("claim d")
            .is_none()
    );

    assert!(
        !queue
            .complete(first.id, "worker-b")
            .await
            .expect("wrong owner completion is rejected")
    );
    assert!(
        queue
            .complete(first.id, "worker-a")
            .await
            .expect("owner completes task")
    );
    assert!(!queue.complete(first.id, "worker-a").await.unwrap());

    let completed = fetch_task(&pool, first.id).await;
    assert_eq!(completed.status, TaskStatus::Completed);
    assert!(completed.completed_at.is_some());
    assert!(completed.leased_by.is_none());
}

#[sqlx::test(migrations = "./migrations")]
async fn expired_lease_is_reclaimed_and_retried_then_dead(pool: PgPool) {
    let queue = TaskQueue::new(pool.clone());
    let task = enqueue_one(&pool, NewTask::new("reconcile", json!({})).max_attempts(2)).await;

    let first = queue
        .claim("worker-a", Duration::from_millis(40))
        .await
        .expect("claim")
        .expect("task");
    assert_eq!(first.id, task.id);

    tokio::time::sleep(Duration::from_millis(90)).await;

    let reclaimed = queue
        .claim("worker-b", Duration::from_secs(60))
        .await
        .expect("reclaim")
        .expect("expired lease is claimable");
    assert_eq!(reclaimed.id, task.id);
    assert_eq!(reclaimed.attempts, 2);
    assert_eq!(reclaimed.leased_by.as_deref(), Some("worker-b"));

    assert!(
        !queue
            .renew_lease(task.id, "worker-a", Duration::from_secs(60))
            .await
            .unwrap(),
        "old owner cannot renew a lost lease"
    );
    assert!(!queue.complete(task.id, "worker-a").await.unwrap());

    let failed = queue
        .fail(
            task.id,
            "worker-b",
            "backend exploded",
            Duration::from_secs(5),
        )
        .await
        .expect("fail records error")
        .expect("worker-b still owns the task");
    assert_eq!(failed.status, TaskStatus::Dead);
    assert_eq!(failed.attempts, 2);
    assert_eq!(failed.last_error.as_deref(), Some("backend exploded"));
    assert!(failed.completed_at.is_some());

    let dead = queue.dead_tasks(10).await.expect("dead letter view");
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].id, task.id);

    let replayed = queue
        .replay_dead(task.id)
        .await
        .expect("replay")
        .expect("dead task can be replayed");
    assert_eq!(replayed.status, TaskStatus::Available);
    assert_eq!(replayed.attempts, 0);
    assert!(replayed.last_error.is_none());
    assert!(
        queue
            .claim("worker-c", Duration::from_secs(60))
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn crash_on_final_attempt_becomes_dead_after_lease_expiry(pool: PgPool) {
    let queue = TaskQueue::new(pool.clone());
    let task = enqueue_one(&pool, NewTask::new("reconcile", json!({})).max_attempts(1)).await;

    queue
        .claim("worker-a", Duration::from_millis(40))
        .await
        .expect("claim")
        .expect("task");
    tokio::time::sleep(Duration::from_millis(90)).await;

    assert!(
        queue
            .claim("worker-b", Duration::from_secs(60))
            .await
            .expect("claim")
            .is_none(),
        "exhausted task is not leased again"
    );

    let dead = fetch_task(&pool, task.id).await;
    assert_eq!(dead.status, TaskStatus::Dead);
    assert_eq!(dead.attempts, 1);
    assert_eq!(
        dead.last_error.as_deref(),
        Some("lease expired after final attempt")
    );
    assert!(dead.completed_at.is_some());
    assert!(dead.leased_by.is_none());
}

#[sqlx::test(migrations = "./migrations")]
async fn failures_back_off_and_dead_letter_after_max_attempts(pool: PgPool) {
    let queue = TaskQueue::new(pool.clone());
    let task = enqueue_one(&pool, NewTask::new("reconcile", json!({})).max_attempts(3)).await;

    let claimed = queue
        .claim("worker-a", Duration::from_secs(60))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.attempts, 1);

    let retried = queue
        .fail(task.id, "worker-a", "temporary", Duration::from_millis(60))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retried.status, TaskStatus::Available);
    assert_eq!(retried.attempts, 1);
    assert!(retried.available_at > Utc::now());
    assert!(
        queue
            .claim("worker-b", Duration::from_secs(60))
            .await
            .unwrap()
            .is_none(),
        "task is not claimable before its backoff expires"
    );
    assert!(
        queue
            .fail(task.id, "worker-b", "not owner", Duration::ZERO)
            .await
            .unwrap()
            .is_none(),
        "a non-owner cannot fail the task"
    );

    tokio::time::sleep(Duration::from_millis(90)).await;

    for expected_attempt in 2..=3 {
        let claimed = queue
            .claim("worker-a", Duration::from_secs(60))
            .await
            .unwrap()
            .expect("retry is claimable");
        assert_eq!(claimed.attempts, expected_attempt);
        let failed = queue
            .fail(task.id, "worker-a", "still failing", Duration::ZERO)
            .await
            .unwrap()
            .unwrap();
        if expected_attempt < 3 {
            assert_eq!(failed.status, TaskStatus::Available);
            assert!(failed.completed_at.is_none());
        } else {
            assert_eq!(failed.status, TaskStatus::Dead);
            assert!(failed.completed_at.is_some());
        }
    }

    assert!(
        queue
            .claim("worker-z", Duration::from_secs(60))
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn claim_respects_priority_delay_and_queue_filter(pool: PgPool) {
    let queue = TaskQueue::new(pool.clone());

    enqueue_one(
        &pool,
        NewTask::new("low", json!({})).priority(1).queue("default"),
    )
    .await;
    enqueue_one(
        &pool,
        NewTask::new("high", json!({}))
            .priority(10)
            .queue("default"),
    )
    .await;
    enqueue_one(
        &pool,
        NewTask::new("delayed", json!({}))
            .priority(100)
            .available_at(Utc::now() + ChronoDuration::seconds(3600)),
    )
    .await;
    enqueue_one(
        &pool,
        NewTask::new("media", json!({})).priority(5).queue("media"),
    )
    .await;

    let lease = Duration::from_secs(60);
    let default_queues = vec!["default".to_owned()];

    let first = queue
        .claim_for_queues("worker-a", lease, Some(&default_queues))
        .await
        .unwrap()
        .expect("highest priority default task");
    assert_eq!(first.kind, "high");

    let second = queue
        .claim_for_queues("worker-a", lease, Some(&default_queues))
        .await
        .unwrap()
        .expect("next default task");
    assert_eq!(second.kind, "low");

    assert!(
        queue
            .claim_for_queues("worker-a", lease, Some(&default_queues))
            .await
            .unwrap()
            .is_none(),
        "delayed task is skipped"
    );

    let media_queues = vec!["media".to_owned()];
    let media = queue
        .claim_for_queues("worker-b", lease, Some(&media_queues))
        .await
        .unwrap()
        .expect("media queue task");
    assert_eq!(media.kind, "media");

    let delayed_state: String = sqlx::query_scalar("SELECT kind FROM task WHERE kind = 'delayed'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(delayed_state, "delayed", "delayed task stays enqueued");
}
