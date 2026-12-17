#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
bash -n up.sh
bash -n diagnose.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp"
export PATH="$tmp:$PATH"
cat > "$tmp/kubectl" <<'STUB'
#!/bin/bash
case "$*" in
 *"get pods"*) echo 'Running true 2';;
 *--previous*) echo '{"event":"worker_stopped","unix":123,"value":1}';;
 *) echo '{"event":"listener_ready","unix":123,"value":1}'
    echo '{"event":"worker_stopped","unix":123,"value":1,"card":"CANARY"}'
    echo 'password=CANARY';;
esac
STUB
cat > "$tmp/curl" <<'STUB'
#!/bin/bash
echo 'decktalk_grades_today 2'
echo 'decktalk_private 123'
echo 'decktalk_grades_today{key="CANARY"} 1'
STUB
chmod +x "$tmp/kubectl" "$tmp/curl"
mkdir -p "$HOME/.decktalk/rust/events"
printf '%s\n' '{"event":"database_retry_seconds","unix":123,"value":2}' '{"event":"secret","unix":123,"value":1}' >"$HOME/.decktalk/rust/events/events.jsonl"
printf '%s\n' 'decktalk_database_connected 1' >"$HOME/.decktalk/rust/events/metrics.prom"
bundle=$(bash diagnose.sh | tail -1)
mkdir "$tmp/check"
tar xzf "$bundle" -C "$tmp/check"
if grep -RE 'CANARY|private' "$tmp/check"; then exit 1; fi
grep -q listener_ready "$tmp/check/current.jsonl"
grep -q worker_stopped "$tmp/check/previous.jsonl"
grep -q 'grades_today 2' "$tmp/check/metrics.prom"
grep -q 'restarts 2' "$tmp/check/summary.txt"
grep -q database_retry_seconds "$tmp/check/persistent-events.jsonl"
! grep -q secret "$tmp/check/persistent-events.jsonl"
grep -q 'database_connected 1' "$tmp/check/persistent-metrics.prom" 
raw=$(bash diagnose.sh --raw | tail -1)
mkdir "$tmp/raw"
tar xzf "$raw" -C "$tmp/raw"
kubectl logs | cmp - "$tmp/raw/current.jsonl"
kubectl logs --previous | cmp - "$tmp/raw/previous.jsonl"
curl | cmp - "$tmp/raw/metrics.prom"
if bash diagnose.sh --oops; then exit 1; fi
echo 'Raw logs and metrics match the source byte for byte'
for tool in kubectl curl docker kind; do printf '#!/bin/sh\nexit 1\n' >"$tmp/$tool";chmod +x "$tmp/$tool";done
bash diagnose.sh >"$tmp/result"
grep -q 'Metrics unavailable' "$tmp/result"
grep -q 'current logs unavailable' "$tmp/result"
if bash up.sh >"$tmp/installer"; then exit 1; fi
grep -q 'Start Docker Desktop' "$tmp/installer"
echo "Export filtering, missing services and installer preflight passed"
# Run the actual new setup flow with local command stubs and a disposable CA.
mkdir -p "$HOME/Downloads"
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=DeckTalk Fake CA'   -keyout "$tmp/test.key" -out "$HOME/Downloads/db.pem" >/dev/null 2>&1
cat > "$tmp/osascript" <<'STUB'
#!/bin/bash
echo "$HOME/Downloads/db.pem"
STUB
cat > "$tmp/docker" <<'STUB'
#!/bin/bash
case "$1" in
 context) case "$2" in show) echo default;; inspect) echo unix:///var/run/docker.sock;; *) exit 2;; esac;;
 info|build) exit 0;;
 exec) if [[ "$*" == *getent* ]]; then echo '192.0.2.1 STREAM host.docker.internal'; fi;;
 *) exit 2;;
esac
STUB
cat > "$tmp/kind" <<'STUB'
#!/bin/bash
case "$1 $2" in "get clusters") echo decktalk;; "get kubeconfig") echo fake-kubeconfig;; esac
STUB
cat > "$tmp/kubectl" <<'STUB'
#!/bin/bash
if [[ "$*" == *" apply "* ]]; then cat >> "$HOME/applied-manifests"; fi
STUB
cat > "$tmp/curl" <<'STUB'
#!/bin/bash
echo '<section>Supabase<strong>Connected</strong></section><section>AnkiConnect<strong>Connected</strong></section>'
STUB
printf '#!/bin/sh\ncat > "$HOME/clipboard"\n' > "$tmp/pbcopy"
printf '#!/bin/sh\nexit 0\n' > "$tmp/open"
chmod +x "$tmp/"{osascript,docker,kind,kubectl,curl,pbcopy,open}
uri='postgresql://postgres.abc123:[YOUR-PASSWORD]@aws-0-test.pooler.supabase.com:5432/postgres'
printf '%s\n' "$uri" 'private-db-password' 'private-anki-key' '' | bash up.sh >"$tmp/setup"
settings="$HOME/.decktalk/rust"
active=$(cat "$settings/config-current")
grep -qx 'abc123' "$settings/$active/ref"
grep -qx 'aws-0-test.pooler.supabase.com' "$settings/$active/host"
grep -qx 'DeckTalk Trial' "$settings/$active/deck"
test "$(stat -c '%a' "$settings/$active/password" 2>/dev/null || stat -f '%Lp' "$settings/$active/password")" = 600
grep -q 'project abc123' "$settings/tutor.txt"
grep -q 'dt2.agent_instructions' "$tmp/setup"
test ! -e "$HOME/clipboard"
! grep -q 'private-db-password\|private-anki-key' "$tmp/setup" "$settings/tutor.txt"
for bad in 'postgres://postgres.abc:secret@aws-0-test.pooler.supabase.com:6543/postgres' 'postgres://postgres.abc:secret@aws-0-test.pooler.supabase.com.evil.invalid:5432/postgres' '$(touch CANARY)'; do
  if printf '%s\n' "$bad" | bash up.sh --configure >"$tmp/bad"; then exit 1; fi
  test "$(cat "$settings/config-current")" = "$active"
done
test ! -e CANARY
bash up.sh >"$tmp/restart"
test "$(cat "$settings/config-current")" = "$active"
printf '%s\n' "$uri" 'new-password' 'new-key' 'My own deck' | bash up.sh --configure >"$tmp/reconfigure"
new=$(cat "$settings/config-current")
test "$new" != "$active"
test ! -d "$settings/$active"
grep -qx 'My own deck' "$settings/$new/deck"
grep -q "config-revision: \"$active-" "$HOME/applied-manifests"
grep -q "config-revision: \"$new-" "$HOME/applied-manifests"
! grep -q 'CONFIG_REVISION' "$HOME/applied-manifests"
echo 'URI validation, certificate picker, private config, restart and atomic reconfiguration passed'
