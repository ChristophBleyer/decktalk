#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if ! command -v go >/dev/null; then echo 'Install Go 1.25.5 or later from go.dev/dl first.'; exit 1; fi
go build -o ./decktalk .
if [[ "${1:-}" == "-list" ]]; then exec ./decktalk -list; fi
read -rp 'Supabase project reference (the ID, not the name): ' ref
[[ "$ref" =~ ^[a-z0-9]+$ ]] || exit 1
read -rp 'Database hostname from Connect (no protocol or port): ' PGHOST
case "$PGHOST" in
  db."$ref".supabase.co) PGUSER=postgres ;;
  *.pooler.supabase.com) PGUSER=postgres."$ref" ;;
  *) echo 'Use a Supabase direct or Session pooler hostname.'; exit 1 ;;
esac
export PGHOST PGUSER PGPORT=5432 PGDATABASE=postgres PGSSLMODE=verify-full
if [[ -f "$HOME/.decktalk/supabase.cer" ]];then export PGSSLROOTCERT="$HOME/.decktalk/supabase.cer";fi
read -rsp 'Database password (hidden, kept only for this process): ' PGPASSWORD
echo
export PGPASSWORD
if [[ "${1:-}" != "-clear" ]]; then
 if command -v pbcopy >/dev/null; then
 sed "s/PROJECT_REF/$ref/g" tutor.txt | pbcopy
 echo 'Tutor prompt copied. Paste into a fresh ChatGPT chat after Ready.'
 else sed "s/PROJECT_REF/$ref/g" tutor.txt; fi
fi
exec ./decktalk "$@"
