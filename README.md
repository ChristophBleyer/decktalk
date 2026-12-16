# DeckTalk · Rust preview

[Mac user manual](https://christophbleyer.github.io/decktalk/) · [Manual source](docs/index.html) · [Rust implementation](rust/)

Use ChatGPT Live to review a practice deck through a dedicated Supabase project. Keep Anki Desktop with AnkiConnect and Docker Desktop running on your Mac. Prepare the certificate and credentials in the manual, then run from the repo root.

```bash
bash rust/up.sh
```

Open [local status](http://127.0.0.1:8766/) and copy the generated prompt with `pbcopy < ~/.decktalk/rust/tutor.txt`. A successful sync request is not proof of cloud completion. Check the first real review on AnkiWeb. Live SQL access, approval frequency and Docker Desktop networking need a device trial.

## Development

```bash
cd rust
cargo test --locked
# Set TEST_DATABASE_URL to an empty disposable local PostgreSQL database.
cargo test --locked -- --ignored
```

The DB test creates a dt2 schema and expects a fresh database each run. Application connections use verified TLS and session pooling. The database row stores a single active session. Inspect interrupted writes in Anki before resuming.

The original root Go launcher and cloud directory are archived prototypes. Avoid running them alongside the Rust deployment.
