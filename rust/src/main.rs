use anyhow::{bail, ensure, Context, Result};
use postgres::{fallible_iterator::FallibleIterator, Client};
use serde_json::{json, Value};
use std::{
    env, fs,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
mod anki;
mod diagnostics;
mod telemetry;
use anki::Anki;
use std::sync::atomic::Ordering::Relaxed;
use telemetry::{log, ACCEPTED, RETRIES, REVIEW_MS};
const SCHEMA: &str = include_str!("../schema.sql");
fn connect() -> Result<Client> {
    let mut tls = native_tls::TlsConnector::builder();
    tls.add_root_certificate(native_tls::Certificate::from_pem(&fs::read(
        "/keys/ca.pem",
    )?)?);
    let mut cfg = postgres::Config::new();
    cfg.host(&env::var("DB_HOST")?)
        .user(&env::var("DB_USER")?)
        .password(fs::read("/keys/password")?)
        .dbname("postgres")
        .connect_timeout(Duration::from_secs(6))
        .ssl_mode(postgres::config::SslMode::Require);
    let mut c = cfg.connect(postgres_native_tls::MakeTlsConnector::new(tls.build()?))?;
    c.batch_execute("set statement_timeout='10s'")?;
    Ok(c)
}
fn claim(c: &mut Client) -> Result<bool> {
    Ok(c.execute(
        "update dt2.session set phase='working' where phase='queued'",
        &[],
    )? == 1)
}
fn recover(c: &mut Client) -> Result<()> {
    c.batch_execute(
        "update dt2.session set phase='inspect',changed=changed+1,flush=true where phase='working'",
    )?;
    Ok(())
}
fn review(c: &mut Client, a: &Mutex<Anki>) -> Result<()> {
    let r = c.query_one(
        "select command,card,rating from dt2.session where phase='working'",
        &[],
    )?;
    let cmd: &str = r.get(0);
    // Never replay an ambiguous external write after a crash.
    let start = std::time::Instant::now();
    let result = a.lock().unwrap().run(cmd, r.get(1), r.get(2));
    let phase = match &result {
        Err(_) => "inspect",
        Ok(Value::Null) => "done",
        Ok(_) => "ready",
    };
    let elapsed = start.elapsed().as_millis() as u64;
    REVIEW_MS.store(elapsed, Relaxed);
    log(
        if phase == "inspect" {
            "review_inspect_ms"
        } else {
            "review_processed_ms"
        },
        elapsed,
    );
    let card = result.ok();
    c.execute(
        "update dt2.session set phase=$1,card=$2,ticket=gen_random_uuid(),
      changed=changed+case when command='grade' then 1 else 0 end,
      flush=flush or $1<>'ready' where phase='working'",
        &[&phase, &card],
    )?;
    Ok(())
}
fn sync_once(c: &mut Client, a: &Mutex<Anki>) -> Result<bool> {
    let Some(row) = c.query_opt(
        "select changed from dt2.session where requested<changed",
        &[],
    )?
    else {
        return Ok(false);
    };
    let generation: i64 = row.get(0);
    a.lock().unwrap().call("sync", json!({}))?;
    c.execute(
        "update dt2.session set requested=$1,last_request=now(),flush=(changed>$1 and flush)",
        &[&generation],
    )?;
    ACCEPTED.fetch_add(1, Relaxed);
    log("sync_request_accepted", 1);
    Ok(true)
}
fn backoff(n: u32) -> u64 {
    (1u64 << n.min(6)).min(60)
}
fn workers(a: Arc<Mutex<Anki>>) -> Result<()> {
    let mut c = connect()?;
    ensure!(
        c.query_one("select pg_try_advisory_lock(70213149)", &[])?
            .get::<_, bool>(0),
        "another worker owns this project"
    );
    c.batch_execute(SCHEMA)?;
    recover(&mut c)?;
    c.batch_execute("listen dt2_in")?;
    log("listener_ready", 1);
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let (out, ready) = std::sync::mpsc::sync_channel::<()>(1);
    let (wake, flush) = std::sync::mpsc::sync_channel::<()>(1);
    let engine = a.clone();
    thread::spawn(move || {
        let mut d = connect().expect("review database unavailable");
        while rx.recv().is_ok() {
            review(&mut d, &engine).expect("review failed");
            out.send(()).unwrap();
        }
    });
    thread::spawn(move || {
        let mut d = connect().expect("outbound database unavailable");
        while ready.recv().is_ok() {
            d.batch_execute("notify dt2_out").unwrap();
            if d.query_one("select flush from dt2.session", &[])
                .unwrap()
                .get::<_, bool>(0)
            {
                let _ = wake.try_send(());
            }
        }
    });
    thread::spawn(move || {
        let mut d = connect().expect("sync database unavailable");
        let mut failures = 0;
        loop {
            let delay = match sync_once(&mut d, &a) {
                Ok(_) => {
                    failures = 0;
                    30
                }
                Err(_) if d.is_closed() => panic!("sync database disconnected"),
                Err(_) => {
                    failures += 1;
                    RETRIES.fetch_add(1, Relaxed);
                    log("sync_retry_seconds", backoff(failures));
                    backoff(failures)
                }
            };
            let _ = flush.recv_timeout(Duration::from_secs(delay));
        }
    });
    loop {
        if claim(&mut c)? {
            tx.send(())?;
        }
        // Notifications accelerate delivery. The row survives missed wakeups.
        let mut notes = c.notifications();
        notes.timeout_iter(Duration::from_secs(2)).next()?;
    }
}
fn main() -> Result<()> {
    std::panic::set_hook(Box::new(|_| {
        log("worker_stopped", 1);
        std::process::exit(1)
    }));
    let a = Arc::new(Mutex::new(Anki {
        url: "http://host.docker.internal:8765".into(),
        key: fs::read_to_string("/keys/anki")?,
        deck: env::var("DECK")?,
    }));
    let api = a.clone();
    thread::spawn(move || dashboard(api).unwrap());
    if workers(a).is_err() {
        log("database_or_worker_failure", 1);
        std::process::exit(1)
    }
    Ok(())
}
fn cluster() -> Result<String> {
    let base = "/var/run/secrets/kubernetes.io/serviceaccount";
    let token = fs::read_to_string(format!("{base}/token"))?;
    let output = std::process::Command::new("curl")
        .args([
            "-fsS",
            "--max-time",
            "3",
            "--cacert",
            &format!("{base}/ca.crt"),
            "-H",
            &format!("Authorization: Bearer {token}"),
            "https://kubernetes.default.svc/apis/apps/v1/namespaces/decktalk/deployments/decktalk",
        ])
        .output()?;
    let obj: Value = serde_json::from_slice(&output.stdout)?;
    let total = obj["spec"]["replicas"]
        .as_u64()
        .context("missing deployment")?;
    let ready = obj["status"]["readyReplicas"].as_u64().unwrap_or(0);
    Ok(format!("{ready} / {total} ready"))
}
fn status(c: &mut Client, a: &Mutex<Anki>) -> Result<String> {
    let r=c.query_one("select phase,changed-requested,coalesce(to_char(last_request at time zone 'UTC','YYYY-MM-DD HH24:MI:SS'),'Never') from dt2.session",&[])?;
    let anki = match a.try_lock() {
        Ok(client) => match client.call("deckNames", json!({})) {
            Ok(names)
                if names
                    .as_array()
                    .is_some_and(|v| v.iter().any(|n| n == &client.deck)) =>
            {
                "Connected"
            }
            Ok(_) => "Check deck name",
            Err(_) => "Check Mac and key",
        },
        Err(_) => "Busy",
    };
    let mut html = include_str!("status.html").to_owned();
    for (name, value) in telemetry::NAMES.iter().zip(telemetry::daily(c)?) {
        html = html.replace(&format!("@{name}"), &value.to_string());
    }
    Ok(html
        .replace(
            "@open",
            if matches!(r.get::<_, &str>(0), "ready" | "working" | "queued") {
                "1"
            } else {
                "0"
            },
        )
        .replace("@retries", &RETRIES.load(Relaxed).to_string())
        .replace("@cluster", &cluster().unwrap_or("Unknown".into()))
        .replace(
            "@phase",
            match r.get::<_, &str>(0) {
                "idle" => "Idle",
                "ready" => "Card ready",
                "done" => "Finished",
                "working" => "Reviewing",
                "queued" => "Queued",
                "inspect" => "Inspect Anki before continuing",
                _ => "Unknown",
            },
        )
        .replace("@anki", anki)
        .replace("@count", &r.get::<_, i64>(1).to_string())
        .replace("@time", r.get(2)))
}
fn dashboard(a: Arc<Mutex<Anki>>) -> Result<()> {
    let web =
        tiny_http::Server::http("0.0.0.0:8080").map_err(|_| anyhow::anyhow!("bind failed"))?;
    let mut db = None;
    let mut pending = diagnostics::Pending::default();
    for req in web.incoming_requests() {
        let (body, code) = match req.url() {
            "/diagnostics/preview" | "/diagnostics/flush" => {
                diagnostics::handle(&req, &mut db, &mut pending)
            }
            "/metrics" => {
                if db.is_none() {
                    db = connect().ok()
                }
                match db.as_mut().and_then(|c| telemetry::metrics(c).ok()) {
                    Some(body) => (body, 200),
                    None => {
                        db = None;
                        ("metrics unavailable".into(), 503)
                    }
                }
            }
            "/live" => ("up".to_owned(), 200),
            "/" => {
                if db.is_none() {
                    db = connect().ok()
                }
                match db.as_mut().and_then(|c| status(c, &a).ok()) {
                    Some(page) => (page, 200),
                    None => {
                        db = None;
                        (
                            "Database unavailable. Check the DeckTalk deployment.".into(),
                            503,
                        )
                    }
                }
            }
            _ => ("Unknown route".into(), 404),
        };
        let mime = if req.url().starts_with("/diagnostics/") {
            "Content-Type: application/json"
        } else if req.url() == "/metrics" {
            "Content-Type: text/plain; version=0.0.4; charset=utf-8"
        } else {
            "Content-Type: text/html; charset=utf-8"
        };
        let _ = req.respond(
            tiny_http::Response::from_string(body)
                .with_status_code(code)
                .with_header("X-Frame-Options: DENY".parse::<tiny_http::Header>().unwrap())
                .with_header("Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'".parse::<tiny_http::Header>().unwrap())
                .with_header(mime.parse::<tiny_http::Header>().unwrap())
                .with_header(
                    "Cache-Control: no-store"
                        .parse::<tiny_http::Header>()
                        .unwrap(),
                ),
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests;
