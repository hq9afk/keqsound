#!/usr/bin/env bash

# Build script for keqsound
# Use:
# <empty>: build the release binary
# setup: install dependencies
# test: run the unit tests
# install: add $USER to the input group, build and deploy system-wide
# restart: kill the running keqsound, wait 1s, start it; extra arguments are passed to it
# run: install and restart
# uninstall: remove the system-wide install
# KEQSOUND_BUILD_JOBS=N: parallel compile jobs (default: all cores)

set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

BIN=keqsound
DATA="/usr/share/$BIN"
JOBS="${KEQSOUND_BUILD_JOBS:-$(nproc)}"

cmd_default() { cargo build --release -j "$JOBS"; }
cmd_setup() { sudo pacman -Syu --needed rust alsa-lib pkgconf; }
cmd_test() { cargo test --release -j "$JOBS"; }
cmd_install() {
    # keqsound reads keyboards from /dev/input, which needs the input group
    if ! id -nG "$USER" | grep -qw input; then
        sudo usermod -aG input "$USER"
        echo "added $USER to the input group; log out and back in to start $BIN without sudo" >&2
    fi
    cmd_default
    sudo install -Dm755 "target/release/$BIN" "/usr/bin/$BIN"
    sudo rm -rf "$DATA/sounds"
    sudo install -Dm644 -t "$DATA/sounds" asset/sounds/*.ogg
}
cmd_restart() { pkill -x "$BIN" || true; sleep 1; "$BIN" "$@"; }
cmd_run() { cmd_install; cmd_restart "$@"; }
cmd_uninstall() { sudo rm -f "/usr/bin/$BIN"; sudo rm -rf "$DATA"; }

main() {
    local cmd="${1:-default}"
    case "$cmd" in
    default | setup | test | install | restart | run | uninstall) shift || true; "cmd_$cmd" "$@" ;;
    *) echo "unknown command: $cmd" >&2; exit 2 ;;
    esac
}

main "$@"
