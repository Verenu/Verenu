#!/bin/sh
# RUSTC_WRAPPER: let only a few copies of the app crate compile at once on this
# machine. One needs about 3 GB, so ten agents building together fill RAM and
# swap. Every other crate starts immediately.
#
# rustc itself holds the lock on an inherited descriptor, so the kernel frees the
# slot when it exits for any reason. Any setup problem runs rustc without a slot.
# VERENU_APP_BUILD_SLOTS accepts 1 to 99; anything else turns the queue off.
case " $* " in
  *" --crate-name verenu "*) ;;
  *) exec "$@" ;;
esac
slots=${VERENU_APP_BUILD_SLOTS:-1}
case $slots in [1-9] | [1-9][0-9]) ;; *) exec "$@" ;; esac
# One fixed place: agent shells differ in HOME and XDG_RUNTIME_DIR.
directory=${VERENU_APP_SLOT_DIR:-/tmp/verenu-app-build-$(id -u)}
mkdir -p "$directory" 2>/dev/null
while :; do
  slot=1
  while [ "$slot" -le "$slots" ]; do
    flock --no-fork -n -E 75 "$directory/slot-$slot" "$@"
    status=$?
    case $status in
      75) ;; # Taken.
      # flock's own errors. rustc never exits with these codes.
      6[4-9] | 7[0-8] | 127) exec "$@" ;;
      *) exit "$status" ;;
    esac
    slot=$((slot + 1))
  done
  sleep 1
done
