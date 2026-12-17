#!/bin/bash
# Read-only snapshot. Raw streams require explicit opt-in.
set -euo pipefail
umask 077
case "${1:-}" in
  --raw) mode=raw ;;
  "") mode=filtered ;;
  *) echo "Usage: bash rust/diagnose.sh [--raw]" >&2; exit 2 ;;
esac
filter_logs(){
  if [[ "$mode" == raw ]]; then cat; else
    awk '/^\{"event":"(listener_ready|review_inspect_ms|review_processed_ms|sync_request_accepted|sync_retry_seconds|worker_stopped|database_or_worker_failure|database_retry_seconds|shutdown_complete)","unix":[0-9]+,"value":[0-9]+\}$/ {print}'
  fi
}
filter_metrics(){
  if [[ "$mode" == raw ]]; then cat; else
    awk '/^decktalk_((sessions|questions|grades|again|hard|good|easy|inspections)_today|open_sessions|sync_pending|last_sync_request_timestamp_seconds|sync_errors_total|sync_requests_accepted_total|last_review_milliseconds|database_connected) [0-9]+$/ {print}'
  fi
}
root="$HOME/.decktalk/diagnostics"
mkdir -p "$root"
out=$(mktemp -d "$root/$mode-$(date -u +%Y%m%dT%H%M%SZ).XXXXXX")
export KUBECONFIG="$HOME/.decktalk/rust/kubeconfig"
kube(){ kubectl --request-timeout=8s --context kind-decktalk -n decktalk "$@" 2>/dev/null; }
report="$out/summary.txt"
echo "DeckTalk $mode snapshot $(date -u)" >"$report"
for stream in current previous; do
  args=()
  if [[ "$stream" = previous ]]; then args=(--previous); fi
  if ! kube logs deployment/decktalk --container=decktalk --tail=5000 --since=24h ${args[@]+"${args[@]}"} |
    filter_logs >"$out/$stream.jsonl"; then
    echo "$stream logs unavailable" >>"$report"
  fi
done
if ! kube get pods -l app=decktalk -o 'custom-columns=PHASE:.status.phase,READY:.status.containerStatuses[0].ready,RESTARTS:.status.containerStatuses[0].restartCount' --no-headers |
  awk '$1~/^(Running|Pending|Failed|Unknown|Succeeded)$/ && $2~/^(true|false)$/ && $3~/^[0-9]+$/ {print "phase",$1,"ready",$2,"restarts",$3}' >>"$report"; then
  echo "Pod status unavailable" >>"$report"
fi
if ! curl --noproxy '*' -fsS --max-time 10 http://127.0.0.1:8766/metrics 2>/dev/null |
 filter_metrics >"$out/metrics.prom" || [[ ! -s "$out/metrics.prom" ]]; then
 echo "Metrics unavailable" >>"$report"
fi
# Persistent application events and last connected metrics survive pod replacement.
for file in events.previous.jsonl events.jsonl metrics.prom; do
  src="$HOME/.decktalk/rust/events/$file"
  dest="$out/persistent-$file"
  read_persistent(){
    if [[ -r "$src" ]]; then cat "$src"
    else docker exec decktalk-control-plane cat "/var/lib/decktalk-diagnostics/$file" 2>/dev/null; fi
  }
  if [[ "$file" = metrics.prom ]]; then
    read_persistent | filter_metrics >"$dest" || echo "$file unavailable" >>"$report"
  else
    read_persistent | filter_logs >"$dest" || echo "$file unavailable" >>"$report"
  fi
done
tar -czf "$out.tar.gz" -C "$out" current.jsonl previous.jsonl metrics.prom summary.txt persistent-events.previous.jsonl persistent-events.jsonl persistent-metrics.prom
cat "$report"
echo "$out.tar.gz"
