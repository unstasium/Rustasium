#!/usr/bin/env bash
# =============================================================================
# build_flatpak.sh — bundle Flatpak du client MCRS
# =============================================================================
#
# Prérequis :
#   flatpak install flathub org.freedesktop.Platform//24.08 org.freedesktop.Sdk//24.08
#   sudo apt-get install flatpak-builder       # ou équivalent
#
# Produit dist/io.github.unstasium.MinecraftRust.flatpak.
# Le manifeste est packaging/flatpak/io.github.unstasium.MinecraftRust.yml.
# L'archive source (assets sans sons + données Prismarine utiles) est écrite
# dans packaging/flatpak/src.tar.gz (gitignorée) puis consommée par le manifeste.
#
# Options : --skip-build, --stage-only, --version <v>, --out <dir>,
#   --with-mojang-assets (assets locaux, opt-in développement uniquement),
#   --no-mojang-assets (défaut : aucun asset Mojang dans le bundle), --help
#   --stage-only prépare uniquement src.tar.gz (validation sans flatpak-builder).
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
# shellcheck source=lib.sh
# shellcheck disable=SC1091
. "$SCRIPT_DIR/lib.sh"

OUT_DIR="$ROOT_DIR/dist"
SKIP_BUILD=0
STAGE_ONLY=0
VERSION=""
NO_MOJANG_ASSETS=1
MANIFEST="$ROOT_DIR/packaging/flatpak/io.github.unstasium.MinecraftRust.yml"
SRC_TARBALL="$ROOT_DIR/packaging/flatpak/src.tar.gz"

die() { echo "erreur : $*" >&2; exit 1; }
log() { printf '==> %s\n' "$*"; }

while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-build) SKIP_BUILD=1; shift ;;
        --stage-only) STAGE_ONLY=1; shift ;;
        --with-mojang-assets) NO_MOJANG_ASSETS=0; shift ;;
        --no-mojang-assets) NO_MOJANG_ASSETS=1; shift ;;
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
        --help | -h) awk 'NR > 1 && /^set -euo pipefail/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) die "option inconnue « $1 »" ;;
    esac
done

if [[ -z "$VERSION" ]]; then
    VERSION="$(mcrs_version_from_manifest "$ROOT_DIR")" || die "version introuvable dans Cargo.toml"
fi
RAW_VERSION="$VERSION"
VERSION="$(mcrs_normalize_version "$RAW_VERSION")" ||
    die "version invalide « ${RAW_VERSION#v} » (attendu : 1.2.3, 1.2.3-rc.1…)"

if [[ $STAGE_ONLY -eq 0 ]]; then
    command -v flatpak-builder >/dev/null ||
        die "flatpak-builder absent (installez-le ; le manifeste reste dans packaging/flatpak/)"
    command -v flatpak >/dev/null || die "flatpak absent"
fi
command -v tar >/dev/null || die "tar requis"
[[ -f "$MANIFEST" ]] || die "manifeste introuvable : $MANIFEST"

cd "$ROOT_DIR"
if [[ $SKIP_BUILD -eq 0 ]]; then
    log "Compilation du moteur…"
    cargo build --release --bin minecraft_rs
    log "Compilation du launcher (UI)…"
    ( cd launcher && cargo build --release --bin launcher-ui )
fi
[[ -x target/release/minecraft_rs ]] || die "moteur release absent"
[[ -x launcher/target/release/launcher-ui ]] || die "launcher-ui release absent"
[[ -f minecraft_data_json/data/pc/1.20/blocks.json ]] || die "minecraft_data_json absent"

log "Préparation de l'archive source (assets sans sons, données utiles)…"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
SRC="$WORK/src"
mkdir -p "$SRC"
install -m 0755 target/release/minecraft_rs "$SRC/minecraft_rs"
install -m 0755 launcher/target/release/launcher-ui "$SRC/launcher-ui"
if [[ $NO_MOJANG_ASSETS -eq 1 ]]; then
    log "Assets Mojang exclus (--no-mojang-assets) : dossier assets/ vide…"
fi
mcrs_copy_assets "$ROOT_DIR" "$SRC" 0 "$((1 - NO_MOJANG_ASSETS))" ||
    die "copie des assets impossible"
mcrs_copy_game_data "$ROOT_DIR" "$SRC/minecraft_data_json" ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"
mcrs_report_game_data "$SRC/minecraft_data_json" || true
install -m 0644 README.md "$SRC/README.md"
install -m 0755 packaging/flatpak/run.sh "$SRC/run.sh"
install -m 0755 packaging/flatpak/launcher-run.sh "$SRC/launcher-run.sh"
# Version gravée dans le wrapper : force la fusion des données après mise à jour.
sed -i "s|@VERSION@|$VERSION|g" "$SRC/run.sh"

mkdir -p "$(dirname "$SRC_TARBALL")"
rm -f "$SRC_TARBALL"
tar -C "$SRC" -czf "$SRC_TARBALL" .
log "Archive source : $SRC_TARBALL"

if [[ $STAGE_ONLY -eq 1 ]]; then
    log "Arrêt après préparation (--stage-only) : $SRC_TARBALL"
    exit 0
fi

log "Build Flatpak…"
BUILD_DIR="$WORK/build"
REPO_DIR="$WORK/repo"
flatpak-builder --force-clean --disable-rofiles-fuse --repo="$REPO_DIR" \
    "$BUILD_DIR" "$MANIFEST"

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
OUT="$OUT_DIR/io.github.unstasium.MinecraftRust.flatpak"
rm -f "$OUT"
flatpak build-bundle "$REPO_DIR" "$OUT" io.github.unstasium.MinecraftRust \
    --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo
[[ -s "$OUT" ]] || die "bundle Flatpak vide"

SIZE="$(stat -c%s "$OUT")"
SHA="$(sha256sum "$OUT" | awk '{print $1}')"
log "Bundle : $OUT"
log "Taille : $((SIZE / 1024 / 1024)) MiB"
log "SHA-256: $SHA"
