"""Make the placeholder sounds for the minigames and menus: short synthesised beeps, chimes and
thumps.

Each sound is built from sine tones and noise, shaped by a quick fade in and a decay, and saved as
a 16-bit mono WAV file next to the minigame's art (assets/minigames/<minigame>/), or in
assets/menu/. The engine sound loops, so it holds a whole number of cycles of every tone in it, and
noise that loops fades from its end into its start (`looped`).
Mimic's clips are real recordings fetched by `fetch_mimic_sounds.py` instead, and music isn't made
here. Run from the repository root:

    uv run --project tools make-sounds

Needs nothing outside Python's standard library. The noise is seeded, so the files come out the
same each time.
"""

import math
import random
import struct
import wave
from collections.abc import Callable, Sequence
from pathlib import Path
from typing import Final

type Signal = list[float]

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
        if strength and max(frequency, frequency * glide) * n < NYQUIST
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
        # Quick swish of cloth and feet when a gunner dodge rolls.
        "roll": mix(
            scaled(0.6, noise(0.20, 0.08, smoothing=0.72, seed=25)),
            at(0.05, scaled(0.5, noise(0.14, 0.05, smoothing=0.5, seed=26))),
            scaled(0.3, tone(150.0, 0.18, 0.07, SOFT, glide=1.7)),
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
        # Sumo charge (tachiai): deep resonant taiko stomp + forceful rush whoosh.
        "dash": mix(
            scaled(0.85, tone(92.0, 0.30, 0.11, SOFT, glide=0.58, bright_decay=0.04)),
            scaled(0.55, noise(0.24, 0.08, smoothing=0.68, seed=31)),
            scaled(0.35, tone(185.0, 0.16, 0.05, BRIGHT, glide=1.35, bright_decay=0.025)),
        ),
        # Belly clash (tsuppari): meaty low thump + crisp palm-slap crack.
        "clash": mix(
            scaled(0.90, tone(115.0, 0.20, 0.065, SOFT, glide=0.52, bright_decay=0.02)),
            scaled(0.70, noise(0.08, 0.022, smoothing=0.35, seed=32)),
            scaled(0.45, tone(420.0, 0.06, 0.018, BRIGHT, glide=0.65, bright_decay=0.01)),
        ),
        # Ring-out: crisp hyoshigi wood clack + deep falling gong thud.
        "ring_out": mix(
            scaled(0.65, tone(1520.0, 0.09, 0.025, BRIGHT, glide=0.92, bright_decay=0.015)),
            at(0.05, scaled(0.75, tone(110.0, 0.52, 0.20, WARM_CHORD, glide=0.55, bright_decay=0.09))),
            at(0.05, scaled(0.40, noise(0.18, 0.06, smoothing=0.78, seed=33))),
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


def dodge_sounds() -> dict[str, Signal]:
    return {
        # Deep, dull thud with a puff of smoke as a cannon fires.
        "cannon": mix(
            scaled(0.8, noise(0.26, 0.07, smoothing=0.88, seed=51)),
            tone(150.0, 0.24, 0.075, SOFT, glide=0.4, bright_decay=0.03),
        ),
        # Longer, rumbling blast as a bomb goes off.
        "blast": mix(
            scaled(0.45, noise(0.12, 0.03, smoothing=0.3, seed=52)),
            noise(0.6, 0.17, smoothing=0.92, seed=53),
            scaled(0.9, tone(95.0, 0.5, 0.15, SOFT, glide=0.45, bright_decay=0.05)),
        ),
        # Rising electric whine as another laser arm begins to burn.
        "laser": mix(
            tone(180.0, 0.5, 0.3, BRIGHT, glide=3.2, bright_decay=0.2),
            scaled(0.4, tone(187.0, 0.5, 0.3, BRIGHT, glide=3.2, bright_decay=0.2)),
        ),
        # Light springy hop.
        "jump": tone(300.0, 0.13, 0.05, SOFT, glide=1.9, bright_decay=0.025),
        # Zap and thump when a hazard hits someone.
        "hurt": mix(
            scaled(0.7, noise(0.12, 0.035, smoothing=0.45, seed=54)),
            tone(420.0, 0.2, 0.065, BRIGHT, glide=0.35, bright_decay=0.035),
        ),
        # Falling three-step tumble when someone is out.
        "knockout": mix(
            scaled(0.7, noise(0.2, 0.06, smoothing=0.8, seed=55)),
            tone(G5, 0.14, 0.06, BRIGHT, glide=0.8, bright_decay=0.03),
            at(0.11, tone(C5, 0.14, 0.06, BRIGHT, glide=0.8, bright_decay=0.03)),
            at(0.22, tone(G4 / 2.0, 0.36, 0.13, SOFT, glide=0.6, bright_decay=0.05)),
        ),
    }


def looped(seconds: float, smoothing: float, seed: int) -> Signal:
    """Steady noise that loops without a seam: what comes after its end is faded into its start."""
    length, fade = round(seconds * RATE), round(0.35 * RATE)
    clamped_smoothing = max(0.0, min(0.999, smoothing))
    rng = random.Random(seed)
    level = 0.0
    raw: Signal = []
    for _ in range(length + fade):
        level = clamped_smoothing * level + (1.0 - clamped_smoothing) * rng.uniform(-1.0, 1.0)
        raw.append(level)
    out = raw[:length]
    for i in range(fade):
        # Noise adds up by its power, so this keeps it as loud all the way through.
        share = i / fade * math.pi / 2.0
        out[i] = raw[i] * math.sin(share) + raw[length + i] * math.cos(share)
    peak = max(abs(value) for value in out)
    return [value / peak for value in out]


def swelling(signal: Signal, depth: float, waves: Sequence[tuple[int, float]]) -> Signal:
    """`signal`, `depth` (0 to 1) quieter and louder in turns. `waves` are how many times each wave
    does so over the whole signal, and where in it it starts, so it still loops."""
    length = len(signal)
    out: Signal = []
    for i, value in enumerate(signal):
        wave_sum = sum(math.sin(2.0 * math.pi * (times * i / length + shift)) for times, shift in waves)
        out.append(value * (1.0 - depth * (0.5 + 0.5 * wave_sum / len(waves))))
    return out


def skiing_sounds() -> dict[str, Signal]:
    return {
        # Skis hissing over the snow under the wind. Loops, as loud as you're fast.
        "skis": mix(
            scaled(0.42, swelling(looped(3.0, 0.25, seed=61), 0.35, ((5, 0.0), (8, 0.3)))),
            scaled(0.55, swelling(looped(3.0, 0.93, seed=62), 0.45, ((2, 0.1), (3, 0.6)))),
        ),
        # The avalanche: a deep rumble with cracks of snow in it. Loops, as loud as it's near.
        "rumble": mix(
            scaled(0.75, swelling(looped(4.0, 0.985, seed=63), 0.4, ((3, 0.0), (7, 0.4)))),
            scaled(0.30, swelling(looped(4.0, 0.9, seed=64), 0.7, ((9, 0.2), (13, 0.7)))),
        ),
        # A quick swish as skis leave the snow.
        "jump": mix(
            scaled(0.6, noise(0.2, 0.07, smoothing=0.5, seed=65)),
            scaled(0.35, tone(240.0, 0.18, 0.07, SOFT, glide=1.8, bright_decay=0.03)),
        ),
        # A soft thump and a spray of snow.
        "land": mix(
            scaled(0.7, noise(0.3, 0.09, smoothing=0.7, seed=66)),
            tone(120.0, 0.16, 0.045, SOFT, glide=0.55, bright_decay=0.02),
        ),
        # A knock on wood, then tumbling through the snow.
        "crash": mix(
            scaled(0.8, tone(210.0, 0.12, 0.03, BRIGHT, glide=0.7, bright_decay=0.015)),
            scaled(0.9, tone(85.0, 0.25, 0.07, SOFT, glide=0.5, bright_decay=0.03)),
            scaled(0.75, noise(0.5, 0.16, smoothing=0.75, seed=67)),
            at(0.2, scaled(0.45, noise(0.3, 0.09, smoothing=0.85, seed=68))),
            at(0.42, scaled(0.3, noise(0.3, 0.09, smoothing=0.85, seed=69))),
        ),
        # Two bright notes and a rush of air through a gate.
        "boost": mix(
            scaled(0.5, noise(0.45, 0.18, smoothing=0.5, seed=70)),
            scaled(0.6, tone(G5, 0.14, 0.06, SOFT, bright_decay=0.03)),
            at(0.07, scaled(0.6, tone(D6, 0.3, 0.12, SOFT, bright_decay=0.05))),
        ),
        # Padded jackets knocking together.
        "bump": mix(
            noise(0.14, 0.035, smoothing=0.9, seed=71),
            scaled(0.7, tone(130.0, 0.14, 0.04, SOFT, glide=0.6, bright_decay=0.02)),
        ),
        # Over the line: a rising arpeggio with sleigh bells on top.
        "finish": mix(
            *(at(0.09 * i, tone(note, 0.2, 0.09, BRIGHT, bright_decay=0.04)) for i, note in enumerate((G5, C6, E6))),
            at(0.27, tone(2.0 * G5, 0.7, 0.32, BRIGHT, bright_decay=0.1)),
            *(at(0.27 + 0.11 * i, scaled(0.18, noise(0.07, 0.02, smoothing=0.0, seed=72 + i))) for i in range(4)),
        ),
    }


def melee_sounds() -> dict[str, Signal]:
    return {
        # Crisp air whoosh for weapon swing.
        "swing": mix(
            scaled(0.75, noise(0.20, 0.06, smoothing=0.62, seed=81)),
            scaled(0.35, tone(240.0, 0.16, 0.05, SOFT, glide=0.55)),
        ),
        # Solid flesh/armour thud.
        "hit": mix(
            scaled(0.95, tone(140.0, 0.14, 0.04, SOFT, glide=0.45)),
            scaled(0.70, noise(0.10, 0.03, smoothing=0.72, seed=82)),
        ),
        # Dull wood + iron shield block.
        "block": mix(
            scaled(0.85, tone(320.0, 0.18, 0.05, BRIGHT, glide=0.85, bright_decay=0.03)),
            scaled(0.55, noise(0.08, 0.02, smoothing=0.55, seed=83)),
        ),
        # Ringing metallic clash for a timed parry.
        "parry": mix(
            scaled(0.85, tone(1180.0, 0.36, 0.14, BRIGHT, bright_decay=0.09)),
            scaled(0.65, tone(1760.0, 0.28, 0.10, SOFT, bright_decay=0.07)),
            scaled(0.45, noise(0.09, 0.02, smoothing=0.25, seed=84)),
        ),
        # Cracking timber + falling iron shards when a shield shatters.
        "shield_break": mix(
            scaled(0.95, noise(0.32, 0.10, smoothing=0.42, seed=85)),
            scaled(0.80, tone(165.0, 0.22, 0.06, BRIGHT, glide=0.35, bright_decay=0.03)),
            at(0.08, scaled(0.55, tone(620.0, 0.16, 0.05, BRIGHT, glide=0.65))),
        ),
        # Quick bright chime on equipping a weapon or shield.
        "pickup": mix(
            scaled(0.65, tone(E5, 0.12, 0.05, BRIGHT, bright_decay=0.03)),
            at(0.06, scaled(0.70, tone(A5, 0.22, 0.09, BRIGHT, bright_decay=0.05))),
        ),
        # Heavy knockout bell/impact.
        "knockout": mix(
            scaled(0.95, tone(105.0, 0.42, 0.14, BRIGHT, glide=0.55, bright_decay=0.06)),
            scaled(0.60, tone(440.0, 0.38, 0.16, SOFT, bright_decay=0.10)),
            scaled(0.65, noise(0.24, 0.07, smoothing=0.65, seed=86)),
        ),
    }


def minigolf_sounds() -> dict[str, Signal]:
    return {
        # Crisp wooden/iron club "tock".
        "putt": mix(
            scaled(0.85, tone(540.0, 0.09, 0.025, BRIGHT, glide=0.72, bright_decay=0.02)),
            scaled(0.55, noise(0.05, 0.015, smoothing=0.45, seed=91)),
        ),
        # Snappy timber rail bounce.
        "bounce": mix(
            scaled(0.75, tone(340.0, 0.08, 0.025, SOFT, glide=0.85)),
            scaled(0.45, noise(0.05, 0.015, smoothing=0.58, seed=92)),
        ),
        # Lively pinball-style brass bumper boing.
        "bumper": mix(
            scaled(0.85, tone(620.0, 0.22, 0.08, BRIGHT, glide=1.35, bright_decay=0.06)),
            scaled(0.55, tone(930.0, 0.18, 0.07, SOFT, glide=1.25)),
        ),
        # Water hazard splash.
        "splash": mix(
            scaled(0.90, noise(0.38, 0.14, smoothing=0.35, seed=93)),
            scaled(0.45, tone(220.0, 0.24, 0.08, SOFT, glide=0.45)),
        ),
        # Classic cup rattle + cheerful chime.
        "cup": mix(
            scaled(0.65, tone(480.0, 0.07, 0.02, BRIGHT, glide=0.90)),
            at(0.06, scaled(0.75, tone(C5, 0.18, 0.07, BRIGHT, bright_decay=0.05))),
            at(0.14, scaled(0.80, tone(G5, 0.28, 0.12, BRIGHT, bright_decay=0.08))),
        ),
        # Bright ascending boost pad whoosh.
        "boost": mix(
            scaled(0.70, tone(360.0, 0.26, 0.09, BRIGHT, glide=2.1, bright_decay=0.08)),
            scaled(0.45, noise(0.20, 0.07, smoothing=0.50, seed=94)),
        ),
        # Celebratory Hole-in-One arpeggio fanfare.
        "hole_in_one": mix(
            scaled(0.70, tone(C5, 0.16, 0.06, BRIGHT, bright_decay=0.04)),
            at(0.08, scaled(0.75, tone(E5, 0.18, 0.07, BRIGHT, bright_decay=0.05))),
            at(0.16, scaled(0.80, tone(G5, 0.20, 0.08, BRIGHT, bright_decay=0.06))),
            at(0.24, scaled(0.90, tone(C6, 0.42, 0.18, BRIGHT, bright_decay=0.12))),
        ),
    }


def obstacle_course_sounds() -> dict[str, Signal]:
    return {
        # Crisp springy parkour jump.
        "jump": mix(
            scaled(0.75, tone(310.0, 0.14, 0.05, SOFT, glide=1.75)),
            scaled(0.35, noise(0.06, 0.02, smoothing=0.55, seed=101)),
        ),
        # Air-dive whoosh lunge.
        "dive": mix(
            scaled(0.70, noise(0.18, 0.06, smoothing=0.48, seed=102)),
            scaled(0.50, tone(420.0, 0.16, 0.05, BRIGHT, glide=0.65)),
        ),
        # High trampoline boing!
        "bounce": mix(
            scaled(0.85, tone(240.0, 0.28, 0.10, BRIGHT, glide=2.6, bright_decay=0.08)),
            scaled(0.55, tone(480.0, 0.22, 0.08, SOFT, glide=2.0)),
        ),
        # Padded Wipeout hazard bonk.
        "hit": mix(
            scaled(0.95, tone(155.0, 0.18, 0.05, SOFT, glide=0.52)),
            scaled(0.65, noise(0.12, 0.035, smoothing=0.65, seed=103)),
        ),
        # Bright two-note checkpoint chime.
        "checkpoint": mix(
            scaled(0.70, tone(E5, 0.14, 0.05, BRIGHT, bright_decay=0.04)),
            at(0.08, scaled(0.80, tone(A5, 0.24, 0.10, BRIGHT, bright_decay=0.07))),
        ),
        # Soft cloud respawn pop.
        "respawn": mix(
            scaled(0.65, noise(0.20, 0.07, smoothing=0.62, seed=104)),
            scaled(0.55, tone(380.0, 0.18, 0.06, SOFT, glide=1.35)),
        ),
        # Celebratory finish line fanfare.
        "finish": mix(
            scaled(0.75, tone(C5, 0.15, 0.06, BRIGHT, bright_decay=0.04)),
            at(0.08, scaled(0.80, tone(E5, 0.16, 0.06, BRIGHT, bright_decay=0.05))),
            at(0.16, scaled(0.85, tone(G5, 0.18, 0.07, BRIGHT, bright_decay=0.06))),
            at(0.24, scaled(0.92, tone(C6, 0.38, 0.16, BRIGHT, bright_decay=0.10))),
        ),
    }


def bell(frequency: float, seconds: float, decay: float) -> Signal:
    """A small bronze bell: its partials aren't in tune with each other, and the high ones die first."""
    partials = [
        (0.5, 0.35, 1.0),
        (1.0, 1.0, 0.8),
        (1.19, 0.55, 0.6),
        (1.5, 0.3, 0.5),
        (2.0, 0.6, 0.4),
        (2.67, 0.3, 0.2),
    ]
    return mix(
        *(
            scaled(0.4 * strength, tone(frequency * ratio, seconds, decay * lasts))
            for ratio, strength, lasts in partials
        ),
        scaled(0.12, noise(0.02, 0.006, smoothing=0.1, seed=111)),
    )


def blend_in_sounds() -> dict[str, Signal]:
    return {
        # A hand bell over a stop, rung twice. Played at a different speed for each stop.
        "bell": mix(bell(A5, 1.3, 0.42), at(0.24, scaled(0.75, bell(A5, 1.1, 0.36)))),
        # A quiet, private "that's done".
        "chime": mix(
            scaled(0.55, tone(E5, 0.16, 0.06, SOFT)),
            at(0.07, scaled(0.60, tone(A5, 0.18, 0.07, SOFT))),
            at(0.14, scaled(0.70, tone(E6, 0.40, 0.15, SOFT, bright_decay=0.08))),
        ),
        # Coat tails flapping.
        "pounce": mix(
            scaled(0.95, noise(0.26, 0.09, smoothing=0.62, seed=112)),
            scaled(0.50, tone(190.0, 0.24, 0.09, SOFT, glide=2.2)),
        ),
        # Got one: a thump and a flourish.
        "catch": mix(
            scaled(0.95, tone(140.0, 0.20, 0.06, SOFT, glide=0.5)),
            scaled(0.60, noise(0.14, 0.04, smoothing=0.60, seed=113)),
            at(0.10, scaled(0.55, tone(G4, 0.14, 0.06, BRIGHT, bright_decay=0.04))),
            at(0.19, scaled(0.60, tone(C5, 0.14, 0.06, BRIGHT, bright_decay=0.04))),
            at(0.28, scaled(0.70, tone(E5, 0.42, 0.17, BRIGHT, bright_decay=0.10))),
        ),
        # Not one: a thump and a sorry slide down.
        "blunder": mix(
            scaled(0.95, tone(120.0, 0.20, 0.06, SOFT, glide=0.5)),
            scaled(0.60, noise(0.14, 0.04, smoothing=0.65, seed=114)),
            at(0.14, scaled(0.55, tone(311.1, 0.22, 0.14, BRIGHT, glide=0.94))),
            at(0.38, scaled(0.60, tone(277.2, 0.55, 0.26, BRIGHT, glide=0.72))),
        ),
    }


def swept(seconds: float, rise: float, decay: float, smoothing: float, seed: int) -> Signal:
    """Noise at full scale that swells for `rise` seconds, then dies away like `noise`."""
    # It never dies away by itself, so all of the shape comes from below.
    steady = noise(seconds, 1e9, smoothing, seed)
    peak = max(abs(value) for value in steady)
    out: Signal = []
    for i, value in enumerate(steady):
        t = i / RATE
        swell = (t / rise) ** 2 if t < rise else math.exp(-(t - rise) / decay)
        out.append(value / peak * swell)
    return out


def brass(frequency: float, seconds: float, attack: float = 0.09, bend: float = 1.0) -> Signal:
    """A horn call: two horns slightly out of tune, that get brighter as they're blown harder, and
    slide up from `frequency * bend` into the note."""
    out: Signal = []
    phases = [0.0, 0.0]
    for i in range(round(seconds * RATE)):
        t = i / RATE
        blown = min(1.0, t / attack) * min(1.0, (seconds - t) / (0.30 * seconds))
        slide = 1.0 + (bend - 1.0) * math.exp(-t / 0.07)
        wobble = 1.0 + 0.004 * math.sin(2.0 * math.pi * 5.1 * t) * min(1.0, t / 0.5)
        value = 0.0
        for k, detune in enumerate((0.997, 1.004)):
            phases[k] += 2.0 * math.pi * frequency * detune * slide * wobble / RATE
            for n in range(1, 9):
                value += (0.72 - 0.30 * (1.0 - blown)) ** (n - 1) * math.sin(n * phases[k])
        out.append(value * blown * 0.16)
    return out


def crackle(seconds: float, count: int, low: float, high: float, seed: int) -> Signal:
    """`count` splinters of ice, fewer and quieter towards the end, ringing between `low` and `high`
    Hz."""
    rng = random.Random(seed)
    pieces: list[Signal] = []
    for _ in range(count):
        when = seconds * rng.random() ** 2
        pitch = low * (high / low) ** rng.random()
        ring = tone(pitch, 0.10, rng.uniform(0.012, 0.035), SOFT, glide=0.96)
        pieces.append(at(when, scaled(rng.uniform(0.3, 1.0) * (1.0 - 0.7 * when / seconds), ring)))
    return mix(*pieces)


def icefall_sounds() -> dict[str, Signal]:
    # The game plays most of them a little higher or lower each time.
    a2, d3, a3, d4, f4, a4 = 110.0, 146.83, 220.0, 293.66, 349.23, 440.0
    return {
        # Kestrel's bow: the string's twang and the arrow leaving.
        "bow": mix(
            scaled(0.75, tone(196.0, 0.20, 0.05, BRIGHT, glide=0.82, bright_decay=0.02)),
            scaled(0.55, noise(0.16, 0.05, smoothing=0.45, seed=121)),
            scaled(0.30, tone(620.0, 0.05, 0.012, SOFT, glide=0.6)),
        ),
        # Tempest's spark: a zap with a hum under it.
        "spark": mix(
            scaled(0.60, tone(920.0, 0.22, 0.07, BRIGHT, glide=0.34, bright_decay=0.05)),
            scaled(0.40, tone(1385.0, 0.14, 0.04, BRIGHT, glide=0.40)),
            scaled(0.45, noise(0.14, 0.035, smoothing=0.10, seed=122)),
        ),
        # Warden's short sword.
        "sword": mix(
            scaled(0.85, swept(0.20, 0.05, 0.045, smoothing=0.40, seed=123)),
            scaled(0.18, tone(1480.0, 0.24, 0.08, SOFT, glide=0.98)),
        ),
        # Bellringer heaving the bell around: slow air, and a faint hum of bronze.
        "bell_swing": mix(
            scaled(0.90, swept(0.46, 0.20, 0.09, smoothing=0.80, seed=124)),
            at(0.16, scaled(0.35, bell(196.0, 0.8, 0.22))),
        ),
        "arrow_hit": mix(
            scaled(0.80, tone(310.0, 0.10, 0.022, BRIGHT, glide=0.6, bright_decay=0.010)),
            scaled(0.50, noise(0.06, 0.014, smoothing=0.40, seed=125)),
        ),
        "spark_burst": mix(
            scaled(0.95, noise(0.34, 0.08, smoothing=0.62, seed=126)),
            scaled(0.70, tone(210.0, 0.26, 0.07, BRIGHT, glide=0.42, bright_decay=0.04)),
            at(0.02, scaled(0.40, crackle(0.24, 9, 1500.0, 4200.0, seed=127))),
        ),
        # Half-frozen water slapping down.
        "slush": mix(
            scaled(1.20, noise(0.28, 0.07, smoothing=0.72, seed=128)),
            scaled(0.45, tone(330.0, 0.16, 0.04, SOFT, glide=0.40)),
        ),
        # A chip out of a frostborn.
        "ice_hit": mix(
            scaled(0.55, noise(0.07, 0.016, smoothing=0.25, seed=129)),
            scaled(0.70, tone(1240.0, 0.12, 0.024, SOFT, glide=0.88)),
            at(0.012, scaled(0.45, tone(2150.0, 0.10, 0.020, SOFT, glide=0.94))),
        ),
        # A frostborn going to pieces.
        "ice_break": mix(
            scaled(0.90, noise(0.22, 0.045, smoothing=0.30, seed=130)),
            scaled(0.70, tone(260.0, 0.18, 0.045, BRIGHT, glide=0.55, bright_decay=0.02)),
            at(0.02, scaled(0.70, crackle(0.55, 22, 1300.0, 5200.0, seed=131))),
        ),
        # Five strings in a row and a gust of feathers.
        "volley": mix(
            *(
                at(0.018 * i, scaled(0.45, tone(174.0 + 22.0 * i, 0.24, 0.06, BRIGHT, glide=0.8, bright_decay=0.025)))
                for i in range(5)
            ),
            scaled(0.90, swept(0.42, 0.07, 0.10, smoothing=0.42, seed=132)),
        ),
        # The crack, then the roll of it over the mountains.
        "thunder": mix(
            scaled(1.20, noise(0.20, 0.035, smoothing=0.08, seed=133)),
            scaled(0.90, tone(130.0, 0.50, 0.14, BRIGHT, glide=0.35, bright_decay=0.05)),
            at(0.04, scaled(0.85, swept(2.2, 0.10, 0.55, smoothing=0.965, seed=134))),
            at(0.30, scaled(0.40, swept(1.8, 0.30, 0.45, smoothing=0.985, seed=135))),
        ),
        # Warden's rally: a rising call and a warm glow.
        "rally": mix(
            scaled(0.75, brass(d4, 0.34)),
            at(0.24, scaled(0.95, brass(a4, 0.85))),
            at(0.26, scaled(0.35, tone(a4 * 2.0, 0.9, 0.30, WARM_CHORD))),
            at(0.26, scaled(0.30, tone(d4 * 4.0, 0.9, 0.26, WARM_CHORD))),
        ),
        # Bellringer's toll, struck with everything they have.
        "toll": mix(
            scaled(1.0, bell(174.6, 2.4, 0.80)),
            scaled(0.55, bell(261.6, 1.6, 0.45)),
            scaled(0.80, tone(82.0, 0.40, 0.10, SOFT, glide=0.55)),
        ),
        "hurt": mix(
            scaled(0.90, tone(180.0, 0.16, 0.045, SOFT, glide=0.55)),
            scaled(0.60, noise(0.10, 0.030, smoothing=0.60, seed=136)),
        ),
        "down": mix(
            scaled(0.90, tone(98.0, 0.55, 0.18, BRIGHT, glide=0.60, bright_decay=0.07)),
            scaled(0.50, brass(a3, 0.55, bend=1.06)),
            at(0.30, scaled(0.60, brass(d3, 0.95, bend=1.10))),
            scaled(0.70, noise(0.30, 0.08, smoothing=0.80, seed=137)),
        ),
        "up": mix(
            scaled(0.55, tone(d4, 0.22, 0.09, WARM_CHORD)),
            at(0.09, scaled(0.60, tone(a4, 0.24, 0.10, WARM_CHORD))),
            at(0.18, scaled(0.75, tone(d4 * 2.0, 0.60, 0.22, WARM_CHORD))),
            scaled(0.35, swept(0.45, 0.25, 0.08, smoothing=0.50, seed=138)),
        ),
        # A spitter's wet cough.
        "spit": mix(
            scaled(0.90, noise(0.20, 0.050, smoothing=0.75, seed=139)),
            scaled(0.75, tone(150.0, 0.22, 0.07, BRIGHT, glide=2.3, bright_decay=0.05)),
        ),
        # Something big breathing through a throat of ice.
        "growl": growl(1.0),
        # A foot of ice the size of a barrel.
        "stomp": mix(
            scaled(1.0, tone(72.0, 0.36, 0.09, SOFT, glide=0.55)),
            scaled(1.3, noise(0.22, 0.05, smoothing=0.88, seed=140)),
            at(0.03, scaled(0.18, crackle(0.22, 6, 900.0, 2400.0, seed=141))),
        ),
        "slam": mix(
            scaled(1.1, tone(58.0, 1.0, 0.26, BRIGHT, glide=0.50, bright_decay=0.06)),
            scaled(1.1, noise(0.40, 0.08, smoothing=0.55, seed=142)),
            at(0.03, scaled(0.70, swept(1.5, 0.06, 0.40, smoothing=0.97, seed=143))),
            at(0.05, scaled(0.55, crackle(0.9, 26, 700.0, 3600.0, seed=144))),
        ),
        # Ice on oak and iron.
        "gate_hit": mix(
            scaled(1.0, tone(96.0, 0.34, 0.085, BRIGHT, glide=0.72, bright_decay=0.04)),
            scaled(0.75, noise(0.14, 0.035, smoothing=0.74, seed=145)),
            at(0.02, scaled(0.28, tone(415.0, 0.30, 0.09, BRIGHT, bright_decay=0.05))),
        ),
        "gate_break": mix(
            scaled(1.1, tone(74.0, 0.9, 0.24, BRIGHT, glide=0.45, bright_decay=0.08)),
            scaled(1.0, noise(0.50, 0.12, smoothing=0.45, seed=146)),
            *(
                at(0.05 + 0.075 * i, scaled(0.75 - 0.08 * i, noise(0.10, 0.018, smoothing=0.35, seed=147 + i)))
                for i in range(7)
            ),
            at(0.10, scaled(0.40, tone(330.0, 0.70, 0.20, BRIGHT, glide=0.8, bright_decay=0.10))),
            at(0.35, scaled(0.60, tone(64.0, 0.60, 0.14, SOFT, glide=0.6))),
        ),
        # The bar dropping back into its brackets.
        "gate_mended": mix(
            scaled(0.80, tone(150.0, 0.24, 0.05, BRIGHT, glide=0.8, bright_decay=0.025)),
            at(0.16, scaled(1.0, tone(110.0, 0.34, 0.08, BRIGHT, glide=0.8, bright_decay=0.04))),
            at(0.18, scaled(0.45, noise(0.12, 0.03, smoothing=0.70, seed=155))),
            at(0.32, scaled(0.50, tone(d4, 0.70, 0.26, WARM_CHORD))),
            at(0.32, scaled(0.40, tone(a4, 0.70, 0.24, WARM_CHORD))),
        ),
        # Water on coals.
        "heart_hit": mix(
            scaled(0.75, swept(0.85, 0.03, 0.22, smoothing=0.05, seed=156)),
            scaled(0.90, tone(120.0, 0.34, 0.09, SOFT, glide=0.55)),
        ),
        # The horde's horn from over the lake, low and a little off.
        "horn": mix(
            scaled(0.95, brass(a2, 1.9, attack=0.22, bend=0.90)),
            scaled(0.55, brass(a2 * 1.498, 1.9, attack=0.34, bend=0.90)),
            scaled(0.30, swept(1.9, 0.5, 0.7, smoothing=0.90, seed=157)),
        ),
        # The Colossus waking up under the lake.
        "colossus": mix(
            scaled(1.0, brass(a2 / 2.0, 3.0, attack=0.45, bend=0.84)),
            scaled(0.55, brass(a2 / 2.0 * 1.06, 3.0, attack=0.70, bend=0.84)),
            scaled(0.75, swept(3.2, 0.9, 0.8, smoothing=0.985, seed=158)),
            at(0.6, scaled(0.80, growl(0.52))),
            at(0.2, scaled(0.35, crackle(2.2, 40, 500.0, 2600.0, seed=159))),
        ),
        "bell_ready": mix(
            scaled(0.75, bell(a4, 1.4, 0.45)),
            at(0.22, scaled(0.85, bell(a4 * 1.335, 1.7, 0.55))),
        ),
        # The Great Bell, heard all the way across the lake.
        "great_bell": mix(
            scaled(1.0, bell(98.0, 4.6, 1.50)),
            scaled(0.50, bell(147.0, 3.6, 1.00)),
            scaled(0.75, tone(49.0, 1.2, 0.35, SOFT, glide=0.9)),
            at(1.55, scaled(0.65, bell(98.0, 3.0, 1.10))),
        ),
        # It lets go, comes down for a second and a half, and buries the lake.
        "avalanche": mix(
            scaled(0.55, noise(0.25, 0.04, smoothing=0.15, seed=160)),
            scaled(1.0, swept(6.2, 1.7, 1.25, smoothing=0.985, seed=161)),
            scaled(0.55, swept(6.2, 1.8, 0.95, smoothing=0.90, seed=162)),
            at(1.45, scaled(0.30, swept(4.2, 0.35, 1.05, smoothing=0.35, seed=163))),
            at(1.6, scaled(1.0, tone(46.0, 1.6, 0.45, SOFT, glide=0.7))),
        ),
        # The sun comes over the mountains.
        "dawn": mix(
            scaled(0.70, brass(d3, 3.4, attack=0.30)),
            scaled(0.60, brass(a3, 3.4, attack=0.30)),
            at(0.35, scaled(0.60, brass(d4, 3.05, attack=0.22))),
            at(0.70, scaled(0.60, brass(d4 * 1.26, 2.70, attack=0.22))),
            at(1.05, scaled(0.75, brass(a4, 2.35, attack=0.22))),
            at(1.05, scaled(0.35, bell(d4 * 4.0, 2.4, 0.70))),
        ),
        # The Heartfire goes out.
        "fell": mix(
            scaled(0.55, swept(1.8, 0.05, 0.55, smoothing=0.10, seed=164)),
            scaled(0.70, brass(d4, 0.75)),
            at(0.55, scaled(0.75, brass(f4 / 1.335, 0.85))),
            at(1.15, scaled(0.95, brass(d3, 2.0, attack=0.20, bend=1.05))),
            at(1.15, scaled(0.60, brass(d3 * 1.189, 2.0, attack=0.25))),
            at(1.15, scaled(0.90, bell(73.4, 2.6, 0.90))),
        ),
        # Wind over the lake and around the towers. Loops.
        "wind": mix(
            scaled(0.55, swelling(looped(9.0, 0.96, seed=165), 0.55, ((2, 0.0), (5, 0.35)))),
            scaled(0.22, swelling(looped(9.0, 0.72, seed=166), 0.80, ((3, 0.2), (4, 0.65)))),
        ),
        # A Rimewing rearing up: a rusty hinge the size of a door.
        "screech": mix(
            scaled(0.65, tone(790.0, 0.55, 0.20, BRIGHT, glide=0.60, bright_decay=0.12)),
            scaled(0.50, tone(850.0, 0.55, 0.18, BRIGHT, glide=0.56, bright_decay=0.10)),
            scaled(0.50, swept(0.60, 0.10, 0.16, smoothing=0.55, seed=168)),
        ),
        # A Chanter holding a note, and another one just off it.
        "chant": mix(
            scaled(0.75, brass(d3 * 1.189, 1.9, attack=0.45)),
            scaled(0.60, brass(a3 * 1.06, 1.9, attack=0.60)),
            at(0.55, scaled(0.35, bell(d4 * 2.12, 1.5, 0.55))),
            at(0.95, scaled(0.28, bell(a4 * 2.0, 1.2, 0.45))),
        ),
        # A Rumbler giving way all at once.
        "rumble": mix(
            scaled(1.1, noise(0.30, 0.055, smoothing=0.30, seed=169)),
            scaled(1.0, tone(88.0, 0.70, 0.18, BRIGHT, glide=0.40, bright_decay=0.05)),
            at(0.02, scaled(0.60, swept(1.1, 0.05, 0.28, smoothing=0.95, seed=170))),
            at(0.03, scaled(0.60, crackle(0.8, 28, 1100.0, 4800.0, seed=171))),
        ),
        # The falls crack, high up, and it runs along the ice.
        "ice_crack": mix(
            scaled(1.0, noise(0.12, 0.020, smoothing=0.10, seed=172)),
            scaled(0.75, tone(540.0, 0.60, 0.14, SOFT, glide=0.35)),
            at(0.16, scaled(0.80, noise(0.10, 0.018, smoothing=0.14, seed=173))),
            at(0.17, scaled(0.60, tone(700.0, 0.70, 0.16, SOFT, glide=0.28))),
            at(0.10, scaled(0.65, crackle(1.5, 34, 900.0, 4200.0, seed=174))),
            at(0.25, scaled(0.70, swept(1.8, 0.25, 0.50, smoothing=0.975, seed=175))),
        ),
        # A block of it hitting the flagstones.
        "ice_crash": mix(
            scaled(1.0, noise(0.24, 0.045, smoothing=0.34, seed=176)),
            scaled(0.95, tone(118.0, 0.38, 0.09, SOFT, glide=0.50)),
            scaled(0.50, tone(830.0, 0.22, 0.05, SOFT, glide=0.80)),
            at(0.02, scaled(0.80, crackle(0.75, 30, 1400.0, 5600.0, seed=177))),
        ),
        # The blizzard closing in from the lake.
        "gust": mix(
            scaled(0.95, swept(5.5, 1.5, 1.60, smoothing=0.955, seed=178)),
            scaled(0.50, swept(5.5, 1.9, 1.20, smoothing=0.80, seed=179)),
            at(0.4, scaled(0.22, tone(410.0, 3.6, 1.60, SOFT, glide=1.35))),
        ),
        # Claws under the courtyard, coming closer.
        "digging": mix(
            *(
                at(0.30 * i, scaled(0.35 + 0.07 * i, noise(0.16, 0.040, smoothing=0.80, seed=180 + i)))
                for i in range(9)
            ),
            *(at(0.30 * i + 0.03, scaled(0.30 + 0.06 * i, tone(64.0, 0.22, 0.06, SOFT, glide=0.7))) for i in range(9)),
            scaled(0.55, swept(2.9, 2.6, 0.12, smoothing=0.985, seed=189)),
        ),
        # The ground breaking open.
        "breach": mix(
            scaled(1.0, tone(78.0, 0.60, 0.15, BRIGHT, glide=0.50, bright_decay=0.05)),
            scaled(1.1, noise(0.36, 0.080, smoothing=0.62, seed=190)),
            at(0.03, scaled(0.55, crackle(0.8, 24, 500.0, 2600.0, seed=191))),
            at(0.12, scaled(0.50, growl(1.35))),
        ),
        # Warmth running up someone's arms.
        "ember": mix(
            scaled(0.55, tone(d4, 0.30, 0.10, WARM_CHORD)),
            at(0.06, scaled(0.55, tone(f4 * 1.06, 0.30, 0.10, WARM_CHORD))),
            at(0.12, scaled(0.65, tone(a4, 0.34, 0.12, WARM_CHORD))),
            at(0.18, scaled(0.75, tone(d4 * 2.0, 0.70, 0.24, WARM_CHORD))),
            scaled(0.45, swept(0.55, 0.12, 0.14, smoothing=0.35, seed=192)),
        ),
        # The Heartfire throwing out embers.
        "flare": mix(
            scaled(0.95, swept(1.4, 0.18, 0.36, smoothing=0.72, seed=193)),
            scaled(0.70, tone(92.0, 0.70, 0.22, SOFT, glide=0.75)),
            at(0.20, scaled(0.55, brass(d4, 1.2, attack=0.12))),
            at(0.32, scaled(0.60, brass(a4, 1.3, attack=0.12))),
            at(0.15, scaled(0.35, crackle(1.0, 24, 1200.0, 3800.0, seed=194))),
        ),
        # The Colossus, hurt and angry.
        "roar": mix(
            scaled(1.0, growl(0.42)),
            at(0.10, scaled(0.60, growl(0.63))),
            scaled(0.70, brass(a2 / 2.0, 1.9, attack=0.18, bend=0.72)),
            at(0.05, scaled(0.60, swept(2.3, 0.35, 0.60, smoothing=0.97, seed=195))),
            at(0.30, scaled(0.35, crackle(1.4, 34, 600.0, 3000.0, seed=196))),
        ),
    }


def growl(speed: float) -> Signal:
    """A rough, low throat: a buzz that flutters, `speed` times as high and as quick as a Brute's."""
    seconds = 0.75 / speed
    rough = swept(seconds, 1e-3, 1e9, smoothing=0.94, seed=167)
    out: Signal = []
    phase = 0.0
    for i, breath in enumerate(rough):
        t = i / RATE
        progress = t / seconds
        phase += 2.0 * math.pi * 78.0 * speed * (1.0 + 0.35 * math.sin(math.pi * progress)) / RATE
        flutter = 0.6 + 0.4 * math.sin(2.0 * math.pi * 23.0 * speed * t)
        buzz = sum(math.sin(n * phase) / n for n in range(1, 12))
        out.append((0.45 * buzz * flutter + 0.75 * breath) * math.sin(math.pi * progress) ** 0.7)
    return out


SOUNDS: Final[dict[Path, Callable[[], dict[str, Signal]]]] = {
    ASSETS / "two_player_pong": pong_sounds,
    ASSETS / "racing": racing_sounds,
    ASSETS / "shootout": shootout_sounds,
    ASSETS / "sumo": sumo_sounds,
    ASSETS / "curvefever": curvefever_sounds,
    ASSETS / "dodge": dodge_sounds,
    ASSETS / "skiing": skiing_sounds,
    ASSETS / "melee": melee_sounds,
    ASSETS / "minigolf": minigolf_sounds,
    ASSETS / "obstacle_course": obstacle_course_sounds,
    ASSETS / "blend_in": blend_in_sounds,
    ASSETS / "icefall": icefall_sounds,
    ASSETS: minigame_sounds,
    MENU_ASSETS: menu_sounds,
}


def main() -> None:
    for folder, make in SOUNDS.items():
        for name, signal in make().items():
            save(folder / f"{name}.wav", signal)


if __name__ == "__main__":
    main()
