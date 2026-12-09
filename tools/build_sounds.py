"""Build Lyfe Music's recorded instruments into assets/sounds/<id>/ (instrument.json + OGG files).

Sources (both public domain, CC0 1.0, by Versilian Studios / Sam Gossner and contributors):
  - VCSL, the Versilian Community Sample Library: https://github.com/sgossner/VCSL
  - VSCO 2 Community Edition: https://github.com/sgossner/VSCO-2-CE

For each instrument this downloads only the notes it keeps (cached in target/sound-cache/), finds
each recording's real pitch and loudness (file names disagree on octave numbering), keeps up to a
few velocity layers, trims silence, shortens long tails with a fade, gives sustained instruments a
seamless crossfaded loop, and writes 44.1 kHz Ogg Vorbis. The output is deterministic, so the
generated folder is not committed: run this before packaging.

    python tools/build_sounds.py            (all instruments)
    python tools/build_sounds.py cello harp (only these)

Needs: pip install soundfile numpy scipy
"""

from __future__ import annotations

import json
import re
import sys
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "sounds"
CACHE = ROOT / "target" / "sound-cache"
SR = 44100

REPOS = {"vcsl": "sgossner/VCSL", "vsco": "sgossner/VSCO-2-CE"}

# id, name, category, repo, folder, include regex, exclude regex, options
#   stereo: keep two channels; secs: longest kept length; loop: sustained (crossfaded loop);
#   step: keep every Nth recorded note; layers: most velocity layers; release: ms after note-off;
#   one_shot: ignore note-off (rings out); character: extra processing in the player.
INSTRUMENTS = [
    # Keys
    ("grand_piano", "Grand Piano", "Keys", "vcsl", "Chordophones/Zithers/Grand Piano, Steinway B/NoSus/", r"Close_", None,
     dict(stereo=True, secs=9.0, step=1, layers=3, release=260)),
    ("upright_piano", "Upright Piano", "Keys", "vcsl", "Chordophones/Zithers/Upright Piano, Yamaha/Sustains/", None, None,
     dict(stereo=True, secs=7.0, step=1, layers=3, release=220)),
    ("lofi_piano", "Lofi Piano", "Keys", "vcsl", "Chordophones/Zithers/Upright Piano, Yamaha/Sustains/", None, None,
     dict(stereo=False, secs=6.0, step=1, layers=2, release=300, character="lofi")),
    ("electric_piano", "Electric Piano", "Keys", "vcsl", "Electrophones/TX81Z/FM Piano/", None, None,
     dict(stereo=False, secs=6.0, step=1, layers=3, release=300)),
    ("harpsichord", "Harpsichord", "Keys", "vcsl", "Chordophones/Zithers/Harpsichord, Italian/Sustains/", None, None,
     dict(stereo=False, secs=5.0, step=1, layers=1, release=120)),
    ("pipe_organ", "Pipe Organ", "Keys", "vcsl", "Aerophones/Edge-blown Aerophones/Pipe Organ/Loud/", None, None,
     dict(stereo=True, secs=4.0, loop=True, step=1, layers=1, release=450)),
    ("clavinet", "Clavinet", "Keys", "vcsl", "Electrophones/TX81Z/Clavisynth/", None, None,
     dict(stereo=False, secs=3.0, step=1, layers=3, release=120)),
    # Strings
    ("violin", "Violin", "Strings", "vsco", "Strings/Solo Violin/Arco Vib/", None, None,
     dict(stereo=False, secs=4.0, loop=True, step=1, layers=2, release=280)),
    ("violins", "Violin Section", "Strings", "vsco", "Strings/Violin Section/susVib/", None, None,
     dict(stereo=True, secs=4.0, loop=True, step=1, layers=2, release=350)),
    ("viola", "Viola Section", "Strings", "vsco", "Strings/Viola Section/susvib/", None, None,
     dict(stereo=True, secs=4.0, loop=True, step=1, layers=2, release=350)),
    ("cello", "Cello Section", "Strings", "vsco", "Strings/Cello Section/susvib/", None, None,
     dict(stereo=True, secs=4.0, loop=True, step=1, layers=2, release=350)),
    ("double_bass", "Double Bass", "Strings", "vsco", "Strings/Solo Contrabass/SusVib/", r"_rr1", None,
     dict(stereo=False, secs=4.0, loop=True, step=1, layers=2, release=300)),
    ("pizzicato", "Pizzicato Strings", "Strings", "vsco", "Strings/Violin Section/Pizz/", r"_rr1", None,
     dict(stereo=True, secs=2.5, step=1, layers=2, release=200, one_shot=True)),
    ("harp", "Harp", "Strings", "vcsl", "Chordophones/Composite Chordophones/Concert Harp/", None, None,
     dict(stereo=False, secs=6.0, step=1, layers=2, release=600, one_shot=True)),
    # Brass
    ("trumpet", "Trumpet", "Brass", "vsco", "Brass/Trumpet/sus/", r"_rr1", None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=180)),
    ("french_horn", "French Horn", "Brass", "vsco", "Brass/F Horn/sus/", None, None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=250)),
    ("trombone", "Trombone", "Brass", "vsco", "Brass/Tenor Trombone/sus/", None, None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=200)),
    ("tuba", "Tuba", "Brass", "vsco", "Brass/Tuba/sus/", r"_rr1", None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=200)),
    # Woodwinds
    ("flute", "Flute", "Woodwinds", "vsco", "Woodwinds/Flute/susvib/", None, None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=1, release=200)),
    ("clarinet", "Clarinet", "Woodwinds", "vsco", "Woodwinds/Clarinet/susLong/", r"_rr1", None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=180)),
    ("oboe", "Oboe", "Woodwinds", "vsco", "Woodwinds/Oboe/Vib/", None, None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=180)),
    ("bassoon", "Bassoon", "Woodwinds", "vsco", "Woodwinds/Bassoon/sus/", None, None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=2, release=180)),
    ("tenor_sax", "Tenor Sax", "Woodwinds", "vcsl", "Aerophones/Reed Aerophones/Tenor Saxophone/Vibrato/", None, None,
     dict(stereo=False, secs=3.5, loop=True, step=1, layers=1, release=180)),
    ("harmonica", "Harmonica", "Woodwinds", "vcsl", "Aerophones/Free Aerophones/Harmonica-Hohner-Special20-C/Sustains/Normal/", None, None,
     dict(stereo=False, secs=3.0, loop=True, step=1, layers=1, release=150)),
    ("recorder", "Recorder", "Woodwinds", "vcsl", "Aerophones/Edge-blown Aerophones/Baroque Alto Recorder/Sustain/", None, None,
     dict(stereo=False, secs=3.0, loop=True, step=1, layers=1, release=150)),
    # Mallets and bells
    ("marimba", "Marimba", "Mallets", "vcsl", "Idiophones/Struck Idiophones/Marimba/", None, None,
     dict(stereo=False, secs=3.0, step=1, layers=3, release=400, one_shot=True)),
    ("vibraphone", "Vibraphone", "Mallets", "vcsl", "Idiophones/Struck Idiophones/Vibraphone/Soft Mallets/", None, None,
     dict(stereo=False, secs=6.0, step=1, layers=2, release=500)),
    ("xylophone", "Xylophone", "Mallets", "vcsl", "Idiophones/Struck Idiophones/Xylophone/Medium Mallets/", None, None,
     dict(stereo=False, secs=2.0, step=1, layers=2, release=300, one_shot=True)),
    ("glockenspiel", "Glockenspiel", "Mallets", "vcsl", "Idiophones/Struck Idiophones/Glockenspiel/", None, None,
     dict(stereo=False, secs=3.5, step=1, layers=2, release=600, one_shot=True)),
    ("tubular_bells", "Tubular Bells", "Mallets", "vcsl", "Idiophones/Struck Idiophones/Tubular Bells 2/", None, None,
     dict(stereo=False, secs=7.0, step=1, layers=2, release=800, one_shot=True)),
    ("kalimba", "Kalimba", "Mallets", "vcsl", "Idiophones/Plucked Idiophones/Kalimba, Tanzania/", None, None,
     dict(stereo=False, secs=3.0, step=1, layers=1, release=400, one_shot=True, retune=True)),
    ("dulcimer", "Dulcimer", "Plucked", "vcsl", "Chordophones/Composite Chordophones/Strumstick/Finger/", None, None,
     dict(stereo=False, secs=4.0, step=1, layers=2, release=300, one_shot=True)),
]

# The acoustic drum kit: General MIDI notes -> (repo, folder, file regex, root offset). Several files
# for one note become velocity layers and round robins.
KIT = [
    (36, "vcsl", "Membranophones/Struck Membranophones/Bass Drum 1/", r"_hit_", 0),
    (38, "vcsl", "Membranophones/Struck Membranophones/Snare Drum, Modern 1/", r"_HitNS_", 0),
    (37, "vcsl", "Membranophones/Struck Membranophones/Tom 1/", r"rimS_", 0),
    (39, "vcsl", "Idiophones/Struck Idiophones/Claps/", r"Clap_rr[1-3]", 0),
    (42, "vcsl", "Idiophones/Struck Idiophones/Hi-Hat Cymbal/", r"HitC_", 0),
    (44, "vcsl", "Idiophones/Struck Idiophones/Hi-Hat Cymbal/", r"HiHat_Close_", 0),
    (46, "vcsl", "Idiophones/Struck Idiophones/Hi-Hat Cymbal/", r"HitO_", 0),
    (41, "vcsl", "Membranophones/Struck Membranophones/Tom 2/", r"Stick/.*HitS_v[34]_rr1", -5),
    (43, "vcsl", "Membranophones/Struck Membranophones/Tom 2/", r"Stick/.*HitS_v[34]_rr1", -2),
    (45, "vcsl", "Membranophones/Struck Membranophones/Tom 2/", r"Stick/.*HitS_v[34]_rr1", 0),
    (47, "vcsl", "Membranophones/Struck Membranophones/Tom 1/", r"Stick/.*HitS_v[34]_rr1", -2),
    (48, "vcsl", "Membranophones/Struck Membranophones/Tom 1/", r"Stick/.*HitS_v[34]_rr1", 0),
    (50, "vcsl", "Membranophones/Struck Membranophones/Tom 1/", r"Stick/.*HitS_v[34]_rr1", 3),
    (49, "vcsl", "Idiophones/Struck Idiophones/Clash Cymbals 1/", r"crash1_(mf1|ff2)", 0),
    (57, "vcsl", "Idiophones/Struck Idiophones/Clash Cymbals 1/", r"crash1_(mp1|ff3)", 0),
    (51, "vcsl", "Idiophones/Struck Idiophones/Suspended Cymbal 2/", r"hit_stick_(mp|mf)1", 0),
    (53, "vcsl", "Idiophones/Struck Idiophones/Suspended Cymbal 2/", r"hit_bell_(p|f)1", 0),
    (54, "vcsl", "Idiophones/Struck Idiophones/Tambourine 1/", r"_Hit_", 0),
    (56, "vcsl", "Idiophones/Struck Idiophones/Cowbells/", r"Cowbell1_Hit_v[24]_rr1", 0),
    (60, "vcsl", "Membranophones/Struck Membranophones/Bongos/", r"BongoH_Hit1_v[12]_rr1", 0),
    (61, "vcsl", "Membranophones/Struck Membranophones/Bongos/", r"BongoL_Hit1_v[12]_rr1", 0),
    (62, "vcsl", "Membranophones/Struck Membranophones/Conga/", r"Conga_HitFM_v[12]_rr1", 0),
    (63, "vcsl", "Membranophones/Struck Membranophones/Conga/", r"Quinto_HitN_v[23]_rr1", 0),
    (64, "vcsl", "Membranophones/Struck Membranophones/Conga/", r"Tumba_HitN_v[34]_rr1", 0),
    (70, "vcsl", "Idiophones/Struck Idiophones/Shaker, Small/", r"Down_rr[12]", 0),
    (75, "vcsl", "Idiophones/Struck Idiophones/Claves/", r"Claves1_Hit_v[23]_rr1", 0),
    (76, "vcsl", "Idiophones/Struck Idiophones/Woodblock/", r"wood_click3_vl[12]", 0),
]

NOTE_RE = re.compile(r"(?:^|[_\s-])([A-G])(#|b)?(-?\d)(?=$|[_\s.-])")
PC = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}


def tree(repo: str) -> list[tuple[str, int]]:
    cache = CACHE / f"{repo}-tree.json"
    if not cache.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        url = f"https://api.github.com/repos/{REPOS[repo]}/git/trees/master?recursive=1"
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "lyfe-music-build"})) as r:
            cache.write_bytes(r.read())
    data = json.loads(cache.read_text())
    return [(e["path"], e.get("size", 0)) for e in data["tree"] if e["type"] == "blob"]


def fetch(repo: str, path: str) -> Path:
    local = CACHE / repo / path
    if not local.exists():
        local.parent.mkdir(parents=True, exist_ok=True)
        url = f"https://raw.githubusercontent.com/{REPOS[repo]}/master/{urllib.parse.quote(path)}"
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "lyfe-music-build"})) as r:
            data = r.read()
        tmp = local.with_suffix(".part")
        tmp.write_bytes(data)
        tmp.replace(local)
    return local


def named_midi(name: str) -> int | None:
    hits = NOTE_RE.findall(Path(name).stem)
    if not hits:
        return None
    letter, acc, octave = hits[-1]
    pc = PC[letter] + (1 if acc == "#" else -1 if acc == "b" else 0)
    return (int(octave) + 1) * 12 + pc


def rr_index(name: str) -> int:
    m = re.search(r"rr(\d+)|_(\d+)\.wav$|var(\d+)", name)
    return int(next(g for g in m.groups() if g)) if m else 1


def load(path: Path, stereo: bool) -> np.ndarray:
    data, sr = sf.read(path, dtype="float32", always_2d=True)
    if stereo:
        data = data[:, :2] if data.shape[1] >= 2 else np.repeat(data, 2, axis=1)
    else:
        data = data.mean(axis=1, keepdims=True)
    if sr != SR:
        g = np.gcd(int(sr), SR)
        data = resample_poly(data, SR // g, int(sr) // g, axis=0).astype("float32")
    return data


def f0(x: np.ndarray) -> float | None:
    """The fundamental of a steady stretch of `x` (mono), by normalised autocorrelation."""
    mono = x.mean(axis=1)
    start = min(int(0.12 * SR), max(0, len(mono) - 8192))
    seg = mono[start : start + 8192]
    if len(seg) < 4096 or np.max(np.abs(seg)) < 1e-4:
        return None
    seg = seg - seg.mean()
    n = len(seg)
    spec = np.fft.rfft(seg, 2 * n)
    ac = np.fft.irfft(spec * np.conj(spec))[:n]
    ac /= ac[0] + 1e-12
    lo, hi = int(SR / 2000), int(SR / 25)
    region = ac[lo:hi]
    if len(region) < 3:
        return None
    best = np.max(region)
    if best < 0.3:
        return None
    lag = lo + int(np.argmax(region >= best * 0.85))
    while lag + 1 < hi and ac[lag + 1] > ac[lag]:
        lag += 1
    return SR / lag


def loudness(x: np.ndarray) -> float:
    mono = np.abs(x).mean(axis=1)
    win = mono[: int(0.4 * SR)]
    return float(np.sqrt(np.mean(win**2))) if len(win) else 0.0


def trim(x: np.ndarray) -> np.ndarray:
    level = np.abs(x).max(axis=1)
    peak = level.max() or 1.0
    above = np.nonzero(level > peak * 10 ** (-48 / 20))[0]
    if not len(above):
        return x
    start = max(0, above[0] - int(0.002 * SR))
    end = min(len(x), above[-1] + int(0.05 * SR))
    return x[start:end]


def fade_cap(x: np.ndarray, secs: float) -> np.ndarray:
    n = min(len(x), int(secs * SR))
    x = x[:n].copy()
    fade = min(n // 3, int(0.6 * SR))
    if fade > 0:
        x[-fade:] *= np.linspace(1.0, 0.0, fade, dtype="float32")[:, None] ** 2
    return x


def make_loop(x: np.ndarray, secs: float, hz: float | None) -> tuple[np.ndarray, int, int]:
    """Cut `x` at a loop end inside its steady part and crossfade so the jump back is seamless."""
    n = min(len(x), int(secs * SR))
    end = int(n * 0.92)
    period = SR / hz if hz else SR / 200
    length = max(int(0.35 * SR), int(round(int(0.5 * SR / period) * period)))
    start = max(int(0.3 * n), end - length)
    if start <= int(0.15 * n) or end - start < int(0.08 * SR):
        return fade_cap(x, secs), 0, 0
    xf = min(int(0.12 * SR), (end - start) // 2, start)
    y = x[:end].copy()
    a = np.linspace(0.0, 1.0, xf, dtype="float32")[:, None]
    # Equal-power crossfade of the loop's tail into the audio just before the loop start.
    y[end - xf : end] = y[end - xf : end] * np.sqrt(1 - a) + x[start - xf : start] * np.sqrt(a)
    return y, start, end


def detune_cents(x: np.ndarray, root: int) -> float:
    """How far the recording sits from its note, in cents: the strongest peak within 80 cents of
    the note's pitch in the first second (for instruments not tuned to A440)."""
    mono = x.mean(axis=1) if x.ndim > 1 else x
    n = 1 << 15
    seg = mono[:n]
    seg = np.pad(seg, (0, n - len(seg))) * np.hanning(n)
    spec = np.abs(np.fft.rfft(seg))
    freqs = np.fft.rfftfreq(n, 1 / SR)
    want = 440.0 * 2 ** ((root - 69) / 12)
    band = (freqs > want * 2 ** (-80 / 1200)) & (freqs < want * 2 ** (80 / 1200))
    if not band.any():
        return 0.0
    hz = freqs[band][spec[band].argmax()]
    return float(1200 * np.log2(hz / want))


def write(path: Path, x: np.ndarray) -> None:
    sf.write(path, np.clip(x, -1, 1), SR, format="OGG", subtype="VORBIS", compression_level=0.45)


def octave_shift(samples: list[tuple[int, np.ndarray]]) -> int:
    """How far file names are from the real pitch, in whole octaves (libraries number octaves differently)."""
    diffs = []
    for named, x in samples:
        hz = f0(x)
        if hz:
            detected = 69 + 12 * np.log2(hz / 440.0)
            diffs.append(round((detected - named) / 12) * 12)
    if not diffs:
        return 0
    vals, counts = np.unique(diffs, return_counts=True)
    return int(vals[np.argmax(counts)])


def key_ranges(roots: list[int]) -> list[tuple[int, int]]:
    out = []
    for i, r in enumerate(roots):
        lo = 0 if i == 0 else (roots[i - 1] + r) // 2 + 1
        hi = 127 if i == len(roots) - 1 else (r + roots[i + 1]) // 2
        out.append((lo, hi))
    return out


def vel_ranges(n: int) -> list[tuple[int, int]]:
    edges = [1 + round(i * 127 / n) for i in range(n + 1)]
    return [(edges[i], edges[i + 1] - 1 if i < n - 1 else 127) for i in range(n)]


def build_instrument(spec) -> dict:
    iid, name, category, repo, folder, include, exclude, opt = spec
    files = [p for p, _ in tree(repo) if p.startswith(folder) and p.lower().endswith(".wav")]
    if include:
        files = [p for p in files if re.search(include, p)]
    if exclude:
        files = [p for p in files if not re.search(exclude, p)]
    by_note: dict[int, list[str]] = {}
    for p in files:
        m = named_midi(Path(p).name)
        if m is not None:
            by_note.setdefault(m, []).append(p)
    notes = sorted(by_note)[:: opt.get("step", 1)]
    # One round robin per velocity variant keeps the download and the package small.
    picks = {}
    for n in notes:
        best: dict[str, str] = {}
        for p in by_note[n]:
            key = re.sub(r"rr\d+|_\d+\.wav$|var\d+", "", Path(p).name)
            if key not in best or rr_index(p) < rr_index(best[key]):
                best[key] = p
        picks[n] = sorted(best.values())
    with ThreadPoolExecutor(8) as pool:
        paths = {p: pool.submit(fetch, repo, p) for ps in picks.values() for p in ps}
        local = {p: f.result() for p, f in paths.items()}

    stereo = opt.get("stereo", False)
    audio = {p: trim(load(local[p], stereo)) for ps in picks.values() for p in ps}
    shift = octave_shift([(n, audio[ps[0]]) for n, ps in picks.items()][:: max(1, len(picks) // 8)])

    dest = OUT / iid
    dest.mkdir(parents=True, exist_ok=True)
    for old in dest.glob("*.ogg"):
        old.unlink()
    roots = [n + shift for n in notes]
    zones = []
    peak = max(float(np.abs(a).max()) for a in audio.values()) or 1.0
    for (lo, hi), n, root in zip(key_ranges(roots), notes, roots):
        layers = sorted(picks[n], key=lambda p: loudness(audio[p]))
        want = opt.get("layers", 1)
        if len(layers) > want:
            idx = np.linspace(0, len(layers) - 1, want).round().astype(int)
            layers = [layers[i] for i in idx]
        for (vlo, vhi), p in zip(vel_ranges(len(layers)), layers):
            x = audio[p] / peak * 0.89
            ls = le = 0
            if opt.get("loop"):
                x, ls, le = make_loop(x, opt["secs"], f0(x))
            else:
                x = fade_cap(x, opt["secs"])
            fname = f"{root:03d}_{vlo:03d}.ogg"
            write(dest / fname, x)
            zone = {"file": fname, "root": root, "lo": lo, "hi": hi, "vlo": vlo, "vhi": vhi}
            if opt.get("retune"):
                zone["tune"] = round(-detune_cents(x, root), 1)
            if le:
                zone.update(loop_start=ls, loop_end=le)
            zones.append(zone)
    return {
        "name": name,
        "category": category,
        "release_ms": opt.get("release", 250),
        "one_shot": opt.get("one_shot", False),
        "character": opt.get("character", ""),
        "zones": zones,
    }


def build_kit() -> dict:
    dest = OUT / "drum_kit"
    dest.mkdir(parents=True, exist_ok=True)
    for old in dest.glob("*.ogg"):
        old.unlink()
    zones = []
    raw = []
    for note, repo, folder, pattern, offset in KIT:
        files = sorted(p for p, _ in tree(repo) if p.startswith(folder) and p.lower().endswith(".wav") and re.search(pattern, p))
        if not files:
            print(f"  drum kit: nothing for note {note} ({pattern})")
            continue
        with ThreadPoolExecutor(8) as pool:
            local = list(pool.map(lambda p: fetch(repo, p), files))
        xs = [fade_cap(trim(load(f, True)), 3.0) for f in local]
        raw.append((note, offset, xs))
    peak = max(float(np.abs(x).max()) for _, _, xs in raw for x in xs) or 1.0
    for note, offset, xs in raw:
        # Softest to loudest become velocity layers; recordings at about the same level take turns.
        xs = sorted(xs, key=loudness)
        groups: list[list[np.ndarray]] = []
        for x in xs:
            if groups and loudness(x) < loudness(groups[-1][0]) * 1.25:
                groups[-1].append(x)
            else:
                groups.append([x])
        groups = groups[-3:]
        for (vlo, vhi), group in zip(vel_ranges(len(groups)), groups):
            for rr, x in enumerate(group[:2]):
                fname = f"{note:03d}_{vlo:03d}_{rr}.ogg"
                write(dest / fname, x / peak * 0.95)
                zones.append({"file": fname, "root": note - offset, "lo": note, "hi": note, "vlo": vlo, "vhi": vhi})
    return {"name": "Acoustic Drum Kit", "category": "Drums", "release_ms": 2000, "one_shot": True, "character": "", "zones": zones}


def main(only: list[str]) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    index = json.loads((OUT / "index.json").read_text()) if (OUT / "index.json").exists() else {}
    for spec in INSTRUMENTS:
        if only and spec[0] not in only:
            continue
        print(f"{spec[1]}...", flush=True)
        manifest = build_instrument(spec)
        (OUT / spec[0] / "instrument.json").write_text(json.dumps(manifest, indent=1))
        index[spec[0]] = {"name": spec[1], "category": spec[2]}
        size = sum(f.stat().st_size for f in (OUT / spec[0]).glob("*.ogg"))
        print(f"  {len(manifest['zones'])} zones, {size / 1e6:.1f} MB")
    if not only or "drum_kit" in only:
        print("Acoustic Drum Kit...", flush=True)
        manifest = build_kit()
        (OUT / "drum_kit" / "instrument.json").write_text(json.dumps(manifest, indent=1))
        index["drum_kit"] = {"name": manifest["name"], "category": "Drums"}
        size = sum(f.stat().st_size for f in (OUT / "drum_kit").glob("*.ogg"))
        print(f"  {len(manifest['zones'])} zones, {size / 1e6:.1f} MB")
    (OUT / "index.json").write_text(json.dumps(index, indent=1))
    (OUT / "LICENSE.txt").write_text(
        "The recorded instruments in this folder come from the Versilian Community Sample Library (VCSL)\n"
        "and VSCO 2 Community Edition by Versilian Studios (Sam Gossner) and contributors, released under\n"
        "CC0 1.0 Universal (public domain): https://creativecommons.org/publicdomain/zero/1.0/\n"
        "https://github.com/sgossner/VCSL  https://github.com/sgossner/VSCO-2-CE\n"
        "They were trimmed, looped and converted to Ogg Vorbis for Lyfe Music.\n"
    )
    total = sum(f.stat().st_size for f in OUT.rglob("*.ogg"))
    print(f"total {total / 1e6:.1f} MB")


if __name__ == "__main__":
    main(sys.argv[1:])
