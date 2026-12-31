#!/bin/sh
exec "$(dirname "$0")/start-rust-local.sh" --stop "$@"
