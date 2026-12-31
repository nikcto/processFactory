#!/bin/sh
set -eu
unset CDPATH
cd "$(dirname "$0")/../rust"
exec cargo run --locked -p pf-build -- --package-macos
