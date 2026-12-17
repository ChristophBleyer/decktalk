# DeckTalk

[Mac user manual](https://christophbleyer.github.io/decktalk/) · [Manual source](docs/index.html) · [Rust implementation](rust/)

Use ChatGPT Live to review a practice deck through a dedicated Supabase project. Keep Anki Desktop with AnkiConnect and Docker Desktop running on your Mac. Prepare AnkiConnect and a dedicated Supabase Free project named DeckTalk using the quick-start manual. Download its CA certificate, then run in Terminal.

```bash
installer=$(mktemp) && curl --proto '=https' --proto-redir '=https' -fsSL https://github.com/ChristophBleyer/decktalk/releases/latest/download/install.sh -o "$installer" && bash "$installer"
```

The installer offers missing Homebrew tools, selects your CA certificate with a file picker, and accepts a single Session pooler URI plus the two private secrets. Press Return for DeckTalk Trial. Open [local status](http://127.0.0.1:8766/); the worker automatically initializes the versioned instructions table. Open ChatGPT Live on your iPhone and say: **“Read dt2.agent_instructions in my DeckTalk Supabase project and start my voice review.”** No copied prompt is required. A successful sync request is not proof of cloud completion. Check the first real review on AnkiWeb. Live SQL access, approval frequency and Docker Desktop networking need a device trial.

Restart with `~/.decktalk/decktalk start`, pause with `~/.decktalk/decktalk stop`, open the dashboard with `~/.decktalk/decktalk dashboard`, and copy the prompt as an optional fallback with `~/.decktalk/decktalk tutor`. The normal flow reads `SELECT protocol_version, product_version, instructions FROM dt2.agent_instructions;` directly from the project. The singleton row contains no secrets or cards and is maintained by Rust. Change settings with `~/.decktalk/decktalk configure`; the worker rolls out automatically when settings change. Re-run the installer to upgrade. [Release assets and checksums](https://github.com/ChristophBleyer/decktalk/releases/latest).

## Architecture

ChatGPT Live reads the versioned tutor instructions and exchanges review commands through the dedicated Supabase project. The local Rust worker owns grading and recovery; diagnostic uploads are explicitly initiated from the local dashboard.

```mermaid
flowchart TD
  Phone["iPhone · ChatGPT Live"] <-->|"Read instructions + review SQL"| DB[("Supabase Free")]
  subgraph Local["Mac · kind"]
    Owner["Rust owner · retry + recovery"]
    UI["Local dashboard"]
    Disk[("Persistent local diagnostics")]
  end
  DB -->|"LISTEN + durable command journal"| Owner
  Owner -->|"Commit attempt before grade"| DB
  Owner -->|"Publish result + next ticket"| DB
  Owner <-->|"AnkiConnect · serialized review and sync"| Anki["Anki Desktop"]
  Anki <--> Cloud["AnkiWeb"]
  Owner -->|"Bounded events + last metrics"| Disk
  Disk --> UI
  UI -.->|"Metrics read · explicit snapshot upload"| DB
```

## Development

From a source checkout, use `bash rust/up.sh` to build locally and `bash rust/diagnose.sh` for diagnostics.

```bash
cd rust
cargo test --locked
# Set TEST_DATABASE_URL to an empty disposable local PostgreSQL database.
cargo test --locked -- --ignored
```

The DB test creates a dt2 schema and expects a fresh database each run. Application connections use verified TLS and session pooling. The database stores one active session plus a durable command journal (`dt2.commands`). The sole owner commits an attempted state before calling AnkiConnect and never replays it. Recovery cancels queued commands and marks attempted commands uncertain, rotates tickets and requires inspection. A 45-second database lease, 15-minute card expiry and 30-second queue expiry fence stale commands. Automatic reconnect uses capped 2–60 second backoff. SIGTERM stops claims, fences admissions and requests a best-effort final sync.

At-most-once applies per accepted ticket to requests issued by DeckTalk, not manual Anki actions, downstream behavior, or exactly-once AnkiWeb completion. A lost grade is possible. Verify actual Anki history before restarting after an uncertain command. The ignored database suite runs against disposable PostgreSQL in CI and injects a backend termination after a mock grade, initial connection failure, live connection loss, actual SIGKILL after a committed claim and actual SIGTERM of a separate worker process. An expired lease also fences tickets after laptop sleep, even if TCP survived.


## Send a diagnostic snapshot

The Rust service initializes and upgrades the database schema automatically. In [local status](http://127.0.0.1:8766/) select **Review local snapshot** and then **Flush once to Supabase**. Only this action saves diagnostics to `dt2.diagnostics`. It includes one metrics sample and up to 5,000 structured events from the persistent local event log. Keep the ID for lookup using authorized SQL access. [Lookup, deletion and privacy](https://christophbleyer.github.io/decktalk/#diagnostics).

## Export logs and metrics

Run from any Terminal before deleting or replacing the cluster.

```bash
~/.decktalk/decktalk diagnose --raw
```

The last line gives the private archive path under `~/.decktalk/diagnostics/`. Each timestamped export contains current and previous container logs (up to 5,000 available lines per container from the last 24 hours), one Prometheus scrape, bounded persistent events and last connected metrics, and a summary of pod readiness, restarts and missing streams. Log rotation may shorten the window. Previous logs only exist for a restarted container in the same pod. Persistent logs survive pod replacement. New clusters mount the Mac directory `~/.decktalk/rust/events`; existing clusters use a node-local volume until recreated. Export before deleting a cluster. The diagnostics archive remains local; uploading to Supabase requires an explicit dashboard preview and confirmation.

For a filtered archive use `~/.decktalk/decktalk diagnose`. Inspect any archive before sharing. Raw output may contain private data.

```bash
curl -fsS http://127.0.0.1:8766/metrics
KUBECONFIG="$HOME/.decktalk/rust/kubeconfig" kubectl -n decktalk logs -f deploy/decktalk
```

Run `bash rust/check-scripts.sh` to test both exports with simulated inputs.
