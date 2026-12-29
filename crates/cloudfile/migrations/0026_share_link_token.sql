-- Store directly-viewable share link tokens for owner management.
-- Legacy links created before this migration only have token_hash/token_prefix
-- and cannot recover their original token; they remain valid until rotated.
ALTER TABLE share_link
    ADD COLUMN token TEXT CHECK (token IS NULL OR length(trim(token)) > 0);

CREATE UNIQUE INDEX share_link_token_idx
    ON share_link (token)
    WHERE token IS NOT NULL;
