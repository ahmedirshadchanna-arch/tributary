use percent_encoding::percent_decode_str;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn random_token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).expect("system random source");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn default_download_dir() -> String {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    let base = home.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Downloads").join("Tributary").to_string_lossy().into_owned()
}

/// Makes a server-supplied name safe to create inside a folder.
pub fn sanitize(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if cleaned.is_empty() {
        return "download".into();
    }
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    let mut out = if reserved { format!("_{cleaned}") } else { cleaned.to_string() };
    if out.chars().count() > 180 {
        let ext: String = match out.rsplit_once('.') {
            Some((_, e)) if e.len() <= 12 => format!(".{e}"),
            _ => String::new(),
        };
        out = out.chars().take(180 - ext.len()).collect::<String>() + &ext;
    }
    out
}

pub fn filename_from(disposition: Option<&str>, url: &str) -> String {
    if let Some(d) = disposition {
        let parts: Vec<&str> = d.split(';').map(str::trim).collect();
        // RFC 5987 form wins over the plain one.
        for p in &parts {
            if let Some(v) = p.strip_prefix("filename*=") {
                if let Some(enc) = v.splitn(3, '\'').nth(2) {
                    return sanitize(&percent_decode_str(enc).decode_utf8_lossy());
                }
            }
        }
        for p in &parts {
            if let Some(v) = p.strip_prefix("filename=") {
                return sanitize(v.trim_matches('"'));
            }
        }
    }
    let from_url = url::Url::parse(url).ok().and_then(|u| {
        u.path_segments()?
            .filter(|s| !s.is_empty())
            .last()
            .map(|s| percent_decode_str(s).decode_utf8_lossy().into_owned())
    });
    sanitize(from_url.as_deref().unwrap_or("download"))
}

pub fn category(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "zip" | "rar" | "7z" | "gz" | "xz" | "bz2" | "tar" | "zst" => "Compressed",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "ts" | "flv" => "Videos",
        "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" => "Music",
        "exe" | "msi" | "apk" | "dmg" | "deb" | "rpm" | "appimage" | "iso" | "img" => "Programs",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "epub" | "csv" => "Documents",
        _ => "Other",
    }
}

/// A path in `dir` that neither a finished file, a partial file nor `taken` uses.
pub fn unique_name(dir: &Path, name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    let mut candidate = name.to_string();
    let mut n = 1;
    while dir.join(&candidate).exists() || dir.join(format!("{candidate}.part")).exists() || taken(&candidate) {
        n += 1;
        candidate = format!("{stem} ({n}){ext}");
    }
    candidate
}

/// A title or file name without its media extension. Other dots stay: titles have them.
pub fn media_stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if ["mp4", "m4a", "mkv", "webm", "m3u8", "mpd", "ts"].contains(&ext.to_ascii_lowercase().as_str()) => stem,
        _ => name,
    }
}

/// yt-dlp options for a quality choice, preferring codecs Windows plays.
pub fn format_args(quality: Option<&str>) -> Vec<String> {
    if quality == Some("audio") {
        return ["-f", "ba[ext=m4a]/ba/b", "--extract-audio", "--audio-format", "m4a"].map(String::from).to_vec();
    }
    let height = quality.and_then(|q| q.parse::<u32>().ok());
    let limit = height.map_or(String::new(), |h| format!("res:{h},"));
    let sort = format!("{limit}{}vcodec:h264,acodec:m4a", if height.is_some() { "" } else { "res," });
    ["-S", &sort, "--merge-output-format", "mp4", "--remux-video", "mp4/mkv"].map(String::from).to_vec()
}

pub fn is_web_url(u: &str) -> bool {
    url::Url::parse(u).map(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some()).unwrap_or(false)
}

/// Looks next to the running program, in ./bin, then on PATH.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors().skip(1).take(4) {
            dirs.push(a.to_path_buf());
            dirs.push(a.join("bin"));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(&file)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_stay_inside_the_folder() {
        assert_eq!(sanitize("../../Windows/evil.exe"), "evil.exe");
        assert_eq!(sanitize("..\\..\\x"), "x");
        assert_eq!(sanitize(".."), "download");
        assert_eq!(sanitize("a:b?.txt"), "a_b_.txt");
        assert_eq!(sanitize("CON.txt"), "_CON.txt");
    }

    #[test]
    fn media_names_and_formats() {
        assert_eq!(media_stem("Dr. Smith on C++"), "Dr. Smith on C++");
        assert_eq!(media_stem("clip.m3u8"), "clip");
        assert!(format_args(Some("720")).contains(&"res:720,vcodec:h264,acodec:m4a".to_string()));
        assert!(format_args(None).contains(&"res,vcodec:h264,acodec:m4a".to_string()));
        assert!(format_args(Some("audio")).contains(&"--extract-audio".to_string()));
    }

    #[test]
    fn names_come_from_headers_then_url() {
        assert_eq!(filename_from(Some("attachment; filename=\"a b.zip\""), "http://x/y"), "a b.zip");
        assert_eq!(filename_from(Some("attachment; filename*=UTF-8''%C3%A9.pdf"), "http://x/y"), "é.pdf");
        assert_eq!(filename_from(None, "http://x/p/file%20one.iso?token=1"), "file one.iso");
    }
}
