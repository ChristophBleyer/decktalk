# iPhone reviews with your Mac powered off

[First try the three-card phone test](phone-test.md). There is no need to change your Anki configuration until it passes.

## What runs where

ChatGPT Live uses the Supabase plugin. An always-on Go service listens on PostgreSQL for session requests and ratings. It starts a private Python process using Anki's scheduler for each session. The process downloads an initial copy from your own Anki sync server and syncs each grade back before acknowledging it. AnkiMobile picks up reviews when you tap Sync. No Mac, AnkiConnect, extra voice app or separately billed OpenAI API key is involved in this mode.

**This changes your sync provider.** A custom client cannot use AnkiWeb directly. Review [Anki's self-hosting guide](https://docs.ankiweb.net/manual/sync-server) and [the Anki team's explanation](https://forums.ankiweb.net/t/is-a-self-hosted-sync-client-built-on-the-official-anki-package-allowed-with-ankiweb/74944). All devices using this collection should use the same server. Do not mix it with ongoing AnkiWeb reviews. If you have only ChatGPT and no AnkiMobile license, this project does not include that app.

## Keep added cost at zero

Use your existing subscription, [Supabase Free](https://supabase.com/pricing), a free [Duck DNS](https://www.duckdns.org/) hostname, and an [Oracle Always Free](https://docs.oracle.com/en-us/iaas/Content/FreeTier/freetier_topic-Always_Free_Resources.htm) Linux VM. Free capacity may be unavailable, account verification may require a card and idle VMs can be reclaimed. Supabase Free projects can pause. Keep independent backups. Do not upgrade to Pay As You Go, rely on expiring trial credits or choose a paid fallback. If any resource would cost money, stop. A permanent free server is not guaranteed.

## One-time setup from a browser

1. In your home region choose an Always Free eligible Ubuntu Ampere A1 VM with 1 OCPU, 6 GB RAM and the standard boot disk, only if the console confirms the free allowance covers it. Use the provider's browser terminal or console for setup. Allow inbound TCP 80 and 443 for Caddy in the cloud firewall and OS. Keep port 8080 private. Use restricted administrative access. Point a free Duck DNS hostname at the VM's public IP. Update DNS if the IP changes.
2. Install [Docker Engine and Compose](https://docs.docker.com/engine/install/ubuntu/) and Git on the server. Run the following in a private shell with Docker access.

```sh
git clone https://github.com/ChristophBleyer/decktalk.git
cd decktalk
umask 077
cp cloud/config.example .env
nano .env
```

3. Fill in the project database host, username and password from Supabase Connect. Use direct IPv6 or the IPv4 session pooler on port 5432, never transaction pooling. With a pooler set PGUSER to postgres.PROJECT_REF. Place the root CA from Supabase Database Settings at ./supabase.cer, readable by container UID 10001, e.g. mode 644 for this public certificate only. Keep .env private, mode 600. Never paste passwords into ChatGPT or GitHub. For system-trusted pooler certificates the system CA bundle can be used as supabase.cer instead. TLS hostname verification stays on.
4. Keep REAL_REVIEWS=no. Run `docker compose up -d --build bridge` and check `docker compose logs bridge` for the ready message. The bridge installs schema.sql automatically in the dedicated project. Try the [live tutor prompt](tutor.txt) with PROJECT_REF replaced. This second test runs the Go bridge with simulated cards. Confirm that voice can start a second session too.
5. For real sync, generate a unique password with `openssl rand -hex 32`. Put `SYNC_USER1='reviewer:YOUR_RANDOM_PASSWORD'` and `SYNC_DOMAIN='yourname.duckdns.org'` in .env. Set DECK to the exact deck name, keep LIMIT=3 and leave real reviews off. Run `docker compose --profile sync up -d --build`. Caddy obtains a certificate automatically. Check logs and verify HTTPS is valid before entering any credentials. Never expose the sync server directly.
6. **Back up the iPhone collection including scheduling and media outside the VM first.** Sync any outstanding AnkiWeb changes before moving. Prefer a disposable test profile. In AnkiMobile preferences find the custom sync server URL. Use https://yourname.duckdns.org/ and sign in with reviewer and the new password. For the first sync only, verify the phone contains the authoritative collection and the new server is empty before choosing upload from the phone. Never download an empty server onto your only copy. Stop on any unexpected full-sync prompt.
7. Set REAL_REVIEWS=yes in .env and run `docker compose --profile sync up -d bridge`. Use the live prompt with a small trusted text deck, then sync on AnkiMobile and verify the review history. To disable real grades set REAL_REVIEWS=no and recreate the bridge.

## Daily use

Sync AnkiMobile, open the saved tutor chat, start Live and ask to start a review. Say “stop” between cards. Sync AnkiMobile after the session. Avoid editing or reviewing concurrently. Media, JS-dependent cards, long cards and images are unsupported. Automatic AI grading may be incorrect. The bridge only supports the configured deck. Each ticket times out after ten minutes. Each session has a two-hour limit.

## Operations

Keep separate backups of your collection and server volumes. Never run compose down with -v unless intentionally discarding them. The sync server stores the full private collection and media. The client volume stores a separate collection. The current text card enters Supabase and ChatGPT. A valid grade can immediately affect scheduling. A sync error can leave a local review awaiting sync. Inspect history before restarting and never blindly resubmit. The worker refuses forced uploads and non-initial full syncs. After schema changes, resolve full sync conflicts manually with backups. Keep both server and clients compatible when upgrading Anki.

Stop the worker with `docker compose stop bridge`. Review the logs before restarting. No remote service is provisioned by cloning this repository. Local checks cover PostgreSQL, the Anki scheduler and an isolated sync server. Docker deployment, Supabase permissions, actual iOS Live and AnkiMobile still require device verification.

To run the local sync test in a Python 3.12 virtual environment, install `anki==26.11` and run `python cloud/test_sync.py`. The test uses disposable data and loopback only.
