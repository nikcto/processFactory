#!/bin/sh
set -eu
umask 077
unset CDPATH
cd -P "$(dirname "$0")"
export PF_RUST_DATA="${PF_RUST_DATA:-$PWD/.runtime}"
export PF_PG_BIN="${PF_PG_BIN:-}"
exec ./pf-launcher --stop
