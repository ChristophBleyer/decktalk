#!/bin/bash
set -euo pipefail
umask 077
version=VERSION_TOKEN
base="https://github.com/ChristophBleyer/decktalk/releases/download/$version"
[[ "$(uname -s)" == Darwin ]] || { echo "DeckTalk requires macOS."; exit 1; }
for tool in curl openssl shasum; do
  command -v "$tool" >/dev/null || { echo "Missing $tool. See https://christophbleyer.github.io/decktalk/#setup"; exit 1; }
done
missing=()
missing_count=0
for tool in kind kubectl; do
  if ! command -v "$tool" >/dev/null; then
    missing+=("$tool")
    missing_count=$((missing_count+1))
  fi
done
if [[ "$missing_count" -gt 0 ]]; then
  command -v brew >/dev/null || { echo "Install Homebrew, then rerun the installer."; exit 1; }
  read -rp "Install required local tools with Homebrew (${missing[*]})? [y/N] " answer
  [[ "$answer" = y || "$answer" = Y ]] || exit 1
  brew install "${missing[@]}"
fi
command -v docker >/dev/null || { echo "Install Docker Desktop first, then rerun."; exit 1; }
if ! docker info >/dev/null 2>&1; then
  echo "Opening Docker Desktop; waiting for its engine…"
  open -a Docker || { echo "Open Docker Desktop manually."; exit 1; }
  for _ in {1..30}; do
    docker info >/dev/null 2>&1 && break
    sleep 3
  done
fi
docker info >/dev/null || { echo "Start Docker Desktop first."; exit 1; }
endpoint=$(docker context inspect --format '{{.Endpoints.docker.Host}}' "$(docker context show)")
[[ "$endpoint" = unix://* && ( -z "${DOCKER_HOST:-}" || "$DOCKER_HOST" = unix://* ) ]] || { echo "Use a local Docker Unix socket; remote Docker is not supported."; exit 1; }
case "$(docker info --format '{{.Architecture}}')" in
  arm64|aarch64) arch=arm64; digest=ARM_TOKEN ;;
  x86_64|amd64) arch=amd64; digest=AMD_TOKEN ;;
  *) echo "Unsupported Docker architecture."; exit 1 ;;
esac
root="$HOME/.decktalk"
mkdir -p "$root/releases"
chmod 700 "$root" "$root/releases"
work=$(mktemp -d "$root/releases/.download.XXXXXX")
trap 'rm -rf "$work"' EXIT
echo "Downloading DeckTalk $version for $arch…"
curl --proto '=https' --proto-redir '=https' -fSL --retry 3 "$base/decktalk-$arch.tar.gz" -o "$work/package"
(cd "$work"; printf '%s  package\n' "$digest" | shasum -a 256 -c -)
tar -xzf "$work/package" -C "$work" up.sh diagnose.sh tutor.txt deploy.yaml image.tar
docker load -i "$work/image.tar"
docker image inspect "decktalk:$version" >/dev/null
dest=$(mktemp -d "$root/releases/$version.XXXXXX")
cp "$work"/{up.sh,diagnose.sh,tutor.txt,deploy.yaml} "$dest/"
printf '%s\n' "$version" > "$dest/version"
cat > "$work/decktalk" <<'LAUNCH'
#!/bin/bash
set -euo pipefail
dir=$(cat "$HOME/.decktalk/active")
case "${1:-start}" in
  start) exec bash "$dir/up.sh" ;;
  configure) exec bash "$dir/up.sh" --configure ;;
  diagnose) shift; exec bash "$dir/diagnose.sh" "$@" ;;
  version) cat "$dir/version" ;;
  tutor) file="$HOME/.decktalk/rust/tutor.txt"; test -s "$file" || { echo "Start DeckTalk first."; exit 1; }; pbcopy <"$file"; echo "Tutor prompt copied." ;;
  dashboard) open http://127.0.0.1:8766/ ;;
  stop) KUBECONFIG="$HOME/.decktalk/rust/kubeconfig" kubectl --context kind-decktalk -n decktalk scale deploy/decktalk --replicas=0 ;;
  *) echo "Usage: decktalk [start|stop|configure|tutor|dashboard|diagnose [--raw]|version]"; exit 2 ;;
esac
LAUNCH
chmod 700 "$work/decktalk"
printf '%s\n' "$dest" > "$work/active"
mv "$work/decktalk" "$root/decktalk"
mv "$work/active" "$root/active"
echo "Installed. Start again with ~/.decktalk/decktalk start"
"$root/decktalk" start
