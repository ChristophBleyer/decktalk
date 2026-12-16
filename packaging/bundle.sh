#!/bin/bash
set -euo pipefail
arch=$1
version=$2
[[ "$arch" = amd64 || "$arch" = arm64 ]]
[[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+-build\.[0-9]+$ ]]
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp rust/{diagnose.sh,tutor.txt,deploy.yaml} "$dir/"
sed -e "s/^tag=.*/tag=$version/" -e '/^docker build /d' rust/up.sh > "$dir/up.sh"
grep -qx "tag=$version" "$dir/up.sh"
! grep -q '^docker build' "$dir/up.sh" || exit 1
bash -n "$dir/up.sh"
docker save -o "$dir/image.tar" "decktalk:$version"
tar -czf "decktalk-$arch.tar.gz" -C "$dir" up.sh diagnose.sh tutor.txt deploy.yaml image.tar
