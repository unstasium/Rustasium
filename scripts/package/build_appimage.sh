#!/usr/bin/env bash
# =============================================================================
# build_appimage.sh — AppImage Linux du client MCRS
# =============================================================================
#
# Produit dist/minecraft_rs-<version>-linux-<arch>.AppImage.
#
# L'AppImage est montée en lecture seule : AppRun fusionne assets/ et les
# données Prismarine dans ${XDG_DATA_HOME:-~/.local/share}/minecraft-rust,
# puis lance le moteur depuis ce dossier inscriptible (saves/, backups/,
# options.txt). La fusion ne supprime jamais de fichier utilisateur.
#
# appimagetool est utilisé s'il est dans PATH, sinon téléchargé dans
# ${XDG_CACHE_HOME:-~/.cache}/mcrs-tools (réseau requis). Prérequis :
# mksquashfs (paquet squashfs-tools).
#
# Options :
#   --version <v>     version publiée (défaut : Cargo.toml)
#   --out <dir>       dossier de sortie (défaut : dist/)
#   --skip-build      réutilise les binaires release existants
#   --tool <path>     appimagetool explicite (sinon PATH puis téléchargement)
#   --stage-only      prépare seulement l'AppDir (sans appimagetool)
#   --stage-dir <dir> dossier de travail persistant (utile avec --stage-only)
#   --with-mojang-assets  inclut assets/ local (opt-in explicite, développement
#                       local uniquement ; jamais pour publier)
#   --no-mojang-assets  n'inclut aucun asset Mojang (défaut ; le moteur les
#                       extrait de l'installation de l'utilisateur)
#   --help
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
# shellcheck source=lib.sh
# shellcheck disable=SC1091
. "$SCRIPT_DIR/lib.sh"

OUT_DIR="$ROOT_DIR/dist"
VERSION=""
SKIP_BUILD=0
STAGE_ONLY=0
STAGE_DIR=""
TOOL=""
NO_MOJANG_ASSETS=1

die() { echo "erreur : $*" >&2; exit 1; }
log() { printf '==> %s\n' "$*"; }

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
        --skip-build) SKIP_BUILD=1; shift ;;
        --tool)
            [[ $# -ge 2 ]] || die "--tool attend un chemin"
            TOOL="$2"
            shift 2
            ;;
        --stage-only) STAGE_ONLY=1; shift ;;
        --with-mojang-assets) NO_MOJANG_ASSETS=0; shift ;;
        --no-mojang-assets) NO_MOJANG_ASSETS=1; shift ;;
        --stage-dir)
            [[ $# -ge 2 ]] || die "--stage-dir attend un dossier"
            STAGE_DIR="$2"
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

ARCH="$(mcrs_detect_arch)"
case "$ARCH" in
    x86_64 | aarch64) ;;
    *) die "architecture AppImage non prise en charge : $ARCH (x86_64 ou aarch64)" ;;
esac

cd "$ROOT_DIR"
if [[ $SKIP_BUILD -eq 0 ]]; then
    log "Compilation du moteur…"
    cargo build --release --bin minecraft_rs
    log "Compilation du launcher…"
    ( cd launcher && cargo build --release --bin launcher --bin launcher-ui )
fi
[[ -x target/release/minecraft_rs ]] || die "moteur release absent"
[[ -x launcher/target/release/launcher-ui ]] || die "launcher-ui release absent"
[[ -f minecraft_data_json/data/pc/1.20/blocks.json ]] ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

WORK=""
cleanup() {
    if [[ -n "$WORK" ]]; then rm -rf "$WORK"; fi
}
trap cleanup EXIT

if [[ -n "$STAGE_DIR" ]]; then
    mkdir -p "$STAGE_DIR"
    STAGE_DIR="$(cd "$STAGE_DIR" && pwd)"
    [[ "$STAGE_DIR" != "/" ]] || die "--stage-dir ne peut pas être /"
    APPDIR="$STAGE_DIR/AppDir"
    rm -rf "$APPDIR"
elif [[ $STAGE_ONLY -eq 1 ]]; then
    # Sans --stage-dir, on garde l'AppDir sous dist/ (gitignoré) pour
    # inspection ; une exécution ultérieure remplace ce dossier.
    APPDIR="$OUT_DIR/AppDir-${VERSION}-${ARCH}"
    rm -rf "$APPDIR"
else
    WORK="$(mktemp -d "$OUT_DIR/.appimage-mcrs-XXXXXX")"
    APPDIR="$WORK/AppDir"
fi

log "Assemblage de l'AppDir…"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/minecraft-rust" \
    "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
    "$APPDIR/usr/share/doc/minecraft-rust"

install -m 0755 target/release/minecraft_rs "$APPDIR/usr/bin/minecraft_rs"
install -m 0755 launcher/target/release/launcher "$APPDIR/usr/bin/launcher"
install -m 0755 launcher/target/release/launcher-ui "$APPDIR/usr/bin/launcher-ui"

if [[ $NO_MOJANG_ASSETS -eq 1 ]]; then
    log "Assets Mojang exclus (--no-mojang-assets) : dossier assets/ vide…"
fi
mcrs_copy_assets "$ROOT_DIR" "$APPDIR/usr/share/minecraft-rust" 0 \
    "$((1 - NO_MOJANG_ASSETS))" || die "copie des assets impossible"
mcrs_copy_game_data "$ROOT_DIR" "$APPDIR/usr/share/minecraft-rust/minecraft_data_json" ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"
mcrs_report_game_data "$APPDIR/usr/share/minecraft-rust/minecraft_data_json" || true
install -m 0644 README.md "$APPDIR/usr/share/doc/minecraft-rust/README.md"

install -m 0644 packaging/minecraft-rust.desktop "$APPDIR/minecraft-rust.desktop"
install -m 0644 packaging/minecraft-rust.desktop \
    "$APPDIR/usr/share/applications/minecraft-rust.desktop"
install -m 0644 packaging/minecraft-rust-256.png "$APPDIR/minecraft-rust.png"
install -m 0644 packaging/minecraft-rust-256.png \
    "$APPDIR/usr/share/icons/hicolor/256x256/apps/minecraft-rust.png"
ln -sfn minecraft-rust.png "$APPDIR/.DirIcon"

cat >"$APPDIR/AppRun" <<'EOF'
#!/bin/sh
# AppRun MCRS : l'AppImage est en lecture seule ; on fusionne les assets et
# les données dans XDG_DATA_HOME puis on lance le moteur depuis ce dossier.
set -eu
SELF="$0"
case "$SELF" in
    */*) HERE="$(cd "$(dirname "$SELF")" && pwd)" ;;
    *) HERE="$(pwd)" ;;
esac
APPDIR="${APPDIR:-$HERE}"
INSTALL="$APPDIR/usr/share/minecraft-rust"
VERSION="@VERSION@"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/minecraft-rust"
STAMP="$DATA/.mcrs-bundle-version"
mkdir -p "$DATA" || exit 1

need_copy=0
[ -d "$DATA/assets" ] && [ -d "$DATA/minecraft_data_json" ] || need_copy=1
if [ ! -f "$STAMP" ] || [ "$(cat "$STAMP" 2>/dev/null || true)" != "$VERSION" ]; then
    need_copy=1
fi
if [ "$need_copy" = 1 ]; then
    # Fusion sans suppression : les mondes et réglages restent intacts.
    mkdir -p "$DATA/assets" "$DATA/minecraft_data_json" || exit 1
    cp -R "$INSTALL/assets/." "$DATA/assets/" || exit 1
    cp -R "$INSTALL/minecraft_data_json/." "$DATA/minecraft_data_json/" || exit 1
    printf '%s\n' "$VERSION" >"$STAMP" 2>/dev/null || true
fi
cd "$DATA"
exec "$APPDIR/usr/bin/minecraft_rs" "$@"
EOF
sed -i "s|@VERSION@|$VERSION|g" "$APPDIR/AppRun"
chmod 0755 "$APPDIR/AppRun"

# Point d'entrée pour l'intégration bureau (Exec=minecraft-rust du .desktop).
cat >"$APPDIR/usr/bin/minecraft-rust" <<'EOF'
#!/bin/sh
SELF="$(cd "$(dirname "$0")" && pwd)"
APPDIR="$(cd "$SELF/../.." && pwd)"
exec "$APPDIR/AppRun" "$@"
EOF
chmod 0755 "$APPDIR/usr/bin/minecraft-rust"

if [[ $STAGE_ONLY -eq 1 ]]; then
    log "AppDir prêt (--stage-only) : $APPDIR"
    trap - EXIT
    exit 0
fi

# -----------------------------------------------------------------------------
# appimagetool : PATH, --tool, ou téléchargement dans le cache utilisateur.
# -----------------------------------------------------------------------------
resolve_tool() {
    if [[ -n "$TOOL" ]]; then
        [[ -x "$TOOL" ]] || die "--tool n'est pas exécutable : $TOOL"
        printf '%s\n' "$TOOL"
        return 0
    fi
    if command -v appimagetool >/dev/null 2>&1; then
        command -v appimagetool
        return 0
    fi
    local tool_dir="${XDG_CACHE_HOME:-$HOME/.cache}/mcrs-tools"
    local cached="$tool_dir/appimagetool-$ARCH.AppImage"
    if [[ -x "$cached" ]]; then
        printf '%s\n' "$cached"
        return 0
    fi
    local url="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    mkdir -p "$tool_dir"
    log "appimagetool absent : téléchargement ($url)…" >&2
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 3 --connect-timeout 20 -o "$cached.part" "$url" || {
            rm -f "$cached.part"
            die "téléchargement d'appimagetool impossible (installez-le ou utilisez --tool)"
        }
    elif command -v wget >/dev/null 2>&1; then
        wget -O "$cached.part" "$url" || {
            rm -f "$cached.part"
            die "téléchargement d'appimagetool impossible (installez-le ou utilisez --tool)"
        }
    else
        die "curl ou wget requis pour télécharger appimagetool (ou utilisez --tool)"
    fi
    chmod 0755 "$cached.part"
    mv "$cached.part" "$cached"
    printf '%s\n' "$cached"
}

command -v mksquashfs >/dev/null 2>&1 ||
    die "mksquashfs requis (paquet squashfs-tools)"
APPIMAGETOOL="$(resolve_tool)"

OUT="$OUT_DIR/minecraft_rs-${VERSION}-linux-${ARCH}.AppImage"
rm -f "$OUT"
log "Création de $OUT…"
# APPIMAGE_EXTRACT_AND_RUN évite d'exiger FUSE (utile en CI/conteneur) ; pour
# un appimagetool téléchargé (AppImage), on passe aussi l'argument explicite.
if [[ "$APPIMAGETOOL" == *.AppImage ]]; then
    set +e
    ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL" --appimage-extract-and-run \
        --no-appstream "$APPDIR" "$OUT"
    status=$?
    set -e
else
    set +e
    ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUT"
    status=$?
    set -e
fi
if [[ $status -ne 0 ]]; then
    rm -f "$OUT"
    die "appimagetool a échoué (voir ci-dessus)"
fi
[[ -s "$OUT" ]] || die "AppImage vide : $OUT"
chmod 0755 "$OUT"

SIZE="$(stat -c%s "$OUT")"
SHA="$(sha256sum "$OUT" | awk '{print $1}')"
log "AppImage : $OUT"
log "Taille   : $((SIZE / 1024 / 1024)) MiB ($SIZE octets)"
log "SHA-256  : $SHA"
