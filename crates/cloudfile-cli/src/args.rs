//! Command-line definitions for `cloudfile-cli`.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::color::ColorChoice;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(
    name = "cloudfile-cli",
    version,
    about = "Official automation and sync CLI for cloudfile",
    long_about = "cloudfile-cli is the script-friendly REST API client and local sync engine for cloudfile. It uses API tokens and never accesses PostgreSQL or object storage directly.",
    after_help = "Examples:\n  cloudfile-cli ls\n  cloudfile-cli ls default:docs\n  cloudfile-cli upload ./report.pdf docs/2026/\n  cloudfile-cli upload ./report.pdf --to work:docs\n  cloudfile-cli download a.png d:/tmp/1\n  cloudfile-cli download a.png d:/tmp/1/a.png\n  cloudfile-cli mkdir -p t2/cq2/yy/2\n  cloudfile-cli stat default:a.png"
)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalOpts,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Clone, Args)]
pub struct GlobalOpts {
    /// Base URL of the cloudfile API.
    #[arg(long, global = true, env = "CLOUDFILE_API_URL")]
    pub api_url: Option<String>,
    /// API token used as a Bearer credential (temporary override).
    #[arg(
        long,
        global = true,
        env = "CLOUDFILE_API_TOKEN",
        hide_env_values = true
    )]
    pub token: Option<String>,
    /// Read the API token from standard input.
    #[arg(long, global = true)]
    pub token_stdin: bool,
    /// Configuration profile name.
    #[arg(long, global = true, env = "CLOUDFILE_PROFILE")]
    pub profile: Option<String>,
    /// Path to the JSON configuration file.
    #[arg(long, global = true, env = "CLOUDFILE_CONFIG")]
    pub config: Option<PathBuf>,
    /// Emit JSON (or NDJSON) on stdout.
    #[arg(long, global = true)]
    pub json: bool,
    /// Reduce non-essential output.
    #[arg(long, short = 'q', global = true)]
    pub quiet: bool,
    /// Print request/transfer diagnostics to stderr.
    #[arg(long, short = 'v', global = true)]
    pub verbose: bool,
    /// Disable progress output on stderr.
    #[arg(long, global = true)]
    pub no_progress: bool,
    /// Preview write operations without performing them.
    #[arg(long, global = true)]
    pub dry_run: bool,
    /// HTTP request/stream timeout in seconds (default 300).
    #[arg(long, global = true)]
    pub timeout: Option<u64>,
    /// Maximum retries for transient failures (default 3).
    #[arg(long, global = true)]
    pub retries: Option<u32>,
    /// Colorize interactive errors/prompts (auto, always, never).
    #[arg(
        long,
        global = true,
        value_enum,
        default_value = "auto",
        env = "CLOUDFILE_COLOR"
    )]
    pub color: ColorChoice,
    /// Disable colored output (same as --color never).
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Show detailed columns/fields instead of the concise default output.
    #[arg(long, short = 'l', global = true)]
    pub detail: bool,
}

impl GlobalOpts {
    pub fn effective_color(&self) -> ColorChoice {
        if self.no_color {
            ColorChoice::Never
        } else {
            self.color
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CompletionShell {
    Bash,
    Zsh,
    Fish,
    Powershell,
    Elvish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum NodeTypeArg {
    File,
    Folder,
}

impl NodeTypeArg {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UploadModeArg {
    Auto,
    Proxy,
    Direct,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CopyConflictArg {
    Fail,
    Rename,
}

impl CopyConflictArg {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fail => "fail",
            Self::Rename => "rename",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SyncConflictArg {
    Skip,
    Overwrite,
    Rename,
}

impl SyncConflictArg {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Overwrite => "overwrite",
            Self::Rename => "rename",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the authenticated user and token information.
    Whoami,
    /// Check connectivity, authentication, API version and capabilities.
    Doctor,
    /// List spaces visible to the token owner.
    Spaces,
    /// Local configuration profiles and tokens.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Generate shell completion scripts.
    Completion {
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    /// Interactive cloudfile shell.
    Shell {
        /// Disable syntax highlighting for shell input.
        #[arg(long)]
        no_highlight: bool,
        /// Disable persistent command history.
        #[arg(long)]
        no_history: bool,
    },
    /// Log in with a browser device flow or an API token.
    Login {
        /// Device name shown on the browser authorization page.
        #[arg(long)]
        client_name: Option<String>,
        /// Print the authorization URL instead of opening a browser.
        #[arg(long)]
        no_browser: bool,
        /// Make this profile the default after a successful login.
        #[arg(long)]
        make_default: bool,
    },
    /// Remove the stored API token from the current profile.
    Logout,
    /// List a space root or a directory path/folder (defaults to your personal space).
    Ls {
        /// `space:path`, a space name/UUID, or a path under the default space.
        target: Option<String>,
        /// Remote directory path when using the legacy `ls <space> <path>` form.
        path: Option<String>,
        /// Folder ID (legacy/direct alternative to path).
        #[arg(long)]
        folder: Option<Uuid>,
    },
    /// Show metadata for a file or folder.
    Stat {
        /// Node UUID, `space:path` (including `default:path`), `/path`, or path under the default space.
        target: String,
    },
    /// Create folders; missing parent folders are created automatically.
    Mkdir {
        /// Folder path(s): `space:path` or a path under the default/current space.
        #[arg(required = true, value_name = "PATH")]
        paths: Vec<String>,
        /// Accepted for compatibility; missing parents are always created.
        #[arg(short = 'p', long = "parents")]
        parents: bool,
        /// Parent folder ID (legacy/direct alternative to path nesting).
        #[arg(long = "parent-id", value_name = "FOLDER_ID")]
        parent: Option<Uuid>,
        /// Space used for paths without a `space:` prefix.
        #[arg(long)]
        space: Option<String>,
    },
    /// Rename a file or folder.
    Rename { target: String, new_name: String },
    /// Move a file or folder to another folder in the same space.
    Move {
        target: String,
        /// Destination folder: folder UUID, `space:path`, or path.
        dest: String,
    },
    /// Copy a file or folder. Folders use the asynchronous copy-job API.
    Copy {
        target: String,
        /// Destination parent folder: folder UUID, `space:path`, or path.
        dest: String,
        /// New name (optional; defaults to source name).
        #[arg(long)]
        name: Option<String>,
        /// Folder conflict policy.
        #[arg(long, value_enum, default_value = "fail")]
        conflict: CopyConflictArg,
        /// For folders: wait until the asynchronous copy job finishes.
        #[arg(long)]
        wait: bool,
    },
    /// Show status of an asynchronous folder copy job.
    CopyJob { job_id: Uuid },
    /// Cancel an asynchronous folder copy job.
    CopyCancel { job_id: Uuid },
    /// Upload local file(s) or directories (proxy or presigned direct mode).
    ///
    /// Recommended: `upload <local...> --to <space>:<dir>`.
    /// Convenience: a trailing positional destination is accepted when it does not
    /// exist locally (for example `upload ./a.png docs/2026/`).
    Upload {
        /// Local file(s)/directories, optionally followed by a remote destination.
        #[arg(value_name = "LOCAL")]
        files: Vec<String>,
        /// Remote destination folder: `<space>:<path>` or `<path>` with --space/default space.
        #[arg(long = "to", alias = "dest", value_name = "SPACE:DIR")]
        to: Option<String>,
        /// Space name or UUID for a destination path without `<space>:`.
        #[arg(long)]
        space: Option<String>,
        /// Destination folder ID (direct alternative to --to).
        #[arg(long)]
        parent: Option<Uuid>,
        /// Override remote file name (single file uploads only).
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        content_type: Option<String>,
        /// Resume an existing upload session ID.
        #[arg(long)]
        resume: Option<Uuid>,
        /// Upload as a new version of an existing file.
        #[arg(long)]
        target_file: Option<String>,
        /// Upload transport mode.
        #[arg(long, value_enum, default_value = "auto")]
        mode: UploadModeArg,
        /// Concurrent file/part transfers (1-16).
        #[arg(long, default_value_t = 1)]
        transfers: usize,
    },
    /// Download a file or recursively download a folder.
    ///
    /// The local output is a directory by default and is created automatically.
    /// If its final component equals the remote name, it is treated as the exact
    /// target path instead (for example `download a.png d:/tmp/a.png`).
    Download {
        target: String,
        /// Local destination directory (defaults to the current directory).
        #[arg(default_value = ".")]
        output: PathBuf,
        /// Exact local file path for a single-file download (used to rename).
        #[arg(long = "output-file", value_name = "PATH")]
        output_file: Option<PathBuf>,
        /// Resume a partial local file using HTTP Range.
        #[arg(long)]
        resume: bool,
        /// Concurrent file downloads for recursive folder downloads.
        #[arg(long, default_value_t = 1)]
        transfers: usize,
    },
    /// Download a historical file version.
    DownloadVersion {
        target: String,
        version: String,
        output: PathBuf,
        #[arg(long)]
        resume: bool,
    },
    /// List retained versions of a file.
    Versions { target: String },
    /// Restore a historical version as a new current version.
    RestoreVersion { target: String, version: String },
    /// Delete a non-current historical version.
    DeleteVersion { target: String, version: String },
    /// Recycle bin: list, batch purge/restore, clear, or inspect batch status.
    Trash {
        #[command(subcommand)]
        action: Option<TrashAction>,
    },
    /// Move a file/folder to the recycle bin (by ID or path target).
    Remove {
        #[arg(value_enum)]
        node_type: NodeTypeArg,
        targets: Vec<String>,
    },
    /// Restore a single recycle-bin root by ID.
    Restore {
        #[arg(value_enum)]
        node_type: NodeTypeArg,
        id: Uuid,
    },
    /// Public share links (create/list/revoke/stats/unlock).
    Share {
        #[command(subcommand)]
        action: ShareAction,
    },
    /// Search files and folders across accessible spaces.
    Search {
        query: String,
        #[arg(long)]
        space: Option<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        owner: Option<Uuid>,
        #[arg(long)]
        updated_after: Option<String>,
        #[arg(long)]
        updated_before: Option<String>,
        #[arg(long)]
        min_size: Option<i64>,
        #[arg(long)]
        max_size: Option<i64>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        tag_ids: Option<String>,
        #[arg(long)]
        favorite: Option<bool>,
        #[arg(long)]
        has_comments: Option<bool>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    /// Tags: space dictionary, personal tags and node tag assignments.
    Tags {
        #[command(subcommand)]
        action: TagsAction,
    },
    /// Personal favorites (list/add/remove).
    Favorites {
        #[command(subcommand)]
        action: FavoritesAction,
    },
    /// Flat node comments (list/create/edit/delete).
    Comments {
        #[command(subcommand)]
        action: CommentsAction,
    },
    /// Show audit activity timeline.
    Activity {
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
        #[arg(long)]
        action: Option<String>,
        #[arg(long)]
        space: Option<String>,
    },
    /// File request management.
    FileRequests {
        #[command(subcommand)]
        action: FileRequestsAction,
    },
    /// Directory lookup for users/teams (sharing/member pickers).
    Directory {
        #[command(subcommand)]
        action: DirectoryAction,
    },
    /// Space membership management.
    Members {
        #[command(subcommand)]
        action: MembersAction,
    },
    /// Raw sync snapshot/changes and local sync engine.
    Sync {
        #[command(subcommand)]
        action: SyncAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum TagsAction {
    /// List the space tag dictionary.
    ListSpace { space: String },
    /// Create a space tag.
    CreateSpace {
        space: String,
        name: String,
        #[arg(long)]
        color: Option<String>,
    },
    /// List current user's personal tags.
    ListPersonal,
    /// Create a personal tag.
    CreatePersonal {
        name: String,
        #[arg(long)]
        color: Option<String>,
    },
    /// Update a tag definition.
    Update {
        tag_id: Uuid,
        /// New tag name.
        #[arg(long)]
        name: Option<String>,
        /// New #RRGGBB color; pass an empty string to clear the color.
        #[arg(long)]
        color: Option<String>,
    },
    /// Delete a tag definition.
    Delete { tag_id: Uuid },
    /// Show tags assigned to a node.
    GetNode { target: String },
    /// Replace node tag assignments for one or both groups.
    SetNode {
        target: String,
        /// Comma-separated space tag IDs to replace the node's space tags.
        #[arg(long, value_delimiter = ',')]
        space_tags: Option<Vec<Uuid>>,
        /// Comma-separated personal tag IDs; only your own tags are allowed.
        #[arg(long, value_delimiter = ',')]
        personal_tags: Option<Vec<Uuid>>,
    },
}

#[derive(Debug, Subcommand)]
pub enum FavoritesAction {
    /// List favorites.
    List {
        /// Page size (default 100).
        #[arg(long)]
        limit: Option<i64>,
        /// Offset (default 0).
        #[arg(long)]
        offset: Option<i64>,
    },
    /// Add a file/folder to favorites.
    Add { target: String },
    /// Remove a file/folder from favorites.
    Remove { target: String },
}

#[derive(Debug, Subcommand)]
pub enum CommentsAction {
    /// List comments on a node.
    List {
        target: String,
        /// Page size (default 100).
        #[arg(long)]
        limit: Option<i64>,
        /// Offset (default 0).
        #[arg(long)]
        offset: Option<i64>,
    },
    /// Create a comment.
    Create { target: String, body: String },
    /// Edit your comment.
    Edit { comment_id: Uuid, body: String },
    /// Hard-delete a comment.
    Delete { comment_id: Uuid },
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Print the effective config file path.
    Path,
    /// List configured profiles (tokens masked).
    List,
    /// Show the selected profile (token masked).
    Get,
    /// Create or update the selected profile using global flags.
    Set {
        /// Default space UUID or name for path-based commands.
        #[arg(long)]
        default_space: Option<String>,
        /// Mark this profile as the default profile.
        #[arg(long)]
        make_default: bool,
    },
    /// Set the default profile.
    Use { profile: String },
    /// Remove a profile.
    Remove { profile: String },
}

#[derive(Debug, Subcommand)]
pub enum TrashAction {
    /// List recycle-bin root entries.
    List,
    /// Permanently delete recycle-bin roots asynchronously.
    Purge {
        #[arg(value_enum)]
        node_type: NodeTypeArg,
        ids: Vec<Uuid>,
        #[arg(long)]
        wait: bool,
    },
    /// Restore recycle-bin roots asynchronously.
    Restore {
        #[arg(value_enum)]
        node_type: NodeTypeArg,
        ids: Vec<Uuid>,
        #[arg(long)]
        wait: bool,
    },
    /// Clear all visible recycle-bin roots asynchronously.
    Clear {
        #[arg(long)]
        wait: bool,
    },
    /// Inspect a trash batch status/result.
    Batch { batch_id: Uuid },
}

#[derive(Debug, Subcommand)]
pub enum ShareAction {
    /// Create a public read-only share link.
    Create {
        #[arg(value_enum)]
        node_type: NodeTypeArg,
        target: String,
        #[arg(long)]
        expires: Option<String>,
        #[arg(long)]
        password: Option<String>,
        #[arg(long)]
        max_views: Option<i64>,
        #[arg(long)]
        max_downloads: Option<i64>,
        #[arg(long)]
        pinned_version: Option<String>,
    },
    /// List active public links for a node.
    List {
        #[arg(value_enum)]
        node_type: NodeTypeArg,
        target: String,
    },
    /// Revoke a share link.
    Revoke { link_id: Uuid },
    /// List my active public links with counters and protection metadata.
    Stats {
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    /// Unlock a password-protected public share (prints access token/expiry only).
    Unlock {
        token: String,
        #[arg(long)]
        password: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum FileRequestsAction {
    List {
        space: String,
    },
    Create {
        space: String,
        #[arg(long)]
        folder: Uuid,
        #[arg(long)]
        title: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        expires: Option<String>,
        #[arg(long)]
        max_files: Option<i32>,
        #[arg(long)]
        max_total_bytes: Option<i64>,
        #[arg(long)]
        max_file_bytes: Option<i64>,
        #[arg(long, value_delimiter = ',')]
        allowed_content_types: Option<Vec<String>>,
    },
    Get {
        request_id: Uuid,
    },
    Revoke {
        request_id: Uuid,
    },
}

#[derive(Debug, Subcommand)]
pub enum DirectoryAction {
    Users {
        q: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
    },
    Teams {
        q: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
    },
}

#[derive(Debug, Subcommand)]
pub enum MembersAction {
    List {
        space: String,
    },
    Set {
        space: String,
        user_id: Uuid,
        role: String,
    },
    Remove {
        space: String,
        user_id: Uuid,
    },
}

#[derive(Debug, Subcommand)]
pub enum SyncAction {
    /// Raw consistent snapshot output.
    Snapshot {
        space: String,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        page_token: Option<String>,
    },
    /// Raw incremental changes output.
    Changes {
        space: String,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// Pull remote snapshot/incremental changes into a local directory.
    Pull {
        space: String,
        local_dir: PathBuf,
        #[arg(long)]
        state: Option<PathBuf>,
        /// Delete locally tracked files that were removed remotely.
        #[arg(long)]
        delete: bool,
        /// Discard existing sync state (including v1) and rebuild from a fresh snapshot.
        #[arg(long)]
        reset: bool,
    },
    /// Push local directory changes to the remote space/directory.
    Push {
        space: String,
        local_dir: PathBuf,
        /// Remote destination directory path (defaults to space root).
        #[arg(long)]
        dest: Option<String>,
        #[arg(long)]
        state: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "overwrite")]
        conflict: SyncConflictArg,
        /// Move remote tracked files/folders missing locally to the recycle bin.
        #[arg(long)]
        delete: bool,
        #[arg(long, default_value_t = 1)]
        transfers: usize,
    },
    /// Show local sync state summary.
    Status {
        space: String,
        local_dir: PathBuf,
        #[arg(long)]
        state: Option<PathBuf>,
    },
    /// Poll incremental changes and pull repeatedly.
    Watch {
        space: String,
        local_dir: PathBuf,
        #[arg(long)]
        state: Option<PathBuf>,
        #[arg(long, default_value_t = 5)]
        interval: u64,
        #[arg(long)]
        once: bool,
        #[arg(long)]
        delete: bool,
    },
}
