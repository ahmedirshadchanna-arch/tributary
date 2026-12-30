use crate::model::{Job, Settings};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

pub struct Store(Mutex<Connection>);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS jobs (id INTEGER PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK (id = 1), data TEXT NOT NULL);",
        )?;
        Ok(Store(Mutex::new(db)))
    }

    pub fn jobs(&self) -> Result<Vec<Job>> {
        let db = self.0.lock().unwrap();
        let mut stmt = db.prepare("SELECT data FROM jobs ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut jobs = Vec::new();
        for row in rows {
            jobs.push(serde_json::from_str(&row?)?);
        }
        Ok(jobs)
    }

    pub fn save_job(&self, job: &Job) -> Result<()> {
        let data = serde_json::to_string(job)?;
        self.0.lock().unwrap().execute(
            "INSERT OR REPLACE INTO jobs (id, data) VALUES (?1, ?2)",
            params![job.id as i64, data],
        )?;
        Ok(())
    }

    pub fn delete_job(&self, id: u64) -> Result<()> {
        self.0.lock().unwrap().execute("DELETE FROM jobs WHERE id = ?1", params![id as i64])?;
        Ok(())
    }

    pub fn settings(&self) -> Result<Option<Settings>> {
        let db = self.0.lock().unwrap();
        let data: Option<String> = db
            .query_row("SELECT data FROM settings WHERE id = 1", [], |r| r.get(0))
            .optional()?;
        Ok(match data {
            Some(d) => Some(serde_json::from_str(&d)?),
            None => None,
        })
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        let data = serde_json::to_string(s)?;
        self.0
            .lock()
            .unwrap()
            .execute("INSERT OR REPLACE INTO settings (id, data) VALUES (1, ?1)", params![data])?;
        Ok(())
    }
}
