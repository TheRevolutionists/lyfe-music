"""Audio processing for build_sounds.py: onset trimming, loudness and pitch matching, and long seamless loops."""

from __future__ import annotations

import numpy as np
from scipy.signal import butter, fftconvolve, sosfilt, sosfiltfilt


def db(v: float) -> float:
    return 20.0 * float(np.log10(max(float(v), 1e-9)))


def gain(d: float) -> float:
    return float(10.0 ** (d / 20.0))


def envelope(x: np.ndarray, sr: int, ms: float = 10.0) -> np.ndarray:
    """RMS level of `x` (all channels) per `ms` hop."""
    hop = max(1, int(sr * ms / 1000))
    n = len(x) // hop
    if n == 0:
        return np.zeros(1)
    p = (x[: n * hop] ** 2).mean(axis=1).reshape(n, hop).mean(axis=1)
    return np.sqrt(p)


def highpass(x: np.ndarray, sr: int, hz: float) -> np.ndarray:
    sos = butter(2, hz, "highpass", fs=sr, output="sos")
    return sosfilt(sos, x, axis=0).astype("float32")


def lowpass(x: np.ndarray, sr: int, hz: float, order: int = 2) -> np.ndarray:
    if hz >= sr * 0.49:
        return x
    sos = butter(order, hz, "lowpass", fs=sr, output="sos")
    return sosfilt(sos, x, axis=0).astype("float32")


def k_weight(x: np.ndarray, sr: int) -> np.ndarray:
    """Close to the BS.1770 loudness weighting: rumble counts for little, presence for more."""
    y = sosfilt(butter(2, 45.0, "highpass", fs=sr, output="sos"), x, axis=0)
    hi = sosfilt(butter(1, 1600.0, "highpass", fs=sr, output="sos"), x, axis=0)
    return y + 0.55 * hi


def loudness(x: np.ndarray, sr: int, start: float = 0.0, secs: float = 0.4) -> float:
    """Perceived level in dB of a stretch of `x`."""
    a, b = int(start * sr), int((start + secs) * sr)
    seg = k_weight(x[: min(len(x), b)], sr)[a:]
    return db(np.sqrt((seg**2).mean())) if len(seg) else -90.0


def trim_start(x: np.ndarray, sr: int, level: float, pre_ms: float, fade_ms: float = 2.0) -> np.ndarray:
    """Start `pre_ms` before the sound first reaches `level` (a share of its early peak)."""
    a = np.abs(x).max(axis=1)
    peak = a[: int(1.5 * sr)].max() if len(a) else 0.0
    if peak <= 0:
        return x
    on = int(np.argmax(a >= peak * level))
    s = max(0, on - int(pre_ms * sr / 1000))
    y = x[s:].copy()
    f = min(len(y), max(1, int(fade_ms * sr / 1000)))
    if s > 0:
        y[:f] *= (0.5 - 0.5 * np.cos(np.linspace(0, np.pi, f, dtype="float32")))[:, None]
    return y


def trim_held(x: np.ndarray, sr: int, share: float = 0.32, pre_ms: float = 14.0) -> np.ndarray:
    """Start a bowed or blown note where it already speaks: the first moment at `share` of its
    steady level. A soft bow stroke may take seconds to bloom, which would play late."""
    e = envelope(x, sr, 10.0)
    body = np.median(e[e > e.max() * 0.2])
    smooth = np.convolve(e, np.ones(3) / 3, mode="same")
    on = np.nonzero(smooth >= body * share)[0]
    s = max(0, int(on[0] * 0.01 * sr) - int(pre_ms * sr / 1000)) if len(on) else 0
    y = x[s:].copy()
    f = min(len(y), int(0.012 * sr))
    y[:f] *= (0.5 - 0.5 * np.cos(np.linspace(0, np.pi, f, dtype="float32")))[:, None]
    return y


def decay_tail(x: np.ndarray, sr: int, secs: float, floor_db: float = -58.0) -> np.ndarray:
    """Keep a ringing note until it is inaudible (or `secs`), then fade over its last third."""
    e = envelope(x, sr, 20.0)
    top = e[: max(1, int(1.0 / 0.02))].max() or 1.0
    live = np.nonzero(e > top * gain(floor_db))[0]
    end = int((live[-1] + 1) * 0.02 * sr) if len(live) else len(x)
    n = min(len(x), int(secs * sr), max(end, int(0.05 * sr)))
    y = x[:n].copy()
    f = min(int(n * 0.4), int(2.5 * sr))
    if f > 1:
        y[-f:] *= (0.5 + 0.5 * np.cos(np.linspace(0, np.pi, f, dtype="float32")))[:, None]
    return y


def detune(x: np.ndarray, sr: int, midi: int, reach: float = 70.0) -> tuple[float, float]:
    """How many cents the recording sits from `midi`, and how clear that reading is (0..1)."""
    mono = x.mean(axis=1)
    e = envelope(x, sr, 20.0)
    at = int(min(len(e) - 1, max(3, int(e.argmax()) + 4)) * 0.02 * sr)
    want = 440.0 * 2 ** ((midi - 69) / 12)
    n = min(len(mono) - at, int(sr * (1.6 if want < 130 else 1.0)))
    if n < 4096:
        at, n = 0, len(mono)
    seg = mono[at : at + n] * np.hanning(n)
    size = 1 << int(np.ceil(np.log2(max(n * 4, 1 << 17))))
    mag = np.abs(np.fft.rfft(seg, size))
    hzbin = sr / size
    cents = np.arange(-reach, reach + 0.5, 1.0)
    f = want * 2 ** (cents / 1200)
    total = np.zeros_like(cents)
    for k in range(1, 7):
        b = f * k / hzbin
        if b[-1] >= len(mag) - 2 or want * k > 5000:
            break
        m = np.interp(b, np.arange(len(mag)), mag)
        total += m / (k**0.5)
    if total.max() <= 0:
        return 0.0, 0.0
    i = int(total.argmax())
    clear = 1.0 - float(np.median(total) / total.max())
    if i in (0, len(cents) - 1):
        return 0.0, 0.0
    return float(cents[i]), clear


def fundamental(x: np.ndarray, sr: int) -> float | None:
    """The pitch of a steady stretch of `x`, by normalised autocorrelation."""
    mono = x.mean(axis=1)
    start = min(int(0.12 * sr), max(0, len(mono) - 8192))
    seg = mono[start : start + 8192]
    if len(seg) < 4096 or np.abs(seg).max() < 1e-4:
        return None
    seg = seg - seg.mean()
    n = len(seg)
    spec = np.fft.rfft(seg, 2 * n)
    ac = np.fft.irfft(spec * np.conj(spec))[:n]
    ac /= ac[0] + 1e-12
    # Past the first dip, so the peak around zero lag isn't taken for a very high note.
    dips = np.nonzero(ac[: int(sr / 25)] < 0.2)[0]
    lo, hi = max(int(sr / 4200), int(dips[0]) if len(dips) else int(sr / 2000)), min(n - 2, int(sr / 25))
    if hi - lo < 4:
        return None
    region = ac[lo:hi]
    best = region.max()
    if best < 0.3:
        return None
    lag = lo + int(np.argmax(region >= best * 0.85))
    while lag + 1 < hi and ac[lag + 1] > ac[lag]:
        lag += 1
    return sr / lag


def band_features(mono: np.ndarray, sr: int, hop: int) -> np.ndarray:
    """Log spectrum in 20 bands plus level, per hop: what a moment of a note sounds like."""
    win = hop * 4
    n = max(1, (len(mono) - win) // hop)
    idx = np.arange(win)[None, :] + hop * np.arange(n)[:, None]
    mag = np.abs(np.fft.rfft(mono[idx] * np.hanning(win), axis=1))
    edges = np.unique(np.geomspace(2, mag.shape[1] - 1, 21).astype(int))
    return np.stack([np.log(mag[:, a:b].mean(axis=1) + 1e-6) for a, b in zip(edges, edges[1:])], axis=1)


def steady(x: np.ndarray, sr: int, depth: float) -> np.ndarray:
    """Even out slow swells and the fade-away of a held note (slower than about 0.8 Hz) by
    `depth`, leaving vibrato and bowing alone."""
    e = envelope(x, sr, 10.0)
    if len(e) < 60:
        return x
    sos = butter(2, 0.8, "lowpass", fs=100.0, output="sos")
    slow = np.exp(sosfiltfilt(sos, np.log(e + e.max() * 1e-3), padlen=min(len(e) - 1, 120)))
    ref = np.median(slow[len(slow) // 5 : max(len(slow) // 5 + 1, int(len(slow) * 0.8))])
    g = np.clip((ref / slow) ** depth, 0.3, 3.0)
    # The attack keeps its own shape: the correction comes in over the first second.
    g = 1.0 + (g - 1.0) * np.clip((np.arange(len(g)) - 15) / 40.0, 0.0, 1.0)
    return (x * np.interp(np.arange(len(x)), (np.arange(len(g)) + 0.5) * 0.01 * sr, g)[:, None]).astype("float32")


def long_loop(x: np.ndarray, sr: int, secs: float, depth: float = 0.8) -> tuple[np.ndarray, int, int, float]:
    """Loop the sustained part of a held note: find two moments far apart that sound and move
    alike, line their waveforms up, and crossfade. Returns the audio, the loop and the match."""
    e = envelope(x, sr, 10.0)
    body = np.median(e[len(e) // 6 : max(len(e) // 6 + 1, len(e) * 3 // 4)])
    strong = np.nonzero(e > body * 0.45)[0]
    first = int(strong[0]) if len(strong) else 0
    last = int(strong[-1]) if len(strong) else 0
    end = min(int((last - 6) * 0.01 * sr), int(secs * sr), len(x) - 1)
    if end < int(0.5 * sr):
        return decay_tail(x, sr, secs), 0, 0, 0.0
    x = steady(x[: end + int(0.02 * sr)], sr, depth)
    end = min(end, len(x) - 1)
    mono = x.mean(axis=1)
    hop = int(0.01 * sr)
    feat = band_features(mono, sr, hop)
    # Moving features (how the sound is changing) keep vibrato in phase across the jump.
    ctx = 8
    feat = (feat - feat.mean(axis=0)) / (feat.std(axis=0).mean() + 1e-3)
    n = len(feat) - ctx
    a0 = min(int(0.28 * n), int((first + 35)))
    a0 = max(a0, 12)
    least = max(int(0.55 * (n - a0)), 45)
    best: list[tuple[float, int, int]] = []
    stack = np.concatenate([feat[k : k + n] for k in range(0, ctx, 2)], axis=1)
    for a in range(a0, max(a0 + 1, n - least), 2):
        ends = np.arange(a + least, n, 1)
        if not len(ends):
            break
        d = ((stack[ends] - stack[a]) ** 2).mean(axis=1)
        # A little in favour of longer loops.
        score = d * (1.0 + 0.5 * (1.0 - (ends - a) / max(1, n - a0)))
        j = int(score.argmin())
        best.append((float(score[j]), a, int(ends[j])))
    if not best:
        return decay_tail(x, sr, secs), 0, 0, 0.0
    best.sort()
    win = int(0.05 * sr)
    reach = int(0.012 * sr)
    pick = (-2.0, 0, 0)
    for _, a, b in best[:24]:
        s = a * hop + win
        t = b * hop + win
        if t + win + reach >= len(mono) or s - win < 0:
            continue
        ref = mono[s - win : s + win]
        hay = mono[t - win - reach : t + win + reach]
        num = fftconvolve(hay, ref[::-1], mode="valid")
        energy = np.convolve(hay**2, np.ones(len(ref)), mode="valid")
        c = num / np.sqrt(energy * (ref**2).sum() + 1e-12)
        j = int(c.argmax())
        if c[j] > pick[0]:
            pick = (float(c[j]), s, t - reach + j)
    match, ls, le = pick
    if le <= ls:
        return decay_tail(x, sr, secs), 0, 0, 0.0
    # A close match crossfades briefly; an ensemble, whose waves never line up, over longer.
    xf = int((0.06 if match > 0.9 else 0.16 if match > 0.6 else 0.35) * sr)
    xf = min(xf, ls - 1, (le - ls) // 2)
    t = np.linspace(0.0, 1.0, xf, dtype="float32")[:, None]
    r = max(0.0, min(1.0, match))
    out_g, in_g = np.cos(t * np.pi / 2) ** 2, np.sin(t * np.pi / 2) ** 2
    norm = np.sqrt(out_g**2 + in_g**2 + 2 * r * out_g * in_g)
    # Match the level of the two sides first.
    tail, head = x[le - xf : le], x[ls - xf : ls]
    y = x[:le].copy()
    y[le - xf : le] = (tail * out_g + head * in_g) / norm
    # A few frames past the loop, so interpolating across its end reads the right audio.
    return np.concatenate([y, x[ls : ls + 1024]]).astype("float32"), ls, le, match
