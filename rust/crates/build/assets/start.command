#!/bin/sh
set -eu
umask 077
unset CDPATH
if [ "$#" -ne 0 ]; then
    if [ "$#" -ne 2 ] || [ "$1" != --restore ] || [ -z "$2" ]; then
        echo 'Usage: ./start.command [--restore ARCHIVE]' >&2
        exit 2
    fi
    case "$2" in
        /*) ;;
        *) set -- --restore "$PWD/$2" ;;
    esac
fi
cd -P "$(dirname "$0")"
if [ "$#" -eq 0 ]; then export PF_RUST_DATA="${PF_RUST_DATA:-$PWD/.runtime}"; fi
export PF_WEB_DIR="$PWD/dist"
if [ -z "${PF_PG_BIN:-}" ]; then
    pg_ctl=$(command -v pg_ctl || true)
    [ -n "$pg_ctl" ] || { echo 'Set PF_PG_BIN to the PostgreSQL 17 bin directory.' >&2; exit 1; }
    PF_PG_BIN=$(dirname "$pg_ctl")
fi
export PF_PG_BIN
for tool in pg_ctl initdb postgres; do
    case "$("$PF_PG_BIN/$tool" --version)" in
        *' (PostgreSQL) 17.'*) ;;
        *) echo "Expected PostgreSQL 17: $PF_PG_BIN/$tool" >&2; exit 1 ;;
    esac
done
exec ./pf-launcher "$@"
