//! The pool of network routes (direct connection plus user proxies).
use crate::model::{Link, RouteStat, Settings};
use anyhow::{Context, Result};
use reqwest::header;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Health {
    speed: f64,
    window: u64,
    bytes: u64,
    active: u32,
    failures: u32,
    cooldown: Option<Instant>,
    refused: bool,
}

pub struct Route {
    pub label: String,
    pub proxied: bool,
    client: reqwest::Client,
    health: Mutex<Health>,
}

impl Route {
    fn new(label: String, proxy: Option<&str>) -> Result<Self> {
        // HTTP/1.1 on purpose: HTTP/2 would multiplex every segment over one TCP
        // connection, which removes the whole benefit of segmenting.
        let mut b = reqwest::Client::builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(10));
        b = match proxy {
            Some(p) => b.proxy(reqwest::Proxy::all(p).with_context(|| format!("proxy \"{label}\" has an invalid address"))?),
            None => b.no_proxy(),
        };
        Ok(Route { proxied: proxy.is_some(), client: b.build()?, label, health: Mutex::default() })
    }

    /// The saved browser request, restricted to `range` when given.
    pub fn request(&self, link: &Link, range: Option<(u64, Option<u64>)>) -> reqwest::RequestBuilder {
        let post = link.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("POST"));
        let mut r = if post {
            self.client.post(&link.url).body(link.body.clone().unwrap_or_default())
        } else {
            self.client.get(&link.url)
        };
        r = r.header(header::ACCEPT_ENCODING, "identity");
        r = r.header(
            header::USER_AGENT,
            link.user_agent.as_deref().unwrap_or("Mozilla/5.0 Tributary/0.1"),
        );
        if let Some(v) = &link.referer {
            r = r.header(header::REFERER, v);
        }
        // A proxy can read plain HTTP, so session cookies never travel through one unencrypted.
        let exposed = self.proxied && link.url.starts_with("http://");
        if let (Some(v), false) = (&link.cookie, exposed) {
            r = r.header(header::COOKIE, v);
        }
        if let Some(v) = &link.content_type {
            r = r.header(header::CONTENT_TYPE, v);
        }
        if let Some((from, to)) = range {
            let to = to.map(|t| t.to_string()).unwrap_or_default();
            r = r.header(header::RANGE, format!("bytes={from}-{to}"));
        }
        r
    }
}

pub struct Pool {
    pub routes: Vec<Route>,
}

impl Pool {
    pub fn new(s: &Settings) -> Result<Self> {
        let mut routes = Vec::new();
        if s.use_direct {
            routes.push(Route::new("Direct".into(), None)?);
        }
        for p in s.proxies.iter().filter(|p| p.enabled && !p.url.trim().is_empty()) {
            let label = if p.label.trim().is_empty() { format!("Proxy {}", routes.len()) } else { p.label.clone() };
            routes.push(Route::new(label, Some(p.url.trim()))?);
        }
        // Never silently fall back to the direct connection: the user may be relying on a proxy.
        anyhow::ensure!(!routes.is_empty(), "No route is enabled. Turn on the direct connection or add a proxy.");
        Ok(Pool { routes })
    }

    /// Reserves the route expected to give a new connection the most speed.
    pub fn acquire(&self) -> Option<usize> {
        let now = Instant::now();
        let best = self
            .routes
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let h = r.health.lock().unwrap();
                if h.refused || h.cooldown.is_some_and(|c| c > now) {
                    return None;
                }
                // An untried route gets two connections to prove itself. One that has
                // only failed ranks last, so it cannot keep taking pieces.
                let speed = match (h.bytes, h.failures) {
                    (0, 0) if h.active < 2 => 1e12,
                    (0, _) => 1e-6,
                    _ => h.speed.max(1.0) / f64::from(1 + h.failures),
                };
                Some((i, speed / f64::from(h.active + 1)))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        self.routes[best].health.lock().unwrap().active += 1;
        Some(best)
    }

    pub fn release(&self, i: usize) {
        let mut h = self.routes[i].health.lock().unwrap();
        h.active = h.active.saturating_sub(1);
    }

    pub fn received(&self, i: usize, n: u64) {
        let mut h = self.routes[i].health.lock().unwrap();
        h.window += n;
        h.bytes += n;
        h.failures = 0;
    }

    pub fn failed(&self, i: usize) {
        let mut h = self.routes[i].health.lock().unwrap();
        h.failures += 1;
        if h.failures >= 3 {
            h.cooldown = Some(Instant::now() + Duration::from_secs(u64::from(h.failures.min(12)) * 5));
        }
    }

    /// The server rejects this route (often an address-bound link). Returns true if none are left.
    pub fn refuse(&self, i: usize) -> bool {
        self.routes[i].health.lock().unwrap().refused = true;
        self.routes.iter().all(|r| r.health.lock().unwrap().refused)
    }

    pub fn tick(&self, seconds: f64) {
        for r in &self.routes {
            let mut h = r.health.lock().unwrap();
            let now = h.window as f64 / seconds;
            h.speed = if h.speed == 0.0 { now } else { h.speed * 0.6 + now * 0.4 };
            if h.speed < 1.0 || (h.active == 0 && h.window == 0) {
                h.speed *= 0.5;
            }
            h.window = 0;
        }
    }

    /// Per-connection speed of a route, and the best per-connection speed of any.
    pub fn relative(&self, i: usize) -> (f64, f64) {
        let each = |r: &Route| {
            let h = r.health.lock().unwrap();
            h.speed / f64::from(h.active.max(1))
        };
        (each(&self.routes[i]), self.routes.iter().map(each).fold(0.0, f64::max))
    }

    pub fn stats(&self) -> Vec<RouteStat> {
        let now = Instant::now();
        self.routes
            .iter()
            .enumerate()
            .map(|(index, r)| {
                let h = r.health.lock().unwrap();
                let state = if h.refused {
                    "refused"
                } else if h.cooldown.is_some_and(|c| c > now) {
                    "cooling"
                } else {
                    "ok"
                };
                RouteStat {
                    index,
                    label: r.label.clone(),
                    speed: if h.active == 0 { 0 } else { h.speed as u64 },
                    bytes: h.bytes,
                    connections: h.active,
                    state: state.into(),
                }
            })
            .collect()
    }
}
