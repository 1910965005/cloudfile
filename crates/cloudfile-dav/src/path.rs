use chrono::{DateTime, Utc};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use sqlx::PgPool;
use uuid::Uuid;

use cloudfile::{
    metadata::{self, DirectoryEntry, File, Folder, MetadataError, NodeRef},
    spaces::{self, Space, SpaceError, SpaceRole},
};

use crate::error::DavError;

const PATH_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'/')
    .add(b'\\')
    .add(b'[')
    .add(b']')
    .add(b'^')
    .add(b'|');

pub fn encode_segment(segment: &str) -> String {
    utf8_percent_encode(segment, PATH_SEGMENT).to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DavPath {
    Root,
    Me {
        segments: Vec<String>,
    },
    Space {
        space_id: Uuid,
        segments: Vec<String>,
    },
}

/// Parse a raw URI path below `/dav` into a space-relative path. Dot segments,
/// encoded slashes, backslashes and NUL bytes are rejected.
pub fn parse_dav_path(raw_path: &str) -> Result<DavPath, DavError> {
    let Some(rest) = raw_path.strip_prefix("/dav") else {
        return Err(DavError::not_found());
    };
    if rest.is_empty() || rest == "/" {
        return Ok(DavPath::Root);
    }
    if !rest.starts_with('/') {
        return Err(DavError::not_found());
    }
    let mut segments = Vec::new();
    for raw in rest.trim_start_matches('/').split('/') {
        if raw.is_empty() {
            continue;
        }
        let decoded = percent_decode_str(raw)
            .decode_utf8()
            .map_err(|_| DavError::bad_request("path is not valid UTF-8"))?;
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
            || decoded.contains('\0')
            || decoded.chars().count() > 255
        {
            return Err(DavError::bad_request("invalid path segment"));
        }
        segments.push(decoded.into_owned());
    }
    if segments.is_empty() {
        return Ok(DavPath::Root);
    }
    if segments[0] == "me" {
        return Ok(DavPath::Me {
            segments: segments[1..].to_vec(),
        });
    }
    if segments[0] == "spaces" {
        if segments.len() < 2 {
            return Ok(DavPath::Root);
        }
        let space_id =
            Uuid::parse_str(&segments[1]).map_err(|_| DavError::bad_request("invalid space id"))?;
        return Ok(DavPath::Space {
            space_id,
            segments: segments[2..].to_vec(),
        });
    }
    Err(DavError::not_found())
}

#[derive(Debug, Clone)]
pub struct SpaceContext {
    pub space: Space,
    pub role: SpaceRole,
    pub root_href: String,
}

impl SpaceContext {
    pub fn tenant_id(&self) -> Uuid {
        self.space.tenant_id
    }

    pub fn space_id(&self) -> Uuid {
        self.space.id
    }
}

pub fn map_space_error(error: SpaceError) -> DavError {
    match error {
        SpaceError::Database(error) => {
            tracing::error!(error = %error, "dav space database error");
            DavError::new(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal server error",
            )
        }
        SpaceError::Validation(message) => DavError::bad_request(message),
        SpaceError::NotFound => DavError::not_found(),
        SpaceError::Forbidden => DavError::forbidden("permission denied"),
        SpaceError::Conflict(message) => DavError::conflict(message),
    }
}

pub fn map_metadata_error(error: MetadataError) -> DavError {
    match error {
        MetadataError::Database(error) => {
            tracing::error!(error = %error, "dav metadata database error");
            DavError::new(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal server error",
            )
        }
        MetadataError::Validation(message) => DavError::bad_request(message),
        MetadataError::NotFound => DavError::not_found(),
        MetadataError::Forbidden => DavError::forbidden("permission denied"),
        MetadataError::Conflict(message) => DavError::conflict(message),
    }
}

pub async fn space_context(
    pool: &PgPool,
    actor_id: Uuid,
    path: &DavPath,
) -> Result<Option<SpaceContext>, DavError> {
    match path {
        DavPath::Root => Ok(None),
        DavPath::Me { .. } => {
            let space = spaces::ensure_personal_space(pool, actor_id)
                .await
                .map_err(map_space_error)?;
            let (space, role) = spaces::get_space(pool, actor_id, space.id)
                .await
                .map_err(map_space_error)?;
            Ok(Some(SpaceContext {
                space,
                role,
                root_href: "/dav/me/".to_owned(),
            }))
        }
        DavPath::Space { space_id, .. } => {
            let (space, role) = spaces::get_space(pool, actor_id, *space_id)
                .await
                .map_err(map_space_error)?;
            Ok(Some(SpaceContext {
                root_href: format!("/dav/spaces/{}/", space.id),
                space,
                role,
            }))
        }
    }
}

#[derive(Debug, Clone)]
pub enum Node {
    Folder(Folder),
    File(File),
}

impl Node {
    pub fn id(&self) -> Uuid {
        match self {
            Self::Folder(folder) => folder.id,
            Self::File(file) => file.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Folder(folder) => &folder.name,
            Self::File(file) => &file.name,
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self, Self::Folder(_))
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        match self {
            Self::Folder(folder) => folder.created_at,
            Self::File(file) => file.created_at,
        }
    }

    pub fn updated_at(&self) -> DateTime<Utc> {
        match self {
            Self::Folder(folder) => folder.updated_at,
            Self::File(file) => file.updated_at,
        }
    }

    pub fn etag(&self) -> String {
        match self {
            Self::Folder(folder) => format!("\"folder-{}\"", folder.id),
            Self::File(file) => match file.blob_id {
                Some(blob_id) => format!("\"{blob_id}\""),
                None => format!("\"file-{}-{}\"", file.id, file.size_bytes),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedNode {
    pub node: Node,
    pub role: SpaceRole,
    pub segments: Vec<String>,
}

pub async fn effective_role(
    pool: &PgPool,
    actor_id: Uuid,
    node: &Node,
) -> Result<Option<SpaceRole>, DavError> {
    let node_ref = match node {
        Node::Folder(folder) => NodeRef::Folder(folder.id),
        Node::File(file) => NodeRef::File(file.id),
    };
    match metadata::effective_role(pool, actor_id, node_ref).await {
        Ok(role) => Ok(Some(role)),
        Err(MetadataError::NotFound) => Ok(None),
        Err(error) => Err(map_metadata_error(error)),
    }
}

async fn lookup_child_node(
    pool: &PgPool,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> Result<Option<Node>, DavError> {
    let folder = sqlx::query_as::<_, Folder>(
        "SELECT id, tenant_id, space_id, parent_id, name, created_by, created_at, updated_at \
         FROM node WHERE tenant_id = $1 AND space_id = $2 AND kind = 'folder' \
           AND parent_id IS NOT DISTINCT FROM $3::uuid AND name = $4 AND deleted_at IS NULL \
           AND staging_job_id IS NULL",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "dav child lookup failed");
        DavError::new(
            http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal server error",
        )
    })?;
    if let Some(folder) = folder {
        return Ok(Some(Node::Folder(folder)));
    }
    let file = sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                content_type, blob_id, created_by, created_at, updated_at \
         FROM node WHERE tenant_id = $1 AND space_id = $2 AND kind = 'file' \
           AND parent_id IS NOT DISTINCT FROM $3::uuid AND name = $4 AND deleted_at IS NULL",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "dav child lookup failed");
        DavError::new(
            http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal server error",
        )
    })?;
    Ok(file.map(Node::File))
}

/// Resolve all path segments, requiring viewer access at every folder and at
/// the final node. Returns `None` when the path does not exist or is hidden by
/// permissions.
pub async fn resolve_node(
    pool: &PgPool,
    actor_id: Uuid,
    space: &SpaceContext,
    segments: &[String],
) -> Result<Option<ResolvedNode>, DavError> {
    if segments.is_empty() {
        if space.role < SpaceRole::Viewer {
            return Err(DavError::not_found());
        }
        return Ok(Some(ResolvedNode {
            node: Node::Folder(root_folder_stub(space)),
            role: space.role,
            segments: Vec::new(),
        }));
    }
    let mut parent_id: Option<Uuid> = None;
    for (index, segment) in segments.iter().enumerate() {
        let Some(node) = lookup_child_node(
            pool,
            space.tenant_id(),
            space.space_id(),
            parent_id,
            segment,
        )
        .await?
        else {
            return Ok(None);
        };
        let Some(role) = effective_role(pool, actor_id, &node).await? else {
            return Ok(None);
        };
        if role < SpaceRole::Viewer {
            return Ok(None);
        }
        if index + 1 == segments.len() {
            return Ok(Some(ResolvedNode {
                node,
                role,
                segments: segments.to_vec(),
            }));
        }
        match node {
            Node::Folder(folder) => parent_id = Some(folder.id),
            Node::File(_) => return Ok(None),
        }
    }
    Ok(None)
}

/// A synthetic root folder used only for metadata (id is nil). Never persist
/// or use its ID in queries.
pub fn root_folder_stub(space: &SpaceContext) -> Folder {
    Folder {
        id: Uuid::nil(),
        tenant_id: space.space.tenant_id,
        space_id: space.space.id,
        parent_id: None,
        name: space.space.name.clone(),
        created_by: space.space.created_by,
        created_at: space.space.created_at,
        updated_at: space.space.updated_at,
    }
}

/// Resolve the parent folder of a child path and return `(parent_id, role)`.
/// `Err(())` means an intermediate component is missing or not a folder.
pub async fn resolve_parent(
    pool: &PgPool,
    actor_id: Uuid,
    space: &SpaceContext,
    segments: &[String],
) -> Result<Result<(Option<Uuid>, SpaceRole), ()>, DavError> {
    if segments.is_empty() {
        return Err(DavError::bad_request("a resource name is required"));
    }
    let mut parent_id: Option<Uuid> = None;
    let mut parent_role = space.role;
    for segment in &segments[..segments.len() - 1] {
        let Some(node) = lookup_child_node(
            pool,
            space.tenant_id(),
            space.space_id(),
            parent_id,
            segment,
        )
        .await?
        else {
            return Ok(Err(()));
        };
        let Node::Folder(folder) = node else {
            return Ok(Err(()));
        };
        let Some(role) = effective_role(pool, actor_id, &Node::Folder(folder.clone())).await?
        else {
            return Ok(Err(()));
        };
        if role < SpaceRole::Viewer {
            return Ok(Err(()));
        }
        parent_role = role;
        parent_id = Some(folder.id);
    }
    Ok(Ok((parent_id, parent_role)))
}

/// Look up an existing child without requiring a path walk.
pub async fn lookup_child(
    pool: &PgPool,
    actor_id: Uuid,
    space: &SpaceContext,
    parent_id: Option<Uuid>,
    name: &str,
) -> Result<Option<ResolvedNode>, DavError> {
    let Some(node) =
        lookup_child_node(pool, space.tenant_id(), space.space_id(), parent_id, name).await?
    else {
        return Ok(None);
    };
    let Some(role) = effective_role(pool, actor_id, &node).await? else {
        return Ok(None);
    };
    if role < SpaceRole::Viewer {
        return Ok(None);
    }
    Ok(Some(ResolvedNode {
        node,
        role,
        segments: Vec::new(),
    }))
}

pub async fn list_children(
    pool: &PgPool,
    actor_id: Uuid,
    space: &SpaceContext,
    folder_id: Option<Uuid>,
) -> Result<Vec<Node>, DavError> {
    let entries = match folder_id {
        Some(folder_id) => metadata::list_folder_entries(pool, actor_id, folder_id)
            .await
            .map_err(map_metadata_error)?,
        None => metadata::list_space_entries(pool, actor_id, space.space_id(), None)
            .await
            .map_err(map_metadata_error)?,
    };
    Ok(entries
        .into_iter()
        .map(|entry| match entry {
            DirectoryEntry::Folder(folder) => Node::Folder(folder),
            DirectoryEntry::File(file) => Node::File(file),
        })
        .collect())
}

pub fn relative_lock_path(segments: &[String]) -> String {
    if segments.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", segments.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dav_path_rejects_traversal_and_encoded_separators() {
        for raw in [
            "/dav/me/../secret",
            "/dav/me/%2e%2e/secret",
            "/dav/me/..%2fsecret",
            "/dav/me/%2e%2e%2fsecret",
            "/dav/me/a%2fb",
            "/dav/me/a%5cb",
            "/dav/me/a%00b",
            "/dav/me/%2e",
            "/dav/me/./x",
            "/dav/me/..",
        ] {
            assert!(
                parse_dav_path(raw).is_err(),
                "path should be rejected: {raw}"
            );
        }
        let parsed = parse_dav_path("/dav/me/Docs/hello%20world.txt").expect("valid path");
        match parsed {
            DavPath::Me { segments } => {
                assert_eq!(segments, vec!["Docs", "hello world.txt"]);
            }
            other => panic!("unexpected path: {other:?}"),
        }
    }
}
