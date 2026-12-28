#!/usr/bin/env bash
# Build once, then start a host on the left half of the secondary monitor and a joiner on the
# right. Set SMOCKA_MONITOR=primary to use the primary monitor instead.
# Set SMOCKA_PLAYERS=N (default 2, e.g. `SMOCKA_PLAYERS=8 tools/dev.sh`) to also spawn N-2
# headless joiners (`P3`..`PN`) with no window or GPU rendering, for testing 3–8 player games on
# one machine. They play by themselves. Closing the joiner (or Ctrl+C) closes the host and every
# headless joiner.
# Set SMOCKA_WINDOWS=1 (default 2) to only open the host's window and make every joiner headless
# (`P2`..`PN`), e.g. `SMOCKA_WINDOWS=1 SMOCKA_PLAYERS=4 tools/dev.sh`. Closing the host (or Ctrl+C)
# then closes every joiner.
# Extra arguments go to `cargo build`, e.g. `tools/dev.sh --release`.
# Shows the game's debug logs (set RUST_LOG to override), each line marked [host], [join], or
# [p2].., and keeps each player's log in logs/<peer>.log.
# Only the host plays sound: the joiner is muted, so nothing is heard twice.
# Set SMOCKA_LAG=good, average or poor to play as if over the internet: all peers get `--lag` (see
# the README), e.g. `SMOCKA_LAG=average tools/dev.sh`.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

players="${SMOCKA_PLAYERS:-2}"
if ! [[ "$players" =~ ^[0-9]+$ ]] || (( players < 2 )); then
    echo "SMOCKA_PLAYERS must be an integer >= 2 (got: $players)" >&2
    exit 2
fi

windows="${SMOCKA_WINDOWS:-2}"
if [[ "$windows" != 1 && "$windows" != 2 ]]; then
    echo "SMOCKA_WINDOWS must be 1 or 2 (got: $windows)" >&2
    exit 2
fi

monitor=()
[[ "${SMOCKA_MONITOR:-secondary}" == secondary ]] && monitor=(--secondary)
lag=()
[[ -n "${SMOCKA_LAG:-}" ]] && lag=(--lag="$SMOCKA_LAG")

cargo build "$@"
profile=debug
[[ " $* " == *" --release "* ]] && profile=release

case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) is_windows=1 ;;
    *) is_windows=0 ;;
esac

# The game's `debug!` logs too; the graphics libraries only when something's wrong (see README).
export RUST_LOG="${RUST_LOG:-info,smocka=debug,wgpu=error,naga=warn}"

if (( is_windows )); then
    game="$root/target/$profile/smocka.exe"
    target_libdir="$(rustc --print target-libdir)"
    if command -v cygpath >/dev/null 2>&1; then
        target_libdir="$(cygpath -u "$target_libdir")"
        export BEVY_ASSET_ROOT="$(cygpath -w "$root")"
    else
        export BEVY_ASSET_ROOT="$(pwd -W 2>/dev/null || printf '%s' "$root")"
    fi
    # Started directly, not through cargo, Windows finds Bevy's and Rust's DLLs via PATH.
    export PATH="$root/target/$profile:$target_libdir${PATH:+:$PATH}"
else
    game="$root/target/$profile/smocka"
    # Started directly, not through cargo, the game wouldn't find Bevy's and Rust's shared libraries.
    export LD_LIBRARY_PATH="$root/target/$profile:$(rustc --print target-libdir)${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    # Started directly, not through cargo, the game would look for `assets/` next to the binary.
    export BEVY_ASSET_ROOT="$root"
    # Wayland doesn't let apps place their own windows, so run on X11 (XWayland) where it's available.
    if [[ -n "${WAYLAND_DISPLAY:-}" && -n "${DISPLAY:-}" ]]; then
        unset WAYLAND_DISPLAY
    fi
fi

logs="$root/logs"
mkdir -p "$logs"

# Mark each line with the peer it came from on the terminal, and save a copy without colours to
# logs/<peer>.log, replacing the last run's.
log_as() {
    local peer=$1
    tee >(sed -u 's/\x1b\[[0-9;]*m//g' >"$logs/$peer.log") | sed -u "s/^/[$peer] /"
}

pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT

"$game" host --left --name=Host "${monitor[@]}" "${lag[@]}" > >(log_as host) 2>&1 &
host=$!
pids+=("$host")

# Give the host a moment to start listening before joiners knock.
sleep 1

# The host is player 1, and the joiner's window (if there is one) is player 2.
for ((i = windows + 1; i <= players; i++)); do
    "$game" join --headless --name="P$i" "${lag[@]}" > >(log_as "p$i") 2>&1 &
    pids+=("$!")
done

if (( windows == 1 )); then
    wait "$host"
else
    "$game" join --right --name=Joiner --mute "${monitor[@]}" "${lag[@]}" > >(log_as join) 2>&1
fi
