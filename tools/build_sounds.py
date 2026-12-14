"""Build Lyfe Music's recorded instruments into assets/sounds/<id>/ (instrument.json + OGG files).

Every source is free for commercial use; SOURCES lists each library, its author and licence, and
the credits are written to assets/sounds/LICENSE.txt, which ships with the sounds.

For each instrument this downloads only the recordings it keeps (cached in target/sound-cache/) and
then, per recording:
  - starts it where the note starts, so it plays on time;
  - finds how far it is from its note in cents and how loud it sounds, and stores both as
    corrections (`tune`, `gain`), so neighbouring keys and velocity layers match: the player's
    velocity curve alone decides how loud a note is;
  - lets ringing notes ring until they are inaudible, and gives held notes a long loop (seconds,
    not a fraction of one) between two moments that sound and move alike.
Velocity layers follow the dynamics named by the library, never measured loudness (many libraries
level their files, which made the old grand piano swap its soft and hard strikes). Output is
deterministic, so the generated folder is not committed: run this before packaging.

    python tools/build_sounds.py                  (all instruments)
    python tools/build_sounds.py grand_piano harp (only these)

Needs: pip install soundfile numpy scipy
"""

from __future__ import annotations

import json
import re
import sys
import urllib.parse
import urllib.request
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

import numpy as np
import soundfile as sf

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sound_dsp as dsp  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "sounds"
CACHE = ROOT / "target" / "sound-cache"

CC0 = "CC0 1.0 (public domain), https://creativecommons.org/publicdomain/zero/1.0/"
BY3 = "CC BY 3.0, https://creativecommons.org/licenses/by/3.0/"
BY4 = "CC BY 4.0, https://creativecommons.org/licenses/by/4.0/"
MTG = "Music Technology Group, Universitat Pompeu Fabra (mapped by kinwie)"
# key: (GitHub repository, branch, title, author, licence)
SOURCES = {
    "salamander": ("sfzinstruments/SalamanderGrandPiano", "master", "Salamander Grand Piano V3", "Alexander Holm", BY3),
    "rhodes": ("sfzinstruments/jlearman.jRhodes3d", "master", "jRhodes3d", "Jeff Learman", BY4),
    "epianos": ("sfzinstruments/GregSullivan.E-Pianos", "master", "E-Pianos", "Greg Sullivan", BY3),
    "sax": ("sfzinstruments/MTG.SoloSax", "master", "MTG Solo Saxophones", MTG, BY4),
    "kawai": ("freepats/upright-piano-KW", "main", "Upright Piano KW", "Gonzalo and Roberto, FreePats project", CC0),
    "nylon": ("freepats/spanish-classical-guitar", "main", "Spanish Classical Guitar", "Roberto, FreePats project", CC0),
    "virtuosity": ("sfzinstruments/virtuosity_drums", "master", "Virtuosity Drums", "Versilian Studios and Karoryfer Samples", CC0),
    "cello": ("sfzinstruments/karoryfer-bigcat.cello", "master", "Karoryfer x bigcat cello", "Karoryfer Samples and bigcat Instruments", CC0),
    "emily": ("sfzinstruments/karoryfer.emilyguitar", "master", "Emilyguitar", "Karoryfer Samples", CC0),
    "growly": ("sfzinstruments/karoryfer.growlybass", "master", "Growlybass", "Karoryfer Samples", CC0),
    "dbass": ("sfzinstruments/dsmolken.double-bass", "master", "Double Bass", "D. Smolken", CC0),
    "vcsl": ("sgossner/VCSL", "master", "Versilian Community Sample Library (VCSL)", "Versilian Studios (Sam Gossner) and contributors", CC0),
    "vsco": ("sgossner/VSCO-2-CE", "master", "VSCO 2 Community Edition", "Versilian Studios (Sam Gossner) and contributors", CC0),
}

V2 = ["_v1", "_v2"]
V3 = ["_v1", "_v2", "_v3"]
V13 = ["_v1", "_v3"]


def ring(low: float, mid: float, top: float):
    """How long a piano-like note is kept, by key."""
    return lambda key: float(np.interp(key, [30, 60, 84, 100], [low, mid, (mid + top) / 2, top]))


# id, name, category, [(source, folder, file regex)...], options.
#   layers   dynamics from soft to loud, as regexes on the file name
#   splits   the top velocity of each layer but the last
#   extend   layers were recorded on different keys: each covers the whole keyboard by itself
#   hold     a held note: loop it. `swell` is how much of its slow swells to even out
#   secs     longest kept length, or a function of the key
#   stereo   keep two channels
#   rr       round robins kept per layer
#   release  ms to fade after the key goes up; one_shot: ignore key-ups
#   start    the share of the early peak where the note is taken to start, and `pre` the ms before it
#   tune     correct the pitch of every recording
#   stretch  tune to a piano's stretched octaves instead of exactly
#   undamped lowest key without a damper (it rings on after the key goes up)
#   octave   how many octaves the library's note names are off (found from the audio when left out)
#   cut      low-pass in Hz
#   q        Ogg quality: 0 best, 1 smallest
INSTRUMENTS = [
    # Keys
    ("grand_piano", "Grand Piano", "Keys", [("salamander", "Samples/", r"^[A-G]#?\dv(2|6|10|12|14|16)\.flac$")],
     dict(stereo=True, layers=[r"v2\.", r"v6\.", r"v10\.", r"v12\.", r"v14\.", r"v16\."], splits=[34, 52, 74, 92, 112],
          secs=ring(14, 10, 3), release=210, start=0.08, undamped=89, octave=0, special="salamander", q=0.35)),
    ("upright_piano", "Upright Piano", "Keys", [("kawai", "samples/", r"v[HL]\.flac$")],
     dict(stereo=True, layers=["vL", "vH"], splits=[72], secs=ring(11, 8, 2.5), release=240, undamped=90, octave=0, stretch=True, q=0.35)),
    ("lofi_piano", "Lofi Piano", "Keys", [("kawai", "samples/", r"vL\.flac$")],
     dict(stereo=True, secs=ring(9, 7, 2), release=340, undamped=90, octave=0, stretch=True, cut=3400.0)),
    ("electric_piano", "Electric Piano", "Keys", [("rhodes", "jRhodes3d-mono/", r"\.flac$")],
     dict(layers=[r"_5\.", r"_4\.", r"_3\.", r"_2\.", r"_1\."], splits=[42, 72, 92, 112], secs=ring(14, 12, 4), release=220, start=0.02, pre=1.0, octave=0)),
    ("wurlitzer", "Wurlitzer", "Keys", [("epianos", "Wurlitzer EP200/Samples/", r"\.flac$")],
     dict(layers=[r"pp\.", r"mp\.", r"[^f]f\.", r"ff\."], splits=[40, 75, 108], secs=10.0, release=180, start=0.02, pre=1.0, extend=True)),
    ("cp80", "Electric Grand", "Keys", [("epianos", "CP80/Samples/", r"\.flac$")],
     dict(layers=["-PP", "-MP", r"-F\.", "-FF"], splits=[40, 75, 108], secs=9.0, release=230, start=0.02, pre=1.0, extend=True, stretch=True)),
    ("pianet", "Pianet", "Keys", [("epianos", "Pianet T/Samples/", r"_(P|FF)\.flac$")],
     dict(layers=["_P", "_FF"], splits=[80], secs=9.0, release=120, start=0.02, pre=1.0, extend=True)),
    ("clavinet", "Clavinet", "Keys", [("vcsl", "Electrophones/TX81Z/Clavisynth/", None)],
     dict(layers=["_vl1", "_vl2", "_vl3"], splits=[55, 98], secs=5.0, release=80, start=0.02, pre=1.0)),
    ("harpsichord", "Harpsichord", "Keys", [("vcsl", "Chordophones/Zithers/Harpsichord, French/Sustains/", r"_rr1")],
     dict(stereo=True, secs=9.0, release=130)),
    ("pipe_organ", "Pipe Organ", "Keys", [("vcsl", "Aerophones/Edge-blown Aerophones/Pipe Organ/Loud/", None)],
     dict(stereo=True, hold=True, secs=8.0, release=700, swell=0.9)),
    # Strings
    ("violin", "Violin", "Strings", [("vsco", "Strings/Solo Violin/Arco Vib/", None)],
     dict(stereo=True, hold=True, layers=["_p", "_f"], splits=[72], secs=9.0, release=260)),
    ("violins", "Violin Section", "Strings", [("vsco", "Strings/Violin Section/susVib/", None)],
     dict(stereo=True, hold=True, layers=V2, splits=[72], secs=9.0, release=420)),
    ("viola", "Viola Section", "Strings", [("vsco", "Strings/Viola Section/susvib/", None)],
     dict(stereo=True, hold=True, layers=V2, splits=[72], secs=9.0, release=420)),
    ("solo_cello", "Solo Cello", "Strings", [("cello", "Samples/sus/", r"_d\.wav$")],
     dict(stereo=True, hold=True, layers=["_p_", "_mp_", "_mf_", "_f_"], splits=[45, 75, 105], secs=9.0, release=280)),
    ("cello", "Cello Section", "Strings", [("vsco", "Strings/Cello Section/susvib/", r"_1\.wav$")],
     dict(stereo=True, hold=True, layers=V13, splits=[72], secs=9.0, release=420)),
    ("double_bass", "Double Bass", "Strings", [("vsco", "Strings/Solo Contrabass/SusVib/", None)],
     dict(stereo=True, hold=True, layers=V13, splits=[72], secs=9.0, release=320)),
    ("pizzicato", "Pizzicato Strings", "Strings",
     [("vsco", "Strings/Cello Section/pizzT/", r"_(C1|E1|G1|B1|D2|F2)_"), ("vsco", "Strings/Violin Section/Pizz/", None)],
     dict(stereo=True, layers=V2, splits=[72], secs=3.0, rr=2, release=300, one_shot=True, start=0.08, pre=6.0)),
    ("harp", "Harp", "Strings", [("vcsl", "Chordophones/Composite Chordophones/Concert Harp/", None)],
     dict(stereo=True, layers=["_(mf|mp|p)", "_f"], splits=[88], secs=8.0, release=900, one_shot=True, start=0.06, pre=4.0)),
    # Guitars and basses
    ("nylon_guitar", "Nylon Guitar", "Guitars & Bass", [("nylon", "samples/", r"^[A-G]#?\d\.flac$")],
     dict(secs=7.0, release=160, pre=4.0)),
    ("electric_guitar", "Electric Guitar", "Guitars & Bass", [("emily", "notes/", r"_rr[12]")],
     dict(layers=["_p_", "_mp_", "_mf_", "_f_"], splits=[50, 78, 108], secs=10.0, rr=2, release=110)),
    ("bass_guitar", "Bass Guitar", "Guitars & Bass", [("growly", "sustain/", r"_(pp|p|f|ff)_rr[123]")],
     dict(layers=["_pp_", "_p_", "_f_", "_ff_"], splits=[40, 78, 110], secs=8.0, rr=3, release=90)),
    ("upright_bass", "Upright Bass", "Guitars & Bass", [("dbass", "pizz/", r"^pizz_[a-g][b#]?\d_[pmf][abc]\.wav$")],
     dict(layers=[r"_p[a-d]\.", r"_m[a-d]\.", r"_f[a-d]\."], splits=[58, 98], secs=6.0, rr=3, release=140, pre=4.0)),
    # Brass
    ("trumpet", "Trumpet", "Brass", [("vsco", "Brass/Trumpet/sus/", r"_rr1")],
     dict(stereo=True, hold=True, layers=V13, splits=[76], secs=8.0, release=170)),
    ("french_horn", "French Horn", "Brass", [("vsco", "Brass/F Horn/sus/", r"_[A-G]#?\d_v[123]_")],
     dict(stereo=True, hold=True, layers=V3, splits=[55, 96], secs=8.0, release=260)),
    ("trombone", "Trombone", "Brass", [("vsco", "Brass/Tenor Trombone/sus/", None)],
     dict(stereo=True, hold=True, layers=V3, splits=[55, 96], secs=8.0, release=200)),
    ("tuba", "Tuba", "Brass", [("vsco", "Brass/Tuba/sus/", r"_rr1")],
     dict(stereo=True, hold=True, layers=V3, splits=[55, 96], secs=8.0, release=200)),
    # Woodwinds
    ("flute", "Flute", "Woodwinds", [("vsco", "Woodwinds/Flute/susvib/", r"_1\.wav$")],
     dict(stereo=True, hold=True, secs=8.0, release=200)),
    ("clarinet", "Clarinet", "Woodwinds", [("vsco", "Woodwinds/Clarinet/susLong/", r"_rr1")],
     dict(stereo=True, hold=True, layers=V3, splits=[55, 96], secs=8.0, release=180)),
    ("oboe", "Oboe", "Woodwinds", [("vsco", "Woodwinds/Oboe/Vib/", None)],
     dict(stereo=True, hold=True, layers=V13, splits=[76], secs=8.0, release=180)),
    ("bassoon", "Bassoon", "Woodwinds", [("vsco", "Woodwinds/Bassoon/vib/", r"_1\.wav$")],
     dict(stereo=True, hold=True, layers=V2, splits=[76], secs=8.0, release=180)),
    ("alto_sax", "Alto Sax", "Woodwinds", [("sax", "alt", None)], dict(hold=True, layers=["p", "f"], splits=[72], secs=7.0, release=150, special="sax")),
    ("tenor_sax", "Tenor Sax", "Woodwinds", [("sax", "ten", None)], dict(hold=True, layers=["p", "f"], splits=[72], secs=7.0, release=150, special="sax")),
    ("harmonica", "Harmonica", "Woodwinds", [("vcsl", "Aerophones/Free Aerophones/Harmonica-Hohner-Super64/Sustains/Vib/", None)],
     dict(stereo=True, hold=True, secs=7.0, release=140)),
    ("recorder", "Recorder", "Woodwinds", [("vcsl", "Aerophones/Edge-blown Aerophones/Baroque Alto Recorder/SusVib/", None)],
     dict(stereo=True, hold=True, secs=7.0, release=150)),
    # Mallets and bells
    ("marimba", "Marimba", "Mallets", [("vcsl", "Idiophones/Struck Idiophones/Marimba/", None)],
     dict(stereo=True, layers=["_soft", "_med", "_loud"], splits=[55, 98], secs=4.0, release=500, one_shot=True, start=0.06, pre=2.0)),
    ("vibraphone", "Vibraphone", "Mallets", [("vcsl", "Idiophones/Struck Idiophones/Vibraphone/Soft Mallets/", None)],
     dict(stereo=True, layers=V2, splits=[76], secs=12.0, release=450, pre=2.0)),
    ("xylophone", "Xylophone", "Mallets", [("vcsl", "Idiophones/Struck Idiophones/Xylophone/Medium Mallets/", None)],
     dict(stereo=True, layers=["_pp", "_ff"], splits=[80], secs=3.0, release=300, one_shot=True, pre=2.0)),
    ("glockenspiel", "Glockenspiel", "Mallets", [("vcsl", "Idiophones/Struck Idiophones/Glockenspiel/", None)],
     dict(stereo=True, layers=["_soft", "_medium", "_loud"], splits=[55, 98], secs=7.0, release=600, one_shot=True, pre=2.0)),
    ("tubular_bells", "Tubular Bells", "Mallets", [("vcsl", "Idiophones/Struck Idiophones/Tubular Bells 2/", None)],
     dict(stereo=True, layers=["_v2", "_v4"], splits=[80], secs=11.0, release=800, one_shot=True, pre=2.0, tune=False)),
    ("kalimba", "Kalimba", "Mallets", [("vcsl", "Idiophones/Plucked Idiophones/Kalimba, Tanzania/", None)],
     dict(stereo=True, secs=5.0, release=400, one_shot=True, start=0.06)),
    ("dulcimer", "Dulcimer", "Plucked", [("vcsl", "Chordophones/Composite Chordophones/Strumstick/Finger/", None)],
     dict(stereo=True, layers=["_vl1", "_vl2", "_vl3"], splits=[55, 98], secs=6.0, release=300, one_shot=True)),
]

# The studio kit: (General MIDI note, piece in Virtuosity Drums, layers, takes per layer, semitones,
# loudness against the others in dB, longest secs). Its four microphones are mixed per piece.
KIT = [
    (35, "kick/{}_kick_snon", 3, 3, -1, 0.0, 2.0),
    (36, "kick/{}_kick_snon", 4, 4, 0, 0.0, 2.0),
    (38, "snare/{}_snare_center", 7, 3, 0, 0.0, 2.0),
    (40, "snare/{}_snare_rimshot", 4, 3, 0, 0.5, 2.0),
    (37, "snare/{}_snare_crossstick", 4, 3, 0, -4.0, 1.0),
    (42, "hh/{}_hh_closed", 4, 4, 0, -7.0, 1.0),
    (44, "hh/{}_hh_pedal", 3, 3, 0, -10.0, 1.0),
    (46, "hh/{}_hh_open", 4, 3, 0, -6.0, 4.0),
    (41, "ltom/{}_ltom_center", 4, 2, -5, 0.0, 3.0),
    (43, "ltom/{}_ltom_center", 4, 2, -2, 0.0, 3.0),
    (45, "ltom/{}_ltom_center", 5, 2, 0, 0.0, 3.0),
    (47, "htom/{}_htom_center", 4, 2, -3, 0.0, 3.0),
    (48, "htom/{}_htom_center", 5, 2, 0, 0.0, 3.0),
    (50, "htom/{}_htom_center", 4, 2, 3, 0.0, 3.0),
    (49, "crash/{}_crash_crash", 3, 3, 0, -2.0, 8.0),
    (57, "crash/{}_crash_crash", 3, 2, 2, -2.0, 7.0),
    (51, "ride/{}_ride_ride", 3, 4, 0, -7.0, 7.0),
    (53, "ride/{}_ride_bell", 3, 3, 0, -5.0, 6.0),
]
# How much of the overhead, room, kick and snare microphones each kind of piece gets.
MICS = {
    "kick": (0.9, 0.7, 1.0, 0.0), "snare": (1.0, 0.6, 0.25, 0.9), "hh": (1.0, 0.35, 0.0, 0.1), "ltom": (1.0, 0.6, 0.7, 0.3),
    "htom": (1.0, 0.6, 0.4, 0.4), "crash": (1.0, 0.4, 0.0, 0.0), "ride": (1.0, 0.3, 0.0, 0.0),
}
# Hand percussion for the kit, from VCSL: note, folder, file regex, loudness in dB.
HANDS = [
    (39, "Idiophones/Struck Idiophones/Claps/", r"Clap_rr[1-4]", -3.0),
    (54, "Idiophones/Struck Idiophones/Tambourine 1/", r"_Hit_", -7.0),
    (56, "Idiophones/Struck Idiophones/Cowbells/", r"Cowbell1_Hit_v[24]_rr1", -6.0),
    (60, "Membranophones/Struck Membranophones/Bongos/", r"BongoH_Hit1_v[12]_rr[12]", -3.0),
    (61, "Membranophones/Struck Membranophones/Bongos/", r"BongoL_Hit1_v[12]_rr[12]", -3.0),
    (62, "Membranophones/Struck Membranophones/Conga/", r"Conga_HitFM_v[12]_rr[12]", -3.0),
    (63, "Membranophones/Struck Membranophones/Conga/", r"Quinto_HitN_v[23]_rr[12]", -2.0),
    (64, "Membranophones/Struck Membranophones/Conga/", r"Tumba_HitN_v[34]_rr[12]", -2.0),
    (70, "Idiophones/Struck Idiophones/Shaker, Small/", r"Down_rr[1-4]", -10.0),
    (75, "Idiophones/Struck Idiophones/Claves/", r"Claves1_Hit_v[23]_rr1", -8.0),
    (76, "Idiophones/Struck Idiophones/Woodblock/", r"wood_click3_vl[12]", -7.0),
]

# Every recording is levelled to this (dB, loudness weighted); the player's velocity curve sits on top.
LEVEL = -19.0
PEAK = 0.97
NOTE_RE = re.compile(r"(?:^|[_\s-])([A-G])(#|b)?(-?\d)(?=$|[_\s.v-])")
SMALL_NOTE_RE = re.compile(r"(?:^|[_\s-])([a-g])(#|b)?(\d)(?=$|[_\s.mpf])")
PC = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}


def get(url: str) -> bytes:
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "lyfe-music-build"}), timeout=120) as r:
        return r.read()


def tree(repo: str) -> list[str]:
    cache = CACHE / f"{repo}-tree.json"
    if not cache.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        name, branch = SOURCES[repo][:2]
        cache.write_bytes(get(f"https://api.github.com/repos/{name}/git/trees/{branch}?recursive=1"))
    return [e["path"] for e in json.loads(cache.read_text(encoding="utf-8"))["tree"] if e["type"] == "blob"]


def fetch(repo: str, path: str) -> Path:
    local = CACHE / repo / path
    if not local.exists():
        local.parent.mkdir(parents=True, exist_ok=True)
        name, branch = SOURCES[repo][:2]
        data = get(f"https://raw.githubusercontent.com/{name}/{branch}/{urllib.parse.quote(path)}")
        tmp = local.with_name(local.name + ".part")
        tmp.write_bytes(data)
        tmp.replace(local)
    return local


def files_in(repo: str, folder: str, pattern: str | None) -> list[str]:
    out = []
    for p in tree(repo):
        name = p[len(folder) :]
        if p.startswith(folder) and "/" not in name and p.lower().endswith((".wav", ".flac")) and (not pattern or re.search(pattern, name)):
            out.append(p)
    return sorted(out)


def named_midi(name: str) -> int | None:
    stem = Path(name).stem + "."
    hits = NOTE_RE.findall(stem) or SMALL_NOTE_RE.findall(stem)
    if not hits:
        return None
    letter, acc, octave = hits[0]
    return (int(octave) + 1) * 12 + PC[letter.upper()] + (1 if acc == "#" else -1 if acc == "b" else 0)


def read(path: Path, stereo: bool) -> tuple[np.ndarray, int]:
    data, sr = sf.read(path, dtype="float32", always_2d=True)
    if stereo and data.shape[1] >= 2:
        data = data[:, :2]
        # A "stereo" file with two equal channels is mono: don't keep it twice.
        if np.abs(data[:, 0] - data[:, 1]).max() < 1e-4:
            data = data[:, :1]
    else:
        data = data.mean(axis=1, keepdims=True)
    if sr > 50000:
        from scipy.signal import resample_poly

        down = round(sr / 48000)
        data = resample_poly(data, 1, down, axis=0).astype("float32")
        sr = round(sr / down)
    return data, sr


def write(path: Path, x: np.ndarray, sr: int, q: float) -> float:
    """Write `x` at full scale; returns the gain in dB that undoes that."""
    peak = float(np.abs(x).max()) or 1.0
    y = np.clip(x * (PEAK / peak), -1, 1)
    with sf.SoundFile(path, "w", sr, y.shape[1], format="OGG", subtype="VORBIS", compression_level=q) as f:
        # In pieces: libsndfile's Vorbis encoder runs out of stack on one long write.
        for i in range(0, len(y), 16384):
            f.write(y[i : i + 16384])
    return dsp.db(peak / PEAK)


def octave_shift(samples: list[tuple[int, np.ndarray, int]]) -> int:
    """How far file names are from the real pitch, in whole octaves (libraries number octaves differently)."""
    diffs = []
    for named, x, sr in samples:
        hz = dsp.fundamental(x, sr)
        if hz:
            diffs.append(round((69 + 12 * np.log2(hz / 440.0) - named) / 12) * 12)
    if not diffs:
        return 0
    vals, counts = np.unique(diffs, return_counts=True)
    return int(vals[np.argmax(counts)])


def key_ranges(roots: list[int]) -> dict[int, tuple[int, int]]:
    out = {}
    for i, r in enumerate(roots):
        lo = 0 if i == 0 else (roots[i - 1] + r) // 2 + 1
        hi = 127 if i == len(roots) - 1 else (r + roots[i + 1]) // 2
        out[r] = (lo, hi)
    return out


def even_splits(n: int) -> list[int]:
    return [round(i * 127 / n) for i in range(1, n)]


def vel_ranges(present: list[int], splits: list[int]) -> dict[int, tuple[int, int]]:
    """Velocities for the layers a key has; a missing layer's go to its softer neighbour."""
    tops = [*splits, 127]
    out, lo = {}, 1
    for i, layer in enumerate(present):
        hi = 127 if i == len(present) - 1 else tops[present[i + 1] - 1]
        out[layer] = (lo, hi)
        lo = hi + 1
    return out


def stretch(key: int) -> float:
    """How far a well-tuned piano sits from equal temperament, in cents: the bass a little flat and
    the top a little sharp, so that octaves ring true with the strings' stiff overtones."""
    return float(-14 * (max(0, 48 - key) / 27) ** 1.6 + 20 * (max(0, key - 80) / 28) ** 1.6)


def render(job: dict) -> dict:
    """Process and write one recording (in a worker process); returns its zone."""
    opt = job["opt"]
    x, sr = read(Path(job["src"]), opt.get("stereo", False))
    root = job["root"]
    hz = 440.0 * 2 ** ((root - 69) / 12)
    x = dsp.highpass(x, sr, max(18.0, min(90.0, hz * 0.45)))
    if opt.get("cut"):
        x = dsp.lowpass(x, sr, opt["cut"], 1)
    hold = opt.get("hold", False)
    if hold:
        x = dsp.trim_held(x, sr)
    else:
        x = dsp.trim_start(x, sr, opt.get("start", 0.05), opt.get("pre", 3.0))
    zone = {"root": root}
    if job["tune"] is not None:
        zone["tune"] = job["tune"]
    elif opt.get("tune", True):
        cents, clear = dsp.detune(x, sr, root)
        aim = stretch(root) if opt.get("stretch") else 0.0
        if clear > 0.5 and abs(cents - aim) >= 2:
            zone["tune"] = round(aim - cents, 1)
    match = None
    if hold:
        x, ls, le, match = dsp.long_loop(x, sr, job["secs"], opt.get("swell", 0.8))
        if le:
            zone.update(loop_start=ls, loop_end=le)
        # Half how it starts, half how it goes on: short and long notes should both match.
        loud = 0.5 * (dsp.loudness(x, sr, 0.0, 0.4) + dsp.loudness(x, sr, 0.4, 1.2))
    else:
        x = dsp.decay_tail(x, sr, job["secs"])
        loud = dsp.loudness(x, sr, 0.0, 0.35)
    undo = write(Path(job["dest"]), x, sr, opt.get("q", 0.4))
    zone["gain"] = round(LEVEL - loud + undo, 2)
    zone["file"] = Path(job["dest"]).name
    return {**zone, "lo": job["lo"], "hi": job["hi"], "vlo": job["vlo"], "vhi": job["vhi"], "_len": len(x) / sr, "_match": match, "_level": LEVEL - loud}


def clear_folder(iid: str) -> Path:
    dest = OUT / iid
    dest.mkdir(parents=True, exist_ok=True)
    for old in dest.glob("*.ogg"):
        old.unlink()
    return dest


def sax_takes(prefix: str) -> list[tuple[str, str, int, int, int]]:
    """MTG's saxophones number their files chromatically, so the pitch comes from the audio."""
    out = []
    for layer, dynamic in enumerate(("p", "f")):
        files = files_in("sax", "MTG Solo Saxophones/Samples/", rf"^{prefix}_{dynamic}_\d+\.flac$")
        with ThreadPoolExecutor(8) as net:
            local = list(net.map(lambda p: fetch("sax", p), files))
        seen = set()
        for p, f in zip(files, local):
            x, sr = read(f, False)
            hz = dsp.fundamental(dsp.trim_start(x, sr, 0.3, 0.0), sr)
            key = round(69 + 12 * np.log2(hz / 440.0)) if hz else None
            if key is not None and len(x) > sr // 2 and key not in seen:
                seen.add(key)
                out.append(("sax", p, key, layer, 0))
    return out


def salamander_extras(dest: Path, q: float, levels: dict[int, float]) -> list[dict]:
    """The grand's key-release noises (each key) and its strings ringing as the dampers land, as loud
    against the hardest strike as Alexander Holm set them. `levels` is the gain that strike got."""
    level = lambda key: float(np.interp(key, sorted(levels), [levels[k] for k in sorted(levels)]))  # noqa: E731
    zones = []
    for n in range(1, 89):
        x, sr = read(fetch("salamander", f"Samples/rel{n}.flac"), True)
        x = dsp.decay_tail(x, sr, 0.5)
        name = f"rel_{20 + n:03d}.ogg"
        undo = write(dest / name, x, sr, q)
        key = 20 + n
        zones.append({"file": name, "root": key, "lo": key, "hi": key, "vlo": 1, "vhi": 127, "gain": round(undo - 37.0 + level(key), 2), "release": "key"})
    files = {named_midi(Path(p).stem.replace("harmL", "")): p for p in files_in("salamander", "Samples/", r"^harmL")}
    for root, (lo, hi) in key_ranges(sorted(files)).items():
        x, sr = read(fetch("salamander", files[root]), True)
        x = dsp.decay_tail(x, sr, 2.8)
        name = f"harm_{root:03d}.ogg"
        undo = write(dest / name, x, sr, q)
        zones.append({"file": name, "root": root, "lo": lo, "hi": min(hi, 88), "vlo": 1, "vhi": 127, "gain": round(undo - 4.0 + level(root), 2), "release": "ring"})
    return zones


def build_instrument(spec, pool) -> dict:
    iid, name, category, sources, opt = spec
    layers = opt.get("layers") or [""]
    takes: list[tuple[str, str, int, int, int]] = []  # source, path, named note, layer, take
    if opt.get("special") == "sax":
        takes = sax_takes(sources[0][1])
    else:
        count: dict[tuple[int, int], int] = {}
        for repo, folder, pattern in sources:
            for p in files_in(repo, folder, pattern):
                base = Path(p).name
                note = named_midi(base)
                layer = next((i for i in reversed(range(len(layers))) if re.search(layers[i], base)), None)
                if note is None or layer is None:
                    continue
                k = count.get((note, layer), 0)
                if k < opt.get("rr", 1):
                    count[(note, layer)] = k + 1
                    takes.append((repo, p, note, layer, k))
    with ThreadPoolExecutor(8) as net:
        local = list(net.map(lambda t: fetch(t[0], t[1]), takes))
    if opt.get("special") == "sax":
        shift = 0
    elif "octave" in opt:
        shift = 12 * opt["octave"]
    else:
        pick = range(0, len(takes), max(1, len(takes) // 12))
        shift = octave_shift([(takes[i][2], *read(local[i], False)) for i in pick])
    dest = clear_folder(iid)
    roots = sorted({t[2] + shift for t in takes})
    splits = opt.get("splits") or even_splits(len(layers))
    tunes = {}
    if opt.get("special") == "salamander":
        values = re.findall(r"\$TUNE\d+ (-?\d+)", fetch("salamander", "Data/tune_ret.txt").read_text())
        tunes = dict(zip(roots, map(int, values)))
    plain = {k: v for k, v in opt.items() if not callable(v)}
    everyone = key_ranges(roots)
    jobs = []
    for (repo, p, note, layer, take), src in zip(takes, local):
        root = note + shift
        if opt.get("extend"):
            lo, hi = key_ranges(sorted({t[2] + shift for t in takes if t[3] == layer}))[root]
            vlo, vhi = vel_ranges(list(range(len(layers))), splits)[layer]
        else:
            lo, hi = everyone[root]
            vlo, vhi = vel_ranges(sorted({t[3] for t in takes if t[2] == note}), splits)[layer]
        secs = opt["secs"](root) if callable(opt["secs"]) else opt["secs"]
        if not opt.get("hold") and len(layers) > 3:
            secs *= 0.7 + 0.3 * layer / (len(layers) - 1)  # soft notes are gone sooner
        jobs.append(dict(src=str(src), root=root, lo=lo, hi=hi, vlo=vlo, vhi=vhi, secs=secs, opt=plain, tune=tunes.get(root),
                         dest=str(dest / f"{root:03d}_{vlo:03d}_{take}.ogg")))
    zones = list(pool.map(render, jobs))
    matches = [z["_match"] for z in zones if z["_match"] is not None]
    loops = [z["loop_end"] - z["loop_start"] for z in zones if z.get("loop_end")]
    text = f"keys {roots[0]}-{roots[-1]} ({len(roots)}), octave {shift // 12:+d}, {sum(z['_len'] for z in zones):.0f} s"
    if matches:
        text += f", loops {len(loops)}/{len(zones)} {min(loops, default=0) / 44100:.1f}-{max(loops, default=0) / 44100:.1f} s, match {min(matches):.2f}/{np.median(matches):.2f}"
    print(f"  {text}", flush=True)
    levels = {z["root"]: z["_level"] for z in zones if z["vhi"] == 127}
    for z in zones:
        del z["_len"], z["_match"], z["_level"]
    if opt.get("special") == "salamander":
        zones += salamander_extras(dest, plain.get("q", 0.4), levels)
    out = {"name": name, "category": category, "release_ms": opt.get("release", 250), "one_shot": opt.get("one_shot", False), "zones": zones}
    if opt.get("undamped"):
        out["undamped_from"] = opt["undamped"]
    out["credits"] = sorted({credit(s[0]) for s in sources})
    return out


def credit(repo: str) -> str:
    name, _, title, author, licence = SOURCES[repo]
    return f"{title}, by {author}. {licence} . https://github.com/{name}"


def drum(job: dict) -> dict:
    """Mix one drum hit's microphones (or take a single file) and write it."""
    mix, sr = None, 48000
    for path, g in job["mics"]:
        x, sr = read(Path(path), True)
        x = (np.repeat(x, 2, axis=1) if x.shape[1] == 1 else x) * g
        if mix is None:
            mix = x
        else:
            n = min(len(mix), len(x))
            mix = mix[:n] + x[:n]
    x = dsp.highpass(mix, sr, 28.0 if job["low"] else 70.0)
    x = dsp.trim_start(x, sr, 0.06, 1.5, 1.0)
    x = dsp.decay_tail(x, sr, job["secs"], -62.0)
    loud = dsp.loudness(x, sr, 0.0, 0.12)
    undo = write(Path(job["dest"]), x, sr, 0.35)
    return {"file": Path(job["dest"]).name, "root": job["note"] - job["semis"], "lo": job["note"], "hi": job["note"],
            "vlo": job["vlo"], "vhi": job["vhi"], "gain": round(LEVEL + 4.0 + job["level"] - loud + undo, 2)}


def natural(p: str) -> list:
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", p)]


def build_kit(pool) -> dict:
    dest = clear_folder("drum_kit")
    jobs = []

    def add(note: int, groups: list[list[list[tuple[str, float]]]], semis: int, level: float, secs: float, low: bool) -> None:
        ranges = vel_ranges(list(range(len(groups))), even_splits(len(groups)))
        for i, takes in enumerate(groups):
            vlo, vhi = ranges[i]
            for t, mics in enumerate(takes):
                jobs.append(dict(mics=mics, note=note, semis=semis, level=level, secs=secs, low=low, vlo=vlo, vhi=vhi,
                                 dest=str(dest / f"{note:03d}_{vlo:03d}_{t}.ogg")))

    for note, stem, n_layers, n_takes, semis, level, secs in KIT:
        kind = stem.split("/")[0]
        base = f"Samples/oh/{stem.format('oh')}"
        hits: dict[int, list[str]] = {}
        for p in tree("virtuosity"):
            m = re.match(re.escape(base) + r"_vl(\d+)(?:_rr\d+)?\.flac$", p)
            if m:
                hits.setdefault(int(m[1]), []).append(p)
        if len(hits) > n_layers:
            # Many single hits from soft to loud: neighbours in strength take turns.
            flat = [p for v in sorted(hits) for p in sorted(hits[v], key=natural)]
            chosen = [list(map(str, g))[-n_takes:] for g in np.array_split(np.array(flat), n_layers)]
        else:
            chosen = [sorted(hits[v], key=natural)[:n_takes] for v in sorted(hits)]
        mics = [(m, g) for m, g in zip(("oh", "room", "kickmic", "snaremic"), MICS[kind]) if g > 0]
        groups = [[[(str(fetch("virtuosity", p.replace("/oh/", f"/{m}/").replace("/oh_", f"/{m}_"))), g) for m, g in mics] for p in c] for c in chosen]
        add(note, groups, semis, level, secs, kind in ("kick", "ltom", "htom"))
    for note, folder, pattern, level in HANDS:
        by_layer: dict[str, list] = {}
        for p in files_in("vcsl", folder, pattern):
            m = re.search(r"_vl?(\d)", Path(p).name)
            by_layer.setdefault(m[1] if m else "0", []).append([(str(fetch("vcsl", p)), 1.0)])
        add(note, [by_layer[v][:4] for v in sorted(by_layer)], 0, level, 2.0, False)
    zones = list(pool.map(drum, jobs))
    return {"name": "Acoustic Drum Kit", "category": "Drums", "release_ms": 2000, "one_shot": True, "zones": zones,
            "credits": [credit("virtuosity"), credit("vcsl")]}


def save(iid: str, manifest: dict) -> None:
    (OUT / iid / "instrument.json").write_text(json.dumps(manifest, indent=1), encoding="utf-8")
    size = sum(f.stat().st_size for f in (OUT / iid).glob("*.ogg"))
    print(f"  {len(manifest['zones'])} recordings, {size / 1e6:.1f} MB", flush=True)


def main(only: list[str]) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(12) as pool:
        for spec in INSTRUMENTS:
            if only and spec[0] not in only:
                continue
            print(f"{spec[1]}...", flush=True)
            save(spec[0], build_instrument(spec, pool))
        if not only or "drum_kit" in only:
            print("Acoustic Drum Kit...", flush=True)
            save("drum_kit", build_kit(pool))
    # The index and the credits cover everything in the folder, also when only some were rebuilt.
    index, credits = {}, set()
    for iid in [*(s[0] for s in INSTRUMENTS), "drum_kit"]:
        f = OUT / iid / "instrument.json"
        if f.exists():
            m = json.loads(f.read_text(encoding="utf-8"))
            index[iid] = {"name": m["name"], "category": m["category"]}
            credits.update(m.get("credits", []))
    (OUT / "index.json").write_text(json.dumps(index, indent=1), encoding="utf-8")
    (OUT / "LICENSE.txt").write_text(
        "The recorded instruments in this folder come from these sample libraries. Lyfe Music trimmed,\n"
        "levelled, tuned, looped and converted the recordings to Ogg Vorbis.\n\n" + "\n\n".join(sorted(credits)) + "\n", encoding="utf-8")
    total = sum(f.stat().st_size for f in OUT.rglob("*.ogg"))
    print(f"total {total / 1e6:.1f} MB")


if __name__ == "__main__":
    main(sys.argv[1:])
