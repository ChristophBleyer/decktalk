# DeckTalk

[Read the illustrated user manual](https://christophbleyer.github.io/decktalk/) · [Manual source](docs/index.html)

**Mac offline?** Start with the [free iPhone permissions test](cloud/phone-test.md), then see [cloud setup](cloud/README.md) for a self-hosted Anki scheduler and sync server.

## Desktop mode

Use ChatGPT Live on an iPhone as an oral Anki tutor. A Go process on your Mac talks to AnkiConnect and a dedicated Supabase Postgres project. The phone needs only ChatGPT. No OpenAI API key, inbound port, custom iOS app or public AnkiConnect endpoint. You can use cellular data away from your Mac if it stays awake and online.

**Status** • Prototype. The PostgreSQL and simulated Anki tests run locally. Real Supabase plugin access from iOS Live, background audio, approval frequency, and desktop Anki compatibility require a device test. A subscription alone does not guarantee hands-free SQL writes. If the demo needs taps, changing the bridge cannot remove ChatGPT's approvals.

## 1. Prepare a private test project

- Create an empty, dedicated Free project at https://supabase.com/dashboard. Keep the database password on your Mac. Never put it in ChatGPT, source files, screenshots or a Git remote. Note the project reference from the dashboard URL.
- In Connect copy just the host for the direct connection (IPv6) or Session pooler (IPv4, port 5432). Avoid transaction mode. This app needs a persistent session for LISTEN and advisory locks.
- In Database Settings download the server root certificate. Create the directory with `mkdir -p ~/.decktalk` and save the certificate as `~/.decktalk/supabase.cer`. The launcher uses system trust if absent. Keep TLS verification on. For connection details see https://supabase.com/docs/guides/database/psql .
- Connect Supabase in ChatGPT Settings → Plugins. Use the same ChatGPT account on both devices. Restrict access to your isolated test project or a dedicated organization where possible. This is a general SQL/admin connector. It may have broader permissions than the three tutor functions. Only use trusted decks. Do not connect a production account for this experiment.

## 2. Run the harmless demo first

Install Go 1.25.5 or newer from https://go.dev/dl/ if necessary. Unzip, open Terminal in this folder and run

```sh
bash start.sh
```

The launcher builds from source, requests the project reference, host and hidden password, and replaces your clipboard with the tutor prompt. It uses the project owner connection to install schema.sql automatically, creates a single session row and serves three fake systems cards. No Anki access in demo mode. Never run two copies on different projects against the same Anki profile.

1. Wait for **Ready for Live**. Paste the copied prompt into a fresh ChatGPT chat on your Mac and send it. Alternatively use Universal Clipboard to paste on your phone. The prompt contains the project ID, never the password.
2. On iPhone open **that same conversation**, select **Live** in Voice and say “Repeat the first question.” If the prompt was sent before starting Live, the first card may already be visible.
3. Say “resource version” for the Kubernetes question. Interrupt or correct yourself mid-answer to test the audio. Check that the Mac prints one grade and Live moves to the Raft question. The correct answer is three votes. Finish with the finalizer question. The last count should be three.
4. If the model cannot access Supabase, verify that Live can actually call execute_sql. If it can read but cannot submit, try the same chat in text mode to distinguish a Live limitation from SQL permissions. Do not circumvent approval requirements. To isolate the bridge, use the Supabase SQL editor during demo only. Run `select decktalk.current_card();` then `select decktalk.submit('REPLACE_WITH_TICKET','Good');`. The returned ticket changes for each card.

## 3. Use a real deck

Back up your collection. Sync AnkiMobile, then desktop Anki with the same AnkiWeb account. Install [AnkiConnect](https://ankiweb.net/shared/info/2055492159) via Tools → Add-ons → Get Add-ons → 2055492159. Restart Anki, open the correct profile and leave it at the deck list. Keep the add-on bound to 127.0.0.1:8765. If you have configured a key, set ANKI_KEY locally.

```sh
bash start.sh -list
caffeinate -i bash start.sh -apply -deck "Exact deck name" -limit 3
```

Use a disposable text deck first. Keep the lid open, leave the reviewer alone, and start a fresh chat with the new prompt. Check review history after three cards. Increase the limit up to 100 if satisfied. Anki selects the next card. Stop by voice or press Ctrl-C on the Mac. Sync desktop Anki and then AnkiMobile after the session. Do not study the same deck on the phone concurrently.

## Reliability and privacy

- Only -apply together with -deck enables real grades. A valid submit triggers an immediate review. AI can misgrade. Stop and inspect desktop history before using Undo. A correction after submission cannot undo a grade by voice.
- The private schema keeps one question and reference at a time. Both pass through Supabase and ChatGPT. Session completion clears the active content. A timeout, outage or crash may leave data in the row. Run `bash start.sh -clear` after reconnecting to delete it. Logs, backups and chats can retain data. Each ticket expires after ten minutes, which alone does not erase the row.
- A UUID and conditional transition prevent duplicates. PostgreSQL NOTIFY wakes the waiting bridge. A 30-second heartbeat and bounded reconnect cover lost wakeups while waiting. The bridge stops on ambiguous writes. There is no distributed transaction across Anki and PostgreSQL. A crash after grading can leave counts stale. Never blindly replay a grade.
- Card ID and text are checked before and after revealing the answer. The final button press is a separate API call. Avoid using Anki while the bridge is active. Only four-button text cards are supported. Images, audio, scripts, MathJax or special templates may be misread. If no card is available the run ends.
- If LISTEN or advisory locking fails, use a direct database connection. Session pooler behavior can vary. A paused project must be resumed. The phone still needs to request each new card and may encounter tool or voice limits.
- Stop the bridge and disconnect Supabase when finished. To remove database objects from the dedicated project, inspect the decktalk schema before deleting it. No secrets or per-user configuration should be committed.

## Development

Run `go test ./...` and `go vet ./...`. Run `bash integration.sh` on a trusted isolated machine with initdb and pg_ctl on PATH. The test starts an ephemeral PostgreSQL server on loopback port 55123 with trust authentication, then shuts it down. It exercises reconnect, notification delivery, duplicate and stale rejection, and the three-card demo. The HTTP test uses a mock AnkiConnect reviewer.
