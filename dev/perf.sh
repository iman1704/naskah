#!/usr/bin/env bash
# Performance benchmark for naskah (standalone report-only script, not a CI gate).
#
# Builds the release binary, then drives it under a pseudo-terminal against
# isolated temporary vaults and measures:
#   1. binary size (informational)
#   2. application launch time, empty and seeded vaults
#   3. idle CPU (avg/min/max) and RSS (avg/max), empty and seeded vaults
#   4. search open (snapshot scan) and per-keystroke type-to-redraw latency,
#      seeded vault
#
# CPU is sampled with `ps` as %CPU over the idle window (whole process group).
# RSS is in KB. Launch time is measured from spawn to the first frame showing
# the "Naskah" header, averaged over --launch-runs fresh launches after one
# unmeasured warmup launch.
#
# The seeded vault contains generated markdown notes (--notes, default 1000)
# with folders, front-matter descriptions, headings, links, and body text. The
# default search query ("atlas needle") matches many notes on short prefixes
# and narrows to a subset on the final word.
#
# Report-only: measurements do not fail on regressions. A run that completes
# all measurements appends a block to dev/perf.log (timestamp, script version,
# commit, dirty flag, rustc, machine/power/load, parameters, results).
# Aborted/incomplete runs are not logged; --no-log skips logging entirely.
#
# Usage:
#   ./dev/perf.sh [--binary PATH] [--keep] [--no-log] [--log PATH]
#                 [--notes N] [--launch-runs N] [--warmup SECS] [--idle SECS]
#                 [--search-query TEXT]
#
# Env overrides (same names as flags): PERF_NOTES, PERF_LAUNCH_RUNS,
# PERF_WARMUP, PERF_IDLE, PERF_SEARCH_QUERY, PERF_LOG.
#
# Pass --search-query "" to skip the search benchmark.
# Requires: python3. State is isolated in a temp dir (XDG_CONFIG_HOME,
# XDG_DATA_HOME, generated vaults), removed on exit unless --keep. Nothing
# touches ~/.config/naskah or your notes.
set -euo pipefail

# Bump on methodology changes (seeding, sampling, defaults). Recorded in
# dev/perf.log so runs before/after a change are not compared blindly.
PERF_SCRIPT_VERSION="1.0.1"

DEV_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$DEV_DIR")"
LOG_FILE=${PERF_LOG:-"$DEV_DIR/perf.log"}
NO_LOG=0
NOTES=${PERF_NOTES:-1000}
LAUNCH_RUNS=${PERF_LAUNCH_RUNS:-5}
WARMUP=${PERF_WARMUP:-3}
IDLE=${PERF_IDLE:-5}
SEARCH_QUERY=${PERF_SEARCH_QUERY:-"atlas needle"}

BIN=""
BIN_KIND=""   # "release" when built in-script, "custom" when --binary given
KEEP=0
usage() {
  sed -n '2,/^set -euo pipefail$/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
  exit 0
}
while [ $# -gt 0 ]; do
  case "$1" in
    --binary) BIN="$2"; shift 2 ;;
    --keep) KEEP=1; shift ;;
    --log) LOG_FILE="$2"; shift 2 ;;
    --no-log) NO_LOG=1; shift ;;
    --notes) NOTES="$2"; shift 2 ;;
    --launch-runs) LAUNCH_RUNS="$2"; shift 2 ;;
    --warmup) WARMUP="$2"; shift 2 ;;
    --idle) IDLE="$2"; shift 2 ;;
    --search-query) SEARCH_QUERY="$2"; shift 2 ;;
    -h|--help) usage ;;
    *) echo "perf.sh: unknown arg: $1" >&2; exit 2 ;;
  esac
done

case "$NOTES" in ''|*[!0-9]*) echo "perf.sh: --notes must be a positive integer" >&2; exit 2 ;; esac
case "$LAUNCH_RUNS" in ''|*[!0-9]*) echo "perf.sh: --launch-runs must be a positive integer" >&2; exit 2 ;; esac
case "$IDLE" in ''|*[!0-9.]*) echo "perf.sh: --idle must be a positive number" >&2; exit 2 ;; esac
case "$WARMUP" in ''|*[!0-9.]*) echo "perf.sh: --warmup must be a non-negative number" >&2; exit 2 ;; esac
[ "$NOTES" -gt 0 ] || { echo "perf.sh: --notes must be a positive integer" >&2; exit 2; }
[ "$LAUNCH_RUNS" -gt 0 ] || { echo "perf.sh: --launch-runs must be a positive integer" >&2; exit 2; }
awk -v v="$IDLE" 'BEGIN { exit !(v + 0 > 0) }' || { echo "perf.sh: --idle must be a positive number" >&2; exit 2; }

fail=0
field() { # field TEXT KEY
  printf '%s\n' "$1" | awk -F= -v k="$2" '$1 == k { print $2; exit }'
}

EMPTY_LAUNCH_AVG=""; EMPTY_LAUNCH_MIN=""; EMPTY_LAUNCH_MAX=""
SEEDED_LAUNCH_AVG=""; SEEDED_LAUNCH_MIN=""; SEEDED_LAUNCH_MAX=""
EMPTY_CPU_AVG=""; EMPTY_CPU_MIN=""; EMPTY_CPU_MAX=""; EMPTY_RSS_AVG=""; EMPTY_RSS_MAX=""; EMPTY_SAMPLES=""
SEEDED_CPU_AVG=""; SEEDED_CPU_MIN=""; SEEDED_CPU_MAX=""; SEEDED_RSS_AVG=""; SEEDED_RSS_MAX=""; SEEDED_SAMPLES=""
SEEDED_SEARCH_OPEN=""; SEEDED_SEARCH_TYPE_AVG=""; SEEDED_SEARCH_TYPE_MAX=""
SEEDED_SEARCH_TOTAL=""; SEEDED_SEARCH_CHARS=""

TMPROOT="$(mktemp -d "${TMPDIR:-/tmp}/naskah-perf.XXXXXX")"
cleanup() {
  rc=$?
  if [ "$rc" -ne 0 ]; then echo "perf.sh: aborted (exit $rc)" >&2; fi
  [ "$KEEP" = 1 ] || rm -rf "$TMPROOT"
}
trap cleanup EXIT

echo "perf workspace: $TMPROOT"
[ "$KEEP" = 1 ] && echo "  (--keep: workspace retained)"

# --- run metadata (for the log) -------------------------------------------------
RUN_TS=$(date '+%Y-%m-%dT%H:%M:%S%z' 2>/dev/null || date '+%Y-%m-%dT%H:%M:%S')
COMMIT_HASH=$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo "unknown")
COMMIT_DATE=$(git -C "$ROOT" log -1 --format=%ad --date=short 2>/dev/null || echo "unknown")
TAG=$(git -C "$ROOT" describe --tags --always 2>/dev/null || echo "none")
if git -C "$ROOT" status --porcelain -- src Cargo.toml Cargo.lock \
     dev/perf.sh >/dev/null 2>&1 \
   && [ -n "$(git -C "$ROOT" status --porcelain -- src Cargo.toml Cargo.lock \
              dev/perf.sh 2>/dev/null)" ]; then
  DIRTY=yes
elif git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  DIRTY=no
else
  DIRTY=unknown
fi
RUSTC_VER=$(rustc --version 2>/dev/null | awk '{print $2}' || true)
[ -n "$RUSTC_VER" ] || RUSTC_VER="unknown"
MACH_CHIP=$(sysctl -n machdep.cpu.brand_string 2>/dev/null | tr -d ' ' || true)
[ -n "$MACH_CHIP" ] || MACH_CHIP=$(uname -m)
MACH_ARCH=$(uname -m)
MACH_CORES=$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo "?")
if command -v sw_vers >/dev/null 2>&1; then
  MACH_OS="macOS$(sw_vers -productVersion 2>/dev/null)"
else
  MACH_OS=$(uname -sr)
fi
if command -v pmset >/dev/null 2>&1; then
  PWR=$(pmset -g ps 2>/dev/null | head -1 | grep -q "AC Power" && echo AC || echo battery)
else
  PWR=unknown
fi
LOAD1=$(uptime 2>/dev/null | sed 's/.*load average[s]*:[[:space:]]*//' | tr ',' ' ' | awk '{print $1}' || true)
[ -n "$LOAD1" ] || LOAD1="?"

# --- binary ------------------------------------------------------------------
if [ -z "$BIN" ]; then
  echo "==> building release binary (cargo build --release)"
  (cd "$ROOT" && cargo build --release)
  BIN="$ROOT/target/release/naskah"
  BIN_KIND=release
else
  BIN_KIND=custom
fi
[ -x "$BIN" ] || { echo "perf.sh: binary not executable: $BIN" >&2; exit 1; }
command -v python3 >/dev/null || { echo "perf.sh: python3 not found" >&2; exit 1; }

echo "==> binary: $BIN"
SIZE=$(stat -f%z "$BIN" 2>/dev/null || stat -c%s "$BIN" 2>/dev/null || echo "unknown")
echo "  binary size: ${SIZE}B"

# --- workspace setup ------------------------------------------------------------
CONFIG_EMPTY="$TMPROOT/config-empty"
CONFIG_SEEDED="$TMPROOT/config-seeded"
VAULT_EMPTY="$TMPROOT/vault-empty"
VAULT_SEEDED="$TMPROOT/vault-seeded"
mkdir -p "$CONFIG_EMPTY/naskah" "$CONFIG_SEEDED/naskah" \
  "$VAULT_EMPTY" "$VAULT_SEEDED" "$TMPROOT/data"
printf 'notes_dir = "%s"\nfetch_remote_images = false\n' "$VAULT_EMPTY" \
  > "$CONFIG_EMPTY/naskah/naskah.toml"
printf 'notes_dir = "%s"\nfetch_remote_images = false\n' "$VAULT_SEEDED" \
  > "$CONFIG_SEEDED/naskah/naskah.toml"

# --- pty driver -----------------------------------------------------------------
# Drives the TUI through a pty (it requires a terminal). `launch` reports time
# from spawn to the first frame containing the Naskah header. `measure` warms
# up, samples CPU/RSS over the idle window, and optionally benchmarks search:
# send `/`, time until the search hint paints (snapshot scan + draw), then type
# each query character and time until its redraw produces output.
cat > "$TMPROOT/drive.py" <<'PY'
import os, pty, select, struct, subprocess, sys, termios, time, fcntl

ROWS, COLS = 30, 100
BRAND = b"Naskah"
HINT = b"type to search"


class DriverError(Exception):
    pass


def child_env():
    env = os.environ.copy()
    # The child runs in a bare pty, not inside the caller's terminal or
    # multiplexer. Clear inherited identity hints so startup capability
    # probing does not take a tmux/Zellij code path and race over stdin.
    for key in (
        "ZELLIJ",
        "ZELLIJ_SESSION_NAME",
        "TMUX",
        "TMUX_PANE",
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
    ):
        env.pop(key, None)
    env["TERM"] = "xterm-256color"
    return env


class Terminal:
    def __init__(self, bin_path):
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
        self.master = master
        self.probe_tail = b""
        self.probe_answered = False
        self.started = time.perf_counter()
        try:
            self.proc = subprocess.Popen(
                [bin_path],
                stdin=slave,
                stdout=slave,
                stderr=slave,
                start_new_session=True,
                close_fds=True,
                env=child_env(),
            )
        finally:
            os.close(slave)

    def answer_probe(self, data):
        # The startup image probe writes a terminal capability query ending
        # with a Device Status Report (\x1b[5n) and blocks reading stdin for
        # the reply. A pty has no terminal emulator to answer, so the probe
        # thread would linger and steal later keypresses. Reply like a terminal.
        if self.probe_answered:
            return
        self.probe_tail = (self.probe_tail + data)[-64:]
        if b"\x1b[5n" in self.probe_tail:
            self.probe_answered = True
            try:
                os.write(self.master, b"\x1b[0n")
            except OSError:
                pass


def show_tail(data):
    text = data.decode("utf-8", "replace")
    clean = "".join(ch if (ch.isprintable() or ch in "\n\t") else "." for ch in text)
    return clean[-800:]


def read_chunk(term, timeout):
    r, _, _ = select.select([term.master], [], [], timeout)
    if not r:
        return None
    try:
        chunk = os.read(term.master, 65536)
    except OSError:
        return b""
    if chunk:
        term.answer_probe(chunk)
    return chunk


def wait_for_marker(term, marker, timeout, since):
    deadline = time.perf_counter() + timeout
    buf = b""
    while True:
        remaining = deadline - time.perf_counter()
        if remaining <= 0:
            return None, buf
        chunk = read_chunk(term, min(0.05, remaining))
        if chunk:
            buf = (buf + chunk)[-8192:]
            if marker in buf:
                return (time.perf_counter() - since) * 1000.0, buf
        elif chunk == b"" and term.proc.poll() is not None:
            return None, buf
        if term.proc.poll() is not None:
            return None, buf


def wait_any(term, timeout, since):
    deadline = time.perf_counter() + timeout
    while True:
        remaining = deadline - time.perf_counter()
        if remaining <= 0:
            return None
        chunk = read_chunk(term, min(0.05, remaining))
        if chunk:
            return (time.perf_counter() - since) * 1000.0
        if chunk == b"" and term.proc.poll() is not None:
            return None
        if term.proc.poll() is not None:
            return None


def drain_for(term, timeout):
    end = time.perf_counter() + timeout
    tail = b""
    while True:
        remaining = end - time.perf_counter()
        if remaining <= 0:
            break
        chunk = read_chunk(term, min(0.05, remaining))
        if chunk is None:
            continue
        if chunk == b"":
            break
        tail = (tail + chunk)[-4000:]
    return tail


def drain_quiet(term, quiet=0.02, max_wait=1.0):
    deadline = time.perf_counter() + max_wait
    while time.perf_counter() < deadline:
        chunk = read_chunk(term, quiet)
        if not chunk:
            break


def sample_group(pgid):
    # %CPU and RSS(KB) summed over the pty session's process group.
    try:
        out = subprocess.check_output(
            ["ps", "-axo", "pgid=,%cpu=,rss="],
            text=True,
            stderr=subprocess.DEVNULL,
        )
    except (subprocess.CalledProcessError, OSError):
        return None
    key = str(pgid)
    cpu = 0.0
    rss = 0
    count = 0
    for line in out.splitlines():
        parts = line.split()
        if len(parts) < 3 or parts[0] != key:
            continue
        try:
            cpu += float(parts[1])
            rss += int(parts[2])
            count += 1
        except ValueError:
            continue
    return (cpu, rss) if count else None


def quit_app(term, from_search=False):
    key = b"\x03" if from_search else b"q"
    try:
        os.write(term.master, key)
    except OSError:
        return
    try:
        term.proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try:
            os.write(term.master, b"\x03")
        except OSError:
            pass
        try:
            term.proc.wait(timeout=2)
        except subprocess.TimeoutExpired:
            term.proc.kill()
            try:
                term.proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                pass
            print("WARN app did not quit; killed", file=sys.stderr)


def cleanup_proc(term):
    if term.proc.poll() is None:
        term.proc.kill()
        try:
            term.proc.wait(timeout=2)
        except subprocess.TimeoutExpired:
            pass
    try:
        os.close(term.master)
    except OSError:
        pass


def launch_sample(bin_path):
    term = Terminal(bin_path)
    try:
        latency, tail = wait_for_marker(term, BRAND, 10.0, term.started)
        if latency is None:
            raise DriverError(
                "app did not render first frame within 10s; output tail: "
                + show_tail(tail)
            )
        # Let the startup probe read its reply and exit before sending quit.
        drain_for(term, 0.3)
        if term.proc.poll() is not None:
            raise DriverError(f"app exited after first frame (rc={term.proc.returncode})")
        drain_quiet(term, 0.02, 0.5)
        quit_app(term)
        return latency
    finally:
        cleanup_proc(term)


def benchmark_search(term, query):
    drain_quiet(term, 0.02, 0.5)
    start = time.perf_counter()
    try:
        os.write(term.master, b"/")
    except OSError as error:
        raise DriverError(f"could not open search: {error}")
    open_ms, tail = wait_for_marker(term, HINT, 30.0, start)
    if open_ms is None:
        raise DriverError(
            f"search view did not open (rc={term.proc.poll()}); output tail: "
            + show_tail(tail)
        )
    drain_quiet(term, 0.02, 1.0)

    latencies = []
    for ch in query:
        drain_quiet(term, 0.015, 0.5)
        if term.proc.poll() is not None:
            raise DriverError(
                f"app exited while typing search (rc={term.proc.returncode})"
            )
        start = time.perf_counter()
        try:
            os.write(term.master, ch.encode("utf-8"))
        except OSError as error:
            raise DriverError(f"could not send search character {ch!r}: {error}")
        latency = wait_any(term, 10.0, start)
        if latency is None:
            raise DriverError(f"no search redraw after typing {ch!r}")
        latencies.append(latency)
        drain_quiet(term, 0.015, 0.5)

    if not latencies:
        return {"open": open_ms, "avg": 0.0, "max": 0.0, "total": 0.0, "chars": 0}
    return {
        "open": open_ms,
        "avg": sum(latencies) / len(latencies),
        "max": max(latencies),
        "total": sum(latencies),
        "chars": len(latencies),
    }


def measure_session(bin_path, warmup, idle, query):
    term = Terminal(bin_path)
    try:
        launched_ms, tail = wait_for_marker(term, BRAND, 10.0, term.started)
        if launched_ms is None:
            raise DriverError(
                "app did not render first frame within 10s; output tail: "
                + show_tail(tail)
            )
        spent = time.perf_counter() - term.started
        drain_for(term, max(0.0, warmup - spent))
        if term.proc.poll() is not None:
            raise DriverError(f"app exited before sampling (rc={term.proc.returncode})")

        cpus, rsss = [], []
        deadline = time.perf_counter() + idle
        while True:
            if time.perf_counter() >= deadline:
                break
            sample = sample_group(term.proc.pid)
            if sample:
                cpus.append(sample[0])
                rsss.append(sample[1])
            remaining = deadline - time.perf_counter()
            if remaining <= 0:
                break
            drain_for(term, min(0.25, remaining))
        if not cpus:
            raise DriverError("no ps samples collected")
        if term.proc.poll() is not None:
            raise DriverError(f"app exited during sampling (rc={term.proc.returncode})")

        search = benchmark_search(term, query) if query else None
        quit_app(term, from_search=bool(query))
        return {
            "samples": len(cpus),
            "cpu_avg": sum(cpus) / len(cpus),
            "cpu_min": min(cpus),
            "cpu_max": max(cpus),
            "rss_avg_kb": sum(rsss) // len(rsss),
            "rss_max_kb": max(rsss),
            "search": search,
        }
    finally:
        cleanup_proc(term)


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    try:
        if mode == "launch":
            bin_path, runs = sys.argv[2], int(sys.argv[3])
            launch_sample(bin_path)  # warm up binary/page cache, not recorded
            samples = [launch_sample(bin_path) for _ in range(runs)]
            print(f"launch_runs={len(samples)}")
            print(f"launch_avg_ms={sum(samples) / len(samples):.2f}")
            print(f"launch_min_ms={min(samples):.2f}")
            print(f"launch_max_ms={max(samples):.2f}")
        elif mode == "measure":
            bin_path = sys.argv[2]
            warmup, idle = float(sys.argv[3]), float(sys.argv[4])
            query = sys.argv[5] if len(sys.argv) > 5 else ""
            result = measure_session(bin_path, warmup, idle, query)
            print(f"samples={result['samples']}")
            print(f"cpu_avg={result['cpu_avg']:.2f}")
            print(f"cpu_min={result['cpu_min']:.2f}")
            print(f"cpu_max={result['cpu_max']:.2f}")
            print(f"rss_avg_kb={result['rss_avg_kb']}")
            print(f"rss_max_kb={result['rss_max_kb']}")
            search = result["search"]
            if search is not None:
                print(f"search_open_ms={search['open']:.2f}")
                print(f"search_type_avg_ms={search['avg']:.2f}")
                print(f"search_type_max_ms={search['max']:.2f}")
                print(f"search_type_total_ms={search['total']:.2f}")
                print(f"search_chars={search['chars']}")
        else:
            raise DriverError(f"unknown driver mode: {mode!r}")
    except DriverError as error:
        print(f"FAIL {error}")
        sys.exit(3)


if __name__ == "__main__":
    main()
PY

measure_launch() { # measure_launch LABEL CONFIG_DIR
  local label="$1" config="$2" out rc=0
  echo "==> launch $label (${LAUNCH_RUNS} runs)"
  out=$(XDG_CONFIG_HOME="$config" XDG_DATA_HOME="$TMPROOT/data" \
    python3 "$TMPROOT/drive.py" launch "$BIN" "$LAUNCH_RUNS") || rc=$?
  printf '%s\n' "$out" | sed 's/^/  /'
  if [ "$rc" -ne 0 ]; then
    echo "perf.sh: launch measurement failed for '$label'" >&2
    fail=1
    return
  fi
  local avg min max
  avg=$(field "$out" launch_avg_ms)
  min=$(field "$out" launch_min_ms)
  max=$(field "$out" launch_max_ms)
  if [ -z "$avg" ] || [ -z "$min" ] || [ -z "$max" ]; then
    echo "perf.sh: could not parse launch output for '$label'" >&2
    fail=1
    return
  fi
  case "$label" in
    empty)
      EMPTY_LAUNCH_AVG=$avg; EMPTY_LAUNCH_MIN=$min; EMPTY_LAUNCH_MAX=$max ;;
    seeded)
      SEEDED_LAUNCH_AVG=$avg; SEEDED_LAUNCH_MIN=$min; SEEDED_LAUNCH_MAX=$max ;;
  esac
}

measure_idle() { # measure_idle LABEL CONFIG_DIR SEARCH_QUERY
  local label="$1" config="$2" query="$3" out rc=0
  echo "==> idle $label (warmup ${WARMUP}s, idle ${IDLE}s)"
  out=$(XDG_CONFIG_HOME="$config" XDG_DATA_HOME="$TMPROOT/data" \
    python3 "$TMPROOT/drive.py" measure "$BIN" "$WARMUP" "$IDLE" "$query") || rc=$?
  printf '%s\n' "$out" | sed 's/^/  /'
  if [ "$rc" -ne 0 ]; then
    echo "perf.sh: measurement failed for '$label'" >&2
    fail=1
    return
  fi
  local samples cpu_avg cpu_min cpu_max rss_avg rss_max
  samples=$(field "$out" samples)
  cpu_avg=$(field "$out" cpu_avg)
  cpu_min=$(field "$out" cpu_min)
  cpu_max=$(field "$out" cpu_max)
  rss_avg=$(field "$out" rss_avg_kb)
  rss_max=$(field "$out" rss_max_kb)
  if [ -z "$samples" ] || [ -z "$cpu_avg" ] || [ -z "$cpu_min" ] \
     || [ -z "$cpu_max" ] || [ -z "$rss_avg" ] || [ -z "$rss_max" ]; then
    echo "perf.sh: could not parse measurement output for '$label'" >&2
    fail=1
    return
  fi
  case "$label" in
    empty)
      EMPTY_CPU_AVG=$cpu_avg; EMPTY_CPU_MIN=$cpu_min; EMPTY_CPU_MAX=$cpu_max
      EMPTY_RSS_AVG=$rss_avg; EMPTY_RSS_MAX=$rss_max; EMPTY_SAMPLES=$samples ;;
    seeded)
      SEEDED_CPU_AVG=$cpu_avg; SEEDED_CPU_MIN=$cpu_min; SEEDED_CPU_MAX=$cpu_max
      SEEDED_RSS_AVG=$rss_avg; SEEDED_RSS_MAX=$rss_max; SEEDED_SAMPLES=$samples ;;
  esac
  if [ -n "$query" ]; then
    local open type_avg type_max total chars
    open=$(field "$out" search_open_ms)
    type_avg=$(field "$out" search_type_avg_ms)
    type_max=$(field "$out" search_type_max_ms)
    total=$(field "$out" search_type_total_ms)
    chars=$(field "$out" search_chars)
    if [ -z "$open" ] || [ -z "$type_avg" ] || [ -z "$type_max" ] \
       || [ -z "$total" ] || [ -z "$chars" ]; then
      echo "perf.sh: could not parse search output for '$label'" >&2
      fail=1
      return
    fi
    SEEDED_SEARCH_OPEN=$open
    SEEDED_SEARCH_TYPE_AVG=$type_avg
    SEEDED_SEARCH_TYPE_MAX=$type_max
    SEEDED_SEARCH_TOTAL=$total
    SEEDED_SEARCH_CHARS=$chars
  fi
}

seed_vault() {
  echo "==> seeding $NOTES notes in $VAULT_SEEDED"
  python3 - "$VAULT_SEEDED" "$NOTES" <<'PY'
import sys
from pathlib import Path

root = Path(sys.argv[1])
count = int(sys.argv[2])
topics = ["cache", "index", "search", "reader", "links", "theme", "layout", "notes", "atlas", "benchmark"]

for i in range(count):
    if i % 5 == 0:
        relative = Path(f"note-{i:04d}.md")
    else:
        relative = (
            Path(f"section-{i % 10:02d}")
            / f"group-{(i // 10) % 10:02d}"
            / f"note-{i:04d}.md"
        )
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    topic = topics[i % len(topics)]
    lines = [
        "---",
        f"description: Synthetic atlas benchmark note {i:04d} for search ranking",
        "---",
        "",
        f"# Note {i:04d}: {topic} {i % 17}",
        "",
        "## Overview",
        "",
        "This synthetic note exercises vault listing, metadata parsing, link",
        "extraction, and full-text search on a predictable corpus.",
        "",
        "## Details",
        "",
    ]
    for j in range(12):
        lines.append(
            f"Paragraph {j:02d} discusses {topics[(i + j) % len(topics)]} "
            "behaviour and deterministic ranking."
        )
    if i % 20 == 0:
        lines.append("A special line mentions atlas needle so the final query has matches.")
    if i % 7 == 0:
        lines.append(f"Related: [[Note {(i + 1) % count:04d}]] and [link](https://example.invalid/{i}).")
    lines.append("")
    path.write_text("\n".join(lines), encoding="utf-8")

print(f"seeded={count}")
PY
}

# --- run 1: empty vault -----------------------------------------------------------
measure_launch "empty" "$CONFIG_EMPTY"
if [ "$fail" -eq 0 ]; then measure_idle "empty" "$CONFIG_EMPTY" ""; fi

# --- run 2: seeded vault + search -------------------------------------------------
if [ "$fail" -eq 0 ]; then
  seed_vault
  measure_launch "seeded" "$CONFIG_SEEDED"
  if [ "$fail" -eq 0 ]; then
    measure_idle "seeded" "$CONFIG_SEEDED" "$SEARCH_QUERY"
  fi
fi

# --- verdict + log ----------------------------------------------------------------
if [ "$fail" -eq 1 ]; then
  echo
  echo "RESULT: FAIL -- measurement incomplete; nothing logged."
  exit 1
fi

if [ "$NO_LOG" = 0 ]; then
  if {
    printf '# %s script=%s commit=%s date=%s tag=%s dirty=%s rustc=%s bin=%s pwr=%s load1=%s\n' \
      "$RUN_TS" "$PERF_SCRIPT_VERSION" "$COMMIT_HASH" "$COMMIT_DATE" "$TAG" \
      "$DIRTY" "$RUSTC_VER" "$BIN_KIND" "$PWR" "$LOAD1"
    printf '# machine=%s/%s cores=%s os=%s notes=%s launch_runs=%s warmup=%ss idle=%ss\n' \
      "$MACH_CHIP" "$MACH_ARCH" "$MACH_CORES" "$MACH_OS" "$NOTES" \
      "$LAUNCH_RUNS" "$WARMUP" "$IDLE"
    printf 'binary       size=%sB\n' "$SIZE"
    printf 'launch-empty  avg=%sms min=%sms max=%sms runs=%s\n' \
      "$EMPTY_LAUNCH_AVG" "$EMPTY_LAUNCH_MIN" "$EMPTY_LAUNCH_MAX" "$LAUNCH_RUNS"
    printf 'launch-seeded avg=%sms min=%sms max=%sms runs=%s\n' \
      "$SEEDED_LAUNCH_AVG" "$SEEDED_LAUNCH_MIN" "$SEEDED_LAUNCH_MAX" "$LAUNCH_RUNS"
    printf 'empty        cpu_avg=%s%% cpu_min=%s%% cpu_max=%s%% rss_avg=%sKB rss_max=%sKB samples=%s\n' \
      "$EMPTY_CPU_AVG" "$EMPTY_CPU_MIN" "$EMPTY_CPU_MAX" \
      "$EMPTY_RSS_AVG" "$EMPTY_RSS_MAX" "$EMPTY_SAMPLES"
    printf 'seeded       cpu_avg=%s%% cpu_min=%s%% cpu_max=%s%% rss_avg=%sKB rss_max=%sKB samples=%s\n' \
      "$SEEDED_CPU_AVG" "$SEEDED_CPU_MIN" "$SEEDED_CPU_MAX" \
      "$SEEDED_RSS_AVG" "$SEEDED_RSS_MAX" "$SEEDED_SAMPLES"
    if [ -n "$SEEDED_SEARCH_OPEN" ]; then
      printf 'search       open=%sms type_avg=%sms type_max=%sms total=%sms chars=%s query="%s"\n' \
        "$SEEDED_SEARCH_OPEN" "$SEEDED_SEARCH_TYPE_AVG" "$SEEDED_SEARCH_TYPE_MAX" \
        "$SEEDED_SEARCH_TOTAL" "$SEEDED_SEARCH_CHARS" "$SEARCH_QUERY"
    else
      printf 'search       skipped\n'
    fi
    printf 'result=OK\n\n'
  } >> "$LOG_FILE"; then
    echo "logged -> $LOG_FILE"
  else
    echo "perf.sh: could not write log $LOG_FILE" >&2
    exit 1
  fi
else
  echo "logging skipped (--no-log)"
fi

echo
echo "RESULT: OK -- measurements complete (report-only; no budgets enforced)."
echo "  Numbers above are this machine's baseline; re-run after changes to spot regressions."
