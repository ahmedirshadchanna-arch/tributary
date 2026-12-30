use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Queued,
    Connecting,
    Downloading,
    Paused,
    /// The server rejected the saved address; a fresh one is required.
    NeedsLink,
    Completed,
    Failed,
}

/// Everything needed to repeat the browser's request.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Link {
    pub url: String,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub cookie: Option<String>,
    pub method: Option<String>,
    pub body: Option<String>,
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NewJob {
    #[serde(flatten)]
    pub link: Link,
    pub filename: Option<String>,
    pub dir: Option<String>,
    /// Treat as a stream or video page and hand it to yt-dlp.
    pub media: bool,
    /// For streams and video pages: "1080", "720", "480" or "audio"; best if empty.
    pub quality: Option<String>,
    pub connections: Option<u32>,
    pub paused: bool,
}

/// Bytes `start..end`, of which `start..pos` are on disk.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub pos: u64,
    /// Index of the route that fetched it last.
    pub route: Option<usize>,
    /// A connection is working on it right now.
    #[serde(default)]
    pub active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u64,
    pub link: Link,
    pub filename: String,
    /// True once the name is final and must not be replaced by the server's.
    pub named: bool,
    pub dir: String,
    pub category: String,
    pub media: bool,
    #[serde(default)]
    pub quality: Option<String>,
    pub connections: u32,
    pub status: Status,
    pub error: Option<String>,
    pub total: Option<u64>,
    pub done: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub resumable: bool,
    pub segments: Vec<Segment>,
    pub created: u64,
    pub finished: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Proxy {
    pub label: String,
    /// http://, https://, socks5:// or socks5h://, credentials allowed.
    pub url: String,
    pub enabled: bool,
}

impl Default for Proxy {
    fn default() -> Self {
        Proxy { label: String::new(), url: String::new(), enabled: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub download_dir: String,
    pub connections: u32,
    pub max_active: u32,
    /// Bytes per second across all downloads; 0 means unlimited.
    pub speed_limit: u64,
    pub use_direct: bool,
    pub proxies: Vec<Proxy>,
    pub sort_into_folders: bool,
    /// Ask before starting a download the browser sends.
    pub confirm_start: bool,
    /// Open the progress and completion windows.
    pub show_windows: bool,
    pub bridge_port: u16,
    pub token: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            download_dir: crate::util::default_download_dir(),
            connections: 16,
            max_active: 3,
            speed_limit: 0,
            use_direct: true,
            proxies: Vec::new(),
            sort_into_folders: true,
            confirm_start: true,
            show_windows: true,
            bridge_port: 9614,
            token: crate::util::random_token(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteStat {
    pub index: usize,
    pub label: String,
    pub speed: u64,
    pub bytes: u64,
    pub connections: u32,
    pub state: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    #[serde(flatten)]
    pub job: Job,
    pub speed: u64,
    pub routes: Vec<RouteStat>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub jobs: Vec<JobView>,
    pub settings: Settings,
    pub bridge_error: Option<String>,
    /// The browser extension has talked to the app since it started.
    pub extension_seen: bool,
    pub ytdlp: bool,
    pub ffmpeg: bool,
}
