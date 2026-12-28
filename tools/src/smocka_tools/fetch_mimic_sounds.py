"""Download, decode, trim, and normalize Mimic's sound clips into assets/minigames/mimic/.

Every clip is a real recording under CC0 1.0 or Public Domain (see CREDITS.md for sources and
attributions). Run from the repository root:

    uv run --project tools fetch-mimic-sounds

Needs Python's standard library and `gst-launch-1.0` (with decodebin, audioconvert, audioresample,
and wavenc) on PATH. Each clip is converted to a 44.1 kHz, 16-bit mono WAV file with a 15 ms
fade-in/fade-out and peak-normalized to 0.85 headroom.
"""

import struct
import subprocess
import tempfile
import time
import urllib.request
import wave
from dataclasses import dataclass
from pathlib import Path
from typing import Final

RATE: Final[int] = 44_100
HEADROOM: Final[float] = 0.85
FADE_SECS: Final[float] = 0.015
OUT_DIR: Final[Path] = Path("assets/minigames/mimic")
USER_AGENT: Final[str] = "smocka-sound-fetcher/1.0 (https://github.com/prokie/smocka)"


@dataclass(frozen=True)
class ClipSource:
    """One Mimic clip's remote source, license metadata, and trim window in seconds."""

    name: str
    url: str
    source_page: str
    author: str
    license: str
    start_s: float
    end_s: float


# Keep in step with minigames::mimic::config::CLIPS and CREDITS.md.
CLIPS: Final[tuple[ClipSource, ...]] = (
    ClipSource(
        name="siren",
        url="https://cdn.freesound.org/previews/70/70938_533680-hq.mp3",
        source_page="https://freesound.org/people/guitarguy1985/sounds/70938/",
        author="guitarguy1985",
        license="CC0 1.0",
        start_s=0.25,
        end_s=3.20,
    ),
    ClipSource(
        name="cuckoo",
        url="https://cdn.freesound.org/previews/371/371784_5302340-hq.mp3",
        source_page="https://freesound.org/people/Iamgiorgio/sounds/371784/",
        author="Iamgiorgio",
        license="CC0 1.0",
        start_s=0.50,
        end_s=3.45,
    ),
    ClipSource(
        name="dog",
        url="https://cdn.freesound.org/previews/517/517128_5026978-hq.mp3",
        source_page="https://freesound.org/people/Wdomino/sounds/517128/",
        author="Wdomino",
        license="CC0 1.0",
        start_s=0.10,
        end_s=1.30,
    ),
    ClipSource(
        name="cow",
        url="https://cdn.freesound.org/previews/700/700380_13818935-hq.mp3",
        source_page="https://freesound.org/people/manofham/sounds/700380/",
        author="manofham",
        license="CC0 1.0",
        start_s=0.55,
        end_s=1.80,
    ),
    ClipSource(
        name="rooster",
        url="https://cdn.freesound.org/previews/435/435508_1196020-hq.mp3",
        source_page="https://freesound.org/people/BenjaminNelan/sounds/435508/",
        author="BenjaminNelan",
        license="CC0 1.0",
        start_s=0.10,
        end_s=1.85,
    ),
    ClipSource(
        name="cat",
        url="https://cdn.freesound.org/previews/110/110011_1537422-hq.mp3",
        source_page="https://freesound.org/people/tuberatanka/sounds/110011/",
        author="tuberatanka",
        license="CC0 1.0",
        start_s=0.10,
        end_s=1.25,
    ),
    ClipSource(
        name="owl",
        url="https://cdn.freesound.org/previews/558/558397_556505-hq.mp3",
        source_page="https://freesound.org/people/Gerent/sounds/558397/",
        author="Gerent",
        license="CC0 1.0",
        start_s=1.00,
        end_s=3.40,
    ),
    ClipSource(
        name="horn",
        url="https://upload.wikimedia.org/wikipedia/commons/8/8c/Car_Horn.wav",
        source_page="https://commons.wikimedia.org/wiki/File:Car_Horn.wav",
        author="15HPanska_Ruttner_Jan",
        license="CC0 1.0",
        start_s=0.40,
        end_s=2.35,
    ),
    ClipSource(
        name="slide_whistle",
        url="https://cdn.freesound.org/previews/517/517633_8031303-hq.mp3",
        source_page="https://freesound.org/people/SamuelGremaud/sounds/517633/",
        author="SamuelGremaud",
        license="CC0 1.0",
        start_s=0.35,
        end_s=2.30,
    ),
    ClipSource(
        name="doorbell",
        url="https://upload.wikimedia.org/wikipedia/commons/f/f5/Doorbell-classic-dingdong.ogg",
        source_page="https://commons.wikimedia.org/wiki/File:Doorbell-classic-dingdong.ogg",
        author="Unknown (Public domain)",
        license="Public domain",
        start_s=0.05,
        end_s=2.85,
    ),
    ClipSource(
        name="ghost",
        url="https://cdn.freesound.org/previews/639/639426_5685306-hq.mp3",
        source_page="https://freesound.org/people/LaurenPonder/sounds/639426/",
        author="LaurenPonder",
        license="CC0 1.0",
        start_s=0.40,
        end_s=2.70,
    ),
    ClipSource(
        name="train",
        url="https://upload.wikimedia.org/wikipedia/commons/c/c6/Parovoz_sound.ogg",
        source_page="https://commons.wikimedia.org/wiki/File:Parovoz_sound.ogg",
        author="Alex Alex Lep",
        license="Public domain",
        start_s=0.00,
        end_s=2.95,
    ),
)


def download(url: str, dest: Path) -> None:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=30) as response:
        dest.write_bytes(response.read())


def decode_to_wav(src: Path, dst: Path) -> None:
    subprocess.run(
        [
            "gst-launch-1.0",
            "-q",
            "filesrc",
            f"location={src}",
            "!",
            "decodebin",
            "!",
            "audioconvert",
            "!",
            "audioresample",
            "!",
            f"audio/x-raw,format=S16LE,channels=1,rate={RATE}",
            "!",
            "wavenc",
            "!",
            "filesink",
            f"location={dst}",
        ],
        check=True,
    )


def trim_and_normalize(src: Path, dst: Path, start_s: float, end_s: float) -> float:
    with wave.open(str(src), "rb") as reader:
        count = reader.getnframes()
        samples = struct.unpack(f"<{count}h", reader.readframes(count))

    start = max(0, round(start_s * RATE))
    end = min(count, round(end_s * RATE))
    segment = [sample / 32768.0 for sample in samples[start:end]]
    if not segment:
        raise ValueError(f"Empty trim range ({start_s}..{end_s}) for {dst.name}")

    fade = min(round(FADE_SECS * RATE), len(segment) // 2)
    for i in range(fade):
        factor = i / fade
        segment[i] *= factor
        segment[-1 - i] *= factor

    peak = max(abs(sample) for sample in segment) or 1.0
    gain = HEADROOM / peak
    frames = bytearray()
    for sample in segment:
        clamped = max(-32768, min(32767, round(sample * gain * 32767.0)))
        frames.extend(struct.pack("<h", clamped))

    dst.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(dst), "wb") as writer:
        writer.setnchannels(1)
        writer.setsampwidth(2)
        writer.setframerate(RATE)
        writer.writeframes(bytes(frames))
    return len(segment) / RATE


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="smocka-mimic-") as tmp:
        tmp_dir = Path(tmp)
        for index, clip in enumerate(CLIPS):
            if index > 0:
                time.sleep(0.4)
            ext = Path(clip.url).suffix or ".audio"
            raw_path = tmp_dir / f"{clip.name}{ext}"
            decoded_path = tmp_dir / f"{clip.name}.decoded.wav"
            out_path = OUT_DIR / f"{clip.name}.wav"
            download(clip.url, raw_path)
            decode_to_wav(raw_path, decoded_path)
            secs = trim_and_normalize(decoded_path, out_path, clip.start_s, clip.end_s)
            print(f"{out_path}: {secs:.2f} s ({clip.license}, {clip.author})")


if __name__ == "__main__":
    main()
