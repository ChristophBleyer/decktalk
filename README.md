# DeckTalk

[Mac user manual](https://christophbleyer.github.io/decktalk/) · [Manual source](docs/index.html) · [Rust implementation](rust/)

Use ChatGPT Live to review a practice deck through a dedicated Supabase project. Keep Anki Desktop with AnkiConnect and Docker Desktop running on your Mac. Prepare the certificate and credentials in the manual, then run in Terminal.

```bash
installer=$(mktemp) && curl -fsSL https://github.com/ChristophBleyer/decktalk/releases/latest/download/install.sh -o "$installer" && bash "$installer"
```

Open [local status](http://127.0.0.1:8766/) and copy the generated prompt with `pbcopy < ~/.decktalk/rust/tutor.txt`. A successful sync request is not proof of cloud completion. Check the first real review on AnkiWeb. Live SQL access, approval frequency and Docker Desktop networking need a device trial.

Restart with `~/.decktalk/decktalk start`. Change settings with `~/.decktalk/decktalk configure`. Re-run the installer to upgrade. [Release assets and checksums](https://github.com/ChristophBleyer/decktalk/releases/latest).

## Development

From a source checkout, use `bash rust/up.sh` to build locally and `bash rust/diagnose.sh` for diagnostics.

```bash
cd rust
cargo test --locked
# Set TEST_DATABASE_URL to an empty disposable local PostgreSQL database.
cargo test --locked -- --ignored
```

The DB test creates a dt2 schema and expects a fresh database each run. Application connections use verified TLS and session pooling. The database row stores a single active session. Inspect interrupted writes in Anki before resuming.


## Send a diagnostic snapshot

The Rust service initializes and upgrades the database schema automatically. In [local status](http://127.0.0.1:8766/) select **Review local snapshot** and then **Flush once to Supabase**. Only this action saves diagnostics to `dt2.diagnostics`. It includes one metrics sample and up to 5,000 structured events from this process. Keep the ID for lookup using authorized SQL access. [Lookup, deletion and privacy](https://christophbleyer.github.io/decktalk/#diagnostics).

## Export logs and metrics

Run from any Terminal before deleting or replacing the cluster.

```bash
~/.decktalk/decktalk diagnose --raw
```

The last line gives the private archive path under `~/.decktalk/diagnostics/`. Each timestamped export contains current and previous container logs (up to 5,000 available lines per container from the last 24 hours), one Prometheus scrape and a summary of pod readiness, restarts and missing streams. Log rotation may shorten the window. Previous logs only exist for a restarted container in the same pod.

For a filtered archive use `~/.decktalk/decktalk diagnose`. Inspect any archive before sharing. Raw output may contain private data.

```bash
curl -fsS http://127.0.0.1:8766/metrics
KUBECONFIG="$HOME/.decktalk/rust/kubeconfig" kubectl -n decktalk logs -f deploy/decktalk
```

Run `bash rust/check-scripts.sh` to test both exports with simulated inputs.
