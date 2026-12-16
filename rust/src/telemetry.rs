use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
pub static RETRIES: AtomicU64 = AtomicU64::new(0);
pub static ACCEPTED: AtomicU64 = AtomicU64::new(0);
pub static REVIEW_MS: AtomicU64 = AtomicU64::new(0);
use std::collections::VecDeque;
const CAP: usize = 5000;
static RECENT: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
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
    eprintln!("{record}");
    // Only fixed event names and numbers are emitted. Never collect arbitrary stderr.
    if let Ok(mut ring) = RECENT.lock() {
        if ring.len() >= CAP {
            ring.pop_front();
        }
        ring.push_back(record);
    }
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
    let mut s = String::new();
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
