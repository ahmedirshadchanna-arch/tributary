//! One file download: probe, segment, fetch across routes, checkpoint.
use crate::model::{Job, Link, Segment, Status};
use crate::routes::Pool;
use crate::util;
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use reqwest::{header, Response, StatusCode};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Smallest piece worth opening another connection for.
const MIN_SPLIT: u64 = 256 * 1024;
const FLUSH: usize = 256 * 1024;
const MAX_FAILURES: u32 = 40;

/// The address was rejected (401, 403 or 410).
#[derive(Debug)]
pub struct Expired(pub u16);
impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The download link has expired (HTTP {}).", self.0)
    }
}
impl std::error::Error for Expired {}

fn is_auth(s: StatusCode) -> bool {
    matches!(s.as_u16(), 401 | 403 | 410)
}

/// Token bucket shared by every download.
#[derive(Default)]
pub struct Limiter {
    pub rate: AtomicU64,
    next: Mutex<Option<Instant>>,
}

impl Limiter {
    pub async fn take(&self, n: usize) {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return;
        }
        let wait = {
            let mut next = self.next.lock().unwrap();
            let now = Instant::now();
            let start = next.map_or(now, |t| t.max(now));
            *next = Some(start + Duration::from_secs_f64(n as f64 / rate as f64));
            start - now
        };
        tokio::time::sleep(wait).await;
    }
}

pub struct Probe {
    pub total: Option<u64>,
    pub resumable: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub filename: String,
    /// The server answered with a web page.
    pub html: bool,
}

fn text(r: &Response, name: header::HeaderName) -> Option<String> {
    r.headers().get(name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
}

fn content_range_total(r: &Response) -> Option<u64> {
    text(r, header::CONTENT_RANGE)?.rsplit('/').next()?.trim().parse().ok()
}

fn content_range_start(r: &Response) -> Option<u64> {
    text(r, header::CONTENT_RANGE)?.strip_prefix("bytes ")?.split('-').next()?.trim().parse().ok()
}

/// Asks for one byte to learn size, range support and identity. Tries each route once.
pub async fn probe(pool: &Pool, link: &Link) -> Result<Probe> {
    anyhow::ensure!(util::is_web_url(&link.url), "Only http and https addresses can be downloaded.");
    let mut refused = None;
    let mut last = None;
    for route in &pool.routes {
        // A POST is repeated only once, without a range: it may not be safe to replay.
        let post = link.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("POST"));
        let range = if post { None } else { Some((0, Some(0))) };
        let r = match route.request(link, range).send().await {
            Ok(r) => r,
            Err(e) => {
                last = Some(anyhow!("{}: {}", route.label, e.without_url()));
                continue;
            }
        };
        let status = r.status();
        if is_auth(status) {
            refused = Some(status.as_u16());
            continue;
        }
        let (total, resumable) = match status {
            StatusCode::PARTIAL_CONTENT => (content_range_total(&r), true),
            StatusCode::OK => (r.content_length(), false),
            // An empty file cannot satisfy bytes=0-0.
            StatusCode::RANGE_NOT_SATISFIABLE if content_range_total(&r) == Some(0) => (Some(0), false),
            s => {
                last = Some(anyhow!("The server answered HTTP {}.", s.as_u16()));
                continue;
            }
        };
        return Ok(Probe {
            total,
            resumable: resumable && total.is_some(),
            html: text(&r, header::CONTENT_TYPE).is_some_and(|t| t.starts_with("text/html")),
            etag: text(&r, header::ETAG),
            last_modified: text(&r, header::LAST_MODIFIED),
            filename: util::filename_from(text(&r, header::CONTENT_DISPOSITION).as_deref(), r.url().as_str()),
        });
    }
    if let Some(code) = refused {
        return Err(Expired(code).into());
    }
    Err(last.unwrap_or_else(|| anyhow!("No route could reach the server.")))
}

/// Refuses to continue a partial file with bytes from a different one.
pub fn same_file(job: &Job, p: &Probe) -> Result<()> {
    if job.total.is_some() && job.total != p.total {
        bail!("The file on the server changed size. Restart the download to get the new version.");
    }
    let strong = |e: &Option<String>| e.clone().filter(|e| !e.starts_with("W/"));
    match (strong(&job.etag), strong(&p.etag)) {
        (Some(a), Some(b)) if a != b => bail!("The file on the server changed. Restart the download to get the new version."),
        (Some(_), Some(_)) => Ok(()),
        _ => match (&job.last_modified, &p.last_modified) {
            (Some(a), Some(b)) if a != b => bail!("The file on the server changed. Restart the download to get the new version."),
            _ => Ok(()),
        },
    }
}

pub fn part_path(job: &Job) -> PathBuf {
    Path::new(&job.dir).join(format!("{}.part", job.filename))
}

fn write_at(file: &File, mut buf: &[u8], mut at: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(file, buf, at)?;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(file, buf, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        at += n as u64;
    }
    Ok(())
}

async fn write(file: &Arc<File>, buf: Vec<u8>, at: u64) -> Result<()> {
    let file = file.clone();
    tokio::task::spawn_blocking(move || write_at(&file, &buf, at))
        .await?
        .context("Could not write to disk")
}

struct Work {
    seg: Segment,
    owned: bool,
    abort: CancellationToken,
    since: Instant,
}

struct Shared {
    work: Mutex<Vec<Work>>,
    failures: AtomicU32,
    link: Link,
    total: u64,
}

impl Shared {
    /// An unowned piece, else half of the largest piece in flight.
    fn claim(&self, pool: &Pool) -> Option<(usize, u64, CancellationToken)> {
        let mut work = self.work.lock().unwrap();
        let free = work.iter().position(|w| !w.owned && w.seg.pos < w.seg.end);
        let index = match free {
            Some(i) => i,
            None => {
                let (i, left) = work
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| w.owned)
                    .map(|(i, w)| (i, w.seg.end.saturating_sub(w.seg.pos)))
                    .max_by_key(|x| x.1)?;
                if left < MIN_SPLIT * 2 {
                    // Nothing to split: take over from a connection far slower than the best.
                    // A new connection gets a moment to start before it can be judged.
                    for w in work.iter().filter(|w| w.owned && w.seg.end > w.seg.pos && w.since.elapsed() > Duration::from_secs(3)) {
                        if let Some(r) = w.seg.route {
                            let (mine, best) = pool.relative(r);
                            if pool.routes.len() > 1 && mine < best / 4.0 {
                                w.abort.cancel();
                            }
                        }
                    }
                    return None;
                }
                let end = work[i].seg.end;
                let mid = end - left / 2;
                work[i].seg.end = mid;
                work.push(Work {
                    seg: Segment { start: mid, end, pos: mid, route: None, active: false },
                    owned: false,
                    abort: CancellationToken::new(),
                    since: Instant::now(),
                });
                work.len() - 1
            }
        };
        let route = pool.acquire()?;
        let w = &mut work[index];
        w.owned = true;
        w.abort = CancellationToken::new();
        w.seg.route = Some(route);
        w.since = Instant::now();
        Some((index, w.seg.pos, w.abort.clone()))
    }

    fn remaining(&self) -> u64 {
        self.work.lock().unwrap().iter().map(|w| w.seg.end.saturating_sub(w.seg.pos)).sum()
    }

    fn segments(&self) -> Vec<Segment> {
        let mut v: Vec<Segment> = self.work.lock().unwrap().iter().map(|w| Segment { active: w.owned, ..w.seg }).collect();
        v.sort_by_key(|s| s.start);
        v
    }
}

/// Fetches one claimed segment until it is complete or the connection gives up.
async fn fetch(sh: &Shared, pool: &Pool, limiter: &Limiter, file: &Arc<File>, index: usize) -> Result<()> {
    let (mut at, end, route) = {
        let w = &sh.work.lock().unwrap()[index];
        (w.seg.pos, w.seg.end, w.seg.route.context("unassigned segment")?)
    };
    let r = pool.routes[route].request(&sh.link, Some((at, Some(end - 1)))).send().await.map_err(|e| e.without_url())?;
    let status = r.status();
    if is_auth(status) {
        return Err(Expired(status.as_u16()).into());
    }
    anyhow::ensure!(status == StatusCode::PARTIAL_CONTENT, "HTTP {}", status.as_u16());
    anyhow::ensure!(
        content_range_start(&r) == Some(at) && content_range_total(&r) == Some(sh.total),
        "the server sent a different range than requested"
    );
    let mut stream = r.bytes_stream();
    let mut buf = Vec::with_capacity(FLUSH * 2);
    let mut flushed = Instant::now();
    loop {
        let chunk = stream.next().await;
        let finished = chunk.is_none();
        let mut failure = None;
        match chunk {
            Some(Ok(c)) => {
                limiter.take(c.len()).await;
                pool.received(route, c.len() as u64);
                buf.extend_from_slice(&c);
            }
            Some(Err(e)) => failure = Some(e.without_url()),
            None => {}
        }
        // The end can shrink while we run, when another connection splits this piece.
        let end = sh.work.lock().unwrap()[index].seg.end;
        let reached = at + buf.len() as u64 >= end;
        if reached || finished || failure.is_some() || buf.len() >= FLUSH || flushed.elapsed() > Duration::from_millis(400) {
            let mut out = std::mem::replace(&mut buf, Vec::with_capacity(FLUSH * 2));
            out.truncate(end.saturating_sub(at) as usize);
            let n = out.len() as u64;
            if n > 0 {
                write(file, out, at).await?;
                at += n;
                sh.work.lock().unwrap()[index].seg.pos = at;
                sh.failures.store(0, Ordering::Relaxed);
            }
            flushed = Instant::now();
        }
        if at >= end {
            return Ok(());
        }
        if let Some(e) = failure {
            return Err(e.into());
        }
        anyhow::ensure!(!finished, "the connection closed early");
    }
}

async fn worker(sh: Arc<Shared>, pool: Arc<Pool>, limiter: Arc<Limiter>, file: Arc<File>, stop: CancellationToken) -> Result<()> {
    loop {
        if stop.is_cancelled() || sh.remaining() == 0 {
            return Ok(());
        }
        let Some((index, _, abort)) = sh.claim(&pool) else {
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = tokio::time::sleep(Duration::from_millis(250)) => continue,
            }
        };
        let (route, from) = {
            let w = &sh.work.lock().unwrap()[index];
            (w.seg.route.unwrap_or(0), w.seg.pos)
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Ok(()),
            _ = abort.cancelled() => {
                // Taken over without delivering a byte: that counts against the route.
                if sh.work.lock().unwrap()[index].seg.pos == from {
                    pool.failed(route);
                }
                Ok(())
            }
            r = fetch(&sh, &pool, &limiter, &file, index) => r,
        };
        pool.release(route);
        sh.work.lock().unwrap()[index].owned = false;
        if let Err(e) = result {
            if let Some(x) = e.downcast_ref::<Expired>() {
                // Expired only if every route is rejected; otherwise the link is tied to an address.
                if pool.refuse(route) {
                    return Err(Expired(x.0).into());
                }
                continue;
            }
            if e.to_string().starts_with("Could not write") {
                return Err(e);
            }
            pool.failed(route);
            let n = sh.failures.fetch_add(1, Ordering::Relaxed) + 1;
            if n >= MAX_FAILURES {
                return Err(e.context("The connection kept failing"));
            }
            let pause = Duration::from_millis(200 * u64::from(n.min(15)));
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = tokio::time::sleep(pause) => {}
            }
        }
    }
}

/// Publishes live progress; `durable` is true when the bytes are flushed to disk.
pub trait Progress: Send + Sync {
    fn update(&self, job: &Job, pool: &Pool, speed: u64, durable: bool);
}

pub async fn run(
    job: &mut Job,
    pool: Arc<Pool>,
    limiter: Arc<Limiter>,
    progress: &dyn Progress,
    stop: CancellationToken,
) -> Result<()> {
    let p = tokio::select! {
        _ = stop.cancelled() => return Ok(()),
        p = probe(&pool, &job.link) => p?,
    };
    let part = part_path(job);
    let have_partial = job.done > 0 && part.exists();
    if have_partial && job.resumable {
        anyhow::ensure!(p.resumable, "The server no longer supports resuming. Restart the download to get the file.");
        same_file(job, &p)?;
    } else {
        job.segments.clear();
        job.done = 0;
    }
    job.total = p.total;
    job.resumable = p.resumable;
    job.etag = p.etag;
    job.last_modified = p.last_modified;
    job.status = Status::Downloading;
    std::fs::create_dir_all(&job.dir).context("Could not write to disk: the folder cannot be created")?;
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(!(have_partial && job.resumable))
        .open(&part)
        .context("Could not write to disk")?;
    let file = Arc::new(file);

    match (job.resumable, job.total) {
        (true, Some(total)) if total > 0 => segmented(job, total, pool, limiter, file, progress, stop.clone()).await?,
        _ => single(job, pool, limiter, file, progress, stop.clone()).await?,
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    // Never replace a file that appeared while we were downloading.
    let dir = PathBuf::from(&job.dir);
    if dir.join(&job.filename).exists() {
        let free = util::unique_name(&dir, &job.filename, &|_| false);
        std::fs::rename(&part, dir.join(&free))?;
        job.filename = free;
    } else {
        std::fs::rename(&part, dir.join(&job.filename))?;
    }
    job.status = Status::Completed;
    job.finished = Some(util::now());
    Ok(())
}

async fn segmented(
    job: &mut Job,
    total: u64,
    pool: Arc<Pool>,
    limiter: Arc<Limiter>,
    file: Arc<File>,
    progress: &dyn Progress,
    stop: CancellationToken,
) -> Result<()> {
    // Full size up front: each connection writes at its own offset, so nothing is merged later.
    file.set_len(total).context("Could not write to disk: not enough space?")?;
    let count = u64::from(job.connections.clamp(1, 32));
    if job.segments.is_empty() {
        let n = count.min((total / MIN_SPLIT).max(1));
        let size = total / n;
        job.segments = (0..n)
            .map(|i| {
                let start = i * size;
                let end = if i == n - 1 { total } else { start + size };
                Segment { start, end, pos: start, route: None, active: false }
            })
            .collect();
    }
    let sh = Arc::new(Shared {
        work: Mutex::new(
            job.segments
                .iter()
                .map(|s| Work { seg: *s, owned: false, abort: CancellationToken::new(), since: Instant::now() })
                .collect(),
        ),
        failures: AtomicU32::new(0),
        link: job.link.clone(),
        total,
    });

    let inner = stop.child_token();
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..count {
        set.spawn(worker(sh.clone(), pool.clone(), limiter.clone(), file.clone(), inner.clone()));
    }
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    tick.tick().await;
    let (mut last, mut seen, mut speed, mut ticks) = (Instant::now(), total - sh.remaining(), 0.0f64, 0u32);
    let mut failure = None;
    loop {
        tokio::select! {
            joined = set.join_next() => match joined {
                None => break,
                Some(Ok(Ok(()))) => {}
                Some(Ok(Err(e))) => { failure.get_or_insert(e); inner.cancel(); }
                Some(Err(e)) => { failure.get_or_insert(e.into()); inner.cancel(); }
            },
            _ = tick.tick() => {
                let secs = last.elapsed().as_secs_f64().max(0.001);
                last = Instant::now();
                pool.tick(secs);
                let done = total - sh.remaining();
                let now = done.saturating_sub(seen) as f64 / secs;
                seen = done;
                speed = if speed == 0.0 { now } else { speed * 0.6 + now * 0.4 };
                job.segments = sh.segments();
                job.done = done;
                ticks += 1;
                // Checkpoint: snapshot first, then flush, so the record never runs ahead of the disk.
                let mut durable = false;
                if ticks % 2 == 0 {
                    let f = file.clone();
                    durable = tokio::task::spawn_blocking(move || f.sync_data()).await?.is_ok();
                }
                progress.update(job, &pool, speed as u64, durable);
            }
        }
    }
    job.segments = sh.segments();
    job.done = total - sh.remaining();
    file.sync_all().context("Could not write to disk")?;
    progress.update(job, &pool, 0, true);
    if let Some(e) = failure {
        return Err(e);
    }
    anyhow::ensure!(stop.is_cancelled() || job.done == total, "The download ended before every byte arrived.");
    Ok(())
}

/// Servers without range support: one connection, no resume.
async fn single(
    job: &mut Job,
    pool: Arc<Pool>,
    limiter: Arc<Limiter>,
    file: Arc<File>,
    progress: &dyn Progress,
    stop: CancellationToken,
) -> Result<()> {
    file.set_len(0)?;
    job.done = 0;
    job.segments.clear();
    let route = pool.acquire().context("No route is available.")?;
    let body = async {
        let r = pool.routes[route].request(&job.link, None).send().await.map_err(|e| e.without_url())?;
        if is_auth(r.status()) {
            return Err(Expired(r.status().as_u16()).into());
        }
        anyhow::ensure!(r.status().is_success(), "The server answered HTTP {}.", r.status().as_u16());
        let mut stream = r.bytes_stream();
        let (mut last, mut window) = (Instant::now(), 0u64);
        while let Some(c) = stream.next().await {
            let c = c.map_err(|e| e.without_url())?;
            limiter.take(c.len()).await;
            pool.received(route, c.len() as u64);
            let n = c.len() as u64;
            write(&file, c.to_vec(), job.done).await?;
            job.done += n;
            window += n;
            if last.elapsed() >= Duration::from_millis(500) {
                let secs = last.elapsed().as_secs_f64();
                pool.tick(secs);
                progress.update(job, &pool, (window as f64 / secs) as u64, false);
                last = Instant::now();
                window = 0;
            }
        }
        if let Some(total) = job.total {
            anyhow::ensure!(job.done == total, "The connection closed early.");
        }
        job.total = Some(job.done);
        file.sync_all()?;
        Ok(())
    };
    let result = tokio::select! {
        _ = stop.cancelled() => Ok(()),
        r = body => r,
    };
    pool.release(route);
    result
}
