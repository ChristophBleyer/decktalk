#!/bin/bash
set -euo pipefail
umask 077
version=VERSION_TOKEN
base="https://github.com/ChristophBleyer/decktalk/releases/download/$version"
[[ "$(uname -s)" == Darwin ]] || { echo "DeckTalk requires macOS."; exit 1; }
for tool in docker kubectl kind curl openssl shasum; do
  command -v "$tool" >/dev/null || { echo "Missing $tool. See https://christophbleyer.github.io/decktalk/#setup"; exit 1; }
done
docker info >/dev/null || { echo "Start Docker Desktop first."; exit 1; }
case "$(docker info --format '{{.Architecture}}')" in
  arm64|aarch64) arch=arm64; digest=ARM_TOKEN ;;
  x86_64|amd64) arch=amd64; digest=AMD_TOKEN ;;
  *) echo "Unsupported Docker architecture."; exit 1 ;;
esac
root="$HOME/.decktalk"
mkdir -p "$root/releases"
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
  *) echo "Usage: decktalk [start|configure|diagnose [--raw]|version]"; exit 2 ;;
esac
LAUNCH
chmod 700 "$work/decktalk"
printf '%s\n' "$dest" > "$work/active"
mv "$work/decktalk" "$root/decktalk"
mv "$work/active" "$root/active"
echo "Installed. Start again with ~/.decktalk/decktalk start"
"$root/decktalk" start
