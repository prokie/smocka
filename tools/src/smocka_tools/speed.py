"""Record uncapped frame times in every minigame with bots, save them per commit, and compare runs.

    uv run --project tools speed record                 # the version that's checked out
    uv run --project tools speed record --only racing   # just matching minigames
    uv run --project tools speed compare main           # what got clearly slower than main
    uv run --project tools speed compare main other-branch

Results are kept in `speeds/`, in a folder for each commit, or in `uncommitted` if the game has
uncommitted changes. The game runs with VSync and the FPS cap off (`src/speed.rs`), records frame
times for a few seconds per minigame, and reports median and slowest 1% frame times.
"""

import argparse
import json
import shutil
import subprocess
import sys
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Self

ROOT = Path(__file__).resolve().parents[3]
SPEEDS = ROOT / "speeds"
UNCOMMITTED = "uncommitted"
# What the game is built from. Changes to anything else don't make it another version.
GAME = ["src", "crates", "assets", ".cargo", "build.rs", "Cargo.toml", "Cargo.lock"]
DEFAULT_SECONDS = 5.0

# Thresholds for calling a change "clearly slower" (or faster), allowing for normal run-to-run
# noise (CPU boost, OS scheduling, live bot motion). Both the relative and absolute margins must be
# crossed so tiny jitter at high FPS (e.g. 1.2 ms -> 1.35 ms) isn't flagged as a regression.
MEDIAN_REL_THRESHOLD = 0.10  # +10%
MEDIAN_ABS_THRESHOLD_MS = 0.30  # +0.30 ms
SLOWEST_REL_THRESHOLD = 0.20  # +20%
SLOWEST_ABS_THRESHOLD_MS = 0.80  # +0.80 ms


class Problem(Exception):
    """Something to tell the user, without a traceback."""


def git(*args: str) -> str:
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise Problem(done.stderr.strip())
    return done.stdout.strip()


def folder_name(commit: str) -> str:
    """The folder in `speeds/` for a commit, branch or tag."""
    return git("rev-parse", "--short=10", "--verify", f"{commit}^{{commit}}")


def checked_out() -> str:
    """The folder for the game as it is now."""
    return UNCOMMITTED if git("status", "--porcelain", "--", *GAME) else folder_name("HEAD")


def end_of(log: Path, lines: int = 15) -> str:
    return "\n".join(log.read_text(encoding="utf-8", errors="replace").splitlines()[-lines:])


@dataclass
class MinigameTiming:
    game: str
    name: str
    frames: int
    recorded_secs: float
    median_ms: float
    slowest_1pct_ms: float

    @property
    def median_fps(self) -> float:
        return 1000.0 / self.median_ms if self.median_ms > 0.0 else 0.0

    @property
    def slowest_1pct_fps(self) -> float:
        return 1000.0 / self.slowest_1pct_ms if self.slowest_1pct_ms > 0.0 else 0.0

    def to_dict(self) -> dict[str, object]:
        return {
            "game": self.game,
            "name": self.name,
            "frames": self.frames,
            "recorded_secs": round(self.recorded_secs, 3),
            "median_ms": round(self.median_ms, 4),
            "slowest_1pct_ms": round(self.slowest_1pct_ms, 4),
        }

    @classmethod
    def from_dict(cls, raw: dict[str, object]) -> Self:
        return cls(
            game=str(raw["game"]),
            name=str(raw["name"]),
            frames=int(str(raw["frames"])),
            recorded_secs=float(str(raw["recorded_secs"])),
            median_ms=float(str(raw["median_ms"])),
            slowest_1pct_ms=float(str(raw["slowest_1pct_ms"])),
        )


@dataclass
class Run:
    """Recorded frame times for one version of the game."""

    folder: Path
    minigames: dict[str, MinigameTiming]
    about: dict[str, str]
    seconds_per_game: float

    @classmethod
    def load(cls, folder: Path) -> Self:
        raw = json.loads((folder / "results.json").read_text(encoding="utf-8"))
        minigames = {entry["game"]: MinigameTiming.from_dict(entry) for entry in raw["minigames"]}
        about_path = folder / "about.json"
        about = json.loads(about_path.read_text(encoding="utf-8")) if about_path.exists() else {}
        return cls(
            folder=folder,
            minigames=minigames,
            about=about,
            seconds_per_game=float(raw.get("seconds_per_game", DEFAULT_SECONDS)),
        )

    @classmethod
    def find(cls, name: str) -> Self:
        folder = SPEEDS / (name if name == UNCOMMITTED else folder_name(name))
        if not (folder / "results.json").exists():
            raise Problem(
                f"There are no speed results for {name} ({folder.name}). Check it out and run"
                " `uv run --project tools speed record` there first."
            )
        return cls.load(folder)

    def save(self) -> None:
        payload = {
            "resolution": [1280, 720],
            "seconds_per_game": self.seconds_per_game,
            "minigames": [m.to_dict() for m in self.minigames.values()],
        }
        (self.folder / "results.json").write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        (self.folder / "about.json").write_text(json.dumps(self.about, indent=2) + "\n", encoding="utf-8")

    def title(self) -> str:
        return f"{self.about.get('branch', '')} {self.folder.name}".strip()

    def describe(self) -> str:
        text = f"{self.title()}, “{self.about.get('commit', '')}”, recorded {self.about.get('recorded', '')}"
        if self.folder.name == UNCOMMITTED:
            text += ", with uncommitted changes on top"
        return text


def format_table(timings: list[MinigameTiming]) -> str:
    lines = [
        f"{'Minigame':<22} {'Median':>10} {'(FPS)':>7}  {'Slowest 1%':>10} {'(FPS)':>7}  {'Frames':>7}",
        "-" * 72,
    ]
    for t in timings:
        lines.append(
            f"{t.name:<22} {t.median_ms:>7.2f} ms {t.median_fps:>6.0f}  "
            f"{t.slowest_1pct_ms:>7.2f} ms {t.slowest_1pct_fps:>6.0f}  {t.frames:>7}"
        )
    return "\n".join(lines)


def record(only: str | None, seconds: float) -> None:
    name = checked_out()
    print(f"Recording frame times of {git('branch', '--show-current') or 'a detached commit'} ({name})")
    if subprocess.run(["cargo", "build"], cwd=ROOT, check=False).returncode != 0:
        raise Problem("The game doesn't build.")

    new = SPEEDS / "unfinished"
    shutil.rmtree(new, ignore_errors=True)
    new.mkdir(parents=True)
    command = ["cargo", "run", "--quiet", "--", f"--speed={new}", f"--seconds={seconds:.2f}"]
    if only:
        command.append(f"--only={only}")
    print("The game opens a window now (VSync & FPS cap off), and closes it when it's done.")
    log = new / "game.log"
    with log.open("w") as stderr:
        code = subprocess.run(command, cwd=ROOT, stderr=stderr, check=False).returncode
    if code != 0:
        raise Problem(f"The game stopped with an error. The end of {log}:\n{end_of(log)}")

    run = Run.load(new)
    run.about = {
        "branch": git("branch", "--show-current"),
        "commit": git("log", "-1", "--format=%s"),
        "recorded": datetime.now().isoformat(sep=" ", timespec="minutes"),
    }
    if only:
        run.about["only"] = only
    run.save()
    shutil.rmtree(new / "settings", ignore_errors=True)

    folder = SPEEDS / name
    if only and name != UNCOMMITTED and (folder / "results.json").exists():
        old = Run.load(folder)
        old.minigames |= run.minigames
        old.about["recorded"] = run.about["recorded"]
        old.save()
        shutil.rmtree(new)
    else:
        shutil.rmtree(folder, ignore_errors=True)
        new.rename(folder)

    print()
    print(format_table(list(run.minigames.values())))
    print(f"\nSaved {len(run.minigames)} minigame results in {folder}")


@dataclass
class MetricDelta:
    before_ms: float
    after_ms: float
    rel_threshold: float
    abs_threshold_ms: float

    @property
    def diff_ms(self) -> float:
        return self.after_ms - self.before_ms

    @property
    def pct(self) -> float:
        return (self.diff_ms / self.before_ms) if self.before_ms > 0.0 else 0.0

    @property
    def clearly_slower(self) -> bool:
        return self.pct >= self.rel_threshold and self.diff_ms >= self.abs_threshold_ms

    @property
    def clearly_faster(self) -> bool:
        return self.pct <= -self.rel_threshold and self.diff_ms <= -self.abs_threshold_ms


def compare_runs(before: Run, after: Run) -> tuple[str, list[str]]:
    """Build a human-readable comparison report and return `(report, slower_messages)`."""
    shared = [slug for slug in after.minigames if slug in before.minigames]
    if not shared:
        raise Problem("They have no minigames in common. Record again without `--only`.")

    lines = [
        f"Before: {before.describe()}",
        f"After:  {after.describe()}",
        "",
        f"{'Minigame':<22} {'Median (ms)':>22}  {'Slowest 1% (ms)':>24}  Status",
        "-" * 86,
    ]
    slower: list[str] = []
    faster: list[str] = []

    for slug in shared:
        old = before.minigames[slug]
        new = after.minigames[slug]
        med = MetricDelta(old.median_ms, new.median_ms, MEDIAN_REL_THRESHOLD, MEDIAN_ABS_THRESHOLD_MS)
        slow = MetricDelta(old.slowest_1pct_ms, new.slowest_1pct_ms, SLOWEST_REL_THRESHOLD, SLOWEST_ABS_THRESHOLD_MS)

        if med.clearly_slower or slow.clearly_slower:
            reasons: list[str] = []
            if med.clearly_slower:
                reasons.append(f"median {old.median_ms:.2f} -> {new.median_ms:.2f} ms ({med.pct:+.1%})")
            if slow.clearly_slower:
                reasons.append(
                    f"slowest 1% {old.slowest_1pct_ms:.2f} -> {new.slowest_1pct_ms:.2f} ms ({slow.pct:+.1%})"
                )
            status = "SLOWER"
            slower.append(f"  {new.name}: {', '.join(reasons)}")
        elif med.clearly_faster or slow.clearly_faster:
            status = "faster"
            faster.append(new.name)
        else:
            status = "same"

        med_col = f"{old.median_ms:5.2f} -> {new.median_ms:5.2f} ({med.pct:+5.1%})"
        slow_col = f"{old.slowest_1pct_ms:5.2f} -> {new.slowest_1pct_ms:5.2f} ({slow.pct:+5.1%})"
        lines.append(f"{new.name:<22} {med_col:>22}  {slow_col:>24}  {status}")

    lines.append("")
    if slower:
        lines.append(f"Clearly slower ({len(slower)} of {len(shared)}):")
        lines.extend(slower)
    else:
        lines.append(f"Nothing got clearly slower across {len(shared)} minigames.")
    if faster:
        lines.append(f"Clearly faster: {', '.join(faster)}.")

    return "\n".join(lines), slower


def compare(before_name: str, after_name: str | None) -> None:
    before = Run.find(before_name)
    after = Run.find(after_name or checked_out())
    if before.folder == after.folder:
        raise Problem(f"Both are the same version, {before.folder.name}: there's nothing to compare.")
    report, _ = compare_runs(before, after)
    print(report)


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="speed",
        description="Record uncapped frame times in each minigame with bots, and compare commits.",
    )
    commands = parser.add_subparsers(dest="command", required=True)
    recording = commands.add_parser("record", help="record frame times of the version that's checked out")
    recording.add_argument("--only", metavar="NAMES", help="only minigames matching any of these: racing,sumo")
    recording.add_argument(
        "--seconds",
        type=float,
        default=DEFAULT_SECONDS,
        help=f"seconds of live frames to record per minigame (default: {DEFAULT_SECONDS:g})",
    )
    comparing = commands.add_parser("compare", help="list what got clearly slower between two versions")
    comparing.add_argument("before", help="a commit, branch or tag, or `uncommitted`")
    comparing.add_argument("after", nargs="?", help="the same (default: the version that's checked out)")
    args = parser.parse_args()
    try:
        if args.command == "record":
            if args.seconds < 1.0:
                raise Problem("--seconds must be at least 1.")
            record(args.only, args.seconds)
        else:
            compare(args.before, args.after)
    except Problem as problem:
        sys.exit(f"{problem}")
    except KeyboardInterrupt:
        sys.exit("Stopped.")


if __name__ == "__main__":
    main()
