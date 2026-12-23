"""Low-latency music lighting for the RK84N RGB (USB 258A:00C8).

python rkmusic.py [--effect 1-7] [--delay MS] [--gap MS] [--seconds N]
python rkmusic.py --selftest     (no keyboard or sound needed)

Turn Music OFF in the RK Keyboard app first, or both programs fight over the lights.
"""
import argparse, colorsys, ctypes as C, msvcrt, re, time, uuid
from ctypes import wintypes as W
import numpy as np
import hidinfo

KB_INI = r"C:\Program Files (x86)\RK Keyboard Software\Dev\00C8\KB.ini"
RATE_WIN, BANDS, ROWS = 2048, 16, 6


# ---------- keyboard ----------
def load_keys():
    """-> led index, x (0..1), row (0 = bottom .. 5 = top) per key"""
    keys = [[int(v, 0) for v in m.split(",")] for m in
            re.findall(r"^K\d+=(.+)$", open(KB_INI, encoding="latin-1").read(), re.M)]
    a = np.array(keys)
    x = (a[:, 0] + a[:, 2]) / 2
    row = 5 - np.clip(np.round((a[:, 1] - 18) / 43.7), 0, 5)
    return a[:, 7], (x - x.min()) / (x.max() - x.min()), row


def packets(rgb):
    """126 LEDs x RGB -> the seven 65-byte feature reports RK's own app sends."""
    data = b"\x06\x00" + rgb.astype(np.uint8).tobytes()
    chunks = [data[i:i + 62] for i in range(0, len(data), 62)]
    return [bytes([0x0A, len(chunks), i + 1]) + c.ljust(62, b"\0") for i, c in enumerate(chunks)]


class Keyboard:
    def __init__(self, gap):
        path = next((p for p in hidinfo.paths() if "vid_258a&pid_00c8&mi_01&col05" in p.lower()), None)
        if not path:
            raise SystemExit("RK84 not found over USB.")
        self.h = hidinfo.k.CreateFileW(path, 0xC0000000, 3, None, 3, 0, None)
        if self.h in (None, C.c_void_p(-1).value):
            raise SystemExit("Could not open the keyboard's lighting interface.")
        self.gap, self.hangs = gap / 1000, 0
        hidinfo.hid.HidD_SetFeature.argtypes = [C.c_void_p, C.c_char_p, W.ULONG]

    def send(self, rgb):
        for p in packets(rgb):
            t = time.perf_counter()
            ok = hidinfo.hid.HidD_SetFeature(self.h, p, 65)
            self.hangs += time.perf_counter() - t > 1
            if not ok:
                raise OSError("keyboard stopped accepting data (unplugged?)")
            time.sleep(self.gap)


# ---------- system audio (WASAPI loopback; never the microphone) ----------
def guid(s):
    return (C.c_byte * 16).from_buffer_copy(uuid.UUID(s).bytes_le)


def com(p, slot, *args):
    vt = C.cast(p, C.POINTER(C.POINTER(C.c_void_p))).contents
    types = [type(a) if isinstance(a, C._SimpleCData) else C.c_void_p for a in args]
    hr = C.WINFUNCTYPE(C.c_long, C.c_void_p, *types)(vt[slot])(p, *args)
    if hr < 0:
        raise OSError(f"audio error {hr & 0xFFFFFFFF:#x}")
    return hr


class Loopback:
    def __init__(self):
        self.ole = C.WinDLL("ole32")
        self.ole.CoInitializeEx(None, 0)
        self.ole.CoTaskMemFree.argtypes = [C.c_void_p]
        self.enum = C.c_void_p()
        hr = self.ole.CoCreateInstance(guid("BCDE0395-E52F-467C-8E3D-C4579291692E"), None, 23,
                                       guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), C.byref(self.enum))
        if hr < 0:
            raise OSError("Windows audio is unavailable")
        self.dev = self.client = self.cap = None
        self.open()

    def default(self):
        dev, sid = C.c_void_p(), C.c_void_p()
        com(self.enum, 4, C.c_int(0), C.c_int(0), C.byref(dev))
        com(dev, 5, C.byref(sid))
        name = C.wstring_at(sid.value)
        self.ole.CoTaskMemFree(sid)
        return dev, name

    def close(self):
        for p in (self.cap, self.client, self.dev):
            if p:
                com(p, 2)
        self.cap = self.client = self.dev = None

    def open(self):
        self.close()
        self.dev, self.id = self.default()
        self.client, fmt = C.c_void_p(), C.c_void_p()
        com(self.dev, 3, guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2"), C.c_ulong(23), None, C.byref(self.client))
        com(self.client, 8, C.byref(fmt))
        f = C.string_at(fmt.value, 16)
        self.ch, self.rate = int.from_bytes(f[2:4], "little"), int.from_bytes(f[4:8], "little")
        if int.from_bytes(f[14:16], "little") != 32:
            raise SystemExit("Unexpected Windows mix format (not 32-bit float).")
        com(self.client, 3, C.c_int(0), C.c_ulong(0x20000), C.c_longlong(2_000_000), C.c_longlong(0), fmt, None)
        self.ole.CoTaskMemFree(fmt)
        self.cap = C.c_void_p()
        com(self.client, 14, guid("C8ADBD64-E71E-48A0-A4DE-185C395CD317"), C.byref(self.cap))
        com(self.client, 10)
        self.ring = np.zeros(self.rate, np.float32)
        self.last = self.check = time.perf_counter()

    def follow_default(self):
        """Reopen when you switch between speakers and headphones."""
        now = time.perf_counter()
        if now - self.check > 1:
            self.check = now
            dev, name = self.default()
            com(dev, 2)
            if name != self.id:
                self.open()

    def push(self, x):
        x = x[-len(self.ring):]
        if len(x):
            self.ring = np.concatenate((self.ring[len(x):], x))

    def read(self):
        """Drain everything waiting, so a slow frame never builds up lag."""
        now = time.perf_counter()
        while True:
            n = C.c_uint()
            com(self.cap, 5, C.byref(n))
            if not n.value:
                break
            ptr, frames, flags = C.c_void_p(), C.c_uint(), C.c_ulong()
            com(self.cap, 3, C.byref(ptr), C.byref(frames), C.byref(flags), None, None)
            if flags.value & 2:
                x = np.zeros(frames.value, np.float32)
            else:
                raw = C.string_at(ptr.value, frames.value * self.ch * 4)
                x = np.frombuffer(raw, np.float32).reshape(-1, self.ch).mean(axis=1)
            com(self.cap, 4, frames)
            self.push(x)
            self.last = now
        if now - self.last > 0.06:      # Windows sends nothing at all during silence
            self.push(np.zeros(int((now - self.last) * self.rate), np.float32))
            self.last = now
        return self.ring


# ---------- analysis ----------
class Analyser:
    def __init__(self, rate):
        # Lopsided window: weight sits ~5 ms from "now" instead of mid-buffer.
        self.win = np.concatenate((np.hanning(3584)[:1792], np.hanning(512)[256:])).astype(np.float32)
        f = np.fft.rfftfreq(RATE_WIN, 1 / rate)
        e = np.geomspace(40, 14000, BANDS + 1)
        self.bins = [np.flatnonzero((f >= a) & (f < b)) for a, b in zip(e, e[1:])]
        self.bins = [b if len(b) else np.array([np.argmin(abs(f - (e[i] * e[i + 1]) ** .5))])
                     for i, b in enumerate(self.bins)]
        self.low = np.flatnonzero((f >= 35) & (f <= 150))
        self.ref = np.full(BANDS, 1e-3)
        self.level, self.avg, self.peak, self.pulse, self.since = np.zeros(BANDS), 0.0, 1e-3, 0.0, 9.0

    def step(self, x, dt):
        m = np.abs(np.fft.rfft(x * self.win)) / 512
        mag = np.array([np.sqrt((m[b] ** 2).sum()) for b in self.bins])
        # Auto gain: each band is judged against its own recent loudness.
        self.ref = np.maximum.reduce([mag, self.ref * np.exp(-dt / 8), np.full(BANDS, max(1e-3, mag.max() * .05))])
        now = np.clip(mag / self.ref, 0, 1) ** .8
        now[mag < 2e-4] = 0
        self.level = np.maximum(now, self.level * np.exp(-dt / .09))   # instant rise, quick fall
        bass = float(np.sqrt((m[self.low] ** 2).sum()))
        self.peak = max(bass, self.peak * np.exp(-dt / 6), 1e-3)
        self.since += dt
        beat = bass > 1.4 * self.avg and bass > .3 * self.peak and self.since > .2
        self.avg += (bass - self.avg) * (1 - np.exp(-dt / .4))
        self.pulse = 1.0 if beat else self.pulse * np.exp(-dt / .14)
        if beat:
            self.since = 0.0
        return beat


# ---------- effects ----------
def hsv(h, v, s=1.0):
    h, v, s = np.broadcast_arrays(np.asarray(h, float) % 1, np.clip(v, 0, 1), s)
    k = (np.array([5, 3, 1])[:, None] + h * 6) % 6
    return (v * (1 - s * np.clip(np.minimum(k, 4 - k), 0, 1))).T * 255


class Effects:
    names = ["Spectrum", "Mirror", "Beat pulse", "Ripple", "Waterfall", "Fire", "Sparkle"]

    def __init__(self):
        self.led, self.x, self.row = load_keys()
        self.t, self.hue, self.rings = 0.0, 0.0, []
        self.hist = np.zeros((ROWS, BANDS))
        self.tick = 0.0
        self.rng = np.random.default_rng()
        self.flick = np.zeros(BANDS)
        self.glow, self.tint = np.zeros(len(self.led)), np.zeros(len(self.led))
        self.prev = np.zeros(BANDS)

    def bars(self, level, pos, hue):
        h = np.interp(pos, np.linspace(0, 1, BANDS), level) * ROWS
        return hsv(hue, np.clip(h - self.row, 0, 1))

    def draw(self, n, a, beat, dt):
        self.t += dt
        if beat:
            self.hue += .13
            self.rings.append(0.0)
        self.rings = [r + dt * 2.6 for r in self.rings if r < 1.6]
        self.tick += dt
        if self.tick > .045:
            self.tick, self.hist = 0.0, np.vstack((a.level, self.hist[:-1]))
        if n == 0:
            c = self.bars(a.level, self.x, self.x * .8 + self.t * .03)
        elif n == 1:                                  # bass in the middle, treble at both edges
            d = abs(self.x - .5) * 2
            c = self.bars(a.level, d, d * .7 + self.hue)
        elif n == 2:                                  # whole board hits on the kick
            d = abs(self.x - .5) * 2
            c = hsv(self.hue + d * .15, np.clip(a.pulse * 1.5 - d * .5, 0, 1) + .12 * a.level.mean())
        elif n == 3:                                  # a ring leaves the centre on every beat
            d = np.hypot((self.x - .5) * 2, (self.row - 2.5) / 5 * .7)
            v = sum((np.exp(-((d - r) / .13) ** 2) * max(0, 1 - r / 1.6) for r in self.rings), np.zeros(len(d)))
            c = hsv(self.hue + d * .3, v + .15 * a.level[:4].mean())
        elif n == 5:                                  # flames climb with the bass
            self.flick += (self.rng.normal(0, 1, BANDS) - self.flick) * min(1, dt * 12)
            bass = a.level[:4].mean()
            tall = (bass * .65 + a.level * .35) * 6 + self.flick * 1.6 * bass + a.pulse * 1.2
            v = np.clip((np.interp(self.x, np.linspace(0, 1, BANDS), tall) - self.row) / 3, 0, 1)
            c = hsv(.13 * v ** 1.5, v ** .7, 1 - .35 * v ** 4)
        elif n == 6:                                  # hi-hats and snares light random keys
            self.glow *= np.exp(-dt / .22)
            rise = np.maximum(a.level - self.prev, 0)[8:].sum()
            new = self.rng.random(len(self.glow)) < min(.5, rise * .05 + .12 * beat)
            self.glow[new], self.tint[new] = 1, self.hue + self.rng.uniform(-.12, .12, new.sum())
            c = hsv(self.tint, self.glow, 1 - .6 * self.glow ** 6)
        else:                                         # newest sound on the top row, falling down
            grid = self.hist[(5 - self.row).astype(int)]
            v = grid[np.arange(len(self.x)), np.round(self.x * (BANDS - 1)).astype(int)]
            c = hsv(.66 - v * .66, v ** 1.5)
        self.prev = a.level.copy()
        out = np.zeros((126, 3))
        out[self.led] = c
        return out


# ---------- self-check ----------
def selftest():
    for h in (0, .2, .5, .9):
        want = np.array(colorsys.hsv_to_rgb(h, 1, 1)) * 255
        assert np.allclose(hsv(np.array([h]), np.array([1.0]))[0], want), h
    p = packets(np.arange(378).reshape(126, 3) % 251)
    assert len(p) == 7 and all(len(q) == 65 for q in p) and p[0][:5] == b"\x0a\x07\x01\x06\x00" and p[6][2] == 7
    led, x, row = load_keys()
    assert len(set(led)) == 84 and led.max() < 126 and set(row) == set(range(6))
    rate, dt = 48000, .02
    a, fx, t = Analyser(rate), Effects(), np.arange(rate * 8) / rate
    ph = t % .5                                       # 120 bpm kick over noise
    s = .5 * np.sin(2 * np.pi * 60 * t) * np.exp(-ph / .08) + .02 * np.random.default_rng(1).standard_normal(len(t))
    hits = []
    for i, end in enumerate(range(RATE_WIN, len(s), int(rate * dt))):
        beat = a.step(s[end - RATE_WIN:end].astype(np.float32), dt)
        if beat:
            hits.append(end / rate)
        f = fx.draw(i % len(fx.names), a, beat, dt)
        assert f.shape == (126, 3) and f.min() >= 0 and f.max() <= 255
    late = [h % .5 for h in hits if h > 1]
    assert 13 <= len(late) <= 15 and max(late) < .06, (len(late), max(late))
    print(f"ok: {len(late)} beats of 14, detected {1000 * np.mean(late):.0f} ms after the kick on average")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--effect", type=int, default=1, choices=range(1, len(Effects.names) + 1))
    ap.add_argument("--delay", type=float, default=0, help="hold lights back, e.g. 150 for Bluetooth headphones")
    ap.add_argument("--gap", type=float, default=2, help="pause between USB packets; raise if colours glitch")
    ap.add_argument("--seconds", type=float, default=0)
    ap.add_argument("--selftest", action="store_true")
    o = ap.parse_args()
    if o.selftest:
        return selftest()
    kb, snd, fx = Keyboard(o.gap), Loopback(), Effects()
    an, n, delay = Analyser(snd.rate), o.effect - 1, min(max(o.delay, 0), 800)
    print("1-7 effect   [ ] lights earlier/later   q quit   (keys work in this window)")
    start = prev = shown = time.perf_counter()
    frames = total = beats = 0
    loud = 0.0
    try:
        while not o.seconds or prev - start < o.seconds:
            while msvcrt.kbhit():
                k = msvcrt.getwch()
                if k in "1234567":
                    n = int(k) - 1
                elif k in "[]":
                    delay = min(max(delay + (10 if k == "]" else -10), 0), 800)
                elif k in "qQ\x1b":
                    return
            rate = snd.rate
            try:
                snd.follow_default()
                ring = snd.read()
            except OSError:                           # output device vanished; retry
                time.sleep(.5)
                try:
                    snd.open()
                except OSError:
                    pass
                continue
            if snd.rate != rate:
                an = Analyser(snd.rate)
            now = time.perf_counter()
            dt, prev = min(now - prev, .2), now
            end = len(ring) - int(delay / 1000 * snd.rate)
            beat = an.step(ring[end - RATE_WIN:end], dt)
            kb.send(fx.draw(n, an, beat, dt))
            frames, total, beats, loud = frames + 1, total + 1, beats + beat, max(loud, float(an.level.max()))
            if now - shown > 1:
                print(f"\r{fx.names[n]:<11} {frames / (now - shown):3.0f} fps  delay {delay:3.0f} ms ", end="", flush=True)
                shown, frames = now, 0
    except KeyboardInterrupt:
        pass
    finally:
        el = time.perf_counter() - start
        print(f"\nstopped: {total} frames, {total / el:.0f} fps, {beats} beats, {kb.hangs} freezes, peak level {loud:.2f}")
        try:
            kb.send(np.zeros((126, 3)))
        except OSError:
            pass


if __name__ == "__main__":
    main()
