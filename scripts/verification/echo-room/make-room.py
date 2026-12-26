#!/usr/bin/env python3
"""Write the room's impulse responses and test signals. Standard library only.

Usage: make-room.py OUT_DIR ECHO_SPEECH.wav [NEAR_SPEECH.wav]
"""
import math
import random
import struct
import sys
import wave

RATE = 48_000


def read_mono(path):
    with wave.open(path) as wav:
        assert wav.getsampwidth() == 2, f"{path} must be 16-bit"
        count, channels, rate = wav.getnframes(), wav.getnchannels(), wav.getframerate()
        raw = struct.unpack(f"<{count * channels}h", wav.readframes(count))
    mono = [sum(raw[i : i + channels]) / channels / 32768 for i in range(0, len(raw), channels)]
    out = []
    for i in range(int(len(mono) * RATE / rate) - 4):
        position = i * rate / RATE
        low = int(position)
        high = min(low + 1, len(mono) - 1)
        out.append(mono[low] + (mono[high] - mono[low]) * (position - low))
    return out


def write(path, channels):
    frames = min(map(len, channels))
    with wave.open(path, "wb") as wav:
        wav.setnchannels(len(channels))
        wav.setsampwidth(2)
        wav.setframerate(RATE)
        flat = (max(-1.0, min(1.0, c[i])) for i in range(frames) for c in channels)
        wav.writeframes(b"".join(struct.pack("<h", int(v * 32767)) for v in flat))


def scaled(samples, target_dbfs):
    active = [s for s in samples if abs(s) > 0.003] or [1.0]
    rms = math.sqrt(sum(s * s for s in active) / len(active))
    gain = 10 ** (target_dbfs / 20) / rms
    return [s * gain for s in samples]


def impulse(seed, direct_ms, direct_gain, tail_gain, decay_ms):
    """A direct path, then an exponentially decaying reverberant tail."""
    noise = random.Random(seed)
    direct = int(RATE * direct_ms / 1000)
    samples = [0.0] * (direct + int(RATE * 0.25))
    samples[direct] = direct_gain
    previous = 0.0
    for i in range(direct + 48, len(samples)):
        previous = 0.6 * previous + 0.4 * noise.gauss(0, 1)
        samples[i] = previous * tail_gain * math.exp(-(i - direct) / (RATE * decay_ms / 1000))
    return samples


def main():
    out, echo_path = sys.argv[1], sys.argv[2]
    # Different paths for each speaker, as with a mic placed off centre.
    write(f"{out}/ir-left.wav", [impulse(1, 4.0, 0.06, 0.005, 40)])
    write(f"{out}/ir-right.wav", [impulse(2, 5.5, 0.04, 0.005, 45)])
    echo = scaled(read_mono(echo_path), -17)
    # A steady start, so the first dictated words always have echo under them.
    while abs(echo[0]) < 0.01:
        echo.pop(0)
    loop = (echo * (1 + int(30 * RATE / len(echo))))[: 30 * RATE]
    write(f"{out}/echo.wav", [[s * 0.9 for s in loop], loop])
    if len(sys.argv) > 3:
        near = scaled(read_mono(sys.argv[3]), -24)
        write(f"{out}/near.wav", [near])


main()
