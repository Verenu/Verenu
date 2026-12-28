#!/usr/bin/env python3
"""Builds the clips that score the pill's voice bars, from public speech and noise.

Speech is Mini LibriSpeech dev-clean-2 (CC BY 4.0, openslr.org/31). Noise is from
MS-SNSD (github.com/microsoft/MS-SNSD). Both are downloaded into a cache and never
enter the repository. The held-out set uses other speakers and other noises, so a
change that only fits the tuning clips shows up as a worse held-out score.

Each clip has a truth file: when speech is present and how loud it is, taken from
the clean voice before level, room, and noise are applied.
"""
import argparse
import json
import subprocess
import tarfile
import urllib.request
from pathlib import Path

import numpy as np
from scipy import signal
from scipy.io import wavfile

RATE = 48_000
SPEECH = ['https://www.openslr.org/resources/31/dev-clean-2.tar.gz',
          'https://openslr.elda.org/resources/31/dev-clean-2.tar.gz']
NOISE = 'https://raw.githubusercontent.com/microsoft/MS-SNSD/master/'
SETS = {
    'tune': {
        'speakers': ['1272', '1988', '2412', '3000', '3752', '6241', '777', '8297'],
        'babble': 'noise_test/Babble_1', 'fan': 'noise_test/AirConditioner_2',
        'vacuum': 'noise_test/VacuumCleaner_1', 'typing': 'noise_test/Typing_1',
    },
    'held': {
        'speakers': ['1462', '174', '251', '3576', '5338', '6319', '7850', '84'],
        'babble': 'noise_train/Babble_2', 'fan': 'noise_test/CopyMachine_1',
        'vacuum': 'noise_train/WasherDryer_2', 'typing': 'noise_test/Typing_2',
    },
}
# name: speech level in dBFS, room noise in dBFS, then what else happens to it.
SPOKEN = {
    'normal': dict(level=-28, floor=-68),
    'loud': dict(level=-14, floor=-62),
    'whisper': dict(level=-50, floor=-68, whisper=True),
    'quiet': dict(level=-46, floor=-70),
    'close': dict(level=-15, floor=-66, close=True),
    'far': dict(level=-44, floor=-64, room=True),
    'low-gain': dict(level=-60, floor=-88),
    'high-gain': dict(level=-6, floor=-42),
    'babble': dict(level=-28, floor=-70, noise='babble', snr=12),
    'fan': dict(level=-30, floor=-70, noise='fan', snr=10),
    'vacuum': dict(level=-26, floor=-70, noise='vacuum', snr=6),
    'typing': dict(level=-32, floor=-68, noise='typing', snr=10),
    'fades': dict(level=-22, floor=-68, drift=-24),
    'swells': dict(level=-46, floor=-70, drift=24),
    'instant': dict(level=-30, floor=-62, lead=0.12),
    'instant-quiet': dict(level=-48, floor=-66, lead=0.12),
}
UNSPOKEN = {
    'zeros': dict(floor=None),
    'silent-room': dict(floor=-72),
    'noisy-mic': dict(floor=-46),
    'hum': dict(floor=-66, hum=-44),
    'fan-only': dict(floor=-70, noise='fan', level=-42),
    'vacuum-only': dict(floor=-70, noise='vacuum', level=-32),
    'typing-only': dict(floor=-68, noise='typing', level=-46),
    'babble-only': dict(floor=-68, noise='babble', level=-52),
    'fan-starts': dict(floor=-70, noise='fan', level=-46, starts=3.0),
}
LEAD, TAIL = 1.2, 1.0


def db(x):
    return 10 ** (x / 20)


def fetch(urls, to):
    if to.exists():
        return to
    to.parent.mkdir(parents=True, exist_ok=True)
    for url in urls:
        try:
            with urllib.request.urlopen(url, timeout=60) as response:
                data = response.read()
            if len(data) > 10_000:
                to.write_bytes(data)
                return to
        except OSError as error:
            print(f'{url}: {error}')
    raise SystemExit(f'Could not download {to.name}')


def utterances(cache, speaker):
    folder = cache / 'dl-speech/LibriSpeech/dev-clean-2' / speaker
    if not folder.exists():
        archive = fetch(SPEECH, cache / 'dl-speech/dev-clean-2.tar.gz')
        with tarfile.open(archive) as tar:
            tar.extractall(cache / 'dl-speech', filter='data')
    return sorted(folder.rglob('*.flac'))


def read(path):
    raw = subprocess.run(['ffmpeg', '-v', 'error', '-i', str(path), '-f', 'f32le', '-ac', '1', '-ar', str(RATE), '-'],
                         check=True, capture_output=True).stdout
    return np.frombuffer(raw, np.float32).astype(np.float64)


def rms(x):
    return float(np.sqrt(np.mean(x ** 2)) + 1e-12)


def pink(n, rng):
    spectrum = np.fft.rfft(rng.standard_normal(n))
    f = np.fft.rfftfreq(n, 1 / RATE)
    spectrum /= np.sqrt(np.maximum(f, 40))
    x = np.fft.irfft(spectrum, n)
    return x / rms(x)


def whispered(x, rng):
    """Replaces the voice's pitch with breath: same mouth shapes, noise instead of vocal cords."""
    low = signal.resample_poly(x, 1, 3)
    size, hop, order = 400, 160, 20
    window = np.hanning(size)
    out = np.zeros(len(low) + size)
    breath = rng.standard_normal(len(out))
    for at in range(0, len(low) - size, hop):
        frame = low[at:at + size] * window
        energy = rms(frame)
        if energy < 1e-6:
            continue
        r = np.correlate(frame, frame, 'full')[size - 1:size + order]
        r[0] *= 1.0001
        a = np.r_[1, np.linalg.solve(signal_toeplitz(r[:-1]), -r[1:])]
        voiced = signal.lfilter([1], a, breath[at:at + size]) * window
        out[at:at + size] += voiced * energy / rms(voiced)
    # Whispering has little below 500 Hz.
    out = signal.sosfilt(signal.butter(2, 450, 'high', fs=16_000, output='sos'), out[:len(low)])
    return signal.resample_poly(out, 3, 1)[:len(x)]


def signal_toeplitz(first):
    n = len(first)
    return first[np.abs(np.arange(n)[:, None] - np.arange(n)[None])]


def in_room(x, rng):
    n = int(RATE * 0.7)
    tail = rng.standard_normal(n) * np.exp(-6.9 * np.arange(n) / (RATE * 0.55))
    tail[:int(RATE * 0.004)] = 0
    tail /= np.sqrt(np.sum(tail ** 2))
    tail[0] = 0.9
    return signal.fftconvolve(x, tail)[:len(x)]


def loudness(x):
    """How loud the clean voice sounds, 0 to 1, every 10 ms. Zero where nobody speaks."""
    x = signal.sosfilt(signal.butter(2, 90, 'high', fs=RATE, output='sos'), x)
    n = RATE // 100
    frames = x[:len(x) // n * n].reshape(-1, n)
    level = 20 * np.log10(np.sqrt(np.mean(frames ** 2, axis=1)) + 1e-9)
    top = np.percentile(level[level > level.max() - 40], 95)
    return np.clip((level - (top - 32)) / 32, 0, 1)


def pick(files, rng, seconds):
    """An utterance long enough to hold a phrase, a pause, and another phrase."""
    for path in rng.permutation(files):
        x = read(path)
        if len(x) >= seconds * RATE:
            loud = loudness(x)
            start = max(0, int(np.argmax(loud > 0.35)) - 3)
            x = x[start * RATE // 100:][:int(seconds * RATE)]
            fade = RATE // 50
            x[-fade:] *= np.linspace(1, 0, fade)
            x[:RATE // 200] *= np.linspace(0, 1, RATE // 200)
            return x
    raise SystemExit('No utterance is long enough')


def build(cache, name, out):
    recipe = SETS[name]
    noises = {}
    for kind in ['babble', 'fan', 'vacuum', 'typing']:
        noises[kind] = read(fetch([NOISE + recipe[kind] + '.wav'], cache / 'dl-noise' / (Path(recipe[kind]).name + '.wav')))
    index = []

    def some_noise(kind, n, rng):
        x = noises[kind]
        x = np.tile(x, n // len(x) + 2)
        at = rng.integers(0, len(x) - n)
        x = x[at:at + n]
        return x / rms(x)

    def save(clip, audio, truth):
        audio = np.clip(audio, -1, 1)
        # Some microphones open with a moment of pure zeros.
        if len(index) % 2:
            audio[:RATE * 60 // 1000] = 0
        wavfile.write(out / f'{clip}.wav', RATE, np.round(audio * 32767).astype(np.int16))
        (out / f'{clip}.json').write_text(json.dumps(truth))
        index.append(clip)

    for c, (kind, spec) in enumerate(SPOKEN.items()):
        for take in range(3):
            rng = np.random.default_rng([ord(name[0]), c, take])
            speaker = recipe['speakers'][(c * 3 + take) % len(recipe['speakers'])]
            voice = pick(utterances(cache, speaker), rng, 6)
            lead = spec.get('lead', LEAD)
            n = int((lead + TAIL) * RATE) + len(voice)
            clean = np.zeros(n)
            start = int(lead * RATE)
            clean[start:start + len(voice)] = voice
            truth = loudness(clean)
            x = clean
            if spec.get('whisper'):
                x = whispered(x, rng)
            if spec.get('close'):
                # Closer means more bass and bursts of breath on the first sound.
                x = x + 1.4 * signal.sosfilt(signal.butter(1, 180, 'low', fs=RATE, output='sos'), x)
                puff = signal.sosfilt(signal.butter(2, 70, 'low', fs=RATE, output='sos'), rng.standard_normal(n))
                gate = np.interp(np.arange(n), np.arange(len(truth)) * RATE / 100, np.maximum(0, np.diff(truth, prepend=0)) > 0.25)
                x = x + puff / rms(puff) * gate * rms(voice) * 1.5
            if spec.get('room'):
                x = in_room(x, rng)
            x = x / rms(x[start:start + len(voice)]) * db(spec['level'] + rng.uniform(-2, 2))
            if 'drift' in spec:
                half = np.interp(np.arange(n), [start, start + len(voice) * 0.42, start + len(voice) * 0.58, n], [0, 0, 1, 1])
                x = x * db(1) ** (spec['drift'] * half)
            x = x + pink(n, rng) * db(spec['floor'])
            if 'noise' in spec:
                x = x + some_noise(spec['noise'], n, rng) * db(spec['level'] - spec['snr'])
            save(f'{kind}-{take + 1}', x, {'kind': kind, 'speaker': speaker, 'speech': True, 'loudness': [round(float(v), 3) for v in truth]})
    for c, (kind, spec) in enumerate(UNSPOKEN.items()):
        for take in range(2):
            rng = np.random.default_rng([ord(name[0]), 100 + c, take])
            n = 7 * RATE
            x = np.zeros(n)
            if spec['floor'] is not None:
                x += pink(n, rng) * db(spec['floor'])
            if 'hum' in spec:
                t = np.arange(n) / RATE
                x += sum(np.sin(2 * np.pi * 60 * k * t + rng.uniform(0, 6)) / k for k in [1, 2, 3, 5]) * db(spec['hum'])
            if 'noise' in spec:
                noise = some_noise(spec['noise'], n, rng) * db(spec['level'])
                if 'starts' in spec:
                    noise *= np.clip((np.arange(n) / RATE - spec['starts']) / 0.4, 0, 1)
                x += noise
            save(f'{kind}-{take + 1}', x, {'kind': kind, 'speech': False, 'loudness': [0.0] * (n * 100 // RATE)})
    (out / 'index.json').write_text(json.dumps(index))
    print(f'{name}: {len(index)} clips in {out}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cache', type=Path, default=Path.home() / '.cache/verenu/pill-motion')
    args = parser.parse_args()
    for which in SETS:
        folder = args.cache / 'clips' / which
        folder.mkdir(parents=True, exist_ok=True)
        build(args.cache, which, folder)
