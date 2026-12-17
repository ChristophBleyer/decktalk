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
