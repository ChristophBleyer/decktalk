#!/bin/sh
set -eu
data=$(mktemp -d)
initdb -D "$data" -A trust >/dev/null
pg_ctl -D "$data" -l "$data/server.log" -o "-c unix_socket_directories='' -h 127.0.0.1 -p 55123" start
trap 'pg_ctl -D "$data" -m fast stop; rm -rf "$data"' EXIT
DECKTALK_TEST=local go test -count=1 -v ./...
