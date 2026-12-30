"""Have bots play minigames headlessly as fast as the CPU can run, and report balance stats.

    uv run --project tools balance                     # 20 rounds of every minigame
    uv run --project tools balance --rounds 40         # 40 rounds each
    uv run --project tools balance --only melee,sumo   # just matching minigames

The game runs headlessly without a window (`src/balance.rs`), writing one JSON line per round, and
this script summarises round length (median, shortest, longest), time-limit rate, and win rates by
starting position, arena/track, and weapon/loadout.
"""

import argparse
import json
import shutil
import statistics
import subprocess
import sys
import tempfile
from collections import Counter, defaultdict
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DEFAULT_ROUNDS = 20


class Problem(Exception):
    """Something to tell the user, without a traceback."""


@dataclass
class RoundOutcome:
    game: str
    name: str
    round_index: int
    arena: str | None
    duration_secs: float
    hit_time_limit: bool
    abandoned: bool
    seats: list[str]
    winner_seats: list[str]
    loadout_kind: str | None
    loadouts: dict[str, str]
    winner_loadouts: list[str]
    winner_weapons: list[str]


def end_of(log: Path, lines: int = 20) -> str:
    return "\n".join(log.read_text(encoding="utf-8", errors="replace").splitlines()[-lines:])


def fmt_secs(secs: float) -> str:
    if secs < 60.0:
        return f"{secs:.1f}s"
    minutes, rem = divmod(secs, 60.0)
    return f"{int(minutes)}m{rem:04.1f}s"


def fmt_pct(count: int, total: int) -> str:
    if total == 0:
        return "0.0%"
    return f"{100.0 * count / total:.1f}%"


def load_outcomes(path: Path) -> list[RoundOutcome]:
    outcomes: list[RoundOutcome] = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        raw = json.loads(line)
        outcomes.append(
            RoundOutcome(
                game=raw["game"],
                name=raw["name"],
                round_index=int(raw["round"]),
                arena=raw.get("arena"),
                duration_secs=float(raw["duration_secs"]),
                hit_time_limit=bool(raw["hit_time_limit"]),
                abandoned=bool(raw["abandoned"]),
                seats=list(raw.get("seats", [])),
                winner_seats=list(raw.get("winner_seats", [])),
                loadout_kind=raw.get("loadout_kind"),
                loadouts=dict(raw.get("loadouts", {})),
                winner_loadouts=list(raw.get("winner_loadouts", [])),
                winner_weapons=list(raw.get("winner_weapons", [])),
            )
        )
    return outcomes


def render_report(outcomes: list[RoundOutcome]) -> str:
    by_game: dict[str, list[RoundOutcome]] = defaultdict(list)
    order: list[str] = []
    for outcome in outcomes:
        if outcome.game not in by_game:
            order.append(outcome.game)
        by_game[outcome.game].append(outcome)

    lines: list[str] = [
        "Round lengths & time limits",
        f"{'Minigame':<22} {'Rounds':>6}  {'Median':>8}  {'Shortest':>8}  {'Longest':>8}  {'Time limit':>12}",
        "-" * 74,
    ]
    for slug in order:
        group = by_game[slug]
        name = group[0].name
        durations = [r.duration_secs for r in group if not r.abandoned]
        time_hits = sum(r.hit_time_limit for r in group)
        if durations:
            med = fmt_secs(statistics.median(durations))
            lo = fmt_secs(min(durations))
            hi = fmt_secs(max(durations))
        else:
            med = lo = hi = "-"
        tl = f"{time_hits}/{len(group)} ({fmt_pct(time_hits, len(group))})"
        lines.append(f"{name:<22} {len(group):>6}  {med:>8}  {lo:>8}  {hi:>8}  {tl:>12}")

    for slug in order:
        group = by_game[slug]
        valid = [r for r in group if not r.abandoned]
        if not valid:
            continue
        lines.extend(("", f"=== {valid[0].name} ({len(valid)} rounds) ==="))

        # Starting position win rates.
        seat_played: Counter[str] = Counter()
        seat_wins: Counter[str] = Counter()
        seat_order: list[str] = []
        for r in valid:
            for seat in r.seats:
                if seat not in seat_order:
                    seat_order.append(seat)
                seat_played[seat] += 1
            for seat in r.winner_seats:
                seat_wins[seat] += 1
        if seat_order:
            parts = [
                f"{seat}: {seat_wins[seat]}/{seat_played[seat]} ({fmt_pct(seat_wins[seat], seat_played[seat])})"
                for seat in seat_order
            ]
            lines.append("  Starting positions: " + " | ".join(parts))

        # Starting loadouts / paddle shapes.
        loadout_played: Counter[str] = Counter()
        loadout_wins: Counter[str] = Counter()
        for r in valid:
            for loadout in r.loadouts.values():
                loadout_played[loadout] += 1
            for loadout in r.winner_loadouts:
                loadout_wins[loadout] += 1
        if loadout_played:
            kind = valid[0].loadout_kind or "loadout"
            labels = {"paddle": "Paddle shapes", "hero": "Heroes"}
            label = labels.get(kind, "Starting loadouts")
            ranked = sorted(
                loadout_played,
                key=lambda k: (-loadout_wins[k] / loadout_played[k], k),
            )
            parts = [
                f"{item}: {loadout_wins[item]}/{loadout_played[item]}"
                f" ({fmt_pct(loadout_wins[item], loadout_played[item])})"
                for item in ranked
            ]
            lines.append(f"  {label}: " + " | ".join(parts))

        # Winning weapon in hand (Melee weapons including pickups; Shooter3d/Shootout active gun).
        weapon_wins: Counter[str] = Counter()
        for r in valid:
            for weapon in r.winner_weapons:
                weapon_wins[weapon] += 1
        if weapon_wins:
            total_w = sum(weapon_wins.values())
            ranked = sorted(weapon_wins, key=lambda k: (-weapon_wins[k], k))
            parts = [f"{w}: {weapon_wins[w]} ({fmt_pct(weapon_wins[w], total_w)})" for w in ranked]
            lines.append("  Winning weapons: " + " | ".join(parts))

        # Per-arena / track breakdown.
        arenas: dict[str, list[RoundOutcome]] = defaultdict(list)
        arena_order: list[str] = []
        for r in valid:
            if r.arena is not None:
                if r.arena not in arena_order:
                    arena_order.append(r.arena)
                arenas[r.arena].append(r)
        if arena_order:
            lines.append("  Arenas:")
            for arena in arena_order:
                ag = arenas[arena]
                durs = [r.duration_secs for r in ag]
                tl = sum(r.hit_time_limit for r in ag)
                a_seat_played: Counter[str] = Counter()
                a_seat_wins: Counter[str] = Counter()
                for r in ag:
                    for seat in r.seats:
                        a_seat_played[seat] += 1
                    for seat in r.winner_seats:
                        a_seat_wins[seat] += 1
                seat_str = ", ".join(f"{seat} {fmt_pct(a_seat_wins[seat], a_seat_played[seat])}" for seat in seat_order)
                extra = ""
                if any(r.winner_weapons for r in ag):
                    aw: Counter[str] = Counter()
                    for r in ag:
                        aw.update(r.winner_weapons)
                    top_w = ", ".join(f"{w} {c}" for w, c in aw.most_common(3))
                    extra = f" | top weapons: {top_w}"
                lines.append(
                    f"    {arena:<14} n={len(ag):<3} med={fmt_secs(statistics.median(durs)):>6} "
                    f"({fmt_secs(min(durs))}..{fmt_secs(max(durs))})  "
                    f"tl={tl}/{len(ag)}  seats: [{seat_str}]{extra}"
                )

    return "\n".join(lines)


def run_balance(only: str | None, rounds: int, save_json: Path | None) -> None:
    if subprocess.run(["cargo", "build"], cwd=ROOT, check=False).returncode != 0:
        raise Problem("The game doesn't build.")

    staging = Path(tempfile.mkdtemp(prefix="smocka-balance-"))
    out_file = staging / "balance.jsonl"
    log = staging / "game.log"
    command = ["cargo", "run", "--quiet", "--", f"--balance={out_file}", f"--rounds={rounds}"]
    if only:
        command.append(f"--only={only}")

    with log.open("w") as stderr:
        code = subprocess.run(command, cwd=ROOT, stderr=stderr, check=False).returncode
    if code != 0:
        raise Problem(f"The game stopped with an error. The end of {log}:\n{end_of(log)}")
    if not out_file.exists():
        raise Problem(f"No balance results written to {out_file}. See {log}")

    outcomes = load_outcomes(out_file)
    if save_json is not None:
        save_json.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(out_file, save_json)
        print(f"Saved raw rounds to {save_json}")

    print()
    print(render_report(outcomes))
    shutil.rmtree(staging, ignore_errors=True)


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="balance",
        description="Have bots play minigames headlessly as fast as possible and report balance stats.",
    )
    parser.add_argument(
        "--only",
        "--games",
        dest="only",
        metavar="NAMES",
        help="only minigames matching any of these names: melee,racing,sumo",
    )
    parser.add_argument(
        "--rounds",
        "-n",
        type=int,
        default=DEFAULT_ROUNDS,
        help=f"how many rounds to play per minigame (default: {DEFAULT_ROUNDS})",
    )
    parser.add_argument(
        "--save",
        type=Path,
        metavar="FILE",
        help="also copy the raw per-round JSONL data to FILE",
    )
    args = parser.parse_args()
    if args.rounds < 1:
        sys.exit("--rounds must be at least 1.")
    try:
        run_balance(args.only, args.rounds, args.save)
    except Problem as problem:
        sys.exit(f"{problem}")
    except KeyboardInterrupt:
        sys.exit("Stopped.")


if __name__ == "__main__":
    main()
