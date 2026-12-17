use super::*;
use tiny_http::{Response, Server};
fn sample(id: i64) -> Value {
    json!({"cardId":id,"buttons":[1,2,3,4],"question":"Q","answer":"A"})
}
fn mock(steps: Vec<(&'static str, Value)>) -> Anki {
    mock_with(steps, || {})
}
fn mock_with(
    steps: Vec<(&'static str, Value)>,
    mut on_grade: impl FnMut() + Send + 'static,
) -> Anki {
    let s = Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", s.server_addr());
    thread::spawn(move || {
        for (action, reply) in steps {
            let mut r = s
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .expect("missing action");
            let body: Value = serde_json::from_reader(r.as_reader()).unwrap();
            assert_eq!(body["version"], 6);
            assert_eq!(body["key"], "testkey");
            assert_eq!(body["action"], action);
            if action == "guiAnswerCard" {
                assert_eq!(body["params"]["ease"], 3);
                on_grade();
            }
            if action == "guiDeckReview" {
                assert_eq!(body["params"]["name"], "Sandbox")
            }
            let data = match reply.as_str() {
                Some("bad") => "junk".into(),
                Some("error") => json!({"error":"denied","result":null}).to_string(),
                Some("disconnect") => {
                    drop(r);
                    return;
                }
                _ => json!({"result":reply,"error":null}).to_string(),
            };
            r.respond(Response::from_string(data)).unwrap();
        }
    });
    Anki {
        url,
        key: "testkey".into(),
        deck: "Sandbox".into(),
    }
}
fn grade(last: Value) -> Vec<(&'static str, Value)> {
    vec![
        ("guiCurrentCard", sample(1)),
        ("guiShowAnswer", json!(true)),
        ("guiCurrentCard", sample(1)),
        ("guiAnswerCard", last),
    ]
}
fn attempt(a: Anki) -> Result<Value> {
    a.run(
        "grade",
        Some(json!({"id":1,"question":"Q","answer":"A"})),
        Some(3),
    )
}
#[test]
fn valid_session() {
    let mut steps = grade(json!(true));
    steps.push(("guiCurrentCard", sample(2)));
    assert_eq!(attempt(mock(steps)).unwrap()["id"], 2)
}
#[test]
fn finished_deck() {
    let mut steps = grade(json!(true));
    steps.push(("guiCurrentCard", Value::Null));
    assert!(attempt(mock(steps)).unwrap().is_null())
}
#[test]
fn no_reveal() {
    assert!(attempt(mock(
        grade(json!(true))[..1]
            .iter()
            .cloned()
            .chain([("guiShowAnswer", json!(false))])
            .collect()
    ))
    .is_err())
}
#[test]
fn stale() {
    assert!(attempt(mock(vec![("guiCurrentCard", sample(2))])).is_err())
}
#[test]
fn moved() {
    let mut steps = grade(json!(true));
    steps.truncate(3);
    steps[2].1 = sample(2);
    assert!(attempt(mock(steps)).is_err())
}
#[test]
fn same_id_but_changed_content_is_stale() {
    let mut card = sample(1);
    card["question"] = json!("Edited");
    assert!(attempt(mock(vec![("guiCurrentCard", card)])).is_err());
}
#[test]
fn failed_preflight_never_sends_grade() {
    let a = mock(grade(json!(true))[..3].to_vec());
    assert!(a
        .run_guarded(
            "grade",
            Some(json!({"id":1,"question":"Q","answer":"A"})),
            Some(3),
            || bail!("lost database")
        )
        .is_err());
}
#[test]
fn malformed() {
    assert!(attempt(mock(vec![("guiCurrentCard", json!("bad"))])).is_err())
}
#[test]
fn rejected() {
    assert!(attempt(mock(grade(json!(false)))).is_err())
}
#[test]
fn lost_response() {
    assert!(attempt(mock(grade(json!("disconnect")))).is_err())
}
#[test]
fn plugin_error() {
    assert!(attempt(mock(grade(json!("error")))).is_err())
}
#[test]
fn stopped() {
    assert!(mock(vec![("guiDeckBrowser", json!(true))])
        .run("stop", None, None)
        .unwrap()
        .is_null())
}
#[test]
fn absent_deck() {
    assert!(mock(vec![("guiDeckReview", json!(false))])
        .run("start", None, None)
        .is_err())
}
#[test]
fn invalid_commands() {
    let a = mock(vec![]);
    for cmd in ["delete", "sync", "", "Grade"] {
        assert!(a.run(cmd, None, None).is_err())
    }
}
#[test]
fn invalid_grades() {
    let a = mock(vec![]);
    for n in [None, Some(0), Some(5), Some(-1)] {
        assert!(a.run("grade", Some(json!({"id":1})), n).is_err())
    }
}
#[test]
fn backoff_caps() {
    assert_eq!(
        (1..=8).map(backoff).collect::<Vec<_>>(),
        [2, 4, 8, 16, 32, 60, 60, 60]
    )
}
#[test]
fn incompatible_cards() {
    for (field, val) in [
        ("buttons", json!([1, 2])),
        ("question", json!("")),
        ("answer", Value::Null),
        ("cardId", json!("x")),
        ("answer", json!("x".repeat(33000))),
    ] {
        let mut c = sample(3);
        c[field] = val;
        assert!(mock(vec![("guiCurrentCard", c)]).current().is_err())
    }
}
fn read(c: &mut Client) -> Value {
    c.query_one("select dt2.read_card()", &[]).unwrap().get(0)
}
fn send(c: &mut Client, s: &str) -> String {
    c.query_one(
        &format!("select dt2.submit(ticket,{s}) from dt2.session"),
        &[],
    )
    .unwrap()
    .get(0)
}
#[test]
#[ignore = "fresh local postgres only"]
fn database_lifecycle() -> Result<()> {
    let url = env::var("TEST_DATABASE_URL")?;
    let mut c = Client::connect(&url, postgres::NoTls)?;
    ensure!(
        !c.query_one(
            "select exists(select from pg_namespace where nspname='dt2')",
            &[]
        )?
        .get::<_, bool>(0),
        "use a fresh test database"
    );
    // Check a clean install in a transaction, then upgrade a pre-diagnostics DB.
    {
        let mut tx = c.transaction()?;
        tx.batch_execute(SCHEMA)?;
        assert_eq!(
            tx.query_one("select count(*) from dt2.diagnostics", &[])?
                .get::<_, i64>(0),
            0
        );
        tx.rollback()?;
    }
    let old = SCHEMA.split_once("-- Idempotent migration").unwrap().0;
    c.batch_execute(old)?;
    let before: String = c
        .query_one("select ticket::text from dt2.session", &[])?
        .get(0);
    c.batch_execute(SCHEMA)?;
    c.batch_execute(SCHEMA)?;
    assert_eq!(read(&mut c)["phase"], "offline");
    heartbeat(&mut c)?;
    assert_eq!(read(&mut c)["ticket"], before);
    assert!(c
        .query_one(
            "select relrowsecurity from pg_class where oid='dt2.diagnostics'::regclass",
            &[]
        )?
        .get::<_, bool>(0));
    install_schema(&mut c)?;
    let agent = c.query_one("select protocol_version,product_version,instructions,updated_at::text from dt2.agent_instructions", &[])?;
    assert!(c
        .query_one(
            "select relrowsecurity from pg_class where oid='dt2.agent_instructions'::regclass",
            &[]
        )?
        .get::<_, bool>(0));
    assert_eq!(agent.get::<_, i32>(0), PROTOCOL_VERSION);
    assert_eq!(agent.get::<_, String>(1), env!("CARGO_PKG_VERSION"));
    let instructions: String = agent.get(2);
    assert!(
        instructions.contains("containing this instruction row")
            && instructions.contains("dt2.read_card()")
            && instructions.contains("dt2.submit")
    );
    for secret in ["PROJECT_REF", "testkey", "Sandbox"] {
        assert!(!instructions.contains(secret));
    }
    let timestamp: String = agent.get(3);
    install_schema(&mut c)?;
    assert_eq!(
        c.query_one("select count(*) from dt2.agent_instructions", &[])?
            .get::<_, i64>(0),
        1
    );
    assert_eq!(
        c.query_one("select updated_at::text from dt2.agent_instructions", &[])?
            .get::<_, String>(0),
        timestamp
    );
    // Simulate an older or changed instruction row: Rust restores the canonical protocol.
    c.batch_execute("update dt2.agent_instructions set instructions='obsolete'")?;
    install_schema(&mut c)?;
    assert_eq!(
        c.query_one("select instructions from dt2.agent_instructions", &[])?
            .get::<_, String>(0),
        instructions
    );
    let mut peer = Client::connect(&url, postgres::NoTls)?;
    peer.batch_execute("listen dt2_in")?;
    assert_eq!(read(&mut c)["phase"], "idle");
    assert_eq!(send(&mut c, "'grade',3"), "rejected");
    assert_eq!(send(&mut c, "'start'"), "queued");
    assert!(peer
        .notifications()
        .timeout_iter(Duration::from_secs(2))
        .next()?
        .is_some());
    assert!(claim(&mut c)?);
    assert!(!claim(&mut peer)?);
    review(
        &mut c,
        &Mutex::new(mock(vec![
            ("guiDeckReview", json!(true)),
            ("guiCurrentCard", sample(1)),
        ])),
    )?;
    let ticket = read(&mut c)["ticket"].as_str().unwrap().to_string();
    for arg in [
        "'grade',0",
        "'grade',5",
        "'grade',null",
        "'start'",
        "'stop',2",
        "'drop'",
    ] {
        assert_eq!(send(&mut c, arg), "rejected")
    }
    assert_eq!(send(&mut c, "'grade',3"), "queued");
    assert_eq!(send(&mut peer, "'grade',3"), "rejected");
    assert!(claim(&mut c)?);
    let mut steps = grade(json!(true));
    steps.push(("guiCurrentCard", sample(2)));
    review(&mut c, &Mutex::new(mock(steps)))?;
    assert_eq!(read(&mut c)["card"]["id"], 2);
    assert_eq!(
        peer.query_one("select dt2.submit($1::text::uuid,'grade',3)", &[&ticket])?
            .get::<_, String>(0),
        "rejected"
    );
    let sync = Mutex::new(mock(vec![("sync", json!("error")), ("sync", Value::Null)]));
    assert!(sync_once(&mut c, &sync).is_err());
    assert!(sync_once(&mut c, &sync)?);
    assert!(!sync_once(&mut c, &sync)?);
    assert_eq!(send(&mut c, "'grade',3"), "queued");
    assert!(claim(&mut c)?);
    recover(&mut peer)?;
    recover(&mut peer)?;
    assert_eq!(read(&mut peer)["phase"], "offline");
    heartbeat(&mut peer)?;
    assert_eq!(read(&mut c)["phase"], "inspect");
    assert!(!claim(&mut c)?);
    assert_eq!(send(&mut c, "'grade',3"), "rejected");
    assert_eq!(send(&mut c, "'stop'"), "queued");
    assert!(claim(&mut c)?);
    review(
        &mut c,
        &Mutex::new(mock(vec![("guiDeckBrowser", json!(true))])),
    )?;
    assert_eq!(read(&mut c)["phase"], "done");
    let page = status(
        &mut c,
        &Mutex::new(mock(vec![("deckNames", json!(["Sandbox"]))])),
    )?;
    assert_eq!(telemetry::daily(&mut c)?, [1, 2, 1, 0, 0, 1, 0, 1]);
    let metrics = telemetry::metrics(&mut c)?;
    assert!(
        metrics.contains("decktalk_open_sessions 0") && metrics.contains("decktalk_sync_pending 1")
    );
    assert!(
        !metrics.contains(&ticket) && !metrics.contains("testkey") && !metrics.contains("Sandbox")
    );
    let count = |client: &mut Client| {
        client
            .query_one("select count(*) from dt2.diagnostics", &[])
            .unwrap()
            .get::<_, i64>(0)
    };
    assert_eq!(count(&mut c), 0);
    let mut pending = diagnostics::Pending::default();
    assert!(pending.flush(&mut c, "missing").is_err());
    let first = pending.preview(&mut c)?;
    let displayed = pending.preview(&mut c)?;
    assert!(pending
        .flush(&mut c, first["id"].as_str().unwrap())
        .is_err());
    assert_eq!(count(&mut c), 0);
    let id = displayed["id"].as_str().unwrap();
    let payload = &displayed["snapshot"];
    assert_eq!(payload["metrics"], metrics);
    assert!(!payload["logs"].as_array().unwrap().is_empty());
    for secret in ["testkey", "Sandbox", &ticket, "question", "answer"] {
        assert!(!payload["logs"].to_string().contains(secret));
    }
    log("sync_request_accepted", 1);
    pending.flush(&mut c, id)?;
    assert!(pending.flush(&mut c, id).is_err());
    assert_eq!(count(&mut c), 1);
    assert_eq!(
        &peer
            .query_one(
                "select snapshot from dt2.diagnostics where id=$1::text::uuid",
                &[&id]
            )?
            .get::<_, Value>(0),
        payload
    );
    c.batch_execute(SCHEMA)?;
    assert_eq!(count(&mut c), 1);
    c.batch_execute("update dt2.activity set at_time=now()-interval '2 days'")?;
    assert_eq!(telemetry::daily(&mut c)?, [0; 8]);
    assert!(page.contains("Finished") && !page.contains("testkey") && !page.contains(&ticket));
    // Fault injection: a lost connection after the irreversible RPC but before
    // publishing the next card must leave exactly one durable attempt.
    assert_eq!(send(&mut c, "'start'"), "queued");
    assert!(claim(&mut c)?);
    review(
        &mut c,
        &Mutex::new(mock(vec![
            ("guiDeckReview", json!(true)),
            ("guiCurrentCard", sample(1)),
        ])),
    )?;
    let lost_ticket = read(&mut c)["ticket"].as_str().unwrap().to_owned();
    assert_eq!(send(&mut c, "'grade',3"), "queued");
    assert!(claim(&mut c)?);
    let pid: i32 = c.query_one("select pg_backend_pid()", &[])?.get(0);
    let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = seen.clone();
    let test_url = url.clone();
    let mut steps = grade(json!(true));
    steps.push(("guiCurrentCard", sample(2)));
    let anki = mock_with(steps, move || {
        observed.fetch_add(1, Relaxed);
        let mut killer = Client::connect(&test_url, postgres::NoTls).unwrap();
        assert!(killer
            .query_one("select pg_terminate_backend($1)", &[&pid])
            .unwrap()
            .get::<_, bool>(0));
    });
    assert!(review(&mut c, &Mutex::new(anki)).is_err());
    assert_eq!(seen.load(Relaxed), 1);
    // Reconnect as a new worker, fence the old ticket and never claim it again.
    let mut c = Client::connect(&url, postgres::NoTls)?;
    recover(&mut c)?;
    assert_eq!(read(&mut c)["phase"], "offline");
    heartbeat(&mut c)?;
    assert_eq!(read(&mut c)["phase"], "inspect");
    assert!(!claim(&mut c)?);
    assert_eq!(
        c.query_one(
            "select state from dt2.commands where ticket=$1::text::uuid",
            &[&lost_ticket]
        )?
        .get::<_, String>(0),
        "uncertain"
    );
    assert_eq!(
        c.query_one(
            "select dt2.submit($1::text::uuid,'grade',3)",
            &[&lost_ticket]
        )?
        .get::<_, String>(0),
        "rejected"
    );
    assert_eq!(seen.load(Relaxed), 1);

    // Lost wakeup/expired queued command: no Anki calls, journal is cancelled.
    let stop_ticket = read(&mut c)["ticket"].as_str().unwrap().to_owned();
    assert_eq!(send(&mut c, "'stop'"), "queued");
    c.batch_execute(
        "update dt2.commands set queued_at=now()-interval '31 seconds' where state='queued'",
    )?;
    assert!(!claim(&mut c)?);
    assert_eq!(
        c.query_one(
            "select state from dt2.commands where ticket=$1::text::uuid",
            &[&stop_ticket]
        )?
        .get::<_, String>(0),
        "cancelled"
    );
    assert_eq!(read(&mut c)["phase"], "inspect");

    // Expiration and shutdown fence admission, even with a valid old ticket.
    c.batch_execute("update dt2.session set phase='ready',issued_at=now()-interval '16 minutes'")?;
    assert_eq!(read(&mut c)["phase"], "expired");
    assert_eq!(send(&mut c, "'grade',3"), "rejected");
    assert!(!claim(&mut c)?);
    let sleeping_ticket = read(&mut c)["ticket"].as_str().unwrap().to_owned();
    c.batch_execute("update dt2.session set bridge_until=now()-interval '1 second'")?;
    assert_eq!(read(&mut c)["phase"], "offline");
    assert_eq!(send(&mut c, "'stop'"), "rejected");
    heartbeat(&mut c)?;
    assert_eq!(
        c.query_one(
            "select dt2.submit($1::text::uuid,'stop')",
            &[&sleeping_ticket]
        )?
        .get::<_, String>(0),
        "rejected"
    );
    assert_eq!(send(&mut c, "'stop'"), "queued");
    recover(&mut c)?;
    assert_eq!(read(&mut c)["phase"], "offline");
    assert!(!claim(&mut c)?);
    assert_eq!(count(&mut c), 1); // No background diagnostic upload.
                                  // Exercise the real supervisor: injected DB failure, bounded reconnect,
                                  // a live backend forcibly disconnected, then graceful shutdown.
    c.batch_execute("update dt2.session set requested=changed")?;
    let stopping = Arc::new(AtomicBool::new(false));
    let flag = stopping.clone();
    let test_url = url.clone();
    let (connected_tx, connected_rx) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        let engine = Mutex::new(mock(vec![]));
        let mut first = true;
        supervise(&engine, &flag, || {
            if first {
                first = false;
                bail!("injected connection failure");
            }
            let mut connection = Client::connect(&test_url, postgres::NoTls)?;
            let pid: i32 = connection.query_one("select pg_backend_pid()", &[])?.get(0);
            connected_tx.send(pid)?;
            Ok(connection)
        });
    });
    let wait_online = |db: &mut Client| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while read(db)["phase"] == "offline" {
            assert!(Instant::now() < deadline, "bridge did not reconnect");
            thread::sleep(Duration::from_millis(50));
        }
    };
    let pid = connected_rx.recv_timeout(Duration::from_secs(10))?;
    wait_online(&mut c);
    assert!(c
        .query_one("select pg_terminate_backend($1)", &[&pid])?
        .get::<_, bool>(0));
    let next = connected_rx.recv_timeout(Duration::from_secs(12))?;
    assert_ne!(pid, next);
    wait_online(&mut c);
    stopping.store(true, Relaxed);
    worker.join().unwrap();
    assert_eq!(read(&mut c)["phase"], "offline");
    assert_eq!(count(&mut c), 1);
    // Spawn the real test executable in a separate process. SIGKILL after the
    // durable claim (before the RPC) is allowed to lose the grade, never replay it.
    use std::os::unix::process::ExitStatusExt;
    heartbeat(&mut c)?;
    c.batch_execute("update dt2.session set phase='ready',issued_at=now()")?;
    let killed_ticket = read(&mut c)["ticket"].as_str().unwrap().to_owned();
    assert_eq!(send(&mut c, "'grade',3"), "queued");
    let child = || {
        let mut cmd = std::process::Command::new(env::current_exe().unwrap());
        cmd.args([
            "--ignored",
            "--exact",
            "tests::process_fault_child",
            "--nocapture",
        ]);
        cmd
    };
    let crashed = child().env("DECKTALK_FAULT_CHILD", "kill").status()?;
    assert_eq!(crashed.signal(), Some(libc::SIGKILL));
    assert_eq!(
        c.query_one(
            "select state from dt2.commands where ticket=$1::text::uuid",
            &[&killed_ticket]
        )?
        .get::<_, String>(0),
        "attempted"
    );
    recover(&mut c)?;
    assert!(!claim(&mut c)?);
    assert_eq!(
        c.query_one(
            "select state from dt2.commands where ticket=$1::text::uuid",
            &[&killed_ticket]
        )?
        .get::<_, String>(0),
        "uncertain"
    );
    c.batch_execute("update dt2.session set requested=changed")?;

    // Actual SIGTERM delivered to an independent bridge supervisor.
    let mut graceful = child().env("DECKTALK_FAULT_CHILD", "term").spawn()?;
    wait_online(&mut c);
    assert_eq!(
        unsafe { libc::kill(graceful.id() as i32, libc::SIGTERM) },
        0
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = graceful.try_wait()? {
            assert!(status.success());
            break;
        }
        if Instant::now() >= deadline {
            graceful.kill()?;
            graceful.wait()?;
            bail!("SIGTERM did not finish in time");
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(read(&mut c)["phase"], "offline");
    assert_eq!(count(&mut c), 1);
    Ok(())
}

#[test]
fn diagnostics_require_local_explicit_post() {
    let host = "127.0.0.1:8766";
    let origin = "http://127.0.0.1:8766";
    assert!(diagnostics::allowed("POST", host, origin, "manual"));
    for (method, h, o, action) in [
        ("GET", host, origin, "manual"),
        ("POST", host, "", "manual"),
        ("POST", host, "https://other.invalid", "manual"),
        ("POST", "other.invalid", origin, "manual"),
        ("POST", host, origin, ""),
    ] {
        assert!(!diagnostics::allowed(method, h, o, action));
    }
}

// Only invoked with the explicit fault-test marker by database_lifecycle.
#[test]
#[ignore = "child process for database fault injection"]
fn process_fault_child() -> Result<()> {
    let Ok(mode) = env::var("DECKTALK_FAULT_CHILD") else {
        return Ok(());
    };
    let url = env::var("TEST_DATABASE_URL")?;
    if mode == "kill" {
        let mut db = Client::connect(&url, postgres::NoTls)?;
        assert!(db
            .query_one("select pg_try_advisory_lock(70213149)", &[])?
            .get::<_, bool>(0));
        assert!(claim(&mut db)?);
        unsafe {
            libc::raise(libc::SIGKILL);
        }
        bail!("SIGKILL returned");
    }
    ensure!(mode == "term", "unknown fault mode");
    install_signal_handlers()?;
    let engine = Mutex::new(mock(vec![]));
    supervise(&engine, &STOP, || {
        Ok(Client::connect(&url, postgres::NoTls)?)
    });
    Ok(())
}
