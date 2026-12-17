#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
for tool in docker kubectl kind curl openssl; do
  command -v "$tool" >/dev/null || { echo "Missing $tool. See the Mac checklist."; exit 1; }
done
docker info >/dev/null || { echo "Start Docker Desktop."; exit 1; }
dir="$HOME/.decktalk/rust"
mkdir -p "$dir"
chmod 700 "$dir"
if [[ ! -d "$dir/events" ]]; then
  mkdir -m 700 "$dir/events"
fi
ca="$HOME/.decktalk/supabase.cer"
openssl x509 -in "$ca" -noout >/dev/null || { echo "Save the Supabase PEM certificate at $ca"; exit 1; }
if [[ ! -s "$dir/deck" || "${1:-}" = --configure ]]; then
  read -rp "Session pooler host only (port 5432): " host
  [[ "$host" =~ ^[a-zA-Z0-9.-]+\.pooler\.supabase\.com$ ]] || { echo "Expected a Supabase session pooler hostname."; exit 1; }
  read -rp "Project reference: " ref
  [[ "$ref" =~ ^[a-z0-9]+$ ]] || exit 1
  read -rsp "Database password: " password; echo
  read -rsp "AnkiConnect API key: " key; echo
  read -rp "Exact deck name: " deck
  [[ -n "$password" && -n "$key" && -n "$deck" ]] || { echo "All values are required."; exit 1; }
  printf %s "$host" >"$dir/host"
  printf %s "$ref" >"$dir/ref"
  printf %s "$key" >"$dir/anki"
  printf %s "$password" >"$dir/password"
  printf %s "$deck" >"$dir/deck"
  unset key password
fi
ref=$(cat "$dir/ref")
tag="local-$(date +%s)"
docker build -t "decktalk:$tag" .
if ! kind get clusters | grep -qx decktalk; then
  kind create cluster --name decktalk --kubeconfig "$dir/kubeconfig" --config - <<YAML
kind: Cluster
apiVersion: kind.x-k8s.io/v1alpha4
nodes:
- role: control-plane
  extraMounts:
  - hostPath: "$dir/events"
    containerPath: /var/lib/decktalk-diagnostics
  extraPortMappings:
  - containerPort: 30080
    hostPort: 8766
    listenAddress: "127.0.0.1"
YAML
fi
# Existing kind nodes may predate the Mac bind mount. Keep their logs on the node.
docker exec decktalk-control-plane mkdir -p /var/lib/decktalk-diagnostics
docker exec decktalk-control-plane chown 10001:10001 /var/lib/decktalk-diagnostics
docker exec decktalk-control-plane chmod 700 /var/lib/decktalk-diagnostics
docker exec --user 10001:10001 decktalk-control-plane test -w /var/lib/decktalk-diagnostics
kind get kubeconfig --name decktalk >"$dir/kubeconfig"
export KUBECONFIG="$dir/kubeconfig"
ip=$(docker exec decktalk-control-plane getent ahostsv4 host.docker.internal | awk 'NR==1 {print $1}')
[[ "$ip" =~ ^[0-9.]+$ ]] || { echo "Cannot resolve Docker Desktop host."; exit 1; }
kind load docker-image --name decktalk "decktalk:$tag"
kube(){ kubectl --context kind-decktalk -n decktalk "$@"; }
kubectl --context kind-decktalk create namespace decktalk --dry-run=client -o yaml | kubectl --context kind-decktalk apply -f -
kube create secret generic decktalk --from-file=ca.pem="$ca" --from-file=anki="$dir/anki" --from-file=password="$dir/password" --dry-run=client -o yaml | kube apply --server-side -f -
kube create configmap settings --from-literal=DB_USER="postgres.$ref" --from-literal=DB_HOST="$(cat "$dir/host")" --from-literal=DECK="$(cat "$dir/deck")" --dry-run=client -o yaml | kube apply -f -
sed -e "s/HOST_IPV4/$ip/" -e "s/BUILD_TAG/$tag/" deploy.yaml | kube apply -f -
kube rollout status deployment/decktalk --timeout=180s
url=http://127.0.0.1:8766
for _ in {1..12}; do
  if curl -fsS --max-time 15 "$url/" >"$dir/status.html" &&
     grep -q 'Supabase<strong>Connected' "$dir/status.html" &&
     grep -q 'AnkiConnect<strong>Connected' "$dir/status.html"; then break; fi
  sleep 2
done
echo "Local dashboard: $url"
grep -q 'Supabase<strong>Connected' "$dir/status.html" || { echo "Waiting for Supabase. Check the dashboard; the service will keep reconnecting."; exit 1; }
grep -q 'AnkiConnect<strong>Connected' "$dir/status.html" || { echo "Check Anki, the deck name and API key. See the dashboard."; exit 1; }
sed "s/PROJECT_REF/$ref/g" tutor.txt >"$dir/tutor.txt"
echo "Paste the contents of $dir/tutor.txt into ChatGPT."
if command -v open >/dev/null; then open "$url"; fi
