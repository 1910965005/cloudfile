-- v0.4: trigram indexes for case-insensitive name search used by /api/v1/search.
CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE INDEX IF NOT EXISTS file_name_trgm_idx
    ON file USING gin (lower(name) gin_trgm_ops)
    WHERE deleted_at IS NULL;

CREATE INDEX IF NOT EXISTS folder_name_trgm_idx
    ON folder USING gin (lower(name) gin_trgm_ops)
    WHERE deleted_at IS NULL;
