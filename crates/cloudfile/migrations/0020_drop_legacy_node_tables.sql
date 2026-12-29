-- F2-E: contract migration for the unified node model.
--
-- All runtime references now use node.id. Remove the temporary legacy
-- file/folder tables and bidirectional sync triggers so the final v0.6.0
-- schema has a single canonical node table.

DROP TRIGGER IF EXISTS node_sync_folder_trigger ON folder;
DROP TRIGGER IF EXISTS node_sync_file_trigger ON file;
DROP TRIGGER IF EXISTS node_sync_legacy_trigger ON node;

DROP FUNCTION IF EXISTS sync_node_from_folder();
DROP FUNCTION IF EXISTS sync_node_from_file();
DROP FUNCTION IF EXISTS sync_legacy_from_node();

DROP TABLE IF EXISTS file;
DROP TABLE IF EXISTS folder;
