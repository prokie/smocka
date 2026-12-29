"""Make the lobby thumbnails of the 3D minigames from the real game, without the HUD.

    uv run --project tools thumbnails                # all 3D minigames, tracks and arenas
    uv run --project tools thumbnails --only racing  # just those with "racing" in their path

The game captures each scene at 960x540 (see `src/thumbnails.rs`), and this script shrinks them to
480x270 in `assets/`. Shootout and Mimic are 2D and stay in `make_art.py`.
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[3]
ASSETS = ROOT / "assets"
THUMBNAIL_SIZE = (480, 270)


class Problem(Exception):
    """Something to tell the user, without a traceback."""


def end_of(log: Path, lines: int = 15) -> str:
    return "\n".join(log.read_text(encoding="utf-8", errors="replace").splitlines()[-lines:])


def make_thumbnails(only: str | None) -> None:
    if subprocess.run(["cargo", "build"], cwd=ROOT, check=False).returncode != 0:
        raise Problem("The game doesn't build.")

    staging = Path(tempfile.mkdtemp(prefix="smocka-thumbnails-"))
    log = staging / "game.log"
    command = ["cargo", "run", "--quiet", "--", f"--thumbnails={staging}"]
    if only:
        command.append(f"--only={only}")
    print("The game opens a window now, and closes it when it's done. You can use the computer meanwhile.")
    with log.open("w") as stderr:
        code = subprocess.run(command, cwd=ROOT, stderr=stderr, check=False).returncode
    if code != 0:
        raise Problem(f"The game stopped with an error. The end of {log}:\n{end_of(log)}")

    manifest = staging / "thumbnails.txt"
    if not manifest.exists():
        raise Problem(f"Manifest missing: {manifest}. See {log}")

    entries: list[tuple[str, str]] = []
    for line in manifest.read_text(encoding="utf-8").splitlines():
        raw_file, _, asset_path = line.partition(" ")
        if raw_file and asset_path:
            entries.append((raw_file, asset_path))

    missing = [asset for raw, asset in entries if not (staging / raw).exists()]
    if missing:
        raise Problem(f"Captures are missing: {', '.join(missing)}. See {log}")

    for raw_file, asset_path in entries:
        dest = ASSETS / asset_path
        dest.parent.mkdir(parents=True, exist_ok=True)
        with Image.open(staging / raw_file) as image:
            resized = image.convert("RGBA").resize(THUMBNAIL_SIZE, Image.Resampling.LANCZOS)
            resized.save(dest)
        print(f"Wrote {dest.relative_to(ROOT)} ({THUMBNAIL_SIZE[0]}x{THUMBNAIL_SIZE[1]})")

    shutil.rmtree(staging, ignore_errors=True)
    print(f"Updated {len(entries)} thumbnails.")


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="thumbnails",
        description="Make the 480x270 lobby thumbnails of the 3D minigames from the real game.",
    )
    parser.add_argument(
        "--only",
        metavar="NAMES",
        help="just thumbnails whose asset path contains any of these: racing,sumo",
    )
    args = parser.parse_args()
    try:
        make_thumbnails(args.only)
    except Problem as problem:
        sys.exit(f"{problem}")
    except KeyboardInterrupt:
        sys.exit("Stopped.")


if __name__ == "__main__":
    main()
