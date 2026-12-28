#!/usr/bin/env python3
"""Breaks a dictation in the private room and checks what is left behind.

Usage: faults.py TEST_BINARY ECHO.wav NEAR.wav

Every case must keep its recording (except when Verenu itself is killed), report
what happened, and leave no PipeWire node and no helper process.
"""
import concurrent.futures
import json
import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent

INSIDE = r"""
pw-cat -p --target room_speakers "$VERENU_ROOM/echo.wav" 2>/dev/null & music=$!
sleep 1
export VERENU_ROOM_READY="$VERENU_ROOM/ready" VERENU_ROOM_OUT="$VERENU_ROOM/out"
if [ -n "$ROOM_HIDE_TOOL" ]; then
  mkdir "$VERENU_ROOM/bin"
  for tool in /usr/bin/pw-dump /usr/bin/wpctl; do ln -s "$tool" "$VERENU_ROOM/bin/"; done
  test_path="$VERENU_ROOM/bin"
fi
PATH="${test_path:-$PATH}" "$ROOM_TEST" --ignored --exact media::audio::tests::private_room_dictation --nocapture & test=$!
while [ ! -e "$VERENU_ROOM_READY" ] && kill -0 $test 2>/dev/null; do sleep .01; done
sleep 1.5
echo "DURING $(pw-dump | grep -c '"node.name": "verenu\.' || true)"
helpers=$(pgrep -P $test | tr '\n' ' ')
eval "$ROOM_FAULT"
wait $test || echo "TEST EXIT $?"
sleep .5
echo "NODES $(pw-dump 2>/dev/null | grep -c '"node.name": "verenu\.' || true)"
alive=0; for pid in $helpers; do ! kill -0 $pid 2>/dev/null || alive=$((alive + 1)); done
echo "HELPERS $alive"
kill $music 2>/dev/null || true
"""

SPEAKERS_GONE = "pw-cli destroy room_speakers >/dev/null; pw-cli destroy room_air >/dev/null"
CASES = {
    "nothing breaks": ("", {}),
    "Verenu is killed": ("kill -9 $test", {}),
    "Verenu is killed while the output is gone": (
        f"{SPEAKERS_GONE}; sleep .3; kill -9 $test", {}),
    "output unplugged": ("pw-cli destroy room_speakers >/dev/null", {}),
    "every output unplugged": (
        f'{SPEAKERS_GONE}; sleep 3; echo "HELPERS_BEFORE_STOP $(pgrep -c -P $test pw-record)"',
        {"VERENU_ROOM_SECONDS": "6"}),
    "microphone unplugged": ("pw-cli destroy room_mic >/dev/null", {}),
    "speaker capture dies": ("pkill -9 -P $test pw-record", {}),
    "pw-record is not installed": ("", {"ROOM_HIDE_TOOL": "1"}),
}
OUTCOMES = {
    "every output unplugged": "Some(Err(SpeakerAudioLost))",
    "speaker capture dies": "Some(Err(SpeakerAudioLost))",
    "pw-record is not installed": "Some(Err(ToolMissing))",
}


def run(binary, echo, near, name):
    fault, extra = CASES[name]
    env = {**os.environ, "ROOM_TEST": binary, "ROOM_FAULT": fault, "ROOM_HIDE_TOOL": "",
           "VERENU_ROOM_ECHO_CANCELLATION": "1", "VERENU_ROOM_SECONDS": "4", **extra}
    # A file, because a helper that outlived the test would hold a pipe open.
    with tempfile.TemporaryFile("w+") as log:
        subprocess.run(["sh", str(HERE / "room.sh"), echo, near, "sh", "-c", INSIDE],
                       env=env, stdout=log, stderr=subprocess.STDOUT, timeout=60)
        log.seek(0)
        text = log.read()
    value = lambda key: next((int(l.split()[1]) for l in text.splitlines() if l.startswith(key + " ")), None)
    room = next((json.loads(l.split("ROOM ", 1)[1]) for l in text.splitlines() if "ROOM {" in l), None)
    kept = room["samples"] / 16_000 if room else None
    problems = []
    if value("NODES") != 0 or value("HELPERS") != 0:
        problems.append("left something behind")
    if "killed" not in name and (kept is None or kept < (1.0 if "microphone" in name else 3.5)):
        problems.append("lost the recording")
    if room and room["echo_outcome"] != OUTCOMES.get(name, "Some(Ok(()))"):
        problems.append("reported the wrong outcome")
    if name == "every output unplugged" and value("HELPERS_BEFORE_STOP") != 0:
        problems.append("kept a useless helper running")
    line = (f"{name:44} nodes during {value('DURING')}, after {value('NODES')}; helpers after {value('HELPERS')}; "
            f"kept {'-' if kept is None else f'{kept:.1f} s'}; {room.get('termination') if room else ''} "
            f"{room.get('echo_outcome', '') if room else ''}")
    return line, problems, text


def main():
    binary, echo, near = sys.argv[1:]
    binary = str(pathlib.Path(binary).resolve())
    failed = False
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for line, problems, text in pool.map(lambda name: run(binary, echo, near, name), CASES):
            print(line + (f"  FAILED: {', '.join(problems)}" if problems else ""))
            if problems:
                failed = True
                print("    " + "\n    ".join(text.splitlines()[-12:]))
    sys.exit(failed)


main()
