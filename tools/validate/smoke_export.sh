#!/usr/bin/env bash
#
# smoke_export.sh — export a world with mcrs-java, then validate it with the
# Vanilla 1.20.1 server harness.
#
# Usage:
#   smoke_export.sh <world-dir> [--build] [validate_world.sh options...]
#
# The export is written to a temporary directory.  All options other than
# --build are forwarded to validate_world.sh (for example --server, --probes,
# --no-probes, --keep).  If mcrs-java is not built, the script skips cleanly
# unless --build is given.
#
# Exit codes match validate_world.sh:
#   0 success/skip, 1 validation failure, 2 usage/config,
#   3 server lifecycle failure, 4 missing prerequisite with --require-server.
#
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd -P)

WORK=""
BUILD=0

usage() {
    cat <<'EOF'
Usage:
  smoke_export.sh <world-dir> [--build] [validate_world.sh options...]

Runs `mcrs-java export <world-dir> <temp>` and then validates the exported
world with the Vanilla 1.20.1 server harness.

Options:
  --build       Build tools/mcrs-java in release mode (offline) if needed.
  -h, --help    Show this help.

All other options are passed to validate_world.sh, e.g.:
  --server <dir>  --probes <file>  --no-probes  --require-server  --keep

Environment:
  MCRS_JAVA_CLI   Explicit path to the mcrs-java executable.

Examples:
  ./smoke_export.sh ../../test_worlds/Minecraft_Rust \
      --server ~/mc-server --probes ./probes_chunk_0_0.txt
  ./smoke_export.sh saves/MyWorld --build --server ~/mc-server --no-probes

Exit codes: 0 success/skip, 1 validation failure, 2 usage/config,
            3 server lifecycle failure, 4 missing prerequisite.
EOF
}

log() {
    printf '[smoke] %s\n' "$*" >&2
}

die_usage() {
    log "ERROR: $*"
    log "Try '$0 --help' for usage."
    exit 2
}

cleanup() {
    local status=$?
    trap - EXIT INT TERM
    if [ -n "$WORK" ] && [ -d "$WORK" ]; then
        rm -rf "$WORK" || true
    fi
    exit "$status"
}

trap 'exit 130' INT
trap 'exit 143' TERM
trap cleanup EXIT

if [ "$#" -eq 0 ]; then
    usage >&2
    exit 2
fi

FORWARD=()
WORLD=""

for argument in "$@"; do
    case "$argument" in
        -h|--help)
            usage
            exit 0
            ;;
        --build)
            BUILD=1
            ;;
        *)
            FORWARD+=("$argument")
            ;;
    esac
done

[ "${#FORWARD[@]}" -gt 0 ] || die_usage "missing <world-dir>"
WORLD=${FORWARD[0]}
FORWARD=("${FORWARD[@]:1}")

[ -d "$WORLD" ] || die_usage "world directory not found: $WORLD"
[ -f "$WORLD/level.dat" ] || die_usage "not a Java world (missing level.dat): $WORLD"

find_cli() {
    local candidate
    if [ -n "${MCRS_JAVA_CLI:-}" ]; then
        case "$MCRS_JAVA_CLI" in
            */*)
                [ -x "$MCRS_JAVA_CLI" ] || return 1
                printf '%s\n' "$MCRS_JAVA_CLI"
                ;;
            *)
                command -v "$MCRS_JAVA_CLI" || return 1
                ;;
        esac
        return 0
    fi
    for candidate in \
        "$REPO_ROOT/tools/mcrs-java/target/release/mcrs-java" \
        "$REPO_ROOT/tools/mcrs-java/target/debug/mcrs-java"
    do
        if [ -x "$candidate" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    if command -v mcrs-java >/dev/null 2>&1; then
        command -v mcrs-java
        return 0
    fi
    return 1
}

CLI=""

if [ -n "${MCRS_JAVA_CLI:-}" ]; then
    case "$MCRS_JAVA_CLI" in
        */*)
            [ -x "${MCRS_JAVA_CLI}" ] || {
                log "ERROR: MCRS_JAVA_CLI is not executable: $MCRS_JAVA_CLI"
                exit 2
            }
            ;;
        *)
            command -v "$MCRS_JAVA_CLI" >/dev/null 2>&1 || {
                log "ERROR: MCRS_JAVA_CLI not found in PATH: $MCRS_JAVA_CLI"
                exit 2
            }
            ;;
    esac
fi

if [ "$BUILD" -eq 1 ]; then
    if ! command -v cargo >/dev/null 2>&1; then
        log "ERROR: --build requires cargo in PATH"
        exit 2
    fi
    log "Building tools/mcrs-java (release, offline)..."
    if ! (cd "$REPO_ROOT/tools/mcrs-java" && cargo build --release --offline); then
        log "ERROR: cargo build failed"
        exit 2
    fi
fi

if ! CLI=$(find_cli); then
    log "SKIP: mcrs-java is not built."
    log "      Looked in tools/mcrs-java/target/{release,debug}/mcrs-java"
    log "      Build with: (cd tools/mcrs-java && cargo build --release)"
    log "      or rerun this script with --build."
    exit 0
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/mcrs-smoke-export.XXXXXX") || {
    log "ERROR: cannot create temporary directory"
    exit 2
}
WORK=$(CDPATH= cd -- "$WORK" && pwd -P)

EXPORT_ROOT="$WORK/exports"
mkdir -p "$EXPORT_ROOT"

log "Exporting $WORLD with $CLI ..."
if ! EXPORT_OUTPUT=$("$CLI" export "$WORLD" "$EXPORT_ROOT"); then
    log "ERROR: mcrs-java export failed"
    exit 2
fi

EXPORTED=$(printf '%s\n' "$EXPORT_OUTPUT" | tail -n 1)
if [ -z "$EXPORTED" ] || [ ! -d "$EXPORTED" ]; then
    log "ERROR: mcrs-java export did not produce a directory"
    log "       output: $EXPORT_OUTPUT"
    exit 2
fi

EXPORTED=$(CDPATH= cd -- "$EXPORTED" && pwd -P)
log "Exported to $EXPORTED"

"$SCRIPT_DIR/validate_world.sh" "$EXPORTED" "${FORWARD[@]}"
