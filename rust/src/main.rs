use anyhow::{bail, ensure, Context, Result};
use postgres::{fallible_iterator::FallibleIterator, Client};
use serde_json::{json, Value};
use std::{
    env, fs,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
mod anki;
mod diagnostics;
mod telemetry;
use anki::Anki;
use std::sync::atomic::Ordering::Relaxed;
use telemetry::{log, ACCEPTED, RETRIES, REVIEW_MS};
static STOP: AtomicBool = AtomicBool::new(false);
static CONNECTED: AtomicBool = AtomicBool::new(false);
extern "C" fn stop_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}
const SCHEMA: &str = include_str!("../schema.sql");
const TUTOR: &str = include_str!("../tutor.txt");
const PROTOCOL_VERSION: i32 = 1;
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
        .keepalives_idle(Duration::from_secs(10))
        .keepalives_interval(Duration::from_secs(5))
        .keepalives_retries(3)
        .tcp_user_timeout(Duration::from_secs(25))
        .ssl_mode(postgres::config::SslMode::Require);
    let mut c = cfg.connect(postgres_native_tls::MakeTlsConnector::new(tls.build()?))?;
    c.batch_execute("set statement_timeout='10s'")?;
    Ok(c)
}
fn heartbeat(c: &mut Client) -> Result<()> {
    // Laptop sleep can expire the lease without breaking the TCP connection.
    // Fence that old session before admitting any new requests.
    if c.query_one(
        "select coalesce(bridge_until<=clock_timestamp(),false) from dt2.session",
        &[],
    )?
    .get::<_, bool>(0)
    {
        recover(c)?;
    }
    c.batch_execute("update dt2.session set bridge_until=clock_timestamp()+interval '45 seconds'")?;
    Ok(())
}
fn claim(c: &mut Client) -> Result<bool> {
    let mut tx = c.transaction()?;
    // Lock the singleton first, matching submit. No command can change underneath us.
    let row = tx.query_one("select phase from dt2.session for update", &[])?;
    let phase: &str = row.get(0);
    if phase == "ready" {
        tx.batch_execute("update dt2.session set phase='inspect',card=null,ticket=gen_random_uuid(),issued_at=clock_timestamp(),flush=true where phase='ready' and issued_at<=clock_timestamp()-interval '15 minutes'")?;
    }
    let n = tx.execute("update dt2.commands set state='attempted',attempted_at=clock_timestamp() where ticket=(select ticket from dt2.session where phase='queued' and bridge_until>clock_timestamp()) and state='queued' and queued_at>clock_timestamp()-interval '30 seconds'", &[])?;
    if n == 1 {
        tx.batch_execute("update dt2.session set phase='working' where phase='queued'")?;
    } else if phase == "queued" {
        tx.batch_execute("update dt2.commands set state='cancelled',finished_at=clock_timestamp() where ticket=(select ticket from dt2.session) and state='queued';
            update dt2.session set phase='inspect',card=null,ticket=gen_random_uuid(),issued_at=clock_timestamp(),flush=true where phase='queued'")?;
    }
    // Only after the database acknowledges this commit may a grade be sent.
    tx.commit()?;
    Ok(n == 1)
}
fn recover(c: &mut Client) -> Result<()> {
    let mut tx = c.transaction()?;
    tx.query_one("select singleton from dt2.session for update", &[])?;
    tx.batch_execute("update dt2.commands set state=case when state='attempted' then 'uncertain' else 'cancelled' end,finished_at=clock_timestamp() where state in ('queued','attempted');
        update dt2.session set phase=case when phase in ('working','queued','ready') then 'inspect' else phase end,
        changed=changed+case when phase='working' and command='grade' then 1 else 0 end,
        flush=flush or phase in ('working','queued','ready'),
        card=null,ticket=gen_random_uuid(),issued_at=clock_timestamp(),bridge_until=null")?;
    tx.commit()?;
    Ok(())
}
fn review(c: &mut Client, a: &Mutex<Anki>) -> Result<()> {
    let r = c.query_one(
        "select s.command,s.card,s.rating,s.ticket::text from dt2.session s join dt2.commands j on j.ticket=s.ticket where s.phase='working' and j.state='attempted'",
        &[],
    )?;
    let cmd: &str = r.get(0);
    let ticket: &str = r.get(3);
    let start = Instant::now();
    let result = a.lock().unwrap().run_guarded(cmd, r.get(1), r.get(2), || {
        ensure!(c.query_one("select exists(select from dt2.session s join dt2.commands j on j.ticket=s.ticket where s.ticket=$1::text::uuid and s.phase='working' and j.state='attempted' and s.bridge_until>clock_timestamp())", &[&ticket])?.get::<_,bool>(0), "grade ownership expired");
        Ok(())
    });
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
    let mut tx = c.transaction()?;
    let n = tx.execute(
        "update dt2.session set phase=$1,card=$2,ticket=gen_random_uuid(),issued_at=clock_timestamp(),
        changed=changed+case when command='grade' then 1 else 0 end,
        bridge_until=clock_timestamp()+interval '45 seconds',
        flush=flush or $1<>'ready' where phase='working' and ticket=$3::text::uuid",
        &[&phase, &card, &ticket],
    )?;
    ensure!(n == 1, "review ownership lost");
    let state = if phase == "inspect" {
        "uncertain"
    } else {
        "completed"
    };
    ensure!(tx.execute("update dt2.commands set state=$1,finished_at=clock_timestamp() where ticket=$2::text::uuid and state='attempted'", &[&state,&ticket])? == 1, "journal ownership lost");
    tx.batch_execute("notify dt2_out")?;
    tx.commit()?;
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
fn install_schema(c: &mut Client) -> Result<()> {
    let mut tx = c.transaction()?;
    tx.batch_execute(SCHEMA)?;
    let instructions = TUTOR.replace("PROJECT_REF", "containing this instruction row");
    tx.execute(
        "insert into dt2.agent_instructions(singleton,protocol_version,product_version,instructions)
        values(true,$1,$2,$3)
        on conflict(singleton) do update set protocol_version=excluded.protocol_version,
        product_version=excluded.product_version,instructions=excluded.instructions,updated_at=clock_timestamp()
        where (dt2.agent_instructions.protocol_version,dt2.agent_instructions.product_version,dt2.agent_instructions.instructions)
        is distinct from (excluded.protocol_version,excluded.product_version,excluded.instructions)",
        &[&PROTOCOL_VERSION, &env!("CARGO_PKG_VERSION"), &instructions],
    )?;
    tx.commit()?;
    Ok(())
}
fn workers(mut c: Client, a: &Mutex<Anki>, stop: &AtomicBool) -> Result<()> {
    // Session-pooler connection owns the lock AND all mutations. No detached grader.
    ensure!(
        c.query_one("select pg_try_advisory_lock(70213149)", &[])?
            .get::<_, bool>(0),
        "another worker owns this project"
    );
    install_schema(&mut c)?;
    recover(&mut c)?;
    c.batch_execute("listen dt2_in")?;
    heartbeat(&mut c)?;
    CONNECTED.store(true, Relaxed);
    log("listener_ready", 1);
    let mut next_sync = Instant::now();
    let mut failures = 0u32;
    while !stop.load(Relaxed) {
        heartbeat(&mut c)?;
        if !stop.load(Relaxed) && claim(&mut c)? {
            review(&mut c, a)?;
        }
        let flush: bool = c
            .query_one("select flush and requested<changed from dt2.session", &[])?
            .get(0);
        if Instant::now() >= next_sync || (flush && failures == 0) {
            let delay = match sync_once(&mut c, a) {
                Ok(_) => {
                    failures = 0;
                    30
                }
                Err(_) if c.is_closed() => bail!("sync database disconnected"),
                Err(_) => {
                    failures = failures.saturating_add(1);
                    RETRIES.fetch_add(1, Relaxed);
                    log("sync_retry_seconds", backoff(failures));
                    backoff(failures)
                }
            };
            next_sync = Instant::now() + Duration::from_secs(delay);
            telemetry::save_metrics(&mut c);
        }
        let mut notes = c.notifications();
        notes.timeout_iter(Duration::from_secs(2)).next()?;
    }
    // Fence admissions first. Abandon queued commands, never replay attempted ones.
    recover(&mut c)?;
    CONNECTED.store(false, Relaxed);
    let _ = sync_once(&mut c, a);
    log("shutdown_complete", 1);
    Ok(())
}
fn install_signal_handlers() -> Result<()> {
    // The signal handler touches only a lock-free atomic. All I/O stays on normal threads.
    unsafe {
        ensure!(
            libc::signal(
                libc::SIGTERM,
                stop_signal as *const () as libc::sighandler_t
            ) != libc::SIG_ERR,
            "SIGTERM handler failed"
        );
        ensure!(
            libc::signal(libc::SIGINT, stop_signal as *const () as libc::sighandler_t)
                != libc::SIG_ERR,
            "SIGINT handler failed"
        );
    }
    Ok(())
}
fn main() -> Result<()> {
    install_signal_handlers()?;
    std::panic::set_hook(Box::new(|_| {
        log("worker_stopped", 1);
        std::process::exit(1)
    }));
    telemetry::init();
    let a = Arc::new(Mutex::new(Anki {
        url: "http://host.docker.internal:8765".into(),
        key: fs::read_to_string("/keys/anki")?,
        deck: env::var("DECK")?,
    }));
    let api = a.clone();
    thread::spawn(move || dashboard(api).unwrap());
    supervise(&a, &STOP, connect);
    Ok(())
}
fn supervise(a: &Mutex<Anki>, stop: &AtomicBool, mut open: impl FnMut() -> Result<Client>) {
    let mut failures = 0u32;
    while !stop.load(Relaxed) {
        if open().and_then(|c| workers(c, a, stop)).is_err() {
            if CONNECTED.swap(false, Relaxed) {
                failures = 0;
            }
            failures = failures.saturating_add(1);
            let delay = backoff(failures);
            log("database_retry_seconds", delay);
            for _ in 0..delay * 4 {
                if stop.load(Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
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
    let r=c.query_one("select case when bridge_until>now() then phase else 'offline' end,changed-requested,coalesce(to_char(last_request at time zone 'UTC','YYYY-MM-DD HH24:MI:SS'),'Never') from dt2.session",&[])?;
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
        .replace(
            "@database",
            if r.get::<_, &str>(0) != "offline" && CONNECTED.load(Relaxed) {
                "Connected"
            } else {
                "Reconnecting"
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
                "offline" => "Offline · wait for recovery",
                _ => "Unknown",
            },
        )
        .replace("@anki", anki)
        .replace("@count", &r.get::<_, i64>(1).to_string())
        .replace("@time", r.get(2)))
}
fn offline_status() -> String {
    let mut html = include_str!("status.html").to_owned();
    for key in [
        "cluster",
        "anki",
        "count",
        "time",
        "open",
        "sessions",
        "questions",
        "grades",
        "inspections",
        "again",
        "hard",
        "good",
        "easy",
    ] {
        html = html.replace(&format!("@{key}"), "—");
    }
    html.replace("@database", "Reconnecting")
        .replace("@phase", "Offline · wait for recovery")
        .replace("@retries", &RETRIES.load(Relaxed).to_string())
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
                        (telemetry::local_metrics(false), 200)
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
                        (offline_status(), 200)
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
