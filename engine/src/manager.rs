//! The queue: owns every download, persists it and starts what may run.
use crate::model::*;
use crate::routes::Pool;
use crate::store::Store;
use crate::transfer::{self, Expired, Limiter, Progress};
use crate::{media, util};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct Entry {
    job: Job,
    speed: u64,
    routes: Vec<RouteStat>,
    /// Present while a task is working on this download.
    stop: Option<CancellationToken>,
}

struct State {
    jobs: BTreeMap<u64, Entry>,
    settings: Settings,
    bridge_error: Option<String>,
    extension_seen: bool,
    /// Downloads the browser sent that still need a window.
    announced: Vec<u64>,
}

pub struct Manager {
    state: Mutex<State>,
    store: Store,
    limiter: Arc<Limiter>,
}

struct Live<'a> {
    manager: &'a Manager,
}

impl Progress for Live<'_> {
    fn update(&self, job: &Job, pool: &Pool, speed: u64, durable: bool) {
        self.manager.publish(job, speed, pool.stats(), durable);
    }
}

impl Manager {
    /// Must be called inside a Tokio runtime.
    pub fn open(database: &Path) -> Result<Arc<Self>> {
        let store = Store::open(database)?;
        let settings = match store.settings()? {
            Some(s) => s,
            None => {
                let s = Settings::default();
                store.save_settings(&s)?;
                s
            }
        };
        let mut jobs = BTreeMap::new();
        for mut job in store.jobs()? {
            // Whatever was running when the app closed continues now.
            if matches!(job.status, Status::Connecting | Status::Downloading) {
                job.status = Status::Queued;
            }
            jobs.insert(job.id, Entry { job, speed: 0, routes: Vec::new(), stop: None });
        }
        let limiter = Arc::new(Limiter::default());
        limiter.rate.store(settings.speed_limit, Ordering::Relaxed);
        let manager = Arc::new(Manager {
            state: Mutex::new(State { jobs, settings, bridge_error: None, extension_seen: false, announced: Vec::new() }),
            store,
            limiter,
        });
        let m = manager.clone();
        tokio::spawn(async move {
            loop {
                m.schedule();
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
        Ok(manager)
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = self.state.lock().unwrap();
        let jobs = s
            .jobs
            .values()
            .map(|e| {
                let mut job = e.job.clone();
                // Session secrets never leave the engine.
                job.link.cookie = None;
                job.link.body = None;
                JobView { job, speed: e.speed, routes: e.routes.clone() }
            })
            .collect();
        Snapshot {
            jobs,
            settings: s.settings.clone(),
            bridge_error: s.bridge_error.clone(),
            extension_seen: s.extension_seen,
            ytdlp: util::find_tool("yt-dlp").is_some(),
            ffmpeg: util::find_tool("ffmpeg").is_some(),
        }
    }

    pub fn settings(&self) -> Settings {
        self.state.lock().unwrap().settings.clone()
    }

    pub(crate) fn saw_extension(&self) {
        self.state.lock().unwrap().extension_seen = true;
    }

    pub(crate) fn set_bridge_error(&self, e: String) {
        self.state.lock().unwrap().bridge_error = Some(e);
    }

    pub fn save_settings(&self, mut new: Settings) -> Result<()> {
        new.connections = new.connections.clamp(1, 32);
        new.max_active = new.max_active.clamp(1, 10);
        anyhow::ensure!(!new.download_dir.trim().is_empty(), "Choose a download folder.");
        Pool::new(&new)?;
        let mut s = self.state.lock().unwrap();
        new.token = s.settings.token.clone();
        self.store.save_settings(&new)?;
        self.limiter.rate.store(new.speed_limit, Ordering::Relaxed);
        s.settings = new;
        Ok(())
    }

    pub fn add(&self, new: NewJob) -> Result<u64> {
        anyhow::ensure!(util::is_web_url(&new.link.url), "Enter a full http or https address.");
        let mut s = self.state.lock().unwrap();
        let id = s.jobs.keys().next_back().map_or(1, |k| k + 1);
        let named = new.filename.as_deref().is_some_and(|f| !f.trim().is_empty());
        let mut filename = match &new.filename {
            Some(f) if named => util::sanitize(f),
            _ => util::filename_from(None, &new.link.url),
        };
        let lower = new.link.url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
        let media = new.media || lower.ends_with(".m3u8") || lower.ends_with(".mpd");
        if media {
            let ext = if new.quality.as_deref() == Some("audio") { "m4a" } else { "mp4" };
            filename = format!("{}.{ext}", util::media_stem(&filename));
        }
        let category = util::category(&filename).to_string();
        let custom = new.dir.filter(|d| !d.trim().is_empty());
        let dir = match custom {
            Some(d) => PathBuf::from(d),
            None if s.settings.sort_into_folders => Path::new(&s.settings.download_dir).join(&category),
            None => PathBuf::from(&s.settings.download_dir),
        };
        let job = Job {
            id,
            link: new.link,
            filename,
            named,
            dir: dir.to_string_lossy().into_owned(),
            category,
            media,
            quality: new.quality,
            connections: new.connections.unwrap_or(s.settings.connections).clamp(1, 32),
            status: if new.paused { Status::Paused } else { Status::Queued },
            error: None,
            total: None,
            done: 0,
            etag: None,
            last_modified: None,
            resumable: false,
            segments: Vec::new(),
            created: util::now(),
            finished: None,
        };
        self.store.save_job(&job)?;
        s.jobs.insert(id, Entry { job, speed: 0, routes: Vec::new(), stop: None });
        Ok(id)
    }

    /// Adds a download the browser sent. It waits for a yes if the user wants to be asked.
    pub fn add_from_browser(&self, mut new: NewJob) -> Result<u64> {
        let settings = self.settings();
        new.paused = settings.confirm_start;
        let id = self.add(new)?;
        if settings.confirm_start || settings.show_windows {
            self.state.lock().unwrap().announced.push(id);
        }
        Ok(id)
    }

    pub fn take_announced(&self) -> Vec<u64> {
        std::mem::take(&mut self.state.lock().unwrap().announced)
    }

    pub fn status(&self) -> Vec<(u64, Status)> {
        self.state.lock().unwrap().jobs.values().map(|e| (e.job.id, e.job.status)).collect()
    }

    /// Learns the name and size of a download that has not started yet.
    pub async fn inspect(&self, id: u64) -> Result<()> {
        let (job, settings) = {
            let s = self.state.lock().unwrap();
            let e = s.jobs.get(&id).context("No such download.")?;
            (e.job.clone(), s.settings.clone())
        };
        if job.media || job.done > 0 {
            return Ok(());
        }
        let found = transfer::probe(&Pool::new(&settings)?, &job.link).await?;
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.get_mut(&id).context("No such download.")?;
        if e.stop.is_none() && e.job.done == 0 {
            if !e.job.named {
                adopt_name(&mut e.job, &settings, found.filename);
            }
            e.job.total = found.total;
            e.job.resumable = found.resumable;
            self.store.save_job(&e.job)?;
        }
        Ok(())
    }

    /// Sets where a download that has not started will be saved.
    pub fn save_as(&self, id: u64, path: &Path) -> Result<()> {
        anyhow::ensure!(path.is_absolute(), "Enter a full path, such as C:\\Downloads\\file.zip.");
        let name = path.file_name().and_then(|n| n.to_str()).context("Enter a file name.")?;
        let dir = path.parent().context("Enter a folder.")?;
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.get_mut(&id).context("No such download.")?;
        anyhow::ensure!(e.stop.is_none() && e.job.done == 0, "This download has already started.");
        e.job.filename = util::sanitize(name);
        e.job.category = util::category(&e.job.filename).to_string();
        e.job.dir = dir.to_string_lossy().into_owned();
        e.job.named = true;
        self.store.save_job(&e.job)
    }

    pub fn pause(&self, id: u64) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.get_mut(&id).context("No such download.")?;
        if e.job.status == Status::Completed {
            return Ok(());
        }
        e.job.status = Status::Paused;
        e.speed = 0;
        if let Some(stop) = &e.stop {
            stop.cancel();
        }
        self.store.save_job(&e.job)
    }

    pub fn resume(&self, id: u64) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.get_mut(&id).context("No such download.")?;
        if e.stop.is_none() && e.job.status != Status::Completed {
            e.job.status = Status::Queued;
            e.job.error = None;
            self.store.save_job(&e.job)?;
        } else if e.job.status == Status::Paused {
            // Still winding down; the task will see Queued when it finishes.
            e.job.status = Status::Queued;
        }
        Ok(())
    }

    /// Throws away partial data and starts from the first byte.
    pub fn restart(&self, id: u64) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.get_mut(&id).context("No such download.")?;
        anyhow::ensure!(e.stop.is_none(), "Pause the download first.");
        if e.job.status != Status::Completed {
            let _ = std::fs::remove_file(transfer::part_path(&e.job));
        }
        let j = &mut e.job;
        (j.done, j.total, j.etag, j.last_modified, j.finished, j.error) = (0, None, None, None, None, None);
        j.segments.clear();
        j.status = Status::Queued;
        self.store.save_job(j)
    }

    /// Removes it from the list. A finished file is deleted only when asked.
    pub fn remove(&self, id: u64, delete_file: bool) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.remove(&id).context("No such download.")?;
        self.store.delete_job(id)?;
        let done = e.job.status == Status::Completed;
        let path = if done { Path::new(&e.job.dir).join(&e.job.filename) } else { transfer::part_path(&e.job) };
        match e.stop {
            // The running task deletes the partial file once it has closed it.
            Some(stop) => stop.cancel(),
            None if !done || delete_file => {
                let _ = std::fs::remove_file(path);
            }
            None => {}
        }
        Ok(())
    }

    /// Stops running work before the app exits, without marking anything paused,
    /// so it continues on the next start. Stream helpers must not outlive us.
    pub async fn shutdown(&self) {
        {
            let mut s = self.state.lock().unwrap();
            // Nothing new may start while we wind down.
            s.settings.max_active = 0;
            for e in s.jobs.values() {
                if let Some(stop) = &e.stop {
                    stop.cancel();
                }
            }
        }
        for _ in 0..80 {
            if self.state.lock().unwrap().jobs.values().all(|e| e.stop.is_none()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub fn pause_all(&self) {
        for j in self.snapshot().jobs {
            if matches!(j.job.status, Status::Queued | Status::Connecting | Status::Downloading) {
                let _ = self.pause(j.job.id);
            }
        }
    }

    pub fn resume_all(&self) {
        for j in self.snapshot().jobs {
            if matches!(j.job.status, Status::Paused | Status::Failed) {
                let _ = self.resume(j.job.id);
            }
        }
    }

    pub fn file_path(&self, id: u64) -> Option<(PathBuf, bool)> {
        let s = self.state.lock().unwrap();
        let j = &s.jobs.get(&id)?.job;
        Some((Path::new(&j.dir).join(&j.filename), j.status == Status::Completed))
    }

    pub fn referer(&self, id: u64) -> Option<String> {
        self.state.lock().unwrap().jobs.get(&id)?.job.link.referer.clone().filter(|u| util::is_web_url(u))
    }

    /// Swaps in a new address after checking it leads to the same file, then resumes.
    pub async fn replace_link(&self, id: u64, mut link: Link) -> Result<()> {
        // A download that was just paused may still be flushing to disk.
        for _ in 0..100 {
            let winding_down = self.state.lock().unwrap().jobs.get(&id).is_some_and(|e| e.stop.as_ref().is_some_and(|s| s.is_cancelled()));
            if !winding_down {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (job, settings) = {
            let s = self.state.lock().unwrap();
            let e = s.jobs.get(&id).context("No such download.")?;
            anyhow::ensure!(e.stop.is_none(), "Pause the download first.");
            anyhow::ensure!(e.job.status != Status::Completed, "This download is already complete.");
            (e.job.clone(), s.settings.clone())
        };
        if link.referer.is_none() {
            link.referer = job.link.referer.clone();
        }
        if !job.media {
            let found = transfer::probe(&Pool::new(&settings)?, &link).await?;
            // Expired links often answer with a sign-in or error page instead of the file.
            let name = job.filename.to_ascii_lowercase();
            anyhow::ensure!(
                !found.html || name.ends_with(".html") || name.ends_with(".htm"),
                "That address opens a web page, not the file."
            );
            anyhow::ensure!(job.total.is_none() || job.total == found.total, "The file on the server changed size.");
            if job.done > 0 {
                anyhow::ensure!(job.total.is_some(), "The partial file has no known size to compare against.");
                transfer::same_file(&Job { etag: None, last_modified: None, ..job.clone() }, &found)?;
                // Mirrors may stamp different validators on identical bytes, so compare the bytes themselves.
                if job.etag.is_none() || job.etag != found.etag {
                    verify_overlap(&Pool::new(&settings)?, &link, &job).await?;
                }
            }
            let mut s = self.state.lock().unwrap();
            let e = s.jobs.get_mut(&id).context("No such download.")?;
            e.job.etag = found.etag;
            e.job.last_modified = found.last_modified;
        }
        let mut s = self.state.lock().unwrap();
        let e = s.jobs.get_mut(&id).context("No such download.")?;
        e.job.link = link;
        e.job.status = Status::Queued;
        e.job.error = None;
        self.store.save_job(&e.job)
    }

    /// Downloads waiting for a fresh address, with the page that can provide one.
    pub fn needs_link(&self) -> Vec<Job> {
        let s = self.state.lock().unwrap();
        s.jobs.values().filter(|e| e.job.status == Status::NeedsLink).map(|e| e.job.clone()).collect()
    }

    fn publish(&self, job: &Job, speed: u64, routes: Vec<RouteStat>, durable: bool) {
        let mut s = self.state.lock().unwrap();
        let Some(e) = s.jobs.get_mut(&job.id) else { return };
        let status = e.job.status;
        e.job = job.clone();
        // A pause requested a moment ago must not be overwritten by progress.
        if matches!(status, Status::Paused | Status::Queued) {
            e.job.status = status;
        }
        e.speed = speed;
        e.routes = routes;
        if durable {
            let _ = self.store.save_job(&e.job);
        }
    }

    fn schedule(self: &Arc<Self>) {
        let mut s = self.state.lock().unwrap();
        let running = s.jobs.values().filter(|e| e.stop.is_some()).count();
        let free = (s.settings.max_active as usize).saturating_sub(running);
        let settings = s.settings.clone();
        for e in s.jobs.values_mut().filter(|e| e.job.status == Status::Queued && e.stop.is_none()).take(free) {
            let stop = CancellationToken::new();
            e.stop = Some(stop.clone());
            e.job.status = Status::Connecting;
            e.job.error = None;
            tokio::spawn(self.clone().drive(e.job.clone(), settings.clone(), stop));
        }
    }

    async fn drive(self: Arc<Self>, mut job: Job, settings: Settings, stop: CancellationToken) {
        let result = self.execute(&mut job, &settings, stop.clone()).await;
        let mut s = self.state.lock().unwrap();
        let Some(e) = s.jobs.get_mut(&job.id) else {
            // Removed while running: drop the partial file now that it is closed.
            let _ = std::fs::remove_file(transfer::part_path(&job));
            return;
        };
        let requested = e.job.status;
        e.stop = None;
        e.speed = 0;
        for r in &mut e.routes {
            (r.speed, r.connections) = (0, 0);
        }
        match result {
            Err(err) => {
                job.status = if err.downcast_ref::<Expired>().is_some() { Status::NeedsLink } else { Status::Failed };
                job.error = Some(format!("{err:#}"));
            }
            Ok(()) if job.status == Status::Completed => {
                // The session is no longer needed once the file is here.
                job.link.cookie = None;
                job.link.body = None;
            }
            Ok(()) => job.status = requested,
        }
        if stop.is_cancelled() && job.status != Status::Completed {
            job.status = requested;
            job.error = None;
        }
        e.job = job;
        let _ = self.store.save_job(&e.job);
    }

    async fn execute(&self, job: &mut Job, settings: &Settings, stop: CancellationToken) -> Result<()> {
        if job.media {
            // Two streams with one title must not share a file.
            if job.done == 0 {
                let others: Vec<String> = {
                    let s = self.state.lock().unwrap();
                    s.jobs.values().filter(|e| e.job.id != job.id && e.job.dir == job.dir && e.stop.is_some()).map(|e| e.job.filename.clone()).collect()
                };
                job.filename = util::unique_name(Path::new(&job.dir), &job.filename, &|n| others.iter().any(|o| o == n));
                self.publish(job, 0, Vec::new(), true);
            }
            let routes = |speed| vec![RouteStat { label: "Stream".into(), speed, connections: 1, state: "ok".into(), ..Default::default() }];
            return media::run(job, settings, |j, speed| self.publish(j, speed, routes(speed), true), stop).await;
        }
        let pool = Arc::new(Pool::new(settings)?);
        // Take the server's file name before the first byte is written.
        if !job.named && job.done == 0 {
            let found = tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                p = transfer::probe(&pool, &job.link) => p?,
            };
            adopt_name(job, settings, found.filename);
        }
        if job.done == 0 {
            let s = self.state.lock().unwrap();
            let others: Vec<String> = s
                .jobs
                .values()
                .filter(|e| e.job.id != job.id && e.job.dir == job.dir && e.job.status != Status::Completed && e.job.done > 0 || e.stop.is_some() && e.job.id != job.id && e.job.dir == job.dir)
                .map(|e| e.job.filename.clone())
                .collect();
            drop(s);
            job.filename = util::unique_name(Path::new(&job.dir), &job.filename, &|n| others.iter().any(|o| o == n));
        }
        job.named = true;
        // Claim the name at once so a simultaneous download picks another.
        self.publish(job, 0, Vec::new(), true);
        transfer::run(job, pool, self.limiter.clone(), &Live { manager: self }, stop).await
    }
}

/// Takes the server's name, moving to the matching category folder.
fn adopt_name(job: &mut Job, settings: &Settings, filename: String) {
    let old = job.category.clone();
    job.category = util::category(&filename).to_string();
    if settings.sort_into_folders && Path::new(&job.dir) == Path::new(&settings.download_dir).join(old) {
        job.dir = Path::new(&settings.download_dir).join(&job.category).to_string_lossy().into_owned();
    }
    job.filename = filename;
}

/// Re-downloads a little of what is already on disk and requires it to match.
async fn verify_overlap(pool: &Pool, link: &Link, job: &Job) -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let part = transfer::part_path(job);
    let mut samples: Vec<(u64, u64)> = job
        .segments
        .iter()
        .filter(|s| s.pos > s.start)
        .map(|s| (s.pos - (s.pos - s.start).min(4096), s.pos))
        .collect();
    let step = (samples.len() / 4).max(1);
    samples = samples.into_iter().step_by(step).take(4).collect();
    for (from, to) in samples {
        let mut mine = vec![0; (to - from) as usize];
        let mut f = std::fs::File::open(&part)?;
        f.seek(SeekFrom::Start(from))?;
        f.read_exact(&mut mine)?;
        let r = pool.routes[0].request(link, Some((from, Some(to - 1)))).send().await.map_err(|e| e.without_url())?;
        anyhow::ensure!(r.status().as_u16() == 206, "The new address does not support resuming.");
        anyhow::ensure!(
            r.bytes().await.map_err(|e| e.without_url())?.as_ref() == mine.as_slice(),
            "The new address leads to a different file, so the partial download was left untouched."
        );
    }
    Ok(())
}
