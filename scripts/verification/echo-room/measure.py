#!/usr/bin/env python3
"""Measures the echo left in a dictation, with echo cancellation off and on.

Usage: measure.py TEST_BINARY ECHO.wav NEAR.wav OUT_DIR [--runs N]

TEST_BINARY is the one `cargo test --lib --no-run` prints. Each case records in
its own private room (see room.sh), so no real device is used. Recordings are
kept in OUT_DIR as 16 kHz mono f32 files. Fails if a microphone was not heard,
if the echo is still there, or if the voice over it is not.
"""
import array
import concurrent.futures
import json
import math
import os
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
RATE = 16_000
WINDOWS = [(0.0, 0.5), (0.5, 1.0), (1.0, 2.0), (2.0, 4.0), (4.0, 6.0)]

INSIDE = r"""
[ "$ROOM_ECHO" = 0 ] || pw-cat -p --target room_speakers "$VERENU_ROOM/echo.wav" & music=$!
sleep 1
export VERENU_ROOM_READY="$VERENU_ROOM/ready"
"$ROOM_TEST" --ignored --exact media::audio::tests::private_room_dictation --nocapture & test=$!
if [ "$ROOM_NEAR" = 1 ]; then
  while [ ! -e "$VERENU_ROOM_READY" ] && kill -0 $test 2>/dev/null; do sleep .01; done
  pw-cat -p --target room_air "$VERENU_ROOM/near.wav" & talk=$!
fi
status=0; wait $test || status=$?
kill $music ${talk:-} 2>/dev/null || true
echo "LEFTOVER $(pw-dump | grep -c 'verenu\.' || true)"
exit $status
"""


def record(binary, echo, near, out, mic, cancel, playing, talking, run):
    name = f"{mic}-{'on' if cancel else 'off'}-{'echo' if playing else 'quiet'}{'-speech' if talking else ''}-{run}"
    path = out / f"{name}.f32"
    env = dict(
        os.environ,
        ROOM_TEST=str(binary),
        ROOM_ECHO=str(int(playing)),
        ROOM_NEAR=str(int(talking)),
        ROOM_DEFAULT_MIC="room_mic" if mic == "default" else "decoy_mic",
        VERENU_ROOM_DEVICE="" if mic == "default" else "room_named_mic",
        VERENU_ROOM_ECHO_CANCELLATION="1" if cancel else "",
        VERENU_ROOM_SECONDS="6",
        VERENU_ROOM_OUT=str(path),
    )
    result = subprocess.run(
        ["sh", str(HERE / "room.sh"), echo, near, "sh", "-c", INSIDE],
        env=env, capture_output=True, text=True, timeout=90,
    )
    (out / f"{name}.log").write_text(result.stdout + result.stderr)
    if result.returncode:
        raise SystemExit(f"{name} failed:\n{result.stdout}{result.stderr}")
    lines = result.stdout.splitlines()
    info = json.loads(next(l for l in lines if "ROOM {" in l).split("ROOM ", 1)[1])
    info["leftover_nodes"] = int(next(l for l in lines if l.startswith("LEFTOVER")).split()[1])
    samples = array.array("f", path.read_bytes())
    info["level_dbfs"] = [level(samples[int(a * RATE) : int(b * RATE)]) for a, b in WINDOWS]
    return name, info


def level(samples):
    if not samples:
        return float("nan")
    return round(20 * math.log10(max(1e-6, math.sqrt(sum(s * s for s in samples) / len(samples)))), 1)


def check(results, runs):
    problems = []
    for run in range(runs):
        for mic in ("default", "named"):
            of = lambda case: results[f"{mic}-{case}-{run}"]["level_dbfs"]
            off, on = of("off-echo"), of("on-echo")
            if off[2] < -40:
                problems.append(f"{mic} {run}: the microphone did not hear the speakers")
            # Later windows can hold a short burst when a busy computer drops audio.
            if any(off[at] - on[at] < 20 for at in (1, 2)):
                problems.append(f"{mic} {run}: the echo is still there")
            if any(abs(of("on-echo-speech")[at] - of("off-quiet-speech")[at]) > 3 for at in range(4)):
                problems.append(f"{mic} {run}: the voice over the echo changed")
    problems += [f"{name}: left a node" for name, info in results.items() if info["leftover_nodes"]]
    return problems


def main():
    args = sys.argv[1:]
    runs = 1
    if "--runs" in args:
        at = args.index("--runs")
        runs = int(args[at + 1])
        del args[at : at + 2]
    binary, echo, near, out = args
    out = pathlib.Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    cases = [
        (mic, cancel, playing, talking, run)
        for run in range(runs)
        for mic in ("default", "named")
        for cancel in (False, True)
        for playing, talking in ((True, False), (True, True), (False, True))
    ]
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        jobs = [pool.submit(record, pathlib.Path(binary).resolve(), echo, near, out, *case) for case in cases]
        results = dict(job.result() for job in jobs)
    (out / "results.json").write_text(json.dumps(results, indent=1))
    print("recording level in dBFS by window:", " ".join(f"{a}-{b}s" for a, b in WINDOWS))
    for name, info in results.items():
        print(f"{name:28} {' '.join(f'{v:6.1f}' for v in info['level_dbfs'])}  start {info['start_ms']:4} ms"
              f"  first audio {info['first_audio_ms']:4} ms  stop {info['stop_ms']:4} ms  leftover {info['leftover_nodes']}")
    problems = check(results, runs)
    print("\n".join(f"FAILED {problem}" for problem in problems) or "passed")
    sys.exit(bool(problems))


main()
