#!/usr/bin/env bash
# Tries the GitHub login in a real gnome-keyring with a made-up password, on a session bus and in a
# folder of its own. The keyring of the user is not touched. Needs gnome-keyring and dbus.
#
#   scripts/test-secret-service.sh <test binary from `cargo test --no-run`>
set -euo pipefail
binary=$(realpath "$1")
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME=$home XDG_DATA_HOME=$home/data XDG_RUNTIME_DIR=$home/run XDG_CONFIG_HOME=$home/config XDG_CACHE_HOME=$home/cache
mkdir -m 700 "$XDG_DATA_HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
unset DISPLAY WAYLAND_DISPLAY GNOME_KEYRING_CONTROL
try() { "$binary" --exact "github_login::vault::tests::$1" --ignored --nocapture; }
export -f try; export binary

dbus-run-session -- bash -euc '
  printf made-up-password | gnome-keyring-daemon --unlock --components=secrets > /dev/null
  try system_store_round_trip
  left=$(busctl --user --json=short call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service SearchItems "a{ss}" 1 service com.verenu.app)
  [[ $left == *"[[],[]]"* ]] || { echo "Something is left in the store: $left"; exit 1; }
  busctl --user call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service Lock ao 1 /org/freedesktop/secrets/aliases/default > /dev/null
  try a_locked_system_store_says_so_without_asking
'
DBUS_SESSION_BUS_ADDRESS=unix:path=$home/nothing try no_system_store_says_so
echo "Secret Service: saved, read, removed, locked, and missing all work."
