//! Command line front end for the engine.
use std::path::PathBuf;
use std::time::Duration;
use tributary_engine::{Link, Manager, NewJob, Proxy, Status};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut job = NewJob::default();
    let mut proxies = Vec::new();
    let mut direct = true;
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" => job.dir = args.next(),
            "-n" => job.connections = args.next().and_then(|v| v.parse().ok()),
            "--proxy" => proxies.extend(args.next().map(|url| Proxy { label: String::new(), url, enabled: true })),
            "--no-direct" => direct = false,
            _ => job.link = Link { url: a, ..Default::default() },
        }
    }
    if job.link.url.is_empty() {
        eprintln!("usage: trib <url> [-o folder] [-n connections] [--proxy url]... [--no-direct]");
        std::process::exit(2);
    }
    let dir = PathBuf::from(job.dir.get_or_insert_with(|| ".".into()).clone());
    let manager = Manager::open(&dir.join(".trib.db"))?;
    let mut settings = manager.settings();
    settings.proxies = proxies;
    settings.use_direct = direct;
    manager.save_settings(settings)?;
    // Running the same address again continues the earlier attempt.
    let earlier = manager.snapshot().jobs.into_iter().find(|j| j.job.link.url == job.link.url && j.job.status != Status::Completed);
    let id = match earlier {
        Some(j) => {
            manager.resume(j.job.id)?;
            j.job.id
        }
        None => manager.add(job)?,
    };
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                manager.pause(id)?;
                tokio::time::sleep(Duration::from_secs(1)).await;
                println!("\nPaused. Run the same command to resume.");
                return Ok(());
            }
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
        let snap = manager.snapshot();
        let v = snap.jobs.iter().find(|j| j.job.id == id).expect("job");
        let total = v.job.total.unwrap_or(0);
        print!("\r{} / {} bytes  {} KB/s      ", v.job.done, total, v.speed / 1024);
        std::io::Write::flush(&mut std::io::stdout())?;
        match v.job.status {
            Status::Completed => {
                println!("\nSaved {}", PathBuf::from(&v.job.dir).join(&v.job.filename).display());
                return Ok(());
            }
            Status::Failed | Status::NeedsLink => anyhow::bail!(v.job.error.clone().unwrap_or_default()),
            _ => {}
        }
    }
}
