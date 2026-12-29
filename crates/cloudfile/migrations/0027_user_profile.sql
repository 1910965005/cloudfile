-- User profile avatar metadata and custom status fields.
ALTER TABLE app_user
    ADD COLUMN avatar_object_key TEXT,
    ADD COLUMN avatar_content_type TEXT,
    ADD COLUMN avatar_updated_at TIMESTAMPTZ,
    ADD COLUMN status_emoji TEXT,
    ADD COLUMN status_text TEXT;

ALTER TABLE app_user
    ADD CONSTRAINT app_user_avatar_content_type_check CHECK (
        avatar_content_type IS NULL
        OR avatar_content_type IN ('image/png', 'image/jpeg', 'image/webp')
    ),
    ADD CONSTRAINT app_user_avatar_metadata_consistent CHECK (
        (avatar_object_key IS NULL AND avatar_content_type IS NULL AND avatar_updated_at IS NULL)
        OR (avatar_object_key IS NOT NULL AND avatar_content_type IS NOT NULL AND avatar_updated_at IS NOT NULL)
    ),
    ADD CONSTRAINT app_user_status_text_length CHECK (
        status_text IS NULL OR char_length(status_text) <= 100
    ),
    ADD CONSTRAINT app_user_status_emoji_length CHECK (
        status_emoji IS NULL OR char_length(status_emoji) <= 16
    );
