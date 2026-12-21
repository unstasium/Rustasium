#!/usr/bin/env bash
#
# validate_world.sh — headless Vanilla 1.20.1 validation for Java worlds.
#
# Copies the supplied world into a temporary server directory, starts a
# Vanilla 1.20.1 server on it, optionally checks a list of blocks with
# `execute if block`, saves, stops, and reports a clear exit code.
#
# The source world is opened read-only.  `session.lock` is never copied into
# the temporary server directory.  Symlinks in the source are dereferenced
# while copying, so a server write cannot escape into the source tree.
#
# Usage:
#   validate_world.sh <world-dir> [--server <server-dir>] [--probes <file>]
#                     [--server-jar <file>] [--no-probes] [--require-server]
#                     [--keep] [--java <path>] [--timeout <seconds>]
#
# Exit codes:
#   0  success, or skipped because no server jar/Java was available
#   1  world/probe validation failure
#   2  usage or configuration error
#   3  server lifecycle failure (startup/probe/save/stop timeout or crash)
#   4  missing prerequisite with --require-server
#
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd -P)

START_TIMEOUT=${MCRS_START_TIMEOUT:-180}
PROBE_TIMEOUT=${MCRS_PROBE_TIMEOUT:-120}
STOP_TIMEOUT=${MCRS_STOP_TIMEOUT:-120}
JAVA_CMD=${MCRS_JAVA:-java}

WORLD=""
SERVER_ARG=""
SERVER_JAR_FLAG=""
PROBES_FILE=""
NO_PROBES=0
REQUIRE_SERVER=0
KEEP_TEMP=0

WORK=""
SERVER_PID=""
LOG=""
PROBES_NORM=""
PROBES_EXPECTED=""
FD_OPEN=0

BLOCK_RE='^[a-z0-9_.-]+:[a-z0-9_./-]+(\[[a-z0-9_=,.-]+\])?$'

usage() {
    cat <<'EOF'
Usage:
  validate_world.sh <world-dir> [options]

Validate a Minecraft Java 1.20.1 world with a headless Vanilla server.
The world is copied to a temporary directory; the source is never modified.

Options:
  --server <dir|jar>   Server directory containing server.jar (or a .jar path).
                       Also looks in <dir>/runserver/ and <dir>/run/.
  --server-jar <jar>   Explicit server.jar path.
  --probes <file>      Probe file (text or JSON).  Without this option the
                       world is only checked for a clean open (no block probes).
  --no-probes          Do not run block probes (cannot be combined with --probes).
  --require-server     Fail with exit 4 instead of skipping when no server jar
                       or Java command is available.
  --keep               Keep the temporary server directory for debugging.
  --java <path>        Java executable (default: $MCRS_JAVA, then "java").
  --timeout <seconds>  Startup timeout (default: $MCRS_START_TIMEOUT or 180).
  -h, --help           Show this help.

Environment:
  MCRS_SERVER_JAR      Default server.jar path.
  MCRS_SERVER_DIR      Default server directory.
  MCRS_JAVA            Java executable path.
  MCRS_START_TIMEOUT   Startup timeout in seconds (default 180).
  MCRS_PROBE_TIMEOUT   Probe/save response timeout in seconds (default 120).
  MCRS_STOP_TIMEOUT    Shutdown timeout in seconds (default 120).

Probe text format (one probe per line; # starts a comment):
  x y z minecraft:block
  13 -62 0 minecraft:tuff

Probe JSON format (a top-level array, or {"probes": [...]}):
  [{"x":13,"y":-62,"z":0,"block":"minecraft:tuff"}]
  JSON probes require python3 or jq.

Exit codes: 0 success/skip, 1 validation failure, 2 usage/config,
            3 server lifecycle failure, 4 missing prerequisite with
            --require-server.
EOF
}

log() {
    printf '[validate] %s\n' "$*" >&2
}

die_usage() {
    log "ERROR: $*"
    log "Try '$0 --help' for usage."
    exit 2
}

die_config() {
    log "ERROR: $*"
    exit 2
}

is_uint() {
    case "${1:-}" in
        ''|*[!0-9]*) return 1 ;;
        *) return 0 ;;
    esac
}

trim() {
    local value=$1
    value=${value#"${value%%[![:space:]]*}"}
    value=${value%"${value##*[![:space:]]}"}
    printf '%s' "$value"
}

cleanup() {
    local status=$?
    local i=0

    trap - EXIT INT TERM

    if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
        kill "$SERVER_PID" 2>/dev/null || true
        while kill -0 "$SERVER_PID" 2>/dev/null && [ "$i" -lt 10 ]; do
            sleep 1
            i=$((i + 1))
        done
        if kill -0 "$SERVER_PID" 2>/dev/null; then
            kill -9 "$SERVER_PID" 2>/dev/null || true
        fi
        wait "$SERVER_PID" 2>/dev/null || true
        SERVER_PID=""
    fi

    if [ "$FD_OPEN" -eq 1 ]; then
        exec 3>&- || true
        FD_OPEN=0
    fi

    if [ -n "$WORK" ] && [ -d "$WORK" ]; then
        if [ "$status" -ne 0 ] && [ -n "$LOG" ] && [ -s "$LOG" ]; then
            printf '\n--- server.log (last 80 lines) ---\n' >&2
            tail -n 80 "$LOG" >&2 || true
            printf '%s\n' '--- end server.log ---' >&2
        fi
        if [ "$KEEP_TEMP" -eq 1 ]; then
            printf '[validate] temporary directory kept: %s\n' "$WORK" >&2
        else
            rm -rf "$WORK" || true
        fi
    fi

    exit "$status"
}

trap 'exit 130' INT
trap 'exit 143' TERM
trap cleanup EXIT

# ── options ──────────────────────────────────────────────────────────────────

while [ "$#" -gt 0 ]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --server)
            [ "$#" -ge 2 ] || die_usage "--server requires a directory or jar"
            SERVER_ARG=$2
            shift 2
            ;;
        --server=*)
            SERVER_ARG=${1#*=}
            [ -n "$SERVER_ARG" ] || die_usage "--server requires a directory or jar"
            shift
            ;;
        --server-jar)
            [ "$#" -ge 2 ] || die_usage "--server-jar requires a file"
            SERVER_JAR_FLAG=$2
            shift 2
            ;;
        --server-jar=*)
            SERVER_JAR_FLAG=${1#*=}
            [ -n "$SERVER_JAR_FLAG" ] || die_usage "--server-jar requires a file"
            shift
            ;;
        --probes)
            [ "$#" -ge 2 ] || die_usage "--probes requires a file"
            PROBES_FILE=$2
            shift 2
            ;;
        --probes=*)
            PROBES_FILE=${1#*=}
            [ -n "$PROBES_FILE" ] || die_usage "--probes requires a file"
            shift
            ;;
        --no-probes)
            NO_PROBES=1
            shift
            ;;
        --require-server)
            REQUIRE_SERVER=1
            shift
            ;;
        --keep|--keep-temp)
            KEEP_TEMP=1
            shift
            ;;
        --java)
            [ "$#" -ge 2 ] || die_usage "--java requires an executable path"
            JAVA_CMD=$2
            shift 2
            ;;
        --java=*)
            JAVA_CMD=${1#*=}
            [ -n "$JAVA_CMD" ] || die_usage "--java requires an executable path"
            shift
            ;;
        --timeout)
            [ "$#" -ge 2 ] || die_usage "--timeout requires seconds"
            START_TIMEOUT=$2
            shift 2
            ;;
        --timeout=*)
            START_TIMEOUT=${1#*=}
            shift
            ;;
        --)
            shift
            while [ "$#" -gt 0 ]; do
                [ -z "$WORLD" ] || die_usage "only one <world-dir> may be given"
                WORLD=$1
                shift
            done
            ;;
        -*)
            die_usage "unknown option: $1"
            ;;
        *)
            [ -z "$WORLD" ] || die_usage "only one <world-dir> may be given"
            WORLD=$1
            shift
            ;;
    esac
done

[ -n "$WORLD" ] || die_usage "missing <world-dir>"

if [ -n "$PROBES_FILE" ] && [ "$NO_PROBES" -eq 1 ]; then
    die_usage "--probes and --no-probes cannot be combined"
fi

if [ -n "$SERVER_ARG" ] && [ -n "$SERVER_JAR_FLAG" ]; then
    die_usage "--server and --server-jar cannot be combined"
fi

is_uint "$START_TIMEOUT" || die_config "invalid --timeout: $START_TIMEOUT"
is_uint "$PROBE_TIMEOUT" || die_config "invalid MCRS_PROBE_TIMEOUT: $PROBE_TIMEOUT"
is_uint "$STOP_TIMEOUT" || die_config "invalid MCRS_STOP_TIMEOUT: $STOP_TIMEOUT"

[ -d "$WORLD" ] || die_config "world directory not found: $WORLD"
[ -r "$WORLD" ] || die_config "world directory is not readable: $WORLD"
[ -f "$WORLD/level.dat" ] || die_config "not a Java world (missing level.dat): $WORLD"
[ -d "$WORLD/region" ] || die_config "not a Java world (missing region/): $WORLD"
if [ -z "$(find "$WORLD/region" -maxdepth 1 -type f -name '*.mca' -print -quit)" ]; then
    die_config "not a Java world (no .mca files in region/): $WORLD"
fi

WORLD=$(CDPATH= cd -- "$WORLD" && pwd -P)

if [ -n "$PROBES_FILE" ]; then
    [ -f "$PROBES_FILE" ] || die_config "probe file not found: $PROBES_FILE"
    [ -r "$PROBES_FILE" ] || die_config "probe file is not readable: $PROBES_FILE"
    PROBES_FILE=$(CDPATH= cd -- "$(dirname -- "$PROBES_FILE")" && pwd -P)/$(basename -- "$PROBES_FILE")
fi

# ── server discovery ─────────────────────────────────────────────────────────

absolute_file() {
    local path=$1
    printf '%s/%s\n' "$(CDPATH= cd -- "$(dirname -- "$path")" && pwd -P)" "$(basename -- "$path")"
}

server_jar_in_dir() {
    local dir=$1
    local candidate
    for candidate in "$dir/server.jar" "$dir/runserver/server.jar" "$dir/run/server.jar"; do
        if [ -s "$candidate" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    return 1
}

JAR=""

if [ -n "$SERVER_JAR_FLAG" ]; then
    [ -f "$SERVER_JAR_FLAG" ] || die_config "server jar not found: $SERVER_JAR_FLAG"
    [ -s "$SERVER_JAR_FLAG" ] || die_config "server jar is empty: $SERVER_JAR_FLAG"
    JAR=$SERVER_JAR_FLAG
elif [ -n "$SERVER_ARG" ]; then
    if [ -f "$SERVER_ARG" ]; then
        [ -s "$SERVER_ARG" ] || die_config "server jar is empty: $SERVER_ARG"
        JAR=$SERVER_ARG
    elif [ -d "$SERVER_ARG" ]; then
        if ! JAR=$(server_jar_in_dir "$SERVER_ARG"); then
            die_config "no server.jar in $SERVER_ARG (looked in ./, runserver/ and run/)"
        fi
    else
        die_config "server path not found: $SERVER_ARG"
    fi
elif [ -n "${MCRS_SERVER_JAR:-}" ]; then
    [ -f "$MCRS_SERVER_JAR" ] || die_config "MCRS_SERVER_JAR not found: $MCRS_SERVER_JAR"
    [ -s "$MCRS_SERVER_JAR" ] || die_config "MCRS_SERVER_JAR is empty: $MCRS_SERVER_JAR"
    JAR=$MCRS_SERVER_JAR
elif [ -n "${MCRS_SERVER_DIR:-}" ]; then
    [ -d "$MCRS_SERVER_DIR" ] || die_config "MCRS_SERVER_DIR not found: $MCRS_SERVER_DIR"
    if ! JAR=$(server_jar_in_dir "$MCRS_SERVER_DIR"); then
        die_config "no server.jar in MCRS_SERVER_DIR=$MCRS_SERVER_DIR"
    fi
else
    for candidate in \
        "$PWD/server.jar" \
        "$REPO_ROOT/server.jar" \
        "$REPO_ROOT/mcp_reborn/runserver/server.jar" \
        "$REPO_ROOT/mcp_reborn/run/server.jar" \
        "$SCRIPT_DIR/server.jar"
    do
        if [ -s "$candidate" ]; then
            JAR=$candidate
            break
        fi
    done
fi

if [ -z "$JAR" ]; then
    log "SKIP: no Vanilla 1.20.1 server.jar found."
    log "      Pass --server <dir> (containing server.jar) or --server-jar <file>,"
    log "      or set MCRS_SERVER_JAR. See tools/validate/README.md."
    if [ "$REQUIRE_SERVER" -eq 1 ]; then
        exit 4
    fi
    exit 0
fi

JAR=$(absolute_file "$JAR")

if ! command -v "$JAVA_CMD" >/dev/null 2>&1; then
    log "SKIP: Java command not found: $JAVA_CMD"
    log "      Install Java 17 and/or pass --java <path>."
    if [ "$REQUIRE_SERVER" -eq 1 ]; then
        exit 4
    fi
    exit 0
fi

# The server is started after a `cd` into the temporary directory, so a
# relative Java path must be resolved now.
case "$JAVA_CMD" in
    */*) JAVA_CMD=$(absolute_file "$JAVA_CMD") ;;
esac

# ── probe parsing ────────────────────────────────────────────────────────────

validate_probe_text() {
    local src=$1
    local dst=$2
    local line trimmed x y z block rest lineno=0

    : > "$dst"

    while IFS= read -r line || [ -n "$line" ]; do
        lineno=$((lineno + 1))
        line=${line%$'\r'}
        trimmed=$(trim "$line")

        [ -z "$trimmed" ] && continue
        case "$trimmed" in
            \#*) continue ;;
        esac

        read -r x y z block rest <<< "$trimmed"

        if [ -n "${rest:-}" ]; then
            case "$rest" in
                \#*) ;;
                *)
                    log "ERROR: $src:$lineno: unexpected extra field: $rest"
                    log "       expected 'x y z minecraft:block'"
                    exit 2
                    ;;
            esac
        fi

        if [ -z "${block:-}" ]; then
            log "ERROR: $src:$lineno: expected 'x y z minecraft:block'"
            exit 2
        fi

        local name value
        for name in x y z; do
            case "$name" in
                x) value=$x ;;
                y) value=$y ;;
                z) value=$z ;;
            esac
            if [[ ! "$value" =~ ^-?(0|[1-9][0-9]*)$ ]]; then
                log "ERROR: $src:$lineno: $name must be an integer (got '$value')"
                exit 2
            fi
        done

        if (( y < -64 || y > 319 )); then
            log "ERROR: $src:$lineno: y=$y is outside the 1.20.1 world (-64..319)"
            exit 2
        fi

        case "$block" in
            *:*) ;;
            *) block="minecraft:$block" ;;
        esac

        if [[ ! "$block" =~ $BLOCK_RE ]]; then
            log "ERROR: $src:$lineno: invalid block id '$block'"
            log "       expected 'minecraft:block' or 'minecraft:block[state=value]' (no NBT)"
            exit 2
        fi

        printf '%s\t%s\t%s\t%s\n' "$x" "$y" "$z" "$block" >> "$dst"
    done < "$src"
}

normalize_probes() {
    local src=$1
    local dst=$2
    local raw="$WORK/probes.from-json"
    local line trimmed first=""

    while IFS= read -r line || [ -n "$line" ]; do
        line=${line%$'\r'}
        trimmed=$(trim "$line")
        [ -z "$trimmed" ] && continue
        case "$trimmed" in
            \#*) continue ;;
        esac
        first=${trimmed:0:1}
        break
    done < "$src"

    if [ "$first" != "[" ] && [ "$first" != "{" ]; then
        validate_probe_text "$src" "$dst"
        return 0
    fi

    if command -v python3 >/dev/null 2>&1; then
        if ! python3 - "$src" "$raw" <<'PY'
import json
import sys

src, dst = sys.argv[1], sys.argv[2]

try:
    with open(src, "r", encoding="utf-8") as handle:
        data = json.load(handle)
except Exception as exc:
    sys.stderr.write(f"{src}: invalid JSON: {exc}\n")
    sys.exit(1)

if isinstance(data, dict):
    data = data.get("probes")

if not isinstance(data, list):
    sys.stderr.write(
        f'{src}: expected a JSON array or an object with a "probes" array\n'
    )
    sys.exit(1)

lines = []
for index, item in enumerate(data, 1):
    if not isinstance(item, dict):
        sys.stderr.write(f"{src}: probe {index}: expected an object\n")
        sys.exit(1)

    block = item.get("block", item.get("id", item.get("name")))
    if not isinstance(block, str) or not block:
        sys.stderr.write(f'{src}: probe {index}: missing string "block"\n')
        sys.exit(1)
    if any(character.isspace() for character in block):
        sys.stderr.write(
            f"{src}: probe {index}: block id must not contain whitespace\n"
        )
        sys.exit(1)

    coordinates = []
    for key in ("x", "y", "z"):
        value = item.get(key)
        if isinstance(value, bool) or not isinstance(value, int):
            sys.stderr.write(
                f'{src}: probe {index}: "{key}" must be an integer\n'
            )
            sys.exit(1)
        coordinates.append(value)

    lines.append(f"{coordinates[0]} {coordinates[1]} {coordinates[2]} {block}")

with open(dst, "w", encoding="utf-8") as handle:
    handle.write("\n".join(lines))
    if lines:
        handle.write("\n")
PY
        then
            log "ERROR: invalid JSON probes in $src"
            exit 2
        fi
    elif command -v jq >/dev/null 2>&1; then
        if ! jq -r '
            (if type == "array" then .
             elif type == "object" and (.probes | type == "array") then .probes
             else error("expected an array or an object with a \"probes\" array")
             end)
            | .[]
            | if type != "object" then error("each probe must be an object")
              else . end
            | "\(.x // "") \(.y // "") \(.z // "") \(.block // .id // .name // "")"
        ' "$src" > "$raw"; then
            log "ERROR: invalid JSON probes in $src"
            exit 2
        fi
    else
        log "ERROR: JSON probes require python3 or jq in PATH"
        exit 2
    fi

    validate_probe_text "$raw" "$dst"
}

# ── temporary server directory ───────────────────────────────────────────────

WORK=$(mktemp -d "${TMPDIR:-/tmp}/mcrs-validate.XXXXXX") || die_config "cannot create temporary directory"
WORK=$(CDPATH= cd -- "$WORK" && pwd -P)

case "$WORK/" in
    "$WORLD"/*)
        log "ERROR: temporary directory would be inside the source world: $WORK"
        rm -rf "$WORK" || true
        WORK=""
        exit 2
        ;;
esac

LOG="$WORK/server.log"
PROBES_NORM="$WORK/probes.tsv"
PROBES_EXPECTED="$WORK/probes.expected"
: > "$LOG"
: > "$PROBES_NORM"
: > "$PROBES_EXPECTED"

if [ -n "$PROBES_FILE" ]; then
    log "Loading probes: $PROBES_FILE"
    normalize_probes "$PROBES_FILE" "$PROBES_NORM"
else
    log "No probes supplied: open-only validation."
fi

PROBE_COUNT=$(awk 'END { print NR + 0 }' "$PROBES_NORM")
PROBE_CHUNKS=$(awk -F'\t' '
    function floor_div(a, b, q) {
        q = int(a / b)
        if (a < 0 && q * b != a) q--
        return q
    }
    {
        cx = floor_div($1, 16)
        cz = floor_div($3, 16)
        if (!seen[cx, cz]++) count++
    }
    END { print count + 0 }
' "$PROBES_NORM")

if [ "$PROBE_CHUNKS" -gt 256 ]; then
    die_config "probes touch $PROBE_CHUNKS chunks; Vanilla forceload supports at most 256"
fi

log "Copying world (source is opened read-only)..."
mkdir -p "$WORK/world"
if ! cp -R -L "$WORLD/." "$WORK/world/"; then
    log "ERROR: failed to copy world to $WORK/world"
    exit 1
fi

# The lock is deliberately absent from the temporary server directory.
rm -rf "$WORK/world/session.lock" || true
find "$WORK/world" -type f -exec chmod u+w {} + 2>/dev/null || true
find "$WORK/world" -type d -exec chmod u+w {} + 2>/dev/null || true

if [ ! -f "$WORK/world/level.dat" ]; then
    log "ERROR: copied world has no level.dat"
    exit 1
fi

ln -s "$JAR" "$WORK/server.jar"
printf 'eula=true\n' > "$WORK/eula.txt"
cat > "$WORK/server.properties" <<'PROPERTIES'
level-name=world
online-mode=false
max-tick-time=-1
enable-command-block=false
sync-chunk-writes=true
server-port=0
view-distance=4
simulation-distance=4
spawn-protection=0
allow-nether=false
difficulty=peaceful
gamemode=creative
max-players=1
PROPERTIES

# ── server lifecycle ─────────────────────────────────────────────────────────

wait_for_pattern() {
    local pattern=$1
    local timeout=$2
    local pid=$3
    local deadline=$((SECONDS + timeout))

    while [ "$SECONDS" -lt "$deadline" ]; do
        if grep -Fq -- "$pattern" "$LOG"; then
            return 0
        fi
        if ! kill -0 "$pid" 2>/dev/null; then
            grep -Fq -- "$pattern" "$LOG"
            return $?
        fi
        sleep 1
    done

    grep -Fq -- "$pattern" "$LOG"
}

wait_for_exit() {
    local pid=$1
    local timeout=$2
    local deadline=$((SECONDS + timeout))

    while [ "$SECONDS" -lt "$deadline" ]; do
        if ! kill -0 "$pid" 2>/dev/null; then
            return 0
        fi
        sleep 1
    done

    return 1
}

send_cmd() {
    if ! printf '%s\n' "$1" >&3; then
        log "ERROR: server stdin closed while sending: $1"
        exit 3
    fi
}

log "Starting Vanilla server (java -Xmx2G -jar server.jar nogui)..."
mkfifo "$WORK/commands.fifo"
exec 3<>"$WORK/commands.fifo"
FD_OPEN=1

(
    cd "$WORK"
    exec "$JAVA_CMD" -Xmx2G -jar server.jar nogui
) <&3 >"$LOG" 2>&1 &
SERVER_PID=$!

if ! wait_for_pattern 'Done (' "$START_TIMEOUT" "$SERVER_PID"; then
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        log "ERROR: server exited before reaching 'Done (' (exit during startup)"
    else
        log "ERROR: server did not reach 'Done (' within ${START_TIMEOUT}s"
    fi
    exit 3
fi

if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    log "ERROR: server exited immediately after startup"
    exit 3
fi

log "Server started; sending gamerules and probes..."
send_cmd 'gamerule doDaylightCycle false'
send_cmd 'gamerule doWeatherCycle false'
send_cmd 'forceload remove all'

# Load each probe chunk explicitly.  forceload accepts block positions and
# force-loads the chunk containing them; deduplicate by chunk to stay well
# below the Vanilla 256-chunk limit.
awk -F'\t' '
    function floor_div(a, b, q) {
        q = int(a / b)
        if (a < 0 && q * b != a) q--
        return q
    }
    {
        cx = floor_div($1, 16)
        cz = floor_div($3, 16)
        key = cx SUBSEP cz
        if (!seen[key]++) {
            bx = cx * 16
            bz = cz * 16
            printf "forceload add %d %d %d %d\n", bx, bz, bx, bz
        }
    }
' "$PROBES_NORM" > "$WORK/forceload.txt"

while IFS= read -r command; do
    [ -n "$command" ] && send_cmd "$command"
done < "$WORK/forceload.txt"

probe_index=0
while IFS=$'\t' read -r x y z block; do
    [ -n "${block:-}" ] || continue
    probe_index=$((probe_index + 1))
    send_cmd "execute if block $x $y $z $block run say OK $block probe=$probe_index"
    printf '%s\t%s\t%s\t%s\t%s\n' \
        "$probe_index" "$x" "$y" "$z" "$block" >> "$PROBES_EXPECTED"
done < "$PROBES_NORM"

PROBES_SENTINEL='__MCRS_PROBES_DONE__'
send_cmd "say $PROBES_SENTINEL"

if ! wait_for_pattern "$PROBES_SENTINEL" "$PROBE_TIMEOUT" "$SERVER_PID"; then
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        log "ERROR: server exited while processing probes"
    else
        log "ERROR: probe commands did not finish within ${PROBE_TIMEOUT}s"
    fi
    exit 3
fi

# ── probe results ────────────────────────────────────────────────────────────

failures=0

if grep -Fq 'Test failed' "$LOG"; then
    log "ERROR: server log contains 'Test failed'"
    failures=$((failures + 1))
fi

while IFS=$'\t' read -r index x y z block; do
    [ -n "${block:-}" ] || continue
    count=$(grep -F -c -- "OK $block probe=$index" "$LOG" 2>/dev/null || true)
    count=${count:-0}

    if [ "$count" -ne 1 ]; then
        if [ "$count" -eq 0 ]; then
            log "PROBE FAILED: ($x,$y,$z) is not $block (probe #$index)"
        else
            log "PROBE FAILED: ($x,$y,$z) $block produced $count responses (expected 1, probe #$index)"
        fi
        failures=$((failures + 1))
    fi
done < "$PROBES_EXPECTED"

response_count=$(grep -E -c 'OK [^[:space:]]+ probe=[0-9]+' "$LOG" 2>/dev/null || true)
response_count=${response_count:-0}
if [ "$response_count" -ne "$PROBE_COUNT" ]; then
    log "PROBE FAILED: expected $PROBE_COUNT OK response(s), got $response_count"
    failures=$((failures + 1))
fi

# ── save and stop ────────────────────────────────────────────────────────────

log "Saving and stopping server..."
send_cmd 'save-all flush'
SAVE_SENTINEL='__MCRS_SAVE_DONE__'
send_cmd "say $SAVE_SENTINEL"

if ! wait_for_pattern "$SAVE_SENTINEL" "$PROBE_TIMEOUT" "$SERVER_PID"; then
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        log "ERROR: server exited during save-all flush"
    else
        log "ERROR: save-all flush did not finish within ${PROBE_TIMEOUT}s"
    fi
    exit 3
fi

send_cmd 'stop'

if ! wait_for_exit "$SERVER_PID" "$STOP_TIMEOUT"; then
    log "ERROR: server did not stop within ${STOP_TIMEOUT}s"
    exit 3
fi

SERVER_STATUS=0
wait "$SERVER_PID" || SERVER_STATUS=$?
SERVER_PID=""

if [ "$SERVER_STATUS" -ne 0 ]; then
    log "ERROR: server exited with status $SERVER_STATUS"
    exit 3
fi

if grep -Eq 'Ignoring chunk|Failed to load chunk|Chunk file at|corrupt' "$LOG"; then
    log "ERROR: chunk load errors found in server log:"
    grep -E 'Ignoring chunk|Failed to load chunk|Chunk file at|corrupt' "$LOG" >&2 || true
    exit 1
fi

if [ "$failures" -ne 0 ]; then
    log "FAILED: $failures probe(s) failed ($PROBE_COUNT probe(s) checked)"
    exit 1
fi

if [ "$PROBE_COUNT" -gt 0 ]; then
    printf 'OK: world opened and %s/%s probes matched\n' "$PROBE_COUNT" "$PROBE_COUNT"
else
    printf 'OK: world opened by Vanilla 1.20.1 (no probes)\n'
fi
