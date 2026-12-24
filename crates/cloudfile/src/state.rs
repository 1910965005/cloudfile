use cloudfile_storage::S3Storage;
use sqlx::PgPool;
use uuid::Uuid;

/// Shared, read-mostly application state.
#[derive(Debug, Clone)]
pub struct AppState {
    instance_id: Uuid,
    db: Option<PgPool>,
    storage: Option<S3Storage>,
}

impl AppState {
    /// Create a state without dependencies. Useful for unit tests that only
    /// exercise liveness and contract endpoints.
    pub fn new() -> Self {
        Self {
            instance_id: Uuid::now_v7(),
            db: None,
            storage: None,
        }
    }

    /// Create a state backed by PostgreSQL and object storage. The instance
    /// identifier uses UUIDv7 as required by the architecture.
    pub fn with_dependencies(db: PgPool, storage: S3Storage) -> Self {
        Self {
            instance_id: Uuid::now_v7(),
            db: Some(db),
            storage: Some(storage),
        }
    }

    /// Create a state backed only by PostgreSQL. Readiness reports object
    /// storage as `not_configured`.
    pub fn with_db(db: PgPool) -> Self {
        Self {
            instance_id: Uuid::now_v7(),
            db: Some(db),
            storage: None,
        }
    }

    pub fn instance_id(&self) -> Uuid {
        self.instance_id
    }

    pub fn db(&self) -> Option<&PgPool> {
        self.db.as_ref()
    }

    pub fn storage(&self) -> Option<&S3Storage> {
        self.storage.as_ref()
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_id_is_uuid_v7() {
        let state = AppState::new();
        assert_eq!(state.instance_id().get_version_num(), 7);
        assert!(state.db().is_none());
        assert!(state.storage().is_none());
    }
}
