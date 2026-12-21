#!/usr/bin/env bash
# =============================================================================
# package-launcher.sh — empaquette le launcher MCRS (UI + CLI) pour une release
# =============================================================================
#
# Produit dans dist/ (ou --out) :
#   - mcrs-launcher-<version>-<os>-<arch>.zip
#       launcher-ui, launcher, README.txt, run.sh, run.bat
#   - latest.json (sauf --no-manifest)
#       manifeste d'auto-update pointant vers l'asset ci-dessus, avec le
#       SHA-256 et la taille calculés localement.
#
# Le script ne touche jamais au moteur ni aux assets Mojang. Il est idempotent :
# les fichiers de sortie sont remplacés et le dossier temporaire est nettoyé,
# y compris en cas d'échec.
#
# Options :
#   --version <v>       version publiée (défaut : [workspace.package] de
#                       launcher/Cargo.toml)
#   --out <dir>         dossier de sortie (défaut : <racine>/dist)
#   --skip-build        réutilise les binaires release déjà compilés
#   --tag <tag>         tag GitHub de la release (défaut : launcher-v<version>)
#   --url-base <url>    base des URLs d'assets (défaut : GitHub Releases du
#                       dépôt, tag ci-dessus)
#   --manifest <path>   chemin de latest.json (défaut : <out>/latest.json)
#   --notes <texte>     notes de version du manifeste
#   --no-manifest       ne génère pas latest.json
#   --help              affiche cette aide
#
# Variables d'environnement :
#   CARGO_TARGET_DIR       dossier target Cargo (respecté tel quel)
#   GITHUB_REPOSITORY      dépôt GitHub owner/name pour l'URL par défaut
#
# Exemple local (sans réseau) :
#   ./launcher/scripts/package-launcher.sh --skip-build \
#       --url-base https://exemple.invalid/releases/download/test
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LAUNCHER_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
ROOT_DIR="$(cd "$LAUNCHER_DIR/.." && pwd)"

REPOSITORY="${GITHUB_REPOSITORY:-unstasium/Minecraft_Rust}"

VERSION=""
OUT_DIR="$ROOT_DIR/dist"
SKIP_BUILD=0
TAG=""
URL_BASE=""
MANIFEST_PATH=""
NOTES=""
WRITE_MANIFEST=1

usage() {
    awk 'NR > 1 && /^set -euo pipefail/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"
}

die() {
    echo "erreur : $*" >&2
    exit 1
}

log() {
    printf '==> %s\n' "$*"
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)
            [[ $# -ge 2 ]] || die "--version attend une valeur"
            VERSION="$2"
            shift 2
            ;;
        --out)
            [[ $# -ge 2 ]] || die "--out attend un dossier"
            OUT_DIR="$2"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --tag)
            [[ $# -ge 2 ]] || die "--tag attend une valeur"
            TAG="$2"
            shift 2
            ;;
        --url-base)
            [[ $# -ge 2 ]] || die "--url-base attend une URL"
            URL_BASE="$2"
            shift 2
            ;;
        --manifest)
            [[ $# -ge 2 ]] || die "--manifest attend un chemin"
            MANIFEST_PATH="$2"
            shift 2
            ;;
        --notes)
            [[ $# -ge 2 ]] || die "--notes attend un texte"
            NOTES="$2"
            shift 2
            ;;
        --no-manifest)
            WRITE_MANIFEST=0
            shift
            ;;
        --help | -h)
            usage
            exit 0
            ;;
        *)
            die "option inconnue « $1 » (voir --help)"
            ;;
    esac
done

# `--out dist` est relatif au dossier d'appel ; le script change ensuite de
# dossier pour construire l'archive. Résoudre en absolu après l'analyse des
# options, AVANT tout `cd`.
if [[ "$OUT_DIR" != /* ]]; then
    OUT_DIR="$(pwd -P)/$OUT_DIR"
fi
if [[ -n "$MANIFEST_PATH" && "$MANIFEST_PATH" != /* ]]; then
    MANIFEST_PATH="$(pwd -P)/$MANIFEST_PATH"
fi

# -----------------------------------------------------------------------------
# Version et plateforme
# -----------------------------------------------------------------------------

version_from_cargo() {
    awk '
        /^\[workspace\.package\]/ { in_section = 1; next }
        /^\[/ { in_section = 0 }
        in_section && /^version[[:space:]]*=/ {
            sub(/^[^=]*=[[:space:]]*"/, "")
            sub(/".*$/, "")
            print
            exit
        }
    ' "$LAUNCHER_DIR/Cargo.toml"
}

if [[ -z "$VERSION" ]]; then
    VERSION="$(version_from_cargo)"
    [[ -n "$VERSION" ]] || die "version introuvable dans $LAUNCHER_DIR/Cargo.toml"
fi
# Accepte v1.2.3 mais publie toujours 1.2.3 (format semver du manifeste).
VERSION="${VERSION#v}"
VERSION="${VERSION#V}"
[[ "$VERSION" =~ ^[0-9]+(\.[0-9]+){0,2}([-+][0-9A-Za-z.-]+)?$ ]] ||
    die "version invalide « $VERSION » (attendu : 1.2.3 ou 1.2.3-rc.1)"

detect_os() {
    case "$(uname -s)" in
        Linux*) echo linux ;;
        Darwin*) echo macos ;;
        MINGW* | MSYS* | CYGWIN* | Windows*) echo windows ;;
        *) uname -s | tr '[:upper:]' '[:lower:]' ;;
    esac
}

detect_arch() {
    case "$(uname -m)" in
        x86_64 | amd64) echo x86_64 ;;
        aarch64 | arm64) echo aarch64 ;;
        armv7l | armv7) echo armv7 ;;
        i386 | i486 | i586 | i686) echo x86 ;;
        *) uname -m ;;
    esac
}

OS="$(detect_os)"
ARCH="$(detect_arch)"
EXE=""
[[ "$OS" == windows ]] && EXE=".exe"

NAME="mcrs-launcher-${VERSION}-${OS}-${ARCH}"
ZIP_NAME="${NAME}.zip"
ZIP_PATH="$OUT_DIR/$ZIP_NAME"

[[ -n "$TAG" ]] || TAG="launcher-v${VERSION}"
[[ -n "$URL_BASE" ]] ||
    URL_BASE="https://github.com/${REPOSITORY}/releases/download/${TAG}"
URL_BASE="${URL_BASE%/}"
[[ -n "$MANIFEST_PATH" ]] || MANIFEST_PATH="$OUT_DIR/latest.json"
[[ -n "$NOTES" ]] || NOTES="Launcher MCRS ${VERSION}."

# -----------------------------------------------------------------------------
# Compilation
# -----------------------------------------------------------------------------

TARGET_DIR="${CARGO_TARGET_DIR:-$LAUNCHER_DIR/target}"
export CARGO_TARGET_DIR="$TARGET_DIR"

if [[ $SKIP_BUILD -eq 0 ]]; then
    log "compilation du launcher (release, UI + CLI)"
    (
        cd "$LAUNCHER_DIR"
        cargo build --release -p launcher-cli -p launcher-ui
    )
else
    log "compilation ignorée (--skip-build)"
fi

UI_BIN="$TARGET_DIR/release/launcher-ui$EXE"
CLI_BIN="$TARGET_DIR/release/launcher$EXE"
[[ -f "$UI_BIN" ]] || die "binaire absent : $UI_BIN (relancez sans --skip-build)"
[[ -f "$CLI_BIN" ]] || die "binaire absent : $CLI_BIN (relancez sans --skip-build)"

# -----------------------------------------------------------------------------
# Assemblage
# -----------------------------------------------------------------------------

mkdir -p "$OUT_DIR"
STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/mcrs-launcher-package.XXXXXX")"
cleanup() {
    rm -rf "$STAGE_ROOT"
}
trap cleanup EXIT

PKG_DIR="$STAGE_ROOT/$NAME"
mkdir -p "$PKG_DIR"
cp "$UI_BIN" "$PKG_DIR/launcher-ui$EXE"
cp "$CLI_BIN" "$PKG_DIR/launcher$EXE"
chmod 0755 "$PKG_DIR/launcher-ui$EXE" "$PKG_DIR/launcher$EXE"

cat > "$PKG_DIR/README.txt" <<EOF
Launcher MCRS ${VERSION} (${OS} ${ARCH})
========================================

Contenu :
  launcher-ui${EXE}   interface graphique
  launcher${EXE}      ligne de commande (install, run, update, java)
  run.sh              lance l'interface (Linux/macOS)
  run.bat             lance l'interface (Windows)

Démarrage :
  ./run.sh            (Linux/macOS)
  run.bat             (Windows)

Le launcher télécharge Minecraft 1.20.1, ses bibliothèques, ses assets et un
JRE officiel au premier lancement. Aucun asset Mojang n'est inclus.

Mise à jour automatique :
  Le launcher interroge latest.json de la dernière release GitHub et propose
  la version plus récente. Mise à jour manuelle :
    ./launcher${EXE} update check
    ./launcher${EXE} update apply

Les archives sont vérifiées par SHA-256 avant remplacement. Aucune signature
de code n'est fournie (voir docs/PACKAGING.md).
EOF

cat > "$PKG_DIR/run.sh" <<'EOF'
#!/bin/sh
# Lance l'interface graphique depuis le dossier du paquet.
set -eu
DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$DIR/launcher-ui" "$@"
EOF
chmod 0755 "$PKG_DIR/run.sh"

cat > "$PKG_DIR/run.bat" <<'EOF'
@echo off
rem Lance l'interface graphique depuis le dossier du paquet.
start "" "%~dp0launcher-ui.exe" %*
EOF

# Idempotence : remplace l'archive précédente.
rm -f "$ZIP_PATH"
if command -v zip >/dev/null 2>&1; then
    (
        cd "$STAGE_ROOT"
        zip -q -r -X "$ZIP_PATH" "$NAME"
    )
elif command -v python3 >/dev/null 2>&1; then
    python3 - "$STAGE_ROOT" "$NAME" "$ZIP_PATH" <<'PY'
import os
import sys
import zipfile

stage, name, out = sys.argv[1], sys.argv[2], sys.argv[3]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
    for root, _dirs, files in os.walk(os.path.join(stage, name)):
        for filename in files:
            path = os.path.join(root, filename)
            archive.write(path, os.path.relpath(path, stage))
PY
else
    die "outil requis : zip (ou python3)"
fi
[[ -s "$ZIP_PATH" ]] || die "archive vide : $ZIP_PATH"

# Vérification d'intégrité si unzip est disponible (non bloquant).
if command -v unzip >/dev/null 2>&1; then
    unzip -tqq "$ZIP_PATH" >/dev/null || die "archive ZIP corrompue : $ZIP_PATH"
fi

# -----------------------------------------------------------------------------
# Empreinte, taille et manifeste
# -----------------------------------------------------------------------------

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        die "outil requis : sha256sum ou shasum"
    fi
}

file_size() {
    if stat -c%s "$1" >/dev/null 2>&1; then
        stat -c%s "$1"
    else
        stat -f%z "$1"
    fi
}

SHA256="$(sha256_of "$ZIP_PATH")"
SIZE="$(file_size "$ZIP_PATH")"
[[ "$SHA256" =~ ^[0-9a-f]{64}$ ]] || die "SHA-256 invalide : $SHA256"

json_escape() {
    local value="$1"
    value="${value//\\/\\\\}"
    value="${value//\"/\\\"}"
    value="${value//$'\n'/\\n}"
    printf '%s' "$value"
}

if [[ $WRITE_MANIFEST -eq 1 ]]; then
    mkdir -p "$(dirname "$MANIFEST_PATH")"
    TMP_MANIFEST="$MANIFEST_PATH.tmp.$$"
    cat > "$TMP_MANIFEST" <<EOF
{
  "version": "$VERSION",
  "date": "$(date -u +%F)",
  "notes": "$(json_escape "$NOTES")",
  "url": "$(json_escape "$URL_BASE/$ZIP_NAME")",
  "sha256": "$SHA256",
  "size": $SIZE
}
EOF
    mv -f "$TMP_MANIFEST" "$MANIFEST_PATH"
fi

# -----------------------------------------------------------------------------
# Récapitulatif
# -----------------------------------------------------------------------------

log "archive   : $ZIP_PATH"
log "taille    : $SIZE octets"
log "sha256    : $SHA256"
[[ $WRITE_MANIFEST -eq 1 ]] && log "manifeste : $MANIFEST_PATH"
log "asset     : $URL_BASE/$ZIP_NAME"
