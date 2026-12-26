#!/bin/sh
# Runs COMMAND against a private PipeWire server that contains a simulated room.
#
#   room_speakers  the default output. Nothing is audible.
#   room_mic       hears room_speakers through a reverberant stereo path, and
#                  anything played to room_air (the person talking).
#   decoy_mic      a silent microphone.
#
# ALSA, and so Verenu's microphone picker, sees "room_named_mic" (room_mic).
# The default microphone is room_mic, or decoy_mic when ROOM_DEFAULT_MIC says so.
# The real server, its devices, and its defaults are never contacted.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
if [ "$#" -lt 3 ]; then
  echo 'usage: room.sh ECHO.wav NEAR.wav COMMAND...' >&2
  exit 2
fi
echo_wav=$(realpath "$1"); near_wav=$(realpath "$2"); shift 2

# Unix socket paths are limited to 107 bytes, so this stays in /tmp.
room=$(mktemp -d /tmp/verenu-room.XXXXXX)
chmod 700 "$room"
mkdir -p "$room/config/pipewire/pipewire.conf.d" "$room/state" "$room/run"
python3 "$here/make-room.py" "$room" "$echo_wav" "$near_wav"

cat >"$room/config/pipewire/pipewire.conf.d/room.conf" <<CONF
context.objects = [
  { factory = adapter args = { factory.name = support.null-audio-sink node.name = room_speakers
      media.class = Audio/Sink audio.position = [ FL FR ] priority.session = 2000 object.linger = true } }
  { factory = adapter args = { factory.name = support.null-audio-sink node.name = room_air
      media.class = Audio/Sink audio.position = [ MONO ] priority.session = 1 object.linger = true } }
  { factory = adapter args = { factory.name = support.null-audio-sink node.name = decoy_mic
      media.class = Audio/Source/Virtual audio.position = [ MONO ] priority.session = 1 object.linger = true } }
]
context.modules = [
  { name = libpipewire-module-filter-chain args = {
      node.description = "Room path"
      filter.graph = {
        nodes = [
          { type = builtin name = left label = convolver config = { filename = "$room/ir-left.wav" } }
          { type = builtin name = right label = convolver config = { filename = "$room/ir-right.wav" } }
          { type = builtin name = mix label = mixer }
        ]
        links = [
          { output = "left:Out" input = "mix:In 1" }
          { output = "right:Out" input = "mix:In 2" }
        ]
        inputs = [ "left:In" "right:In" ]
        outputs = [ "mix:Out" ]
      }
      capture.props = { node.name = room_path_in audio.position = [ FL FR ]
        stream.capture.sink = true target.object = room_speakers }
      playback.props = { node.name = room_path_out audio.position = [ MONO ] target.object = room_air }
  } }
  { name = libpipewire-module-loopback args = {
      audio.position = [ MONO ]
      capture.props = { node.name = room_mic_in stream.capture.sink = true target.object = room_air }
      playback.props = { node.name = room_mic media.class = Audio/Source priority.session = 2000 }
  } }
]
CONF

cat >"$room/asound.conf" <<CONF
</usr/share/alsa/alsa.conf>
pcm.room_named_mic {
  type pipewire
  capture_node "room_mic"
  hint { show on description "Room microphone" }
}
CONF

export XDG_RUNTIME_DIR="$room/run" PIPEWIRE_RUNTIME_DIR="$room/run"
export XDG_CONFIG_HOME="$room/config" XDG_STATE_HOME="$room/state"
export ALSA_CONFIG_PATH="$room/asound.conf" DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent
export PULSE_SERVER=unix:/nonexistent
unset PIPEWIRE_REMOTE PIPEWIRE_NODE PIPEWIRE_ALSA PIPEWIRE_CONFIG_DIR 2>/dev/null || true
export VERENU_ROOM="$room"

pw=; wp=
cleanup() {
  for pid in $wp $pw; do kill "$pid" 2>/dev/null || true; done
  for pid in $wp $pw; do wait "$pid" 2>/dev/null || true; done
  rm -rf "$room"
}
trap cleanup EXIT
trap 'exit 143' TERM HUP INT
pipewire >"$room/pipewire.log" 2>&1 & pw=$!
tries=0
until pw-cli info 0 >/dev/null 2>&1; do
  tries=$((tries + 1))
  [ "$tries" -lt 50 ] || { cat "$room/pipewire.log" >&2; exit 1; }
  sleep .1
done
wireplumber -p policy >"$room/wireplumber.log" 2>&1 & wp=$!

default_mic=${ROOM_DEFAULT_MIC:-room_mic}
tries=0
until pw-metadata 0 default.audio.source 2>/dev/null | grep -q "\"$default_mic\"" &&
  pw-metadata 0 default.audio.sink 2>/dev/null | grep -q '"room_speakers"' &&
  pw-link -l 2>/dev/null | grep -q room_path_in; do
  # Written to the private server's metadata only.
  pw-metadata 0 default.configured.audio.source "{\"name\":\"$default_mic\"}" Spa:String:JSON >/dev/null 2>&1 || true
  tries=$((tries + 1))
  [ "$tries" -lt 50 ] || { cat "$room"/*.log >&2; pw-cli ls Node >&2; exit 1; }
  sleep .1
done
if pw-dump | grep -q '"api\.\(alsa\|bluez5\|v4l2\)'; then
  echo 'The private server found a hardware device.' >&2
  exit 1
fi
"$@"
