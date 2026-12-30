//! Streams (HLS, DASH) and video pages, delegated to yt-dlp with ffmpeg remuxing.
use crate::model::{Job, Settings, Status};
use crate::transfer::Expired;
use crate::util;
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// yt-dlp's cookie file format, scoped to the link's host so cookies go nowhere else.
fn cookie_file(job: &Job) -> Result<Option<PathBuf>> {
    let Some(cookie) = &job.link.cookie else { return Ok(None) };
    let url = url::Url::parse(&job.link.url)?;
    let host = url.host_str().context("address has no host")?;
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for pair in cookie.split(';') {
        if let Some((k, v)) = pair.trim().split_once('=') {
            if !format!("{k}{v}").contains(['\t', '\n', '\r']) {
                out += &format!("{host}\tFALSE\t/\tFALSE\t2147483647\t{k}\t{v}\n");
            }
        }
    }
    let path = std::env::temp_dir().join(format!("tributary-{}.cookies", util::random_token()));
    std::fs::write(&path, out)?;
    Ok(Some(path))
}

async fn kill_tree(child: &mut tokio::process::Child) {
    // yt-dlp starts helpers (ffmpeg); ending only the parent would leave them writing.
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null());
        c.creation_flags(0x0800_0000);
        let _ = c.status().await;
    }
    let _ = child.kill().await;
}

pub async fn run(
    job: &mut Job,
    settings: &Settings,
    mut update: impl FnMut(&Job, u64),
    stop: CancellationToken,
) -> Result<()> {
    let ytdlp = util::find_tool("yt-dlp").context("yt-dlp was not found. Put yt-dlp.exe next to the app.")?;
    anyhow::ensure!(util::is_web_url(&job.link.url), "Only http and https addresses can be downloaded.");
    std::fs::create_dir_all(&job.dir)?;
    let stem = util::media_stem(&job.filename).replace('%', "_");
    let cookies = cookie_file(job)?;

    let mut c = Command::new(ytdlp);
    c.args(["--ignore-config", "--newline", "--no-playlist", "--continue", "--windows-filenames"])
        .args(["--concurrent-fragments", "16"])
        .args(util::format_args(job.quality.as_deref()))
        .args(["--progress-template", "download:@P|%(progress.downloaded_bytes)s|%(progress.total_bytes,progress.total_bytes_estimate)s|%(progress.speed)s"])
        .args(["--print", "after_move:@F|%(filepath)s", "--progress", "--no-simulate"])
        .arg("-P")
        .arg(&job.dir)
        .args(["-o", &format!("{stem}.%(ext)s")]);
    // YouTube needs a JavaScript runtime to reveal its formats.
    for runtime in ["deno", "node"] {
        if let Some(path) = util::find_tool(runtime) {
            c.arg("--js-runtimes").arg(format!("{runtime}:{}", path.display()));
            break;
        }
    }
    if let Some(f) = util::find_tool("ffmpeg") {
        c.arg("--ffmpeg-location").arg(f);
    }
    // One stream uses one route: the first proxy when the direct connection is off.
    match settings.proxies.iter().find(|p| p.enabled && !p.url.trim().is_empty()) {
        Some(p) if !settings.use_direct => {
            c.args(["--proxy", p.url.trim()]);
        }
        _ if !settings.use_direct => bail!("No route is enabled. Turn on the direct connection or add a proxy."),
        _ => {
            c.args(["--proxy", ""]);
        }
    }
    if settings.speed_limit > 0 {
        c.args(["--limit-rate", &settings.speed_limit.to_string()]);
    }
    if let Some(v) = &job.link.referer {
        c.args(["--referer", v]);
    }
    if let Some(v) = &job.link.user_agent {
        c.args(["--user-agent", v]);
    }
    if let Some(p) = &cookies {
        c.arg("--cookies").arg(p);
    }
    // "--" keeps an address from being read as an option.
    c.arg("--").arg(&job.link.url);
    c.env("PYTHONIOENCODING", "utf-8").stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);

    job.status = Status::Downloading;
    let mut child = c.spawn().context("yt-dlp could not start")?;
    let mut out = BufReader::new(child.stdout.take().unwrap()).split(b'\n');
    let err = child.stderr.take().unwrap();
    let errors = tokio::spawn(async move {
        let mut lines = BufReader::new(err).split(b'\n');
        let mut last = String::new();
        while let Ok(Some(l)) = lines.next_segment().await {
            let l = String::from_utf8_lossy(&l).trim().to_string();
            if l.starts_with("ERROR") {
                last = l;
            }
        }
        last
    });

    // Video and audio arrive as separate files; keep the total moving forward across them.
    let (mut base, mut previous) = (0u64, 0u64);
    let mut output = None;
    loop {
        let line = tokio::select! {
            _ = stop.cancelled() => {
                kill_tree(&mut child).await;
                if let Some(p) = &cookies { let _ = std::fs::remove_file(p); }
                return Ok(());
            }
            l = out.next_segment() => l?,
        };
        let Some(line) = line else { break };
        let line = String::from_utf8_lossy(&line).trim().to_string();
        if let Some(rest) = line.strip_prefix("@P|") {
            let n: Vec<u64> = rest.split('|').map(|s| s.parse::<f64>().unwrap_or(0.0) as u64).collect();
            if n.len() == 3 {
                if n[0] < previous {
                    base += previous;
                }
                previous = n[0];
                job.done = base + n[0];
                job.total = (n[1] > 0).then(|| base + n[1].max(n[0]));
                update(job, n[2]);
            }
        } else if let Some(path) = line.strip_prefix("@F|") {
            output = Some(PathBuf::from(path));
        }
    }
    let status = child.wait().await?;
    let error = errors.await.unwrap_or_default();
    if let Some(p) = &cookies {
        let _ = std::fs::remove_file(p);
    }
    if !status.success() {
        for code in [401u16, 403, 410] {
            if error.contains(&format!("HTTP Error {code}")) {
                return Err(Expired(code).into());
            }
        }
        bail!("{}", if error.is_empty() { "yt-dlp failed without saying why." } else { &error });
    }
    if let Some(path) = output {
        if let Some(name) = path.file_name() {
            job.filename = name.to_string_lossy().into_owned();
        }
        if let Ok(m) = std::fs::metadata(&path) {
            job.done = m.len();
            job.total = Some(m.len());
        }
    }
    job.status = Status::Completed;
    job.finished = Some(util::now());
    Ok(())
}
