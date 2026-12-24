-- Stage 1: identity projection, local administrator credentials, sessions,
-- emergency mode, API tokens, teams, spaces, basic file metadata and audit.
--
-- Every tenant-owned table carries explicit tenant-aware foreign keys so a
-- row can never reference a user, team, space, folder or blob from another
-- tenant, even if application code has a bug.

CREATE TABLE tenant (
    id UUID PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,62}$'),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE app_user (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
    email TEXT CHECK (email IS NULL OR length(trim(email)) > 0),
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'disabled')),
    is_platform_admin BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id)
);

CREATE INDEX app_user_tenant_idx ON app_user (tenant_id);
CREATE INDEX app_user_email_idx ON app_user (tenant_id, lower(email));

CREATE TABLE oidc_provider (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    slug TEXT NOT NULL CHECK (slug ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    issuer TEXT NOT NULL UNIQUE CHECK (length(trim(issuer)) > 0),
    client_id TEXT NOT NULL CHECK (length(trim(client_id)) > 0),
    scopes TEXT NOT NULL DEFAULT 'openid profile email',
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    auto_provision BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, slug),
    UNIQUE (tenant_id, id)
);

CREATE TABLE external_identity (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    provider_id UUID REFERENCES oidc_provider(id) ON DELETE SET NULL,
    issuer TEXT NOT NULL CHECK (length(trim(issuer)) > 0),
    subject TEXT NOT NULL CHECK (length(trim(subject)) > 0),
    email TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_login_at TIMESTAMPTZ,
    UNIQUE (issuer, subject)
);

CREATE INDEX external_identity_user_idx ON external_identity (user_id);

CREATE TABLE local_credential (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL UNIQUE REFERENCES app_user(id) ON DELETE CASCADE,
    username TEXT NOT NULL CHECK (username ~ '^[A-Za-z0-9._-]{3,64}$'),
    password_hash TEXT NOT NULL CHECK (length(password_hash) > 0),
    last_rotated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    disabled_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX local_credential_username_idx
    ON local_credential (lower(username));

CREATE TABLE emergency_mode (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    activated_by UUID NOT NULL REFERENCES app_user(id) ON DELETE RESTRICT,
    reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    activated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    deactivated_at TIMESTAMPTZ,
    deactivated_by UUID REFERENCES app_user(id) ON DELETE RESTRICT,
    CONSTRAINT emergency_mode_window CHECK (expires_at > activated_at),
    CONSTRAINT emergency_mode_deactivation CHECK (
        deactivated_at IS NULL OR deactivated_at >= activated_at
    )
);

-- At most one open emergency window exists. A new activation must first close
-- an expired window; the expiry time still bounds every request.
CREATE UNIQUE INDEX emergency_mode_single_open_idx
    ON emergency_mode ((true))
    WHERE deactivated_at IS NULL;

CREATE INDEX emergency_mode_tenant_idx ON emergency_mode (tenant_id, activated_at DESC);

CREATE TABLE user_session (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    emergency_mode_id UUID REFERENCES emergency_mode(id) ON DELETE RESTRICT,
    token_hash TEXT NOT NULL UNIQUE,
    auth_method TEXT NOT NULL
        CHECK (auth_method IN ('local_admin', 'oidc', 'emergency')),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    revoked_at TIMESTAMPTZ,
    CONSTRAINT user_session_emergency_consistent CHECK (
        (auth_method = 'emergency' AND emergency_mode_id IS NOT NULL)
        OR (auth_method <> 'emergency' AND emergency_mode_id IS NULL)
    )
);

CREATE INDEX user_session_user_idx ON user_session (user_id);
CREATE INDEX user_session_expiry_idx ON user_session (expires_at)
    WHERE revoked_at IS NULL;

CREATE TABLE api_token (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_user(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    token_prefix TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    scopes TEXT[] NOT NULL DEFAULT '{}',
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX api_token_user_idx ON api_token (user_id);

CREATE TABLE team (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    description TEXT NOT NULL DEFAULT '',
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id)
);

CREATE UNIQUE INDEX team_tenant_name_idx ON team (tenant_id, lower(name));

CREATE TABLE team_member (
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    team_id UUID NOT NULL,
    user_id UUID NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (team_id, user_id),
    CONSTRAINT team_member_team_same_tenant
        FOREIGN KEY (tenant_id, team_id) REFERENCES team (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT team_member_user_same_tenant
        FOREIGN KEY (tenant_id, user_id) REFERENCES app_user (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX team_member_user_idx ON team_member (user_id);

CREATE TABLE space (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    description TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL CHECK (kind IN ('personal', 'team')),
    owner_user_id UUID,
    team_id UUID,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT space_kind_consistent CHECK (
        (kind = 'personal' AND owner_user_id IS NOT NULL AND team_id IS NULL)
        OR (kind = 'team' AND owner_user_id IS NULL AND team_id IS NOT NULL)
    ),
    CONSTRAINT space_owner_same_tenant
        FOREIGN KEY (tenant_id, owner_user_id) REFERENCES app_user (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT space_team_same_tenant
        FOREIGN KEY (tenant_id, team_id) REFERENCES team (tenant_id, id) ON DELETE CASCADE,
    UNIQUE (tenant_id, id)
);

CREATE UNIQUE INDEX space_personal_owner_idx
    ON space (owner_user_id)
    WHERE kind = 'personal';

CREATE UNIQUE INDEX space_team_name_idx
    ON space (team_id, lower(name))
    WHERE kind = 'team';

CREATE INDEX space_tenant_idx ON space (tenant_id);

CREATE TABLE space_member (
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    user_id UUID NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'editor', 'viewer')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, user_id),
    CONSTRAINT space_member_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT space_member_user_same_tenant
        FOREIGN KEY (tenant_id, user_id) REFERENCES app_user (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX space_member_user_idx ON space_member (user_id);

CREATE TABLE blob (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    bucket TEXT NOT NULL CHECK (length(trim(bucket)) > 0),
    object_key TEXT NOT NULL CHECK (length(trim(object_key)) > 0),
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    checksum_algorithm TEXT,
    checksum_value TEXT,
    content_type TEXT,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'committed', 'deleted')),
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (bucket, object_key),
    UNIQUE (tenant_id, id)
);

CREATE TABLE folder (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    parent_id UUID,
    name TEXT NOT NULL CHECK (
        length(name) BETWEEN 1 AND 255 AND name !~ '[/\x00]' AND length(trim(name)) > 0
    ),
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at TIMESTAMPTZ,
    CONSTRAINT folder_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT folder_parent_same_space
        FOREIGN KEY (tenant_id, space_id, parent_id)
        REFERENCES folder (tenant_id, space_id, id) ON DELETE RESTRICT,
    UNIQUE (tenant_id, space_id, id)
);

CREATE UNIQUE INDEX folder_root_name_idx
    ON folder (space_id, lower(name))
    WHERE parent_id IS NULL AND deleted_at IS NULL;

CREATE UNIQUE INDEX folder_child_name_idx
    ON folder (space_id, parent_id, lower(name))
    WHERE parent_id IS NOT NULL AND deleted_at IS NULL;

CREATE INDEX folder_parent_idx ON folder (parent_id)
    WHERE deleted_at IS NULL;

CREATE TABLE file (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,
    parent_id UUID,
    name TEXT NOT NULL CHECK (
        length(name) BETWEEN 1 AND 255 AND name !~ '[/\x00]' AND length(trim(name)) > 0
    ),
    size_bytes BIGINT NOT NULL DEFAULT 0 CHECK (size_bytes >= 0),
    content_type TEXT,
    blob_id UUID,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at TIMESTAMPTZ,
    CONSTRAINT file_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT file_parent_same_space
        FOREIGN KEY (tenant_id, space_id, parent_id)
        REFERENCES folder (tenant_id, space_id, id) ON DELETE RESTRICT,
    CONSTRAINT file_blob_same_tenant
        FOREIGN KEY (tenant_id, blob_id) REFERENCES blob (tenant_id, id) ON DELETE SET NULL (blob_id),
    UNIQUE (tenant_id, space_id, id)
);

CREATE UNIQUE INDEX file_root_name_idx
    ON file (space_id, lower(name))
    WHERE parent_id IS NULL AND deleted_at IS NULL;

CREATE UNIQUE INDEX file_child_name_idx
    ON file (space_id, parent_id, lower(name))
    WHERE parent_id IS NOT NULL AND deleted_at IS NULL;

CREATE INDEX file_parent_idx ON file (parent_id)
    WHERE deleted_at IS NULL;

CREATE TABLE node_grant (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    node_type TEXT NOT NULL CHECK (node_type IN ('folder', 'file')),
    node_id UUID NOT NULL,
    grantee_type TEXT NOT NULL CHECK (grantee_type IN ('user', 'team')),
    grantee_id UUID NOT NULL,
    permission TEXT NOT NULL CHECK (permission IN ('viewer', 'editor', 'admin')),
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (node_type, node_id, grantee_type, grantee_id)
);

CREATE INDEX node_grant_grantee_idx ON node_grant (grantee_type, grantee_id);

CREATE TABLE audit_log (
    id UUID PRIMARY KEY,
    tenant_id UUID REFERENCES tenant(id) ON DELETE SET NULL,
    actor_user_id UUID REFERENCES app_user(id) ON DELETE SET NULL,
    action TEXT NOT NULL CHECK (length(trim(action)) > 0),
    target_type TEXT,
    target_id UUID,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX audit_log_tenant_time_idx ON audit_log (tenant_id, created_at DESC);
CREATE INDEX audit_log_actor_time_idx ON audit_log (actor_user_id, created_at DESC);
