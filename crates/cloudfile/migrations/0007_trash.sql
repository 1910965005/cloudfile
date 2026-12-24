-- Stage 11: recycle bin metadata. Soft-deleted nodes carry a trash batch so
-- folder subtrees restore/purge together; blobs and quota remain until purge.

ALTER TABLE file
    ADD COLUMN trash_batch UUID,
    ADD COLUMN deleted_by UUID REFERENCES app_user(id) ON DELETE SET NULL;

ALTER TABLE folder
    ADD COLUMN trash_batch UUID,
    ADD COLUMN deleted_by UUID REFERENCES app_user(id) ON DELETE SET NULL;

CREATE INDEX file_trash_batch_idx ON file (trash_batch)
    WHERE trash_batch IS NOT NULL;
CREATE INDEX folder_trash_batch_idx ON folder (trash_batch)
    WHERE trash_batch IS NOT NULL;
CREATE INDEX file_deleted_at_idx ON file (deleted_at)
    WHERE deleted_at IS NOT NULL;
CREATE INDEX folder_deleted_at_idx ON folder (deleted_at)
    WHERE deleted_at IS NOT NULL;
