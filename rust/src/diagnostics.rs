use super::*;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Pending(Option<(Instant, String, Value)>);

impl Pending {
    pub fn preview(&mut self, db: &mut Client) -> Result<Value> {
        let id: String = db.query_one("select gen_random_uuid()::text", &[])?.get(0);
        let snapshot = json!({
            "format":1,
            "version":env!("CARGO_PKG_VERSION"),
            "metrics":telemetry::metrics(db)?,
            "logs":telemetry::recent()
        });
        self.0 = Some((Instant::now(), id.clone(), snapshot.clone()));
        Ok(json!({"id":id,"snapshot":snapshot}))
    }
    pub fn flush(&mut self, db: &mut Client, id: &str) -> Result<()> {
        let (created, expected, snapshot) = self.0.as_ref().context("preview first")?;
        ensure!(
            created.elapsed() < Duration::from_secs(300) && expected == id,
            "refresh preview"
        );
        // A retry after losing the response must never produce a second row.
        let row=db.query_opt("insert into dt2.diagnostics(id,snapshot) values ($1::text::uuid,$2) on conflict(id) do nothing returning id",&[&id,snapshot])?;
        if row.is_none() {
            ensure!(db.query_one("select exists(select from dt2.diagnostics where id=$1::text::uuid and snapshot=$2)",&[&id,snapshot])?.get::<_,bool>(0),"snapshot mismatch");
        }
        self.0 = None;
        Ok(())
    }
}

pub fn allowed(method: &str, host: &str, origin: &str, action: &str) -> bool {
    method == "POST"
        && host == "127.0.0.1:8766"
        && origin == "http://127.0.0.1:8766"
        && action == "manual"
}
pub fn handle(
    req: &tiny_http::Request,
    db: &mut Option<Client>,
    pending: &mut Pending,
) -> (String, u16) {
    let header = |name: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str())
            .unwrap_or("")
    };
    if !allowed(
        req.method().as_str(),
        header("Host"),
        header("Origin"),
        header("X-DeckTalk-Diagnostics"),
    ) {
        return ("{}".into(), 403);
    }
    if db.is_none() {
        *db = connect().ok()
    }
    let Some(c) = db.as_mut() else {
        return ("{}".into(), 503);
    };
    let result = match req.url() {
        "/diagnostics/preview" => pending.preview(c),
        "/diagnostics/flush" => pending
            .flush(c, header("X-DeckTalk-Snapshot"))
            .map(|_| json!({"saved":true})),
        _ => return ("{}".into(), 404),
    };
    match result {
        Ok(v) => (v.to_string(), 200),
        Err(_) => {
            if c.is_closed() {
                *db = None
            };
            ("{}".into(), 503)
        }
    }
}
