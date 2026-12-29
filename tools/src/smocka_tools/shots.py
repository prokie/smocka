"""Pictures of the game's menus and minigames, to see what a change does to them.

    uv run --project tools shots take                  # the version that's checked out
    uv run --project tools shots take --only racing    # just the pictures with "racing" in their name
    uv run --project tools shots compare main          # what's different from main
    uv run --project tools shots compare main other-branch

Pictures are kept in `screenshots/`, in a folder for each commit, or in `uncommitted` if the game
has changes that aren't committed. `compare` makes `screenshots/compare/index.html`, which shows each
picture before, after, and what differs.

The game takes the pictures itself, with bots: see `src/shots.rs`. It opens a window and takes a few
minutes. Most menus look the same every time. Minigames are random and played live, so their pictures
always differ, and so do the few menus with something random on them.
"""

import argparse
import html
import json
import shutil
import subprocess
import sys
import webbrowser
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Self

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parents[3]
SHOTS = ROOT / "screenshots"
UNCOMMITTED = "uncommitted"
# What the game is built from. Changes to anything else don't make it another version.
GAME = ["src", "crates", "assets", ".cargo", "build.rs", "Cargo.toml", "Cargo.lock"]
# Colours closer than this (of 255) count as the same: the graphics card may round differently.
TOLERANCE = 6
# A menu with less than this share of its pixels changed counts as the same.
SAME_BELOW = 0.0001


class Problem(Exception):
    """Something to tell the user, without a traceback."""


def git(*args: str) -> str:
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise Problem(done.stderr.strip())
    return done.stdout.strip()


def folder_name(commit: str) -> str:
    """The folder in `screenshots/` for a commit, branch or tag."""
    return git("rev-parse", "--short=10", "--verify", f"{commit}^{{commit}}")


def checked_out() -> str:
    """The folder for the game as it is now."""
    return UNCOMMITTED if git("status", "--porcelain", "--", *GAME) else folder_name("HEAD")


@dataclass
class Version:
    """The pictures of one version of the game."""

    folder: Path
    # In the order they were taken, and whether each is random, so that it always differs.
    pictures: dict[str, bool]
    about: dict[str, str]

    @classmethod
    def load(cls, folder: Path) -> Self:
        pictures = {}
        for line in (folder / "pictures.txt").read_text(encoding="utf-8").splitlines():
            name, _, kind = line.partition(" ")
            pictures[name] = kind == "random"
        about = folder / "about.json"
        return cls(folder, pictures, json.loads(about.read_text(encoding="utf-8")) if about.exists() else {})

    @classmethod
    def find(cls, name: str) -> Self:
        """The pictures of the commit, branch or tag called `name`, or `uncommitted`."""
        folder = SHOTS / (name if name == UNCOMMITTED else folder_name(name))
        if not (folder / "pictures.txt").exists():
            raise Problem(
                f"There are no pictures of {name} ({folder.name}). Check it out and run"
                " `uv run --project tools shots take` there first."
            )
        return cls.load(folder)

    def save(self) -> None:
        lines = [f"{name} random" if random else name for name, random in self.pictures.items()]
        (self.folder / "pictures.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        (self.folder / "about.json").write_text(json.dumps(self.about, indent=2) + "\n", encoding="utf-8")

    def picture(self, name: str) -> Path | None:
        return self.folder / f"{name}.png" if name in self.pictures else None

    def title(self) -> str:
        return f"{self.about.get('branch', '')} {self.folder.name}".strip()


# Taking pictures


def take(only: str | None) -> None:
    name = checked_out()
    print(f"Taking pictures of {git('branch', '--show-current') or 'a detached commit'} ({name})")
    if subprocess.run(["cargo", "build"], cwd=ROOT, check=False).returncode != 0:
        raise Problem("The game doesn't build.")

    # Only put in place once they're all there.
    new = SHOTS / "unfinished"
    shutil.rmtree(new, ignore_errors=True)
    new.mkdir(parents=True)
    command = ["cargo", "run", "--quiet", "--", f"--shots={new}"]
    if only:
        command.append(f"--only={only}")
    print("The game opens a window now, and closes it when it's done. You can use the computer meanwhile.")
    log = new / "game.log"
    with log.open("w") as stderr:
        code = subprocess.run(command, cwd=ROOT, stderr=stderr, check=False).returncode
    if code != 0:
        raise Problem(f"The game stopped with an error. The end of {log}:\n{end_of(log)}")

    version = Version.load(new)
    missing = [picture for picture in version.pictures if not (new / f"{picture}.png").exists()]
    if missing:
        raise Problem(f"Pictures are missing: {', '.join(missing)}. See {log}")
    version.about = {
        "branch": git("branch", "--show-current"),
        "commit": git("log", "-1", "--format=%s"),
        "taken": datetime.now().isoformat(sep=" ", timespec="minutes"),
    }
    if only:
        version.about["only"] = only
    version.save()
    count = len(version.pictures)
    # Only has a copy of the log.
    shutil.rmtree(new / "settings", ignore_errors=True)

    folder = SHOTS / name
    if only and name != UNCOMMITTED and (folder / "pictures.txt").exists():
        # The same code, so its other pictures are still right.
        old = Version.load(folder)
        for picture in version.pictures:
            shutil.copy2(new / f"{picture}.png", folder)
        old.pictures |= version.pictures
        old.save()
        shutil.rmtree(new)
    else:
        shutil.rmtree(folder, ignore_errors=True)
        new.rename(folder)
    print(f"Saved {count} pictures in {folder}")


def end_of(log: Path, lines: int = 15) -> str:
    return "\n".join(log.read_text(encoding="utf-8", errors="replace").splitlines()[-lines:])


# Comparing them


@dataclass
class Comparison:
    name: str
    random: bool
    before: Path | None
    after: Path | None
    difference: Path | None = None
    # The share of the picture's pixels that differ.
    changed: float = 1.0

    @property
    def status(self) -> str:
        if self.before is None:
            return "new"
        if self.after is None:
            return "missing"
        if self.random:
            return "random"
        return "same" if self.changed < SAME_BELOW else "changed"


def compare_pictures(before: Path, after: Path, difference: Path) -> float:
    """Save a picture of what differs, in pink over a faded `after`, and return the share of pixels
    that do."""
    old, new = Image.open(before).convert("RGB"), Image.open(after).convert("RGB")
    if old.size != new.size:
        old = old.resize(new.size)
    red, green, blue = ImageChops.difference(old, new).split()
    most = ImageChops.lighter(ImageChops.lighter(red, green), blue)
    differs = most.point(lambda value: 255 if value > TOLERANCE else 0)
    faded = Image.blend(new.convert("L").convert("RGB"), Image.new("RGB", new.size, "white"), 0.75)
    faded.paste((230, 0, 120), mask=differs)
    faded.save(difference)
    return differs.histogram()[255] / (new.width * new.height)


def compare(before_name: str, after_name: str | None, show: bool) -> None:
    before, after = Version.find(before_name), Version.find(after_name or checked_out())
    if before.folder == after.folder:
        raise Problem(f"Both are the same version, {before.folder.name}: there's nothing to compare.")
    out = SHOTS / "compare"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir()

    comparisons = []
    # With `--only`, a picture that just one of them has wasn't asked for, rather than new or gone.
    partial = "only" in before.about or "only" in after.about
    for name in after.pictures | before.pictures:
        if partial and not (name in before.pictures and name in after.pictures):
            continue
        random = before.pictures.get(name, False) or after.pictures.get(name, False)
        old, new = before.picture(name), after.picture(name)
        comparison = Comparison(name, random, old, new)
        if old and new:
            comparison.difference = out / f"{name}.png"
            comparison.changed = compare_pictures(old, new, comparison.difference)
        comparisons.append(comparison)
    if not comparisons:
        raise Problem("They have no pictures in common. Take them again without `--only`.")

    page = out / "index.html"
    page.write_text(make_page(before, after, comparisons), encoding="utf-8")
    for comparison in comparisons:
        if comparison.status == "changed":
            print(f"  changed  {comparison.name} ({percent(comparison.changed)} of it)")
        elif comparison.status in ("new", "missing"):
            print(f"  {comparison.status:<8} {comparison.name}")
    print(f"{summary(comparisons)}\n{page.as_uri()}")
    if show:
        webbrowser.open(page.as_uri())


def percent(share: float) -> str:
    return "under 0.1%" if share < 0.001 else f"{share:.1%}"


def summary(comparisons: list[Comparison]) -> str:
    def count(status: str) -> int:
        return sum(comparison.status == status for comparison in comparisons)

    menus = count("same") + count("changed")
    parts = [f"{count('changed')} of {menus} pictures that should be the same changed"]
    if count("random"):
        parts.append(f"{count('random')} random ones to look through")
    parts += [f"{count(status)} {status}" for status in ("new", "missing") if count(status)]
    return ", ".join(parts) + "."


# The comparison's page

STATUS = {
    "changed": "Changed",
    "new": "New",
    "missing": "Missing",
    "random": "Random, always differs",
    "same": "Same",
}

PAGE = """<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>{title}</title>
<style>
  :root {{ color-scheme: light dark; --line: light-dark(#d5d8de, #3a3f4a); --soft: light-dark(#5b6270, #a3aab8);
    --mark: light-dark(#b8005f, #ff77b7); }}
  body {{ font: 15px/1.5 system-ui, sans-serif; margin: 0 auto; max-width: 1500px; padding: 24px;
    background: light-dark(#fff, #16181d); color: light-dark(#1b1e24, #e8eaef); }}
  h1 {{ font-size: 22px; margin: 0; }}
  h2 {{ font-size: 16px; margin: 0; }}
  p {{ margin: 4px 0 0; color: var(--soft); }}
  nav {{ margin: 20px 0; display: flex; flex-wrap: wrap; gap: 8px; }}
  button {{ font: inherit; color: inherit; background: none; border: 1px solid var(--line); border-radius: 6px;
    padding: 4px 12px; cursor: pointer; }}
  button[aria-pressed=true] {{ border-color: currentColor; font-weight: 600; }}
  section {{ border-top: 1px solid var(--line); padding: 16px 0 24px; }}
  header {{ display: flex; gap: 12px; align-items: baseline; margin-bottom: 8px; }}
  .changed, .new, .missing {{ color: var(--mark); font-weight: 600; }}
  .random, .same {{ color: var(--soft); }}
  .row {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; }}
  figure {{ margin: 0; }}
  figcaption {{ color: var(--soft); font-size: 13px; }}
  img {{ width: 100%; display: block; border: 1px solid var(--line); box-sizing: border-box; }}
  .row img {{ cursor: zoom-in; }}
  dialog {{ border: 0; padding: 12px; max-width: 98vw; background: #16181d; color: #e8eaef; }}
  dialog img {{ width: auto; max-width: 95vw; max-height: 86vh; border: 0; }}
  dialog::backdrop {{ background: #000c; }}
  @media (max-width: 800px) {{ .row {{ grid-template-columns: 1fr; }} }}
</style>
<h1>{title}</h1>
<p>Before: {before}<br>After: {after}</p>
<p>{summary}</p>
<nav>{filters}</nav>
<main>{sections}</main>
<dialog><p id="caption"></p><img alt=""></dialog>
<script>
  const sections = [...document.querySelectorAll("section")];
  const buttons = [...document.querySelectorAll("nav button")];
  for (const button of buttons) button.onclick = () => {{
    for (const other of buttons) other.ariaPressed = other === button;
    for (const section of sections)
      section.hidden = button.value !== "all" && section.dataset.status !== button.value;
  }};
  // Click a picture for its full size, then use the arrow keys (or click) to flip between before,
  // after and the difference in the same place.
  const dialog = document.querySelector("dialog");
  let row = [], at = 0;
  const show = (index) => {{
    at = (index + row.length) % row.length;
    dialog.querySelector("img").src = row[at].src;
    dialog.querySelector("#caption").textContent = row[at].alt + " (arrow keys or click to flip, Esc to close)";
  }};
  for (const image of document.querySelectorAll(".row img")) image.onclick = () => {{
    row = [...image.closest(".row").querySelectorAll("img")];
    show(row.indexOf(image));
    dialog.showModal();
  }};
  dialog.onclick = (event) => event.target === dialog ? dialog.close() : show(at + 1);
  dialog.onkeydown = (event) => {{
    if (event.key === "ArrowRight") show(at + 1);
    if (event.key === "ArrowLeft") show(at - 1);
  }};
</script>
</html>
"""


def make_page(before: Version, after: Version, comparisons: list[Comparison]) -> str:
    order = list(STATUS)
    comparisons = sorted(comparisons, key=lambda comparison: order.index(comparison.status))
    filters = [("all", "All", len(comparisons))]
    for status, label in STATUS.items():
        if count := sum(comparison.status == status for comparison in comparisons):
            filters.append((status, label.partition(",")[0], count))
    return PAGE.format(
        title=html.escape(f"{before.title()} → {after.title()}"),
        before=describe(before),
        after=describe(after),
        summary=html.escape(summary(comparisons)),
        filters="".join(
            f'<button value="{value}" aria-pressed="{str(value == "all").lower()}">{label} ({count})</button>'
            for value, label, count in filters
        ),
        sections="".join(map(make_section, comparisons)),
    )


def describe(version: Version) -> str:
    about = version.about
    text = f"{version.title()}, “{about.get('commit', '')}”, taken {about.get('taken', '')}"
    if version.folder.name == UNCOMMITTED:
        text += ", with uncommitted changes on top"
    return html.escape(text)


def make_section(comparison: Comparison) -> str:
    status = STATUS[comparison.status]
    if comparison.status == "changed":
        status += f", {percent(comparison.changed)} of the picture"
    figures = []
    for caption, path in (
        ("Before", comparison.before),
        ("After", comparison.after),
        ("Difference", comparison.difference),
    ):
        if path:
            source = f"{path.stem}.png" if caption == "Difference" else f"../{path.parent.name}/{path.name}"
            image = f'<img loading="lazy" src="{html.escape(source)}" alt="{comparison.name}: {caption.lower()}">'
            figures.append(f"<figure><figcaption>{caption}</figcaption>{image}</figure>")
    return (
        f'<section data-status="{comparison.status}"><header><h2>{comparison.name}</h2>'
        f'<span class="{comparison.status}">{status}</span></header>'
        f'<div class="row">{"".join(figures)}</div></section>'
    )


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="shots", description="Pictures of the game's menus and minigames, to see what a change does to them."
    )
    commands = parser.add_subparsers(dest="command", required=True)
    taking = commands.add_parser("take", help="take pictures of the version that's checked out")
    taking.add_argument("--only", metavar="NAMES", help="just those with any of these in their name: racing,lobby")
    comparing = commands.add_parser("compare", help="make a page that compares the pictures of two versions")
    comparing.add_argument("before", help="a commit, branch or tag, or `uncommitted`")
    comparing.add_argument("after", nargs="?", help="the same (default: the version that's checked out)")
    comparing.add_argument("--open", action="store_true", help="open the page in the browser")
    args = parser.parse_args()
    try:
        if args.command == "take":
            take(args.only)
        else:
            compare(args.before, args.after, args.open)
    except Problem as problem:
        sys.exit(f"{problem}")
    except KeyboardInterrupt:
        sys.exit("Stopped.")


if __name__ == "__main__":
    main()
