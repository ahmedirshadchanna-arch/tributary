//! End to end against a local server that can throttle, drop connections and expire links.
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tributary_engine::*;

struct Server {
    data: Vec<u8>,
    token: AtomicU32,
    /// Cut every n-th response off half way (0 = never).
    drop_every: AtomicU32,
    requests: AtomicU32,
    ranged: AtomicBool,
    delay_ms: AtomicU64,
}

async fn file(State(s): State<Arc<Server>>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if q.get("token").and_then(|t| t.parse().ok()) != Some(s.token.load(Ordering::SeqCst)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let n = s.requests.fetch_add(1, Ordering::SeqCst) + 1;
    let len = s.data.len();
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| {
        let (a, b) = v.strip_prefix("bytes=")?.split_once('-')?;
        Some((a.parse::<usize>().ok()?, b.parse::<usize>().map_or(len, |b| b + 1).min(len)))
    });
    let range = range.filter(|_| s.ranged.load(Ordering::SeqCst));
    let (from, to) = range.unwrap_or((0, len));
    let body = s.data[from..to].to_vec();
    let every = s.drop_every.load(Ordering::SeqCst);
    let cut = every > 0 && n % every == 0 && body.len() > 2;
    let send = if cut { body.len() / 2 } else { body.len() };
    let delay = s.delay_ms.load(Ordering::SeqCst);
    let chunks: Vec<Bytes> = body[..send].chunks(64 * 1024).map(Bytes::copy_from_slice).collect();
    let stream = futures_util::stream::unfold((chunks.into_iter(), cut), move |(mut it, cut)| async move {
        tokio::time::sleep(Duration::from_millis(delay)).await;
        match it.next() {
            Some(c) => Some((Ok::<_, std::io::Error>(c), (it, cut))),
            None if cut => Some((Err(std::io::Error::other("cut")), (it, false))),
            None => None,
        }
    });
    let mut r = Response::builder()
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::ETAG, "\"v1\"")
        .header(header::CONTENT_DISPOSITION, "attachment; filename=\"big.zip\"");
    if range.is_some() {
        r = r.status(206).header(header::CONTENT_RANGE, format!("bytes {from}-{}/{len}", to - 1));
    }
    r.body(Body::from_stream(stream)).unwrap()
}

async fn serve(size: usize) -> (Arc<Server>, String) {
    let data = (0..size).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let s = Arc::new(Server {
        data,
        token: AtomicU32::new(1),
        drop_every: AtomicU32::new(0),
        requests: AtomicU32::new(0),
        ranged: AtomicBool::new(true),
        delay_ms: AtomicU64::new(0),
    });
    let app = Router::new().route("/big", get(file)).with_state(s.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/big?token=", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (s, url)
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("trib-test-{}", util::random_token()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn job(url: String, dir: &Temp) -> NewJob {
    NewJob { link: Link { url, ..Default::default() }, dir: Some(dir.0.to_string_lossy().into()), ..Default::default() }
}

fn view(m: &Manager, id: u64) -> Job {
    m.snapshot().jobs.into_iter().find(|j| j.job.id == id).unwrap().job
}

async fn until(m: &Manager, id: u64, what: impl Fn(&Job) -> bool) -> Job {
    for _ in 0..1200 {
        let j = view(m, id);
        if what(&j) {
            return j;
        }
        assert_ne!(j.status, Status::Failed, "{:?}", j.error);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {:?}", view(m, id));
}

fn content(j: &Job) -> Vec<u8> {
    std::fs::read(PathBuf::from(&j.dir).join(&j.filename)).unwrap()
}

const SIZE: usize = 8 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn survives_dropped_connections() {
    let (server, url) = serve(SIZE).await;
    server.drop_every.store(3, Ordering::SeqCst);
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let id = m.add(job(url + "1", &dir)).unwrap();
    let j = until(&m, id, |j| j.status == Status::Completed).await;
    assert_eq!(j.filename, "big.zip");
    assert!(content(&j) == server.data, "file differs");
}

#[tokio::test(flavor = "multi_thread")]
async fn resumes_after_restart_and_expired_link() {
    let (server, url) = serve(SIZE).await;
    server.delay_ms.store(60, Ordering::SeqCst);
    let dir = Temp::new();
    let db = dir.0.join("db");
    let id;
    let saved;
    {
        let m = Manager::open(&db).unwrap();
        let mut new = job(url.clone() + "1", &dir);
        new.connections = Some(4);
        id = m.add(new).unwrap();
        until(&m, id, |j| j.done > 1_000_000).await;
        m.pause(id).unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        saved = view(&m, id).done;
        assert!(saved > 0 && saved < SIZE as u64);
    }
    // The link expires while the app is closed.
    server.token.store(2, Ordering::SeqCst);
    server.delay_ms.store(0, Ordering::SeqCst);
    let m = Manager::open(&db).unwrap();
    assert_eq!(view(&m, id).done, saved);
    m.resume(id).unwrap();
    let j = until(&m, id, |j| j.status == Status::NeedsLink).await;
    assert_eq!(j.done, saved, "partial data is kept");
    assert_eq!(m.needs_link().len(), 1);
    m.replace_link(id, Link { url: url + "2", ..Default::default() }).await.unwrap();
    let j = until(&m, id, |j| j.status == Status::Completed).await;
    assert!(content(&j) == server.data, "file differs");
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_to_splice_a_different_file() {
    let (server, url) = serve(SIZE).await;
    server.delay_ms.store(300, Ordering::SeqCst);
    let (_other, other_url) = serve(SIZE + 100).await;
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let id = m.add(job(url + "1", &dir)).unwrap();
    until(&m, id, |j| j.done > 500_000).await;
    m.pause(id).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let error = m.replace_link(id, Link { url: other_url + "1", ..Default::default() }).await.unwrap_err();
    assert!(error.to_string().contains("changed size"), "{error}");
    assert_eq!(view(&m, id).status, Status::Paused);
}

#[tokio::test(flavor = "multi_thread")]
async fn server_without_ranges() {
    let (server, url) = serve(SIZE / 4).await;
    server.ranged.store(false, Ordering::SeqCst);
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let id = m.add(job(url + "1", &dir)).unwrap();
    let j = until(&m, id, |j| j.status == Status::Completed).await;
    assert!(!j.resumable);
    assert!(content(&j) == server.data);
}

/// Minimal forwarding HTTP proxy that counts the bytes it relays.
async fn proxy() -> (String, Arc<AtomicU64>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", l.local_addr().unwrap());
    let relayed = Arc::new(AtomicU64::new(0));
    let count = relayed.clone();
    tokio::spawn(async move {
        loop {
            let (mut client, _) = l.accept().await.unwrap();
            let count = count.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8];
                while !head.ends_with(b"\r\n\r\n") {
                    if client.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&head).replacen("\r\n\r\n", "\r\nConnection: close\r\n\r\n", 1);
                let target = text.split_whitespace().nth(1).unwrap().trim_start_matches("http://");
                let host = target.split('/').next().unwrap().to_string();
                let text = text.replacen(&format!("http://{host}"), "", 1);
                let mut server = tokio::net::TcpStream::connect(host).await.unwrap();
                server.write_all(text.as_bytes()).await.unwrap();
                if let Ok(n) = tokio::io::copy(&mut server, &mut client).await {
                    count.fetch_add(n, Ordering::SeqCst);
                }
            });
        }
    });
    (address, relayed)
}

#[tokio::test(flavor = "multi_thread")]
async fn spreads_work_over_proxies_and_skips_a_dead_one() {
    let (server, url) = serve(SIZE).await;
    server.delay_ms.store(10, Ordering::SeqCst);
    let (address, relayed) = proxy().await;
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let mut s = m.settings();
    s.proxies = vec![
        Proxy { label: "Good".into(), url: address, enabled: true },
        Proxy { label: "Dead".into(), url: "http://127.0.0.1:1".into(), enabled: true },
    ];
    m.save_settings(s).unwrap();
    let id = m.add(job(url + "1", &dir)).unwrap();
    let j = until(&m, id, |j| j.status == Status::Completed).await;
    assert!(content(&j) == server.data);
    assert!(relayed.load(Ordering::SeqCst) > 500_000, "the proxy carried part of the file");
}

#[tokio::test(flavor = "multi_thread")]
async fn bridge_rejects_web_pages_and_bad_codes() {
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let mut s = m.settings();
    s.bridge_port = 19614;
    m.save_settings(s).unwrap();
    tokio::spawn(bridge::serve(m.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let c = reqwest::Client::builder().no_proxy().build().unwrap();
    let ping = || c.get("http://127.0.0.1:19614/ping");
    let token = m.settings().token;
    assert_eq!(ping().send().await.unwrap().status(), 401);
    assert_eq!(ping().header("x-tributary-token", &token).header("origin", "https://evil.example").send().await.unwrap().status(), 403);
    assert_eq!(ping().header("x-tributary-token", &token).header("host", "evil.example:19614").send().await.unwrap().status(), 403);
    assert_eq!(ping().header("x-tributary-token", &token).header("origin", "chrome-extension://abc").send().await.unwrap().status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_page_cannot_replace_a_file() {
    let (server, url) = serve(SIZE).await;
    server.token.store(2, Ordering::SeqCst);
    let page = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", page.local_addr().unwrap());
    let app = Router::new().route("/", get(|| async { axum::response::Html("<p>Sign in</p>") }));
    tokio::spawn(async move { axum::serve(page, app).await.unwrap() });
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let id = m.add(job(url + "1", &dir)).unwrap();
    until(&m, id, |j| j.status == Status::NeedsLink).await;
    let error = m.replace_link(id, Link { url: address, ..Default::default() }).await.unwrap_err();
    assert!(error.to_string().contains("web page"), "{error}");
    assert_eq!(view(&m, id).status, Status::NeedsLink);
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_keeps_downloads_going_next_time() {
    let (server, url) = serve(SIZE).await;
    server.delay_ms.store(300, Ordering::SeqCst);
    let dir = Temp::new();
    let db = dir.0.join("db");
    let m = Manager::open(&db).unwrap();
    let id = m.add(job(url + "1", &dir)).unwrap();
    until(&m, id, |j| j.done > 300_000).await;
    m.shutdown().await;
    assert_ne!(view(&m, id).status, Status::Paused);
    server.delay_ms.store(0, Ordering::SeqCst);
    let again = Manager::open(&db).unwrap();
    let j = until(&again, id, |j| j.status == Status::Completed).await;
    assert!(content(&j) == server.data, "file differs");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_download_waits_for_a_yes_and_can_be_renamed() {
    let (server, url) = serve(SIZE / 4).await;
    let dir = Temp::new();
    let m = Manager::open(&dir.0.join("db")).unwrap();
    let id = m.add_from_browser(job(url + "1", &dir)).unwrap();
    assert_eq!(m.take_announced(), vec![id]);
    m.inspect(id).await.unwrap();
    let j = view(&m, id);
    assert_eq!((j.status, j.total, j.filename.as_str()), (Status::Paused, Some(SIZE as u64 / 4), "big.zip"));
    m.save_as(id, &dir.0.join("mine.zip")).unwrap();
    m.resume(id).unwrap();
    let j = until(&m, id, |j| j.status == Status::Completed).await;
    assert_eq!(j.filename, "mine.zip");
    assert!(content(&j) == server.data);
}
