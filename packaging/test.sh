#!/bin/bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home" PATH="$tmp:$PATH"
mkdir "$HOME"
printf '#!/bin/sh\necho Darwin\n' >"$tmp/uname"
printf '#!/bin/sh\ncp "$HOME/$TEST_ARCH.tar.gz" "${10}"\n' >"$tmp/curl"
cat > "$tmp/docker" <<'STUB'
#!/bin/bash
case "$1" in
 info) echo "$TEST_ARCH";;
 context) case "$2" in show) echo default;; inspect) echo unix:///var/run/docker.sock;; *) exit 2;; esac;;
 save) echo "$TEST_ARCH" >"$3";;
 load) grep -qx "$TEST_ARCH" "$3";;
 image) exit 0;;
 *) exit 2;;
esac
STUB
printf '#!/bin/sh\nexit 0\n' >"$tmp/kind"
cp "$tmp/kind" "$tmp/kubectl"
chmod +x "$tmp"/*
version=v0.2.0-build.9
mkdir "$tmp/rust"
cp rust/{diagnose.sh,tutor.txt,deploy.yaml} "$tmp/rust"
printf 'tag=local\ndocker build .\necho "$tag" > "$HOME/check"\n' >"$tmp/rust/up.sh"
for arch in arm64 amd64; do
 export TEST_ARCH=$arch
 (cd "$tmp"; bash "$OLDPWD/packaging/bundle.sh" "$TEST_ARCH" "$version")
 mv "$tmp/decktalk-$arch.tar.gz" "$HOME/$arch.tar.gz"
done
digest(){ shasum -a 256 "$HOME/$1.tar.gz" | cut -d' ' -f1; }
sed -e "s/VERSION_TOKEN/$version/" -e "s/AMD_TOKEN/$(digest amd64)/" -e "s/ARM_TOKEN/$(digest arm64)/" packaging/install.sh > "$tmp/install"
for arch in arm64 amd64; do
 export TEST_ARCH=$arch
 bash "$tmp/install"
 grep -qx "$version" "$HOME/check"
 "$HOME/.decktalk/decktalk" version | grep -qx "$version"
 echo tamper >> "$HOME/$arch.tar.gz"
 if bash "$tmp/install"; then exit 1; fi
done
if DOCKER_HOST=tcp://example.invalid:2375 bash "$tmp/install" >"$tmp/remote"; then exit 1; fi
grep -q 'local Docker Unix socket' "$tmp/remote"
echo "Both simulated installers passed, rejected corrupt bundles and rejected remote Docker"
