#!/usr/bin/env bash
# =============================================================================
# build_macos.sh — .app + .dmg macOS (à exécuter sur macOS)
# =============================================================================
# Produit dist/Minecraft Rust.app et dist/minecraft_rs-<version>-macos-<arch>.dmg
#
# Le bundle copie ses assets/données dans ~/Library/Application Support/
# minecraft-rust (dossier inscriptible), puis lance le moteur depuis ce dossier.
# Une fusion (jamais une suppression) est refaite après chaque mise à jour.
#
# Options :
#   --version <v>   version publiée (défaut : Cargo.toml)
#   --out <dir>     dossier de sortie (défaut : dist/)
#   --target <triple>  aarch64-apple-darwin ou x86_64-apple-darwin
#   --skip-build    réutilise les binaires release existants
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
TARGET=""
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
        --with-mojang-assets) NO_MOJANG_ASSETS=0; shift ;;
        --no-mojang-assets) NO_MOJANG_ASSETS=1; shift ;;
        --target)
            [[ $# -ge 2 ]] || die "--target attend un triple"
            TARGET="$2"
            shift 2
            ;;
        --help | -h) awk 'NR > 1 && /^set -euo pipefail/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) die "option inconnue « $1 »" ;;
    esac
done

[[ "$(uname -s)" == Darwin ]] || die "ce script doit tourner sur macOS"

cd "$ROOT_DIR"
if [[ -z "$VERSION" ]]; then
    VERSION="$(mcrs_version_from_manifest "$ROOT_DIR")" || die "version introuvable dans Cargo.toml"
fi
RAW_VERSION="$VERSION"
VERSION="$(mcrs_normalize_version "$RAW_VERSION")" ||
    die "version invalide « ${RAW_VERSION#v} » (attendu : 1.2.3, 1.2.3-rc.1…)"

if [[ -n "$TARGET" ]]; then
    case "$TARGET" in
        aarch64-apple-darwin) ARCH=aarch64 ;;
        x86_64-apple-darwin) ARCH=x86_64 ;;
        *) die "--target non pris en charge : $TARGET (aarch64-apple-darwin ou x86_64-apple-darwin)" ;;
    esac
    BIN_DIR="target/$TARGET/release"
    LAUNCHER_DIR="launcher/target/$TARGET/release"
else
    case "$(uname -m)" in
        arm64) ARCH=aarch64 ;;
        x86_64) ARCH=x86_64 ;;
        *) ARCH="$(mcrs_detect_arch)" ;;
    esac
    BIN_DIR="target/release"
    LAUNCHER_DIR="launcher/target/release"
fi

if [[ $SKIP_BUILD -eq 0 ]]; then
    if [[ -n "$TARGET" ]]; then
        command -v rustup >/dev/null || die "rustup requis pour --target $TARGET"
        rustup target add "$TARGET" >/dev/null
        log "Compilation du moteur ($TARGET)…"
        cargo build --release --target "$TARGET" --bin minecraft_rs
        log "Compilation du launcher ($TARGET)…"
        ( cd launcher && cargo build --release --target "$TARGET" --bin launcher --bin launcher-ui )
    else
        log "Compilation du moteur…"
        cargo build --release --bin minecraft_rs
        log "Compilation du launcher…"
        ( cd launcher && cargo build --release --bin launcher --bin launcher-ui )
    fi
fi
[[ -x "$BIN_DIR/minecraft_rs" ]] || die "moteur release absent ($BIN_DIR)"
[[ -x "$LAUNCHER_DIR/launcher" ]] || die "launcher release absent ($LAUNCHER_DIR)"
[[ -x "$LAUNCHER_DIR/launcher-ui" ]] || die "launcher-ui release absent ($LAUNCHER_DIR)"
[[ -f minecraft_data_json/data/pc/1.20/blocks.json ]] || die "minecraft_data_json absent"

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
APP="$OUT_DIR/Minecraft Rust.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/game"
GAME="$APP/Contents/Resources/game"

install -m 0755 "$BIN_DIR/minecraft_rs" "$GAME/minecraft_rs"
install -m 0755 "$LAUNCHER_DIR/launcher" "$GAME/launcher"
install -m 0755 "$LAUNCHER_DIR/launcher-ui" "$GAME/launcher-ui"
if [[ $NO_MOJANG_ASSETS -eq 1 ]]; then
    log "Assets Mojang exclus (--no-mojang-assets) : dossier assets/ vide…"
else
    log "Copie des assets (sans sons) et des données utiles…"
fi
mcrs_copy_assets "$ROOT_DIR" "$GAME" 0 "$((1 - NO_MOJANG_ASSETS))" ||
    die "copie des assets impossible"
mcrs_copy_game_data "$ROOT_DIR" "$GAME/minecraft_data_json" ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"
mcrs_report_game_data "$GAME/minecraft_data_json" || true
install -m 0644 README.md "$GAME/README.md"

cat >"$APP/Contents/MacOS/minecraft-rust" <<'EOF'
#!/bin/sh
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
GAME="$HERE/../Resources/game"
VERSION="@VERSION@"
DATA="$HOME/Library/Application Support/minecraft-rust"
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
    cp -R "$GAME/assets/." "$DATA/assets/" || exit 1
    cp -R "$GAME/minecraft_data_json/." "$DATA/minecraft_data_json/" || exit 1
    printf '%s\n' "$VERSION" >"$STAMP" 2>/dev/null || true
fi
cd "$DATA"
exec "$GAME/minecraft_rs" "$@"
EOF
sed -i '' "s|@VERSION@|$VERSION|g" "$APP/Contents/MacOS/minecraft-rust"
chmod 0755 "$APP/Contents/MacOS/minecraft-rust"

cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>Minecraft Rust</string>
    <key>CFBundleDisplayName</key><string>Minecraft Rust</string>
    <key>CFBundleIdentifier</key><string>io.github.unstasium.MinecraftRust</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleExecutable</key><string>minecraft-rust</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>icon.icns</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>Minecraft Java 1.20.1 client written in Rust</string>
</dict>
</plist>
EOF

# Icône .icns (sips + iconutil sont fournis par macOS).
ICONSET_ROOT=""
if command -v sips >/dev/null && command -v iconutil >/dev/null; then
    ICONSET_ROOT="$(mktemp -d)"
    ICONSET="$ICONSET_ROOT/icon.iconset"
    mkdir -p "$ICONSET"
    for s in 16 32 64 128 256 512; do
        sips -z "$s" "$s" packaging/minecraft-rust.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
        sips -z "$((s * 2))" "$((s * 2))" packaging/minecraft-rust.png \
            --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
    done
    iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/icon.icns"
    rm -rf "$ICONSET_ROOT"
else
    log "avertissement : sips/iconutil absents, bundle sans icône .icns"
fi

# Signature ad-hoc : évite le blocage « app endommagée » sur Apple Silicon.
# Ce n'est PAS une signature Developer ID ni une notarisation.
if command -v codesign >/dev/null; then
    codesign --force --deep --sign - "$APP" >/dev/null 2>&1 ||
        log "avertissement : signature ad-hoc impossible"
fi

DMG="$OUT_DIR/minecraft_rs-${VERSION}-macos-${ARCH}.dmg"
rm -f "$DMG"
log "Création de $DMG…"
hdiutil create -volname "Minecraft Rust $VERSION" -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null
[[ -s "$DMG" ]] || die "DMG vide : $DMG"

SIZE="$(stat -f%z "$DMG")"
SHA="$(shasum -a 256 "$DMG" | awk '{print $1}')"
log "DMG : $DMG"
log "Taille : $((SIZE / 1024 / 1024)) MiB"
log "SHA-256 : $SHA"
