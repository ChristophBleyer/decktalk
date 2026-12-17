#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
for tool in docker kubectl kind curl openssl; do
  command -v "$tool" >/dev/null || { echo "Missing $tool. See the Mac checklist."; exit 1; }
done
docker info >/dev/null || { echo "Start Docker Desktop."; exit 1; }
endpoint=$(docker context inspect --format '{{.Endpoints.docker.Host}}' "$(docker context show)")
[[ "$endpoint" = unix://* && ( -z "${DOCKER_HOST:-}" || "$DOCKER_HOST" = unix://* ) ]] || { echo "DeckTalk requires a local Docker Unix socket, not a remote endpoint."; exit 1; }
dir="$HOME/.decktalk/rust"
mkdir -p "$dir"
chmod 700 "$HOME/.decktalk" "$dir"
if [[ ! -d "$dir/events" ]]; then
  mkdir -m 700 "$dir/events"
fi
ca="$HOME/.decktalk/supabase.cer"
valid_ca(){ openssl x509 -in "$1" -noout -checkend 0 >/dev/null 2>&1; }
if ! valid_ca "$ca"; then
  echo "Select the database CA certificate you downloaded from Supabase."
  if command -v osascript >/dev/null; then
    cert=$(osascript -e 'POSIX path of (choose file with prompt "Select your Supabase database CA certificate")') || exit 1
  else
    read -rp "Full certificate file path: " cert
  fi
  valid_ca "$cert" || { echo "Not a valid, unexpired PEM certificate."; exit 1; }
  cp "$cert" "$ca.tmp"
  chmod 600 "$ca.tmp"
  mv -f "$ca.tmp" "$ca"
fi
settings="$dir"
generation=legacy
if [[ -f "$dir/config-current" ]]; then
  generation=$(cat "$dir/config-current")
  [[ "$generation" =~ ^config\.[a-zA-Z0-9]+$ ]] || { echo "Invalid settings pointer."; exit 1; }
  settings="$dir/$generation"
  [[ -d "$settings" && ! -L "$settings" ]] || { echo "Missing settings. Restore or remove config-current."; exit 1; }
fi
configured=false
if [[ ! -s "$settings/deck" || ! -s "$settings/host" || ! -s "$settings/ref" || ! -s "$settings/password" || ! -s "$settings/anki" || "${1:-}" = --configure ]]; then
  echo "Supabase → Connect → Session pooler (port 5432). Copy its URI."
  read -rsp "Paste session pooler URI: " uri; echo
  # Treat input as data. Never evaluate URLs, forward URL options or print secrets.
  pattern='^postgres(ql)?://postgres\.([a-z0-9]+):[^@]*@([a-zA-Z0-9.-]+\.pooler\.supabase\.com):5432/postgres(\?sslmode=(require|verify-full))?$'
  if [[ "$uri" =~ $pattern ]]; then
    ref="${BASH_REMATCH[2]}"
    host="${BASH_REMATCH[3]}"
  else
    echo "Expected the Supabase Session pooler URI (port 5432, database postgres)."
    exit 1
  fi
  unset uri
  read -rsp "Database password: " password; echo
  read -rsp "AnkiConnect API key: " key; echo
  read -rp "Deck name [DeckTalk Trial]: " deck
  deck="${deck:-DeckTalk Trial}"
  [[ -n "$password" && -n "$key" ]] || { echo "Both secrets are required."; exit 1; }
  # Stage the whole config privately, then atomically replace its pointer.
  # An interruption cannot expose a mixture of old and new credentials.
  previous="$settings"
  staged=$(mktemp -d "$dir/config.XXXXXX")
  pointer=$(mktemp "$dir/.config-current.XXXXXX")
  trap 'rm -rf "$staged"; rm -f "$pointer"' EXIT
  printf %s "$host" >"$staged/host"
  printf %s "$ref" >"$staged/ref"
  printf %s "$key" >"$staged/anki"
  printf %s "$password" >"$staged/password"
  printf %s "$deck" >"$staged/deck"
  printf '%s\n' "${staged##*/}" >"$pointer"
  trap - EXIT
  mv -f "$pointer" "$dir/config-current"
  settings="$staged"
  generation="${staged##*/}"
  if [[ "$previous" = "$dir" ]]; then
    rm -f "$dir/"{host,ref,anki,password,deck}
  else
    rm -rf "$previous"
  fi
  unset key password
  configured=true
fi
# Validate saved settings as well, including configurations from earlier releases.
chmod 600 "$settings/"{host,ref,anki,password,deck} "$ca"
host=$(cat "$settings/host")
[[ "$host" =~ ^[a-zA-Z0-9.-]+\.pooler\.supabase\.com$ ]] || { echo "Run decktalk configure to correct the pooler."; exit 1; }
ref=$(cat "$settings/ref")
[[ "$ref" =~ ^[a-z0-9]+$ ]] || { echo "Run decktalk configure to correct the project."; exit 1; }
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
kube create secret generic decktalk --from-file=ca.pem="$ca" --from-file=anki="$settings/anki" --from-file=password="$settings/password" --dry-run=client -o yaml | kube apply --server-side -f -
kube create configmap settings --from-literal=DB_USER="postgres.$ref" --from-literal=DB_HOST="$(cat "$settings/host")" --from-literal=DECK="$(cat "$settings/deck")" --dry-run=client -o yaml | kube apply -f -
ca_digest=$(openssl dgst -sha256 -r "$ca" | awk '{print $1}')
[[ "$ca_digest" =~ ^[a-fA-F0-9]{64}$ ]] || { echo "Cannot fingerprint the CA certificate."; exit 1; }
revision="$generation-$ca_digest"
sed -e "s/HOST_IPV4/$ip/" -e "s/BUILD_TAG/$tag/" -e "s/CONFIG_REVISION/$revision/" deploy.yaml | kube apply -f -
kube rollout status deployment/decktalk --timeout=180s
url=http://127.0.0.1:8766
for _ in {1..12}; do
  if curl --noproxy '*' -fsS --max-time 15 "$url/" >"$dir/status.html" &&
     grep -q 'Supabase<strong>Connected' "$dir/status.html" &&
     grep -q 'AnkiConnect<strong>Connected' "$dir/status.html"; then break; fi
  sleep 2
done
echo "Local dashboard: $url"
grep -q 'Supabase<strong>Connected' "$dir/status.html" || { echo "Waiting for Supabase. Check the dashboard; the service will keep reconnecting."; exit 1; }
grep -q 'AnkiConnect<strong>Connected' "$dir/status.html" || { echo "Check Anki, the deck name and API key. See the dashboard."; exit 1; }
sed "s/PROJECT_REF/$ref/g" tutor.txt >"$dir/tutor.txt"
if [[ "$configured" = true ]] && command -v pbcopy >/dev/null; then
  pbcopy <"$dir/tutor.txt"
  echo "Tutor prompt copied. Paste it into a new ChatGPT chat."
else
  echo "Run ~/.decktalk/decktalk tutor to copy the tutor prompt."
fi
if command -v open >/dev/null; then open "$url"; fi
