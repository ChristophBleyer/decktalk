use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
pub static RETRIES: AtomicU64 = AtomicU64::new(0);
pub static ACCEPTED: AtomicU64 = AtomicU64::new(0);
pub static REVIEW_MS: AtomicU64 = AtomicU64::new(0);
use std::{
    collections::VecDeque,
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
};
const CAP: usize = 5000;
const MAX_FILE: u64 = 512 * 1024;
static RECENT: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
const EVENTS: &[&str] = &[
    "listener_ready",
    "review_inspect_ms",
    "review_processed_ms",
    "sync_request_accepted",
    "sync_retry_seconds",
    "worker_stopped",
    "database_retry_seconds",
    "shutdown_complete",
];
fn valid(v: &Value) -> bool {
    v.as_object().is_some_and(|o| o.len() == 3)
        && v["event"].as_str().is_some_and(|e| EVENTS.contains(&e))
        && v["value"].is_u64()
        && v["unix"].is_u64()
}
fn load(dir: &Path) -> VecDeque<Value> {
    let mut ring = VecDeque::new();
    for file in ["events.previous.jsonl", "events.jsonl"] {
        let path = dir.join(file);
        if fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_FILE + 256) {
            if let Ok(data) = fs::read_to_string(path) {
                for line in data.lines() {
                    if let Ok(v) = serde_json::from_str(line) {
                        if valid(&v) {
                            if ring.len() == CAP {
                                ring.pop_front();
                            }
                            ring.push_back(v);
                        }
                    }
                }
            }
        }
    }
    ring
}
fn append_disk(dir: &Path, record: &Value) -> std::io::Result<()> {
    let path = dir.join("events.jsonl");
    if fs::metadata(&path).is_ok_and(|m| m.len() >= MAX_FILE) {
        fs::rename(&path, dir.join("events.previous.jsonl"))?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{record}")?;
    file.sync_data()
}
pub fn init() {
    let dir = PathBuf::from("/diagnostics");
    *RECENT.lock().unwrap() = load(&dir);
    let _ = DIRECTORY.set(dir);
}
pub fn recent() -> Vec<Value> {
    RECENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}
pub fn log(event: &'static str, value: u64) {
    let record = json!({"event":event,"value":value,"unix":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()});
    if !valid(&record) {
        return;
    }
    eprintln!("{record}");
    if let Ok(mut ring) = RECENT.lock() {
        if let Some(dir) = DIRECTORY.get() {
            if append_disk(dir, &record).is_err() {
                eprintln!("diagnostics volume unavailable");
            }
        }
        if ring.len() >= CAP {
            ring.pop_front();
        }
        ring.push_back(record);
    }
}
pub fn save_metrics(c: &mut Client) {
    if let (Some(dir), Ok(sample)) = (DIRECTORY.get(), metrics(c)) {
        let tmp = dir.join("metrics.tmp");
        if fs::write(&tmp, sample).is_ok() {
            let _ = fs::rename(tmp, dir.join("metrics.prom"));
        }
    }
}
pub fn local_metrics(connected: bool) -> String {
    format!("decktalk_database_connected {}\ndecktalk_sync_errors_total {}\ndecktalk_sync_requests_accepted_total {}\ndecktalk_last_review_milliseconds {}\n", u8::from(connected), RETRIES.load(Relaxed), ACCEPTED.load(Relaxed), REVIEW_MS.load(Relaxed))
}
#[cfg(test)]
#[test]
fn disk_survives_reload_and_filters_partial_records() {
    let dir = env::temp_dir().join(format!("decktalk-diagnostics-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let record = json!({"event":"listener_ready","value":1,"unix":2});
    append_disk(&dir, &record).unwrap();
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(dir.join("events.jsonl"))
        .unwrap();
    writeln!(f, "{{\"event\":\"secret\",\"value\":1,\"unix\":2}}").unwrap();
    writeln!(f, "{{").unwrap();
    assert_eq!(load(&dir).into_iter().collect::<Vec<_>>(), vec![record]);
    fs::remove_dir_all(dir).unwrap();
}
pub const NAMES: [&str; 8] = [
    "sessions",
    "questions",
    "grades",
    "again",
    "hard",
    "good",
    "easy",
    "inspections",
];
pub fn daily(db: &mut Client) -> Result<[i64; 8]> {
    let row = db.query_one("select * from dt2.today", &[])?;
    Ok(std::array::from_fn(|i| row.get(i)))
}
pub fn metrics(db: &mut Client) -> Result<String> {
    let row=db.query_one("select (phase in ('ready','working','queued'))::integer, changed-requested,extract(epoch from last_request)::bigint from dt2.session",&[])?;
    let mut s = String::from("decktalk_database_connected 1\n");
    let mut append = |name: &str, kind: &str, n: u64| {
        s.push_str(&format!(
            "# TYPE decktalk_{name} {kind}\ndecktalk_{name} {n}\n"
        ))
    };
    for (key, n) in NAMES.iter().zip(daily(db)?) {
        append(&format!("{key}_today"), "gauge", n as u64)
    }
    append("open_sessions", "gauge", row.get::<_, i32>(0) as u64);
    append("sync_pending", "gauge", row.get::<_, i64>(1) as u64);
    append(
        "last_sync_request_timestamp_seconds",
        "gauge",
        row.get::<_, Option<i64>>(2).unwrap_or_default() as u64,
    );
    append("sync_errors_total", "counter", RETRIES.load(Relaxed));
    append(
        "sync_requests_accepted_total",
        "counter",
        ACCEPTED.load(Relaxed),
    );
    append("last_review_milliseconds", "gauge", REVIEW_MS.load(Relaxed));
    Ok(s)
}
