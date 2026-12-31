#!/bin/sh
set -eu
unset CDPATH
usage() {
    echo 'Usage: ./start-local.sh [--debug|--no-build|--stop|--restore ARCHIVE]' >&2
    exit 2
}
if [ "${1:-}" = --restore ]; then
    [ "$#" -eq 2 ] && [ -n "$2" ] || usage
    case "$2" in
        /*) archive=$2 ;;
        *) archive=$PWD/$2 ;;
    esac
else
    [ "$#" -le 1 ] || usage
fi
cd "$(dirname "$0")/rust"
target_dir=${CARGO_TARGET_DIR:-target}
launcher="$target_dir/release/pf-launcher"
# Use the project-local macOS toolchain when available. Honour explicit overrides.
if [ -z "${PF_PG_BIN:-}" ] && [ ! -d ../.runtime/pgsql/bin ]; then
    for bin in "$PWD"/.tools/pg17/Cellar/postgresql@17/*/bin; do
        if [ -x "$bin/initdb" ] && [ -x "$bin/pg_ctl" ]; then
            export PF_PG_BIN="$bin"
            break
        fi
    done
fi
case "${1:-}" in
    '') cargo run --locked -p pf-build -- --release
        cargo build --locked --release -p pf-launcher ;;
    --debug) cargo run --locked -p pf-build -- --debug
        cargo build --locked -p pf-launcher
        launcher="$target_dir/debug/pf-launcher" ;;
    --no-build|--stop|--restore)
        if [ ! -x "$launcher" ]; then launcher="$target_dir/debug/pf-launcher"; fi
        if [ ! -x "$launcher" ]; then
            echo 'Missing pf-launcher. Build without starting the database from the rust directory:' >&2
            echo '  cargo run --locked -p pf-build -- --release' >&2
            echo '  cargo build --locked --release -p pf-launcher' >&2
            echo 'Before --restore, leave PF_RUST_DATA pointing to a NEW, nonexistent directory.' >&2
            exit 1
        fi
        if [ "$1" = --stop ]; then exec "$launcher" --stop; fi
        if [ "$1" = --restore ]; then exec "$launcher" --restore "$archive"; fi ;;
    *) usage ;;
esac
exec "$launcher"
