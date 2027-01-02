#!/bin/sh
case " $* " in
  *" --crate-name verenu "*) ;;
  *) exec "$@" ;;
esac
slots=${VERENU_APP_BUILD_SLOTS:-1}
case $slots in [1-9] | [1-9][0-9]) ;; *) exec "$@" ;; esac
directory=${VERENU_APP_SLOT_DIR:-/tmp/verenu-app-build-$(id -u)}
mkdir -p "$directory" 2>/dev/null
while :; do
  slot=1
  while [ "$slot" -le "$slots" ]; do
    flock --no-fork -n -E 75 "$directory/slot-$slot" "$@"
    status=$?
    case $status in
      75) ;;
      # flock's own errors. rustc never exits with these codes.
      6[4-9] | 7[0-8] | 127) exec "$@" ;;
      *) exit "$status" ;;
    esac
    slot=$((slot + 1))
  done
  sleep 1
done
