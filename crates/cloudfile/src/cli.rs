//! Rust CLI for the public REST API (v0.8 / 7.5).
//!
//! The CLI speaks the same token-authenticated OpenAPI endpoints as external
//! clients: directory browsing, proxy uploads (single/multipart with resume),
//! resumable proxy downloads, recycle bin, versions, share links and sync.

use std::{
    fmt,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use bytes::Bytes;
use clap::{Args, Subcommand, ValueEnum};
use http::{Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Debug, Args)]
pub struct CliArgs {
    /// Base URL of the cloudfile API.
    #[arg(
        long,
        env = "CLOUDFILE_API_URL",
        default_value = "http://127.0.0.1:8080"
    )]
    pub api_url: String,
    /// API token used as a Bearer credential.
    #[arg(long, env = "CLOUDFILE_API_TOKEN", hide_env_values = true)]
    pub token: Option<String>,
    #[command(subcommand)]
    pub command: CliCommand,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum NodeType {
    File,
    Folder,
}

impl NodeType {
    fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum CliCommand {
    /// Show the authenticated user and token scopes.
    Whoami,
    /// List spaces visible to the token owner.
    Spaces,
    /// List space root or folder entries.
    Ls {
        space: Uuid,
        #[arg(long)]
        folder: Option<Uuid>,
    },
    /// Create a folder in a space root or parent folder.
    Mkdir {
        space: Uuid,
        name: String,
        #[arg(long)]
        parent: Option<Uuid>,
    },
    /// Upload a file through a proxy upload session (single or multipart).
    Upload {
        space: Uuid,
        file: PathBuf,
        #[arg(long)]
        parent: Option<Uuid>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        content_type: Option<String>,
        /// Resume an existing upload session id.
        #[arg(long)]
        resume: Option<Uuid>,
        /// Upload as a new version of an existing file.
        #[arg(long)]
        target_file: Option<Uuid>,
    },
    /// Download a file, optionally resuming a partial local file.
    Download {
        file: Uuid,
        output: PathBuf,
        #[arg(long)]
        resume: bool,
    },
    /// List recycle bin entries.
    Trash,
    /// Move a file or folder to the recycle bin.
    Remove { node_type: NodeType, id: Uuid },
    /// Restore a file or folder from the recycle bin.
    Restore { node_type: NodeType, id: Uuid },
    /// List retained versions of a file.
    Versions { file: Uuid },
    /// Restore a historical version as a new current version.
    RestoreVersion { file: Uuid, version: Uuid },
    /// Create a public read-only share link for a file or folder.
    Share {
        node_type: NodeType,
        id: Uuid,
        #[arg(long)]
        expires: Option<String>,
    },
    /// Print sync snapshot or incremental changes.
    Sync {
        space: Uuid,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        /// Ignore cursor and request a snapshot.
        #[arg(long)]
        snapshot: bool,
    },
}

#[derive(Debug)]
struct CliError(String);

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CliError {}

impl From<serde_json::Error> for CliError {
    fn from(error: serde_json::Error) -> Self {
        Self(format!("JSON serialization failed: {error}"))
    }
}

type CliResult<T> = Result<T, CliError>;

fn error(message: impl Into<String>) -> CliError {
    CliError(message.into())
}

type HttpsClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

struct ApiClient {
    base_url: String,
    token: String,
    client: HttpsClient,
}

struct ApiResponse {
    status: StatusCode,
    body: Bytes,
}

impl ApiClient {
    fn new(base_url: &str, token: &str) -> CliResult<Self> {
        #[allow(deprecated)]
        let connector = HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|err| error(format!("TLS roots unavailable: {err}")))?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            client,
        })
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_owned()
        } else {
            format!("{}{}", self.base_url, path)
        }
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        extra_headers: &[(&str, String)],
        body: Option<Bytes>,
    ) -> CliResult<ApiResponse> {
        let url = self.url(path);
        let mut builder = Request::builder()
            .method(method.clone())
            .uri(&url)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::ACCEPT, "application/json");
        let mut has_content_type = false;
        for (name, value) in extra_headers {
            if name.eq_ignore_ascii_case("content-type") {
                has_content_type = true;
            }
            builder = builder.header(*name, value);
        }
        let send_body = if let Some(body) = body {
            builder = builder.header(header::CONTENT_LENGTH, body.len().to_string());
            if !has_content_type {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
            }
            body
        } else {
            Bytes::new()
        };
        let request = builder
            .body(Full::new(send_body))
            .map_err(|err| error(format!("failed to build request for {url}: {err}")))?;
        let response_future = self.client.request(request);
        let response = tokio::time::timeout(Duration::from_secs(300), response_future)
            .await
            .map_err(|_| error(format!("request timed out: {method} {url}")))?
            .map_err(|err| error(format!("request failed: {method} {url}: {err}")))?;
        let status = response.status();
        let body = tokio::time::timeout(Duration::from_secs(300), response.into_body().collect())
            .await
            .map_err(|_| error("response body timed out"))?
            .map_err(|err| error(format!("failed to read response body: {err}")))?
            .to_bytes();
        Ok(ApiResponse { status, body })
    }
}

fn api_message(status: StatusCode, body: &[u8]) -> String {
    if let Ok(value) = serde_json::from_slice::<Value>(body)
        && let Some(message) = value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
    {
        return format!("HTTP {}: {message}", status.as_u16());
    }
    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    if text.is_empty() {
        format!("HTTP {}", status.as_u16())
    } else {
        format!(
            "HTTP {}: {}",
            status.as_u16(),
            text.chars().take(300).collect::<String>()
        )
    }
}

fn expect_json(response: ApiResponse) -> CliResult<Value> {
    if !response.status.is_success() {
        return Err(error(api_message(response.status, &response.body)));
    }
    if response.body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&response.body)
        .map_err(|err| error(format!("invalid JSON response: {err}")))
}

fn query(params: &[(&str, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in params {
        serializer.append_pair(key, value);
    }
    let encoded = serializer.finish();
    if encoded.is_empty() {
        String::new()
    } else {
        format!("?{encoded}")
    }
}

fn string_field<'a>(value: &'a Value, field: &str) -> CliResult<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| error(format!("response is missing string field {field}")))
}

fn int_field(value: &Value, field: &str) -> CliResult<i64> {
    value
        .get(field)
        .and_then(Value::as_i64)
        .ok_or_else(|| error(format!("response is missing integer field {field}")))
}

fn guess_content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("txt" | "md" | "csv" | "log") => "text/plain",
        Some("json") => "application/json",
        Some("html" | "htm") => "text/html",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

pub async fn run(args: CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let token = args
        .token
        .clone()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| error("API token is required (--token or CLOUDFILE_API_TOKEN)"))?;
    let client = ApiClient::new(&args.api_url, token.trim())?;
    match args.command {
        CliCommand::Whoami => {
            let value = expect_json(
                client
                    .send(Method::GET, "/api/v1/auth/me", &[], None)
                    .await?,
            )?;
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        CliCommand::Spaces => {
            let value = expect_json(
                client
                    .send(Method::GET, "/api/v1/spaces", &[], None)
                    .await?,
            )?;
            for space in value.as_array().into_iter().flatten() {
                println!(
                    "{}\t{}\t{}\t{}",
                    string_field(space, "id")?,
                    string_field(space, "kind")?,
                    string_field(space, "role")?,
                    string_field(space, "name")?
                );
            }
        }
        CliCommand::Ls { space, folder } => {
            let path = match folder {
                Some(folder) => format!("/api/v1/folders/{folder}/entries"),
                None => format!("/api/v1/spaces/{space}/entries"),
            };
            let value = expect_json(client.send(Method::GET, &path, &[], None).await?)?;
            for entry in value.as_array().into_iter().flatten() {
                let size = entry
                    .get("sizeBytes")
                    .and_then(Value::as_i64)
                    .map(|size| size.to_string())
                    .unwrap_or_else(|| "-".to_owned());
                println!(
                    "{}\t{}\t{}\t{}",
                    string_field(entry, "kind")?,
                    string_field(entry, "id")?,
                    size,
                    string_field(entry, "name")?
                );
            }
        }
        CliCommand::Mkdir {
            space,
            name,
            parent,
        } => {
            let body = json!({ "name": name, "parentId": parent });
            let value = expect_json(
                client
                    .send(
                        Method::POST,
                        &format!("/api/v1/spaces/{space}/folders"),
                        &[],
                        Some(Bytes::from(body.to_string())),
                    )
                    .await?,
            )?;
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        CliCommand::Upload {
            space,
            file,
            parent,
            name,
            content_type,
            resume,
            target_file,
        } => {
            upload_command(
                &client,
                space,
                &file,
                parent,
                name,
                content_type,
                resume,
                target_file,
            )
            .await?;
        }
        CliCommand::Download {
            file,
            output,
            resume,
        } => {
            download_command(&client, file, &output, resume).await?;
        }
        CliCommand::Trash => {
            let value = expect_json(client.send(Method::GET, "/api/v1/trash", &[], None).await?)?;
            for item in value.as_array().into_iter().flatten() {
                println!(
                    "{}\t{}\t{}\t{}",
                    string_field(item, "nodeType")?,
                    string_field(item, "nodeId")?,
                    string_field(item, "spaceId")?,
                    string_field(item, "name")?
                );
            }
        }
        CliCommand::Remove { node_type, id } => {
            let path = match node_type {
                NodeType::File => format!("/api/v1/files/{id}"),
                NodeType::Folder => format!("/api/v1/folders/{id}"),
            };
            let response = client.send(Method::DELETE, &path, &[], None).await?;
            let _ = expect_json(response)?;
            println!("moved to recycle bin: {} {id}", node_type.as_str());
        }
        CliCommand::Restore { node_type, id } => {
            let response = client
                .send(
                    Method::POST,
                    &format!("/api/v1/trash/{}/{id}/restore", node_type.as_str()),
                    &[],
                    None,
                )
                .await?;
            let _ = expect_json(response)?;
            println!("restored: {} {id}", node_type.as_str());
        }
        CliCommand::Versions { file } => {
            let value = expect_json(
                client
                    .send(
                        Method::GET,
                        &format!("/api/v1/files/{file}/versions?limit=100&offset=0"),
                        &[],
                        None,
                    )
                    .await?,
            )?;
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        CliCommand::RestoreVersion { file, version } => {
            let value = expect_json(
                client
                    .send(
                        Method::POST,
                        &format!("/api/v1/files/{file}/versions/{version}/restore"),
                        &[],
                        None,
                    )
                    .await?,
            )?;
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        CliCommand::Share {
            node_type,
            id,
            expires,
        } => {
            let body = json!({ "expiresAt": expires });
            let value = expect_json(
                client
                    .send(
                        Method::POST,
                        &format!("/api/v1/nodes/{}/{id}/share-links", node_type.as_str()),
                        &[],
                        Some(Bytes::from(body.to_string())),
                    )
                    .await?,
            )?;
            let token = string_field(&value, "token")?;
            println!("share token (shown once): {token}");
            println!("public page: /s/{token}");
            println!(
                "download: {}/api/v1/public/shares/{token}/download",
                client.base_url
            );
        }
        CliCommand::Sync {
            space,
            cursor,
            limit,
            snapshot,
        } => {
            let value = if snapshot || cursor.is_none() {
                let path = format!(
                    "/api/v1/spaces/{space}/sync/snapshot{}",
                    query(&[("limit", limit.unwrap_or(100).clamp(1, 500).to_string())])
                );
                expect_json(client.send(Method::GET, &path, &[], None).await?)?
            } else {
                let path = format!(
                    "/api/v1/spaces/{space}/changes{}",
                    query(&[
                        ("cursor", cursor.unwrap_or_default()),
                        ("limit", limit.unwrap_or(100).clamp(1, 500).to_string()),
                    ])
                );
                expect_json(client.send(Method::GET, &path, &[], None).await?)?
            };
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn upload_command(
    client: &ApiClient,
    space: Uuid,
    file: &Path,
    parent: Option<Uuid>,
    name: Option<String>,
    content_type: Option<String>,
    resume: Option<Uuid>,
    target_file: Option<Uuid>,
) -> CliResult<()> {
    let metadata = std::fs::metadata(file)
        .map_err(|err| error(format!("cannot read {}: {err}", file.display())))?;
    if !metadata.is_file() {
        return Err(error(format!("{} is not a regular file", file.display())));
    }
    let size = i64::try_from(metadata.len())
        .map_err(|_| error("file is too large for the API upload size range"))?;
    let default_name = file
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| error("file name is not valid UTF-8; pass --name"))?
        .to_owned();
    let content_type = content_type.unwrap_or_else(|| guess_content_type(file).to_owned());

    let session = if let Some(upload_id) = resume {
        let current = expect_json(
            client
                .send(
                    Method::GET,
                    &format!("/api/v1/uploads/{upload_id}"),
                    &[],
                    None,
                )
                .await?,
        )?;
        let session_size = int_field(&current, "sizeBytes")?;
        if session_size != size {
            return Err(error(format!(
                "resume session expects {session_size} bytes, but local file is {size} bytes"
            )));
        }
        current
    } else {
        let body = json!({
            "parentId": parent,
            "name": name.unwrap_or(default_name),
            "contentType": content_type,
            "sizeBytes": size,
            "preferredMode": "proxy",
            "allowFallback": false,
            "targetFileId": target_file,
        });
        expect_json(
            client
                .send(
                    Method::POST,
                    &format!("/api/v1/spaces/{space}/uploads"),
                    &[],
                    Some(Bytes::from(body.to_string())),
                )
                .await?,
        )?
    };

    let upload_id = string_field(&session, "id")?.to_owned();
    let status = string_field(&session, "status")?;
    if status == "committed" {
        let completed = expect_json(
            client
                .send(
                    Method::POST,
                    &format!("/api/v1/uploads/{upload_id}/complete"),
                    &[],
                    None,
                )
                .await?,
        )?;
        println!(
            "{}",
            serde_json::to_string_pretty(&completed.get("file").unwrap_or(&completed))?
        );
        return Ok(());
    }
    if !matches!(status, "created" | "uploading" | "verifying") {
        return Err(error(format!("upload session {upload_id} is {status}")));
    }

    let upload_result: CliResult<()> = async {
        let strategy = string_field(&session, "strategy")?;
        if strategy == "single" {
            if status != "verifying" {
                let mut file_handle = File::open(file)
                    .map_err(|err| error(format!("cannot open {}: {err}", file.display())))?;
                let mut bytes = Vec::new();
                file_handle
                    .read_to_end(&mut bytes)
                    .map_err(|err| error(format!("cannot read {}: {err}", file.display())))?;
                let response = client
                    .send(
                        Method::PUT,
                        &format!("/api/v1/uploads/{upload_id}/content"),
                        &[("Content-Type", "application/octet-stream".to_owned())],
                        Some(Bytes::from(bytes)),
                    )
                    .await?;
                if !response.status.is_success() {
                    return Err(error(api_message(response.status, &response.body)));
                }
            }
        } else if strategy == "multipart" {
            let part_size = int_field(&session, "partSizeBytes")?;
            let part_count = int_field(&session, "partCount")?;
            if part_size <= 0 || part_count <= 0 {
                return Err(error("upload session has invalid multipart parameters"));
            }
            let mut uploaded = std::collections::BTreeSet::new();
            let parts = expect_json(
                client
                    .send(
                        Method::GET,
                        &format!("/api/v1/uploads/{upload_id}/parts"),
                        &[],
                        None,
                    )
                    .await?,
            )?;
            for part in parts
                .get("parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(number) = part.get("partNumber").and_then(Value::as_i64) {
                    uploaded.insert(number);
                }
            }
            let mut handle = File::open(file)
                .map_err(|err| error(format!("cannot open {}: {err}", file.display())))?;
            for part_number in 1..=part_count {
                if uploaded.contains(&part_number) {
                    continue;
                }
                let offset = u64::try_from((part_number - 1) * part_size)
                    .map_err(|_| error("invalid multipart offset"))?;
                let expected = if part_number == part_count {
                    size - (part_number - 1) * part_size
                } else {
                    part_size
                };
                let mut bytes =
                    vec![0_u8; usize::try_from(expected).map_err(|_| error("part is too large"))?];
                handle
                    .seek(SeekFrom::Start(offset))
                    .map_err(|err| error(format!("seek failed: {err}")))?;
                handle
                    .read_exact(&mut bytes)
                    .map_err(|err| error(format!("read part {part_number} failed: {err}")))?;
                eprintln!("uploading part {part_number}/{part_count} ({expected} bytes)");
                let response = client
                    .send(
                        Method::PUT,
                        &format!("/api/v1/uploads/{upload_id}/parts/{part_number}"),
                        &[("Content-Type", "application/octet-stream".to_owned())],
                        Some(Bytes::from(bytes)),
                    )
                    .await?;
                if !response.status.is_success() {
                    return Err(error(api_message(response.status, &response.body)));
                }
            }
        } else {
            return Err(error(format!("unsupported upload strategy {strategy}")));
        }
        let completed = expect_json(
            client
                .send(
                    Method::POST,
                    &format!("/api/v1/uploads/{upload_id}/complete"),
                    &[],
                    None,
                )
                .await?,
        )?;
        println!(
            "{}",
            serde_json::to_string_pretty(&completed.get("file").unwrap_or(&completed))?
        );
        Ok(())
    }
    .await;

    if let Err(upload_error) = upload_result {
        return Err(error(format!(
            "{upload_error} (retry with --resume {upload_id})"
        )));
    }
    Ok(())
}

async fn download_command(
    client: &ApiClient,
    file_id: Uuid,
    output: &Path,
    resume: bool,
) -> CliResult<()> {
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| error(format!("cannot create {}: {err}", parent.display())))?;
    }
    let existing = if resume && output.exists() {
        std::fs::metadata(output)
            .map(|metadata| metadata.len())
            .unwrap_or(0)
    } else {
        0
    };
    let mut extra_headers = Vec::new();
    if existing > 0 {
        extra_headers.push(("Range", format!("bytes={existing}-")));
    }
    let url = client.url(&format!("/api/v1/files/{file_id}/content"));
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(header::AUTHORIZATION, format!("Bearer {}", client.token));
    for (name, value) in &extra_headers {
        builder = builder.header(*name, value);
    }
    let request = builder
        .body(Full::new(Bytes::new()))
        .map_err(|err| error(format!("failed to build download request: {err}")))?;
    let response = client
        .client
        .request(request)
        .await
        .map_err(|err| error(format!("download request failed: {err}")))?;
    let status = response.status();
    if status == StatusCode::RANGE_NOT_SATISFIABLE {
        return Err(error(
            "range not satisfiable (local file may already be complete)",
        ));
    }
    if !status.is_success() {
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|err| error(format!("failed to read error response: {err}")))?
            .to_bytes();
        return Err(error(api_message(status, &body)));
    }
    let append = status == StatusCode::PARTIAL_CONTENT && existing > 0;
    let mut handle = if append {
        std::fs::OpenOptions::new()
            .append(true)
            .open(output)
            .map_err(|err| error(format!("cannot open {}: {err}", output.display())))?
    } else {
        File::create(output)
            .map_err(|err| error(format!("cannot create {}: {err}", output.display())))?
    };
    let mut written = if append { existing } else { 0 };
    let mut body = response.into_body();
    while let Some(frame) = body
        .frame()
        .await
        .transpose()
        .map_err(|err| error(format!("download stream failed: {err}")))?
    {
        if let Some(data) = frame.data_ref() {
            handle
                .write_all(data)
                .map_err(|err| error(format!("write failed: {err}")))?;
            written += u64::try_from(data.len()).unwrap_or(0);
        }
    }
    handle
        .flush()
        .map_err(|err| error(format!("flush failed: {err}")))?;
    println!("downloaded {written} bytes to {}", output.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_encodes_values() {
        assert_eq!(query(&[]), "");
        assert_eq!(
            query(&[("limit", "10".to_owned()), ("cursor", "v1:2:3".to_owned())]),
            "?limit=10&cursor=v1%3A2%3A3"
        );
    }

    #[test]
    fn content_type_guesses_common_extensions() {
        assert_eq!(guess_content_type(Path::new("a.txt")), "text/plain");
        assert_eq!(guess_content_type(Path::new("a.JSON")), "application/json");
        assert_eq!(
            guess_content_type(Path::new("a.bin")),
            "application/octet-stream"
        );
    }
}
