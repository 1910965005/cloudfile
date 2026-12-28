-- Representative v0.5.2 database fixture used by migration_safety tests.
-- The schema is created by migrations 0001..0017 before this file is loaded.
BEGIN;

INSERT INTO tenant (id, slug, name) VALUES
  ('019b0000-0000-7000-8000-000000000001', 'default', 'Default tenant');

INSERT INTO app_user (id, tenant_id, display_name, email, status, is_platform_admin) VALUES
  ('019b0000-0000-7000-8000-000000000011', '019b0000-0000-7000-8000-000000000001', 'Seed Admin', 'admin@example.test', 'active', TRUE),
  ('019b0000-0000-7000-8000-000000000012', '019b0000-0000-7000-8000-000000000001', 'Seed Alice', 'alice@example.test', 'active', FALSE);

INSERT INTO local_credential (id, user_id, username, password_hash) VALUES
  ('019b0000-0000-7000-8000-000000000110', '019b0000-0000-7000-8000-000000000011', 'admin', 'seed-password-hash');

INSERT INTO team (id, tenant_id, name, description, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000021', '019b0000-0000-7000-8000-000000000001', 'Seed Team', 'Seed team', '019b0000-0000-7000-8000-000000000011');

INSERT INTO team_member (tenant_id, team_id, user_id, role) VALUES
  ('019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000021', '019b0000-0000-7000-8000-000000000011', 'owner'),
  ('019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000021', '019b0000-0000-7000-8000-000000000012', 'member');

INSERT INTO space (id, tenant_id, name, description, kind, owner_user_id, team_id, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000001', 'Seed Admin Space', '', 'personal', '019b0000-0000-7000-8000-000000000011', NULL, '019b0000-0000-7000-8000-000000000011'),
  ('019b0000-0000-7000-8000-000000000032', '019b0000-0000-7000-8000-000000000001', 'Seed Alice Space', '', 'personal', '019b0000-0000-7000-8000-000000000012', NULL, '019b0000-0000-7000-8000-000000000012'),
  ('019b0000-0000-7000-8000-000000000033', '019b0000-0000-7000-8000-000000000001', 'Seed Team Space', '', 'team', NULL, '019b0000-0000-7000-8000-000000000021', '019b0000-0000-7000-8000-000000000011');

INSERT INTO space_member (tenant_id, space_id, user_id, role) VALUES
  ('019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000011', 'owner'),
  ('019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000032', '019b0000-0000-7000-8000-000000000012', 'owner'),
  ('019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000033', '019b0000-0000-7000-8000-000000000011', 'owner'),
  ('019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000033', '019b0000-0000-7000-8000-000000000012', 'viewer');

INSERT INTO space_quota (space_id, tenant_id, quota_bytes, used_bytes, reserved_bytes) VALUES
  ('019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000001', 1073741824, 17, 0),
  ('019b0000-0000-7000-8000-000000000032', '019b0000-0000-7000-8000-000000000001', 1073741824, 0, 0),
  ('019b0000-0000-7000-8000-000000000033', '019b0000-0000-7000-8000-000000000001', 1073741824, 0, 0);

INSERT INTO blob (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, checksum_value, content_type, status, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000051', '019b0000-0000-7000-8000-000000000001', 'cloudfile-test', 'blobs/019b0000-0000-7000-8000-000000000051', 12, 'sha256', 'seed-checksum', 'text/plain', 'committed', '019b0000-0000-7000-8000-000000000011'),
  ('019b0000-0000-7000-8000-000000000052', '019b0000-0000-7000-8000-000000000001', 'cloudfile-test', 'blobs/019b0000-0000-7000-8000-000000000052', 0, 'crc64nvme', NULL, 'text/plain', 'pending', '019b0000-0000-7000-8000-000000000011'),
  ('019b0000-0000-7000-8000-000000000053', '019b0000-0000-7000-8000-000000000001', 'cloudfile-test', 'blobs/019b0000-0000-7000-8000-000000000053', 5, 'sha256', 'seed-trashed-checksum', 'text/plain', 'committed', '019b0000-0000-7000-8000-000000000011');

INSERT INTO folder (id, tenant_id, space_id, parent_id, name, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000041', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000031', NULL, 'Docs', '019b0000-0000-7000-8000-000000000011'),
  ('019b0000-0000-7000-8000-000000000042', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000041', 'Nested', '019b0000-0000-7000-8000-000000000011');

INSERT INTO file (id, tenant_id, space_id, parent_id, name, size_bytes, content_type, blob_id, created_by, current_version_id, current_version_no) VALUES
  ('019b0000-0000-7000-8000-000000000061', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000041', 'report.txt', 12, 'text/plain', '019b0000-0000-7000-8000-000000000051', '019b0000-0000-7000-8000-000000000011', '019b0000-0000-7000-8000-000000000071', 1);

INSERT INTO file_version (id, tenant_id, file_id, version_no, blob_id, size_bytes, content_type, checksum_algorithm, checksum_value, created_by, source) VALUES
  ('019b0000-0000-7000-8000-000000000071', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000061', 1, '019b0000-0000-7000-8000-000000000051', 12, 'text/plain', 'sha256', 'seed-checksum', '019b0000-0000-7000-8000-000000000011', 'upload');

INSERT INTO file (id, tenant_id, space_id, parent_id, name, size_bytes, content_type, blob_id, created_by, deleted_at, deleted_by, trash_batch, current_version_id, current_version_no) VALUES
  ('019b0000-0000-7000-8000-000000000062', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000041', 'old.txt', 5, 'text/plain', '019b0000-0000-7000-8000-000000000053', '019b0000-0000-7000-8000-000000000011', now(), '019b0000-0000-7000-8000-000000000011', '019b0000-0000-7000-8000-000000000094', '019b0000-0000-7000-8000-000000000072', 1);

INSERT INTO file_version (id, tenant_id, file_id, version_no, blob_id, size_bytes, content_type, checksum_algorithm, checksum_value, created_by, source) VALUES
  ('019b0000-0000-7000-8000-000000000072', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000062', 1, '019b0000-0000-7000-8000-000000000053', 5, 'text/plain', 'sha256', 'seed-trashed-checksum', '019b0000-0000-7000-8000-000000000011', 'upload');

INSERT INTO upload_session (
  id, tenant_id, space_id, parent_id, name, content_type, size_bytes, mode,
  status, strategy, blob_id, bucket, object_key, part_size_bytes, part_count,
  checksum_algorithm, expires_at, idle_expires_at, created_by
) VALUES (
  '019b0000-0000-7000-8000-000000000091', '019b0000-0000-7000-8000-000000000001',
  '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000041', 'pending.txt',
  'text/plain', 0, 'proxy', 'uploading', 'single', '019b0000-0000-7000-8000-000000000052',
  'cloudfile-test', 'blobs/019b0000-0000-7000-8000-000000000052', 0, 0, 'crc64nvme',
  now() + interval '1 hour', now() + interval '30 minutes', '019b0000-0000-7000-8000-000000000011'
);

INSERT INTO quota_ledger (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) VALUES
  ('019b0000-0000-7000-8000-000000000092', '019b0000-0000-7000-8000-000000000001', '019b0000-0000-7000-8000-000000000031', NULL, 'settle', 17);

INSERT INTO share_link (
  id, tenant_id, node_type, node_id, token_hash, token_prefix, permission,
  max_downloads, max_views, pinned_version_id, created_by
) VALUES (
  '019b0000-0000-7000-8000-000000000081', '019b0000-0000-7000-8000-000000000001',
  'file', '019b0000-0000-7000-8000-000000000061',
  'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'cfsh_seed',
  'read', 10, 20, '019b0000-0000-7000-8000-000000000071', '019b0000-0000-7000-8000-000000000011'
);

INSERT INTO share_access_session (id, share_link_id, token_hash, expires_at) VALUES
  ('019b0000-0000-7000-8000-000000000082', '019b0000-0000-7000-8000-000000000081',
   'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', now() + interval '1 hour');

INSERT INTO node_grant (id, tenant_id, node_type, node_id, grantee_type, grantee_id, permission, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000083', '019b0000-0000-7000-8000-000000000001',
   'folder', '019b0000-0000-7000-8000-000000000041', 'user', '019b0000-0000-7000-8000-000000000012', 'viewer', '019b0000-0000-7000-8000-000000000011');

INSERT INTO space_sync_state (space_id, generation, base_seq, last_seq, pruned_through_seq, snapshot_ready_at) VALUES
  ('019b0000-0000-7000-8000-000000000031', 1, 0, 1, 0, now());

INSERT INTO sync_change (space_id, seq, generation, tenant_id, node_type, node_id, operation, payload) VALUES
  ('019b0000-0000-7000-8000-000000000031', 1, 1, '019b0000-0000-7000-8000-000000000001',
   'file', '019b0000-0000-7000-8000-000000000061', 'upsert', '{"name":"report.txt","kind":"file"}');

INSERT INTO audit_log (id, tenant_id, actor_user_id, action, target_type, target_id, metadata) VALUES
  ('019b0000-0000-7000-8000-000000000106', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000011', 'file.uploaded', 'file',
   '019b0000-0000-7000-8000-000000000061', '{"name":"report.txt"}');

INSERT INTO task (id, kind, queue, payload, status, idempotency_key, attempts, max_attempts) VALUES
  ('019b0000-0000-7000-8000-000000000084', 'cleanup.orphans', 'cleanup', '{"seed":true}', 'available', 'seed:task:1', 0, 8);

INSERT INTO webhook (id, tenant_id, name, url, secret, events, enabled, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000085', '019b0000-0000-7000-8000-000000000001',
   'Seed Hook', 'https://example.test/hook', 'seed-webhook-secret', ARRAY['*']::text[], TRUE,
   '019b0000-0000-7000-8000-000000000011');

INSERT INTO webhook_delivery (id, tenant_id, webhook_id, event_id, event_action, payload, status, attempts) VALUES
  ('019b0000-0000-7000-8000-000000000086', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000085', '019b0000-0000-7000-8000-000000000199',
   'file.uploaded', '{"seed":true}', 'pending', 0);

INSERT INTO file_request (id, tenant_id, space_id, folder_id, token_hash, token_prefix, title, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000087', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000041',
   'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc', 'cfr_seed', 'Seed request',
   '019b0000-0000-7000-8000-000000000011');

INSERT INTO file_request_upload (upload_id, request_id, tenant_id, file_name) VALUES
  ('019b0000-0000-7000-8000-000000000091', '019b0000-0000-7000-8000-000000000087',
   '019b0000-0000-7000-8000-000000000001', 'pending.txt');

INSERT INTO preview_pack (id, tenant_id, bucket, object_key, status, size_bytes, sealed_at) VALUES
  ('019b0000-0000-7000-8000-000000000095', '019b0000-0000-7000-8000-000000000001',
   'cloudfile-test', 'previews/pack-019b0000-0000-7000-8000-000000000095', 'sealed', 100, now());

INSERT INTO preview_asset (
  id, tenant_id, source_blob_id, variant, spec_version, generator_version,
  status, content_type, width, height, byte_length, pack_id, pack_offset, pack_length
) VALUES (
  '019b0000-0000-7000-8000-000000000096', '019b0000-0000-7000-8000-000000000001',
  '019b0000-0000-7000-8000-000000000051', 'sm', 1, 1, 'ready', 'image/webp', 1, 1, 100,
  '019b0000-0000-7000-8000-000000000095', 0, 100
);

INSERT INTO dav_lock (id, tenant_id, space_id, node_path, node_type, node_id, lock_token_hash, owner_user_id, scope, depth, timeout_seconds, expires_at) VALUES
  ('019b0000-0000-7000-8000-000000000097', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000031', '/Docs/report.txt', 'file',
   '019b0000-0000-7000-8000-000000000061',
   'dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd',
   '019b0000-0000-7000-8000-000000000011', 'exclusive', '0', 3600, now() + interval '1 hour');

INSERT INTO oidc_provider (id, tenant_id, slug, issuer, client_id) VALUES
  ('019b0000-0000-7000-8000-000000000098', '019b0000-0000-7000-8000-000000000001',
   'dex', 'https://seed.example.test/dex', 'seed-client');

INSERT INTO external_identity (id, user_id, provider_id, issuer, subject, email) VALUES
  ('019b0000-0000-7000-8000-000000000099', '019b0000-0000-7000-8000-000000000012',
   '019b0000-0000-7000-8000-000000000098', 'https://seed.example.test/dex', 'seed-subject', 'alice@example.test');

INSERT INTO oidc_login_flow (id, provider_id, state_hash, nonce, code_verifier, redirect_uri, expires_at) VALUES
  ('019b0000-0000-7000-8000-000000000100', '019b0000-0000-7000-8000-000000000098',
   'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee', 'seed-nonce',
   '0123456789012345678901234567890123456789012345', 'https://seed.example.test/callback', now() + interval '10 minutes');

INSERT INTO user_session (id, user_id, token_hash, auth_method, expires_at) VALUES
  ('019b0000-0000-7000-8000-000000000101', '019b0000-0000-7000-8000-000000000011',
   'ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff', 'local_admin', now() + interval '1 day');

INSERT INTO api_token (id, user_id, name, token_prefix, token_hash, scopes) VALUES
  ('019b0000-0000-7000-8000-000000000102', '019b0000-0000-7000-8000-000000000011', 'Seed token',
   'cfat_seed', '1111111111111111111111111111111111111111111111111111111111111111',
   ARRAY['spaces:read', 'spaces:write']::text[]);

INSERT INTO cli_device_auth (id, device_code_hash, user_code_hash, client_name, scopes, status, interval_seconds, expires_at) VALUES
  ('019b0000-0000-7000-8000-000000000103', '2222222222222222222222222222222222222222222222222222222222222222',
   '3333333333333333333333333333333333333333333333333333333333333333', 'seed-cli',
   ARRAY['spaces:read']::text[], 'pending', 5, now() + interval '10 minutes');

INSERT INTO user_totp (user_id, tenant_id, secret_ciphertext, enabled, setup_started_at, enabled_at, last_used_step) VALUES
  ('019b0000-0000-7000-8000-000000000011', '019b0000-0000-7000-8000-000000000001',
   'seed-encrypted-secret', TRUE, now() - interval '1 day', now() - interval '1 day', 100);

INSERT INTO user_totp_recovery_code (id, user_id, code_hash) VALUES
  ('019b0000-0000-7000-8000-000000000105', '019b0000-0000-7000-8000-000000000011', 'seed-recovery-hash');

INSERT INTO mfa_challenge (id, tenant_id, user_id, auth_method, token_hash, expires_at, failed_attempts) VALUES
  ('019b0000-0000-7000-8000-000000000104', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000011', 'local_admin',
   '4444444444444444444444444444444444444444444444444444444444444444', now() + interval '5 minutes', 0);

INSERT INTO copy_job (id, tenant_id, space_id, target_space_id, source_folder_id, target_name, created_by) VALUES
  ('019b0000-0000-7000-8000-000000000093', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000031', '019b0000-0000-7000-8000-000000000031',
   '019b0000-0000-7000-8000-000000000041', 'Docs Copy', '019b0000-0000-7000-8000-000000000011');

INSERT INTO trash_batch (id, tenant_id, actor_id, kind, total) VALUES
  ('019b0000-0000-7000-8000-000000000094', '019b0000-0000-7000-8000-000000000001',
   '019b0000-0000-7000-8000-000000000011', 'purge', 1);

INSERT INTO trash_batch_item (batch_id, tenant_id, position, node_type, node_id) VALUES
  ('019b0000-0000-7000-8000-000000000094', '019b0000-0000-7000-8000-000000000001', 0,
   'file', '019b0000-0000-7000-8000-000000000062');

COMMIT;
