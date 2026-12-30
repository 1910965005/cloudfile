use cloudfile_sdk::dto::{
    ActivityEventDto, AuthMeResponse, FileDto, FolderDto, PersonalStorageDto, SearchResponse,
    SpaceDto, SyncChangesResponse, SyncSnapshotResponse, UploadPartsResponse, UploadSessionDto,
    VersionDto,
};
use serde_json::{Value, json};

const OPENAPI: &str = include_str!("../../../openapi/openapi.json");

fn openapi_spec() -> Value {
    serde_json::from_str(OPENAPI).expect("valid openapi json")
}

#[test]
fn core_dtos_match_openapi_paths_and_fields() {
    let spec = openapi_spec();
    let paths = &spec["paths"];
    let schemas = &spec["components"]["schemas"];
    let checks: &[(&str, &str, &str, &[&str])] = &[
        (
            "/api/v1/auth/me",
            "get",
            "AuthMeResponse",
            &["user", "method"],
        ),
        (
            "/api/v1/auth/me/storage",
            "get",
            "PersonalStorageDto",
            &[
                "spaceId",
                "spaceName",
                "quotaBytes",
                "usedBytes",
                "reservedBytes",
                "remainingBytes",
                "fileCount",
                "folderCount",
                "updatedAt",
            ],
        ),
        (
            "/api/v1/spaces",
            "get",
            "SpaceDto",
            &["id", "name", "kind", "role"],
        ),
        (
            "/api/v1/spaces/{space_id}",
            "get",
            "SpaceDto",
            &["id", "name"],
        ),
        (
            "/api/v1/files/{file_id}",
            "get",
            "FileDto",
            &["id", "spaceId", "name", "sizeBytes"],
        ),
        (
            "/api/v1/folders/{folder_id}",
            "get",
            "FolderDto",
            &["id", "spaceId", "name"],
        ),
        (
            "/api/v1/files/{file_id}/versions",
            "get",
            "VersionDto",
            &["id", "fileId", "versionNo", "isPinned", "isCurrent"],
        ),
        (
            "/api/v1/uploads/{upload_id}",
            "get",
            "UploadSessionDto",
            &["id", "status", "strategy", "partCount", "partSizeBytes"],
        ),
        (
            "/api/v1/uploads/{upload_id}/parts",
            "get",
            "UploadPartsResponse",
            &["upload", "parts"],
        ),
        (
            "/api/v1/spaces/{space_id}/sync/snapshot",
            "get",
            "SyncSnapshotResponse",
            &["spaceId", "generation", "cursor", "entries"],
        ),
        (
            "/api/v1/spaces/{space_id}/changes",
            "get",
            "SyncChangesResponse",
            &["spaceId", "generation", "changes", "nextCursor", "hasMore"],
        ),
        (
            "/api/v1/search",
            "get",
            "SearchResponse",
            &["items", "total", "limit", "offset"],
        ),
        (
            "/api/v1/activity",
            "get",
            "ActivityEventDto",
            &["id", "action", "metadata", "createdAt"],
        ),
    ];

    for (path, method, schema_name, fields) in checks {
        assert!(
            paths
                .get(*path)
                .and_then(|entry| entry.get(*method))
                .is_some(),
            "missing OpenAPI path {method} {path}"
        );
        let properties = &schemas[*schema_name]["properties"];
        assert!(
            properties.is_object(),
            "missing OpenAPI schema properties for {schema_name}"
        );
        for field in *fields {
            assert!(
                properties.get(*field).is_some(),
                "OpenAPI schema {schema_name} is missing field {field}"
            );
        }
    }
}

#[test]
fn core_dtos_deserialize_and_ignore_unknown_fields() {
    let user_id = uuid::Uuid::now_v7();
    let tenant_id = uuid::Uuid::now_v7();
    let raw_me = json!({
        "user": {
            "id": user_id,
            "tenantId": tenant_id,
            "displayName": "Test User",
            "status": "active",
            "isPlatformAdmin": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z",
            "unknownFutureField": true
        },
        "method": "api_token",
        "apiScopes": ["spaces:read", "spaces:write"],
        "unknownFutureField": 42
    });
    let me: AuthMeResponse = serde_json::from_value(raw_me).expect("auth/me DTO");
    assert_eq!(me.user.id, user_id);
    assert_eq!(me.method, "api_token");
    assert_eq!(me.api_scopes.as_ref().map(Vec::len), Some(2));

    let raw_space = json!({
        "id": uuid::Uuid::now_v7(),
        "tenantId": tenant_id,
        "name": "Personal",
        "description": "",
        "kind": "personal",
        "role": "owner",
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z",
        "unknownField": null
    });
    let space: SpaceDto = serde_json::from_value(raw_space).expect("space DTO");
    assert_eq!(space.name, "Personal");

    let raw_file = json!({
        "id": uuid::Uuid::now_v7(),
        "tenantId": tenant_id,
        "spaceId": space.id,
        "name": "report.txt",
        "sizeBytes": 12,
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z",
        "extra": true
    });
    let file: FileDto = serde_json::from_value(raw_file).expect("file DTO");
    assert_eq!(file.size_bytes, 12);

    let raw_folder = json!({
        "id": uuid::Uuid::now_v7(),
        "tenantId": tenant_id,
        "spaceId": space.id,
        "name": "Docs",
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    });
    let folder: FolderDto = serde_json::from_value(raw_folder).expect("folder DTO");
    assert_eq!(folder.name, "Docs");

    let raw_version = json!({
        "id": uuid::Uuid::now_v7(),
        "fileId": file.id,
        "versionNo": 1,
        "sizeBytes": 12,
        "createdAt": "2026-01-01T00:00:00Z",
        "source": "upload",
        "isPinned": false,
        "isCurrent": true
    });
    let version: VersionDto = serde_json::from_value(raw_version).expect("version DTO");
    assert_eq!(version.version_no, 1);

    let raw_storage = json!({
        "spaceId": space.id,
        "spaceName": "Personal",
        "quotaBytes": 100,
        "usedBytes": 12,
        "reservedBytes": 0,
        "remainingBytes": 88,
        "fileCount": 1,
        "folderCount": 1,
        "updatedAt": "2026-01-01T00:00:00Z"
    });
    let storage: PersonalStorageDto = serde_json::from_value(raw_storage).expect("storage DTO");
    assert_eq!(storage.remaining_bytes, 88);

    let raw_upload = json!({
        "id": uuid::Uuid::now_v7(),
        "tenantId": tenant_id,
        "spaceId": space.id,
        "name": "report.txt",
        "sizeBytes": 12,
        "mode": "proxy",
        "fallbackUsed": false,
        "status": "created",
        "strategy": "single",
        "blobId": uuid::Uuid::now_v7(),
        "partSizeBytes": 12,
        "partCount": 1,
        "checksumAlgorithm": "crc64nvme",
        "expiresAt": "2026-01-02T00:00:00Z",
        "idleExpiresAt": "2026-01-01T01:00:00Z",
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    });
    let upload: UploadSessionDto = serde_json::from_value(raw_upload.clone()).expect("upload DTO");
    assert_eq!(upload.status, "created");
    let parts: UploadPartsResponse = serde_json::from_value(json!({
        "upload": raw_upload,
        "parts": [{"partNumber": 1, "etag": "etag-1"}]
    }))
    .expect("upload parts DTO");
    assert_eq!(parts.parts.len(), 1);

    let raw_snapshot = json!({
        "spaceId": space.id,
        "generation": 1,
        "cursor": "v2:1:1",
        "entries": [{
            "kind": "file",
            "nodeId": file.id,
            "payload": {
                "name": "report.txt",
                "updatedAt": "2026-01-01T00:00:00Z",
                "sizeBytes": 12,
                "future": true
            }
        }]
    });
    let snapshot: SyncSnapshotResponse =
        serde_json::from_value(raw_snapshot).expect("snapshot DTO");
    assert_eq!(snapshot.entries.len(), 1);

    let raw_changes = json!({
        "spaceId": space.id,
        "generation": 1,
        "changes": [{
            "seq": 1,
            "kind": "file",
            "nodeId": file.id,
            "operation": "upsert",
            "payload": {"name": "report.txt", "updatedAt": "2026-01-01T00:00:00Z"}
        }],
        "nextCursor": "v2:1:1",
        "hasMore": false
    });
    let changes: SyncChangesResponse = serde_json::from_value(raw_changes).expect("changes DTO");
    assert_eq!(changes.changes.len(), 1);

    let raw_search = json!({
        "items": [{
            "kind": "file",
            "nodeId": file.id,
            "name": "report.txt",
            "spaceId": space.id,
            "spaceName": "Personal",
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z",
            "tags": [],
            "favorite": false,
            "commentCount": 0,
            "matchedFields": ["name"]
        }],
        "total": 1,
        "limit": 50,
        "offset": 0
    });
    let search: SearchResponse = serde_json::from_value(raw_search).expect("search DTO");
    assert_eq!(search.items.len(), 1);

    let activity: Vec<ActivityEventDto> = serde_json::from_value(json!([{
        "id": uuid::Uuid::now_v7(),
        "action": "file.uploaded",
        "metadata": {"name": "report.txt"},
        "createdAt": "2026-01-01T00:00:00Z"
    }]))
    .expect("activity DTO");
    assert_eq!(activity.len(), 1);
}
