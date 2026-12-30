//! SQLite schema documentation only.
//!
//! The target DDL for account/space/node/local_file/hydration/offline_item/
//! pending_op/content_cache is documented here for future Windows/Android
//! clients. This batch intentionally adds no SQLite driver and no executable
//! SQLite migrations or CRUD implementation.

pub const SQLITE_SCHEMA_PLAN_VERSION: u32 = 1;

pub const SQLITE_DDL: &str = r#"
CREATE TABLE schema_version (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL
);

CREATE TABLE account (
    account_id TEXT PRIMARY KEY,
    server_url TEXT NOT NULL,
    profile_name TEXT,
    user_id TEXT,
    credential_ref TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE space (
    space_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    remote_root_id TEXT,
    remote_root_path TEXT NOT NULL DEFAULT '',
    generation INTEGER NOT NULL DEFAULT 0,
    cursor TEXT NOT NULL DEFAULT '',
    last_sync_at TEXT,
    selected INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE node (
    space_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    parent_id TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('file', 'folder')),
    name TEXT NOT NULL,
    size_bytes INTEGER,
    content_type TEXT,
    blob_id TEXT,
    version_no INTEGER,
    updated_at TEXT,
    local_rel_path TEXT,
    state TEXT NOT NULL DEFAULT 'remote' CHECK (state IN ('remote', 'placeholder', 'cached', 'dirty', 'deleted')),
    PRIMARY KEY (space_id, node_id)
);

CREATE TABLE local_file (
    space_id TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    node_id TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    modified_secs INTEGER NOT NULL,
    modified_nanos INTEGER NOT NULL,
    blob_id TEXT,
    version_no INTEGER,
    pending_change TEXT CHECK (pending_change IN ('create', 'update', 'delete')),
    PRIMARY KEY (space_id, relative_path)
);

CREATE TABLE hydration (
    space_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    blob_id TEXT,
    version_no INTEGER,
    state TEXT NOT NULL CHECK (state IN ('placeholder', 'hydrating', 'hydrated', 'partial', 'dirty')),
    pinned INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT,
    PRIMARY KEY (space_id, node_id)
);

CREATE TABLE offline_item (
    offline_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    space_id TEXT,
    node_id TEXT,
    state TEXT NOT NULL CHECK (state IN ('queued', 'downloading', 'ready', 'failed')),
    priority INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE pending_op (
    op_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    space_id TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('upload', 'update', 'mkdir', 'rename', 'move', 'delete')),
    node_id TEXT,
    relative_path TEXT,
    payload_json TEXT NOT NULL,
    base_cursor TEXT,
    base_version_no INTEGER,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'running', 'conflict', 'failed', 'done')),
    attempts INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE content_cache (
    blob_id TEXT NOT NULL,
    version_no INTEGER NOT NULL,
    range_start INTEGER NOT NULL DEFAULT 0,
    range_end INTEGER NOT NULL,
    cache_path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    checksum TEXT,
    last_accessed_at TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (blob_id, version_no, range_start, range_end)
);

CREATE INDEX content_cache_lru_idx ON content_cache (last_accessed_at);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_schema_covers_reserved_tables() {
        for table in [
            "schema_version",
            "account",
            "space",
            "node",
            "local_file",
            "hydration",
            "offline_item",
            "pending_op",
            "content_cache",
        ] {
            assert!(
                SQLITE_DDL.contains(&format!("CREATE TABLE {table}")),
                "SQLite DDL is missing {table}"
            );
        }
        assert!(SQLITE_DDL.contains("CREATE INDEX content_cache_lru_idx"));
    }
}
