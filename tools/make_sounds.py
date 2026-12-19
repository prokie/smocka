"""Make the placeholder sounds for every minigame and the menus: short synthesised beeps, chimes
and thumps, and the sounds Mimic's players copy (a siren, a rooster, a doorbell...), which are
meant to be replaced with real recordings.

Each sound is built from sine tones and noise, shaped by a quick fade in and a decay, and saved as
a 16-bit mono WAV file next to the minigame's art (assets/minigames/<minigame>/), or in
assets/menu/. The engine sound loops, so it holds a whole number of cycles of every tone in it.
Music isn't made here. Run from the repository root:

    python3 tools/make_sounds.py

Needs nothing outside Python's standard library. The noise is seeded, so the files come out the
same each time.
"""

import math
import random
import struct
import wave
from collections.abc import Callable, Sequence
from pathlib import Path
from typing import Final, TypeAlias

Signal: TypeAlias = list[float]

RATE: Final[int] = 44_100
NYQUIST: Final[float] = RATE / 2.0
# Every sound fades in this fast, so it starts without a click.
ATTACK: Final[float] = 0.004
# Keeps sounds that add up several tones below full scale.
HEADROOM: Final[float] = 0.8

ASSETS: Final[Path] = Path("assets/minigames")
MENU_ASSETS: Final[Path] = Path("assets/menu")

# Note frequencies, in Hz.
C5, D5, E5, G5, A5 = 523.25, 587.33, 659.25, 783.99, 880.00
C6, D6, E6 = 1046.50, 1174.66, 1318.51
G4 = 392.00


def silence(seconds: float) -> Signal:
    return [0.0] * max(0, round(seconds * RATE))


def tone(
    frequency: float,
    seconds: float,
    decay: float,
    harmonics: Sequence[float] = (1.0,),
    glide: float = 1.0,
    bright_decay: float | None = None,
) -> Signal:
    """A note that fades in over ATTACK and dies away, falling to 1/e every `decay` seconds.

    `harmonics` are the strengths of the 1st, 2nd, 3rd... partials, so (1.0,) is a pure sine and
    more of them sound brighter. If `bright_decay` is set, upper partials decay faster than the
    fundamental for a crisper attack without harshness. The pitch slides from `frequency` to
    `frequency * glide`.
    """
    samples = max(0, round(seconds * RATE))
    if samples == 0:
        return []

    active_harmonics = [
        (n, strength)
        for n, strength in enumerate(harmonics, 1)
        if strength != 0.0 and max(frequency, frequency * glide) * n < NYQUIST
    ]
    if not active_harmonics:
        active_harmonics = [(1, 1.0)]

    total = sum(abs(strength) for _, strength in active_harmonics)
    high_decay = bright_decay if bright_decay is not None else decay
    phase = 0.0
    out: Signal = []

    for i in range(samples):
        t = i / RATE
        progress = t / seconds if seconds > 0.0 else 1.0
        pitch = frequency * (glide**progress)
        phase += 2.0 * math.pi * pitch / RATE

        base_env = envelope(t, seconds, decay)
        high_env = envelope(t, seconds, high_decay)

        wave_value = 0.0
        for n, strength in active_harmonics:
            env = base_env if n == 1 else high_env
            wave_value += strength * env * math.sin(n * phase)

        out.append(wave_value / total)

    return out


def noise(seconds: float, decay: float, smoothing: float, seed: int) -> Signal:
    """A burst of noise that dies away like `tone`. Higher `smoothing` (0 to 1) muffles it."""
    samples = max(0, round(seconds * RATE))
    if samples == 0:
        return []

    clamped_smoothing = max(0.0, min(0.999, smoothing))
    rng = random.Random(seed)
    level = 0.0
    out: Signal = []
    for i in range(samples):
        t = i / RATE
        level = clamped_smoothing * level + (1.0 - clamped_smoothing) * rng.uniform(-1.0, 1.0)
        out.append(level * envelope(t, seconds, decay))
    return out


def envelope(t: float, seconds: float, decay: float) -> float:
    """Fade in over ATTACK, die away with `decay`, and reach 0 exactly at `seconds`."""
    if seconds <= 0.0:
        return 0.0
    fade_in = min(1.0, max(0.0, t / ATTACK)) if ATTACK > 0.0 else 1.0
    fade_out = min(1.0, max(0.0, (seconds - t) / ATTACK)) if ATTACK > 0.0 else 1.0
    decay_factor = math.exp(-t / decay) if decay > 0.0 else 1.0
    return fade_in * fade_out * decay_factor


def breakpoints(points: Sequence[tuple[float, float]], t: float) -> float:
    """The value at time `t` along `points`, (seconds, value) pairs joined by straight lines and
    held past either end."""
    if t <= points[0][0]:
        return points[0][1]
    for (t0, v0), (t1, v1) in zip(points, points[1:]):
        if t <= t1:
            return v1 if t1 <= t0 else v0 + (v1 - v0) * (t - t0) / (t1 - t0)
    return points[-1][1]


def voice(
    contour: Sequence[tuple[float, float]],
    loudness: Sequence[tuple[float, float]],
    harmonics: Sequence[float] = (1.0, 0.5, 0.3),
    vibrato: tuple[float, float] = (0.0, 0.0),
    breath: float = 0.0,
    seed: int = 0,
) -> Signal:
    """A sung, called or blown sound: a pitch that follows `contour` ((seconds, Hz) points, sliding
    between them), at a loudness that follows `loudness` ((seconds, level) points, which also set
    how long it lasts). `harmonics` are the partials' strengths, as in `tone`. `vibrato` is (rate in
    Hz, depth in semitones). `breath` (0 to 1) mixes in noise, for a breathy or rough sound.
    """
    seconds = loudness[-1][0]
    rng = random.Random(seed)
    total = sum(abs(strength) for strength in harmonics) or 1.0
    log_contour = [(t, math.log(hz)) for t, hz in contour]
    rate, depth = vibrato
    phase = 0.0
    hiss = 0.0
    out: Signal = []
    for i in range(round(seconds * RATE)):
        t = i / RATE
        pitch = math.exp(breakpoints(log_contour, t))
        pitch *= 2.0 ** (depth * math.sin(2.0 * math.pi * rate * t) / 12.0)
        phase += 2.0 * math.pi * pitch / RATE
        tonal = sum(strength * math.sin(n * phase) for n, strength in enumerate(harmonics, 1) if pitch * n < NYQUIST)
        hiss = 0.5 * hiss + 0.5 * rng.uniform(-1.0, 1.0)
        level = max(0.0, breakpoints(loudness, t))
        out.append(level * ((1.0 - breath) * tonal / total + breath * hiss))
    return out


def notes(
    pattern: Sequence[tuple[float, float, float]],
    fade: float = 0.03,
) -> list[tuple[float, float]]:
    """Loudness points for separate notes: (start, length, level) each, fading in and out over
    `fade` seconds, silent between them."""
    points: list[tuple[float, float]] = [(0.0, 0.0)]
    for start, length, level in pattern:
        points += [
            (start, 0.0),
            (start + fade, level),
            (start + length - fade, level),
            (start + length, 0.0),
        ]
    return points


def mix(*signals: Signal) -> Signal:
    if not signals:
        return []
    max_len = max((len(signal) for signal in signals), default=0)
    out = [0.0] * max_len
    for signal in signals:
        for i, value in enumerate(signal):
            out[i] += value
    return out


def then(*signals: Signal) -> Signal:
    """The signals one after another."""
    return [value for signal in signals for value in signal]


def at(seconds: float, signal: Signal) -> Signal:
    """`signal`, starting `seconds` in."""
    return silence(seconds) + signal


def scaled(volume: float, signal: Signal) -> Signal:
    return [volume * value for value in signal]


def save(path: Path, signal: Signal) -> None:
    peak = max((abs(value) for value in signal), default=0.0)
    gain = HEADROOM / peak if peak > HEADROOM else 1.0
    path.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(path), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        frames = bytearray()
        for value in signal:
            sample = round(value * gain * 32767.0)
            clamped = max(-32768, min(32767, sample))
            frames.extend(struct.pack("<h", clamped))
        file.writeframes(bytes(frames))
    print(f"{path}: {len(signal) / RATE:.2f} s")


BRIGHT: Final[tuple[float, ...]] = (1.0, 0.5, 0.3, 0.15)
SOFT: Final[tuple[float, ...]] = (1.0, 0.25)
WARM_CHORD: Final[tuple[float, ...]] = (1.0, 0.35, 0.12)


def pong_sounds() -> dict[str, Signal]:
    # The game plays each paddle hit and wall bounce a little higher or lower, so a rally doesn't
    # repeat one sound: one file of each is enough.
    return {
        # Short crisp knock with quick high-overtone decay and slight pitch drop.
        "paddle_hit": tone(A5, 0.09, 0.03, BRIGHT, glide=0.85, bright_decay=0.012),
        # Softer and lower than a paddle hit.
        "wall_bounce": scaled(
            0.7,
            tone(D5 / 2.0, 0.07, 0.025, SOFT, glide=0.9, bright_decay=0.01),
        ),
        # Two rising notes.
        "goal": mix(
            tone(E5, 0.18, 0.08, BRIGHT, bright_decay=0.035),
            at(0.12, tone(A5, 0.35, 0.12, BRIGHT, bright_decay=0.05)),
        ),
    }


def racing_sounds() -> dict[str, Signal]:
    sounds: dict[str, Signal] = {
        # Two quick rising notes when your car completes a lap.
        "lap": mix(
            tone(A5, 0.12, 0.06, SOFT, bright_decay=0.025),
            at(0.08, tone(E6, 0.22, 0.09, SOFT, bright_decay=0.035)),
        ),
        # A rising arpeggio when your car crosses the line on its last lap.
        "finish": mix(
            *(at(0.09 * i, tone(note, 0.18, 0.08, BRIGHT, bright_decay=0.035)) for i, note in enumerate((C5, E5, G5))),
            at(0.27, tone(C6, 0.6, 0.3, BRIGHT, bright_decay=0.11)),
        ),
        # Muffled thud: low-passed noise over a falling low tone. Like Pong's bounces, the game
        # varies its pitch each time.
        "bump": mix(
            noise(0.16, 0.04, smoothing=0.88, seed=12),
            scaled(0.8, tone(90.0, 0.16, 0.05, SOFT, glide=0.6, bright_decay=0.02)),
        ),
        # A rising whoosh when your car gets onto a boost pad: airy noise under a tone sliding up
        # an octave.
        "boost": mix(
            noise(0.4, 0.18, smoothing=0.55, seed=21),
            scaled(0.45, tone(330.0, 0.4, 0.2, SOFT, glide=2.0)),
        ),
        "engine": engine(),
    }
    return sounds


def engine() -> Signal:
    """A warmer looping engine hum.

    Uses a gentler harmonic roll-off with a subtle low-mid resonance and an asymmetric firing
    pulse so it stays warm rather than buzzy when sped up. Because `seconds = 0.5` and
    `base_freq = 60.0` Hz, every harmonic and pulse cycle completes an exact integer number of
    cycles within the loop.
    """
    base_freq = 60.0
    seconds = 0.5
    pulse_freq = base_freq / 2.0  # 30 Hz cylinder firing cadence
    samples = max(0, round(seconds * RATE))

    # Shape harmonics with a low-mid body emphasis (around 110-250 Hz) and smooth roll-off.
    weights: list[tuple[int, float]] = []
    for n in range(1, 17):
        freq = base_freq * n
        if freq >= NYQUIST:
            break
        roll_off = 1.0 / (n**1.45)
        body_boost = 1.35 if 110.0 <= freq <= 250.0 else 1.0
        weights.append((n, roll_off * body_boost))

    norm = sum(w for _, w in weights) or 1.0
    out: Signal = []

    for i in range(samples):
        t = i / RATE
        harm_sum = sum(w * math.sin(2.0 * math.pi * base_freq * n * t) for n, w in weights) / norm

        # Asymmetric pulse: slightly sharper compression/firing stroke, smoother tail.
        pulse_phase = (pulse_freq * t) % 1.0
        firing = 0.78 + 0.22 * (math.sin(2.0 * math.pi * pulse_phase) ** 3)

        out.append(0.65 * harm_sum * firing)

    return out


def shootout_sounds() -> dict[str, Signal]:
    return {
        # Punchy pneumatic paintball pop: brief noise puff over a quick falling tone.
        "shot": mix(
            scaled(0.55, noise(0.06, 0.018, smoothing=0.6, seed=21)),
            tone(380.0, 0.08, 0.025, SOFT, glide=0.45, bright_decay=0.01),
        ),
        # Soft paint splat against a wall or cover block.
        "wall_hit": scaled(
            0.65,
            mix(
                noise(0.07, 0.02, smoothing=0.78, seed=22),
                scaled(0.5, tone(180.0, 0.06, 0.02, SOFT, glide=0.6)),
            ),
        ),
        # Crisp splat/thwack when a gunner takes a hit.
        "hit": mix(
            noise(0.09, 0.025, smoothing=0.68, seed=23),
            scaled(0.8, tone(260.0, 0.1, 0.035, BRIGHT, glide=0.65, bright_decay=0.015)),
        ),
        # Heavier two-step descending thump when a gunner is knocked out.
        "knockout": mix(
            noise(0.18, 0.05, smoothing=0.84, seed=24),
            tone(330.0, 0.16, 0.06, BRIGHT, glide=0.55, bright_decay=0.025),
            at(0.11, tone(185.0, 0.3, 0.11, SOFT, glide=0.5, bright_decay=0.04)),
        ),
        # Bright rising chime when someone grabs a centre pickup.
        "pickup": mix(
            tone(E5, 0.12, 0.05, BRIGHT, bright_decay=0.025),
            at(0.07, tone(C6, 0.24, 0.09, BRIGHT, bright_decay=0.04)),
        ),
        # Urgent two-tone warning chime when the sudden-death border starts closing in.
        "sudden_death": mix(
            tone(A5, 0.16, 0.08, BRIGHT, bright_decay=0.03),
            at(0.15, tone(E5, 0.16, 0.08, BRIGHT, bright_decay=0.03)),
            at(0.30, tone(A5, 0.32, 0.14, BRIGHT, bright_decay=0.05)),
        ),
    }


def minigame_sounds() -> dict[str, Signal]:
    return {
        # The countdown before a minigame starts: one beep per second, then a higher, longer one
        # at the start.
        "countdown": tone(D5, 0.2, 0.15, BRIGHT, bright_decay=0.06),
        "go": tone(D6, 0.6, 0.4, BRIGHT, bright_decay=0.14),
        # When a minigame is won: up through a chord, then a warmer chord together.
        "minigame_won": then(
            mix(
                *(
                    at(0.1 * i, tone(note, 0.16, 0.08, BRIGHT, bright_decay=0.035))
                    for i, note in enumerate((G4, C5, E5))
                ),
            ),
            mix(
                *(tone(note, 0.8, 0.35, WARM_CHORD, bright_decay=0.12) for note in (C5, E5, G5, C6)),
            ),
        ),
    }


def sumo_sounds() -> dict[str, Signal]:
    return {
        # Punchy low-end Ram Dash roar: bass thump + rising turbo whoosh.
        "dash": mix(
            scaled(0.75, noise(0.24, 0.075, smoothing=0.72, seed=31)),
            tone(125.0, 0.22, 0.08, BRIGHT, glide=2.1, bright_decay=0.05),
            scaled(0.55, tone(250.0, 0.16, 0.055, SOFT, glide=1.7)),
        ),
    }


# Partials of a brassy horn, a flute and a nasal moo.
BRASS: Final[tuple[float, ...]] = (1.0, 0.7, 0.55, 0.4, 0.3, 0.2)
FLUTE: Final[tuple[float, ...]] = (1.0, 0.12, 0.04)
NASAL: Final[tuple[float, ...]] = (1.0, 0.9, 0.8, 0.6, 0.45, 0.3, 0.2)


def mimic_sounds() -> dict[str, Signal]:
    """The sounds Mimic's players copy. Keep in step with minigames::mimic::config::CLIPS. Each is
    a placeholder for a real recording of the same name."""
    hi, lo = 950.0, 720.0
    return {
        # Nee-naw, twice: two tones, switching sharply.
        "siren": voice(
            [(0.0, hi), (0.43, hi), (0.47, lo), (0.9, lo), (0.94, hi), (1.37, hi), (1.41, lo)],
            [(0.0, 0.0), (0.05, 1.0), (1.75, 1.0), (1.85, 0.0)],
            BRASS,
        ),
        # Cu-ckoo, cu-ckoo: a major third down, soft and hollow.
        "cuckoo": voice(
            [(0.0, E5), (0.24, E5), (0.3, C5), (0.8, E5), (1.04, E5), (1.1, C5)],
            notes([(0.0, 0.24, 1.0), (0.3, 0.38, 0.9), (0.8, 0.24, 1.0), (1.1, 0.4, 0.9)]),
            FLUTE,
            breath=0.06,
            seed=1,
        ),
        # Woof! Woof! Rough barks, dropping fast in pitch.
        "dog": voice(
            [(0.0, 520.0), (0.16, 260.0), (0.4, 540.0), (0.56, 250.0)],
            notes([(0.0, 0.18, 1.0), (0.4, 0.2, 1.0)], fade=0.015),
            BRASS,
            breath=0.35,
            seed=2,
        ),
        # Moooo: low and nasal, swelling, then sagging at the end.
        "cow": voice(
            [(0.0, 140.0), (0.5, 165.0), (1.2, 150.0), (1.7, 110.0)],
            [(0.0, 0.0), (0.25, 0.7), (0.8, 1.0), (1.45, 0.8), (1.75, 0.0)],
            NASAL,
            vibrato=(4.0, 0.15),
            breath=0.08,
            seed=3,
        ),
        # Cock-a-doodle-doooo: three short calls, then a long falling one.
        "rooster": voice(
            [(0.0, 620.0), (0.13, 760.0), (0.27, 700.0), (0.42, 820.0), (0.9, 800.0), (1.2, 620.0)],
            notes([(0.0, 0.12, 0.8), (0.14, 0.11, 0.9), (0.27, 0.13, 0.9), (0.42, 0.8, 1.0)], fade=0.02),
            BRIGHT,
            vibrato=(7.0, 0.3),
            breath=0.15,
            seed=4,
        ),
        # Mee-ow: up, then a long slide down.
        "cat": voice(
            [(0.0, 480.0), (0.3, 820.0), (0.5, 760.0), (1.0, 420.0)],
            [(0.0, 0.0), (0.08, 0.6), (0.35, 1.0), (0.8, 0.7), (1.05, 0.0)],
            (1.0, 0.55, 0.4, 0.2),
            vibrato=(5.5, 0.2),
            breath=0.05,
            seed=5,
        ),
        # Hoo... hoo-hoo: low, round and breathy.
        "owl": voice(
            [(0.0, 400.0), (0.35, 380.0), (0.6, 410.0), (0.86, 400.0), (1.35, 360.0)],
            notes([(0.0, 0.38, 1.0), (0.6, 0.18, 0.8), (0.86, 0.5, 1.0)], fade=0.06),
            FLUTE,
            breath=0.15,
            seed=6,
        ),
        # Beep beep: two blasts of a two-note horn.
        "horn": mix(
            voice(
                [(0.0, 420.0)],
                notes([(0.0, 0.28, 0.6), (0.4, 0.4, 0.6)], fade=0.015),
                BRASS,
            ),
            voice(
                [(0.0, 528.0)],
                notes([(0.0, 0.28, 0.5), (0.4, 0.4, 0.5)], fade=0.015),
                BRASS,
            ),
        ),
        # Wheee... and back down.
        "slide_whistle": voice(
            [(0.0, 420.0), (0.85, 1400.0), (1.0, 1400.0), (1.7, 480.0)],
            [(0.0, 0.0), (0.05, 0.9), (1.65, 0.9), (1.75, 0.0)],
            FLUTE,
            vibrato=(6.0, 0.15),
            breath=0.04,
            seed=7,
        ),
        # Ding... dong: two bell notes, ringing on.
        "doorbell": mix(
            tone(E5, 1.0, 0.4, WARM_CHORD, bright_decay=0.15),
            at(0.55, tone(C5, 1.3, 0.5, WARM_CHORD, bright_decay=0.18)),
        ),
        # Wooooo-oooo: wavering up and down, breathy.
        "ghost": voice(
            [(0.0, 300.0), (0.6, 460.0), (1.1, 340.0), (1.6, 500.0), (2.2, 280.0)],
            [(0.0, 0.0), (0.4, 0.8), (1.0, 1.0), (1.8, 0.9), (2.3, 0.0)],
            (1.0, 0.2, 0.08),
            vibrato=(5.0, 0.6),
            breath=0.2,
            seed=8,
        ),
        # Whoo-whooo, then chuff chuff chuff chuff: a whistle chord and puffs of steam.
        "train": mix(
            *(
                voice(
                    [(0.0, hz)],
                    notes([(0.0, 0.32, 0.4), (0.4, 0.55, 0.4)], fade=0.04),
                    FLUTE,
                    breath=0.15,
                    seed=9 + i,
                )
                for i, hz in enumerate((554.4, 698.5, 880.0))
            ),
            *(at(1.05 + 0.22 * i, scaled(0.8, noise(0.16, 0.06, smoothing=0.35, seed=20 + i))) for i in range(4)),
        ),
    }


def menu_sounds() -> dict[str, Signal]:
    return {
        # Played at the new volume when the player changes it on the Sound screen.
        "volume_check": tone(A5, 0.15, 0.06, SOFT, bright_decay=0.025),
        # Soft two-note bubble pop when a player sends a quick emote.
        "emote": mix(
            tone(G5, 0.085, 0.032, SOFT, glide=1.32, bright_decay=0.018),
            at(0.03, scaled(0.7, tone(C6, 0.07, 0.028, SOFT, glide=1.12))),
        ),
    }


def curvefever_sounds() -> dict[str, Signal]:
    return {
        # Crisp arcade crunch + downward zap when a curve crashes into a wall or trail.
        "crash": mix(
            scaled(0.8, noise(0.22, 0.065, smoothing=0.35, seed=41)),
            tone(340.0, 0.22, 0.075, BRIGHT, glide=0.28, bright_decay=0.05),
            scaled(0.5, tone(140.0, 0.24, 0.085, SOFT, glide=0.45)),
        ),
        # Bright rising three-note arcade chime when grabbing a power-up orb.
        "powerup": mix(
            tone(E5, 0.1, 0.045, SOFT, bright_decay=0.02),
            at(0.05, tone(G5, 0.1, 0.045, SOFT, bright_decay=0.02)),
            at(0.10, tone(C6, 0.14, 0.06, SOFT, bright_decay=0.03)),
        ),
        # Airy shimmering sweep when Clear Trails wipes the arena.
        "clear": mix(
            scaled(0.55, noise(0.28, 0.1, smoothing=0.65, seed=42)),
            tone(C5, 0.28, 0.12, WARM_CHORD, glide=2.0, bright_decay=0.08),
            at(0.06, scaled(0.65, tone(G5, 0.24, 0.1, SOFT, glide=1.5))),
        ),
    }


SOUNDS: Final[dict[Path, Callable[[], dict[str, Signal]]]] = {
    ASSETS / "two_player_pong": pong_sounds,
    ASSETS / "racing": racing_sounds,
    ASSETS / "shootout": shootout_sounds,
    ASSETS / "sumo": sumo_sounds,
    ASSETS / "mimic": mimic_sounds,
    ASSETS / "curvefever": curvefever_sounds,
    ASSETS: minigame_sounds,
    MENU_ASSETS: menu_sounds,
}


def main() -> None:
    for folder, make in SOUNDS.items():
        for name, signal in make().items():
            save(folder / f"{name}.wav", signal)


if __name__ == "__main__":
    main()
