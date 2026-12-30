//! `ContentCache` trait and data model boundary only.
//!
//! No content cache implementation, chunk store or LRU driver is added in
//! this batch; future Windows/Android clients implement it against these
//! types and the documented SQLite `content_cache` DDL.

use crate::state::StoreError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub blob_id: String,
    pub version_no: i64,
    pub range_start: u64,
    pub range_end: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentCacheEntry {
    pub key: CacheKey,
    pub path: String,
    pub size_bytes: u64,
    pub checksum: Option<String>,
    pub last_accessed_at: String,
    pub pinned: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentCacheStats {
    pub entries: u64,
    pub total_bytes: u64,
    pub capacity_bytes: Option<u64>,
    pub pinned_bytes: u64,
}

pub trait ContentCache {
    fn get(&self, key: &CacheKey) -> Result<Option<Vec<u8>>, StoreError>;
    fn put(&self, key: &CacheKey, bytes: &[u8], checksum: Option<&str>) -> Result<(), StoreError>;
    fn verify(&self, key: &CacheKey) -> Result<bool, StoreError>;
    fn evict_to_capacity(&mut self, max_bytes: u64) -> Result<(), StoreError>;
    fn stats(&self) -> Result<ContentCacheStats, StoreError>;
}
