#!/usr/bin/env bash
# =============================================================================
# build_deb.sh — paquet Debian/Ubuntu (.deb) du client MCRS
# =============================================================================
#
# Produit dist/minecraft-rust_<version>_<arch>.deb contenant :
#   /usr/bin/minecraft-rust          wrapper (copie les données dans XDG_DATA_HOME)
#   /usr/bin/mcrs-launcher           interface du launcher
#   /usr/bin/mcrs-launcher-cli       launcher en ligne de commande
#   /usr/bin/mcrs-java               import/export de mondes Anvil
#   /opt/minecraft-rust/             moteur, launcher, mcrs-java, assets,
#                                    données Prismarine, scripts/fetch_assets.py
#   /usr/share/applications/…        entrée de menu
#   /usr/share/icons/…               icône
#   /usr/share/doc/minecraft-rust/   README, copyright, changelog.Debian.gz
#
# `/opt` n'est pas inscriptible par l'utilisateur : au premier lancement (ou
# après une mise à jour du paquet), le wrapper fusionne assets/ et les données
# dans ${XDG_DATA_HOME:-~/.local/share}/minecraft-rust, puis y place le cwd
# (saves/, backups/, options.txt). Corollaire : l'auto-update du launcher ne
# peut pas fonctionner sur ce paquet (le dossier binaire est root) ; il est
# refusé explicitement et la mise à jour se fait via apt/dpkg.
#
# Les binaires installés dans le paquet sont strippés (`strip --strip-unneeded`,
# ~222 Mio de binaires deviennent ~61 Mio) : aucun profil Cargo n'est modifié.
#
# Options :
#   --version <v>    version du paquet (défaut : Cargo.toml)
#   --out <dir>      dossier de sortie (défaut : dist/)
#   --skip-build     réutilise target/release, launcher/target/release et
#                    tools/mcrs-java/target/release
#   --with-sounds    inclut assets/minecraft/sounds (paquet très lourd)
#   --with-mojang-assets  inclut assets/ local (opt-in explicite, développement
#                    local uniquement ; jamais pour publier)
#   --no-mojang-assets  n'inclut aucun asset Mojang (défaut ; le moteur les
#                    extrait de l'installation de l'utilisateur)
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
WITH_SOUNDS=0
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
        --with-sounds) WITH_SOUNDS=1; shift ;;
        --with-mojang-assets) NO_MOJANG_ASSETS=0; shift ;;
        --no-mojang-assets) NO_MOJANG_ASSETS=1; shift ;;
        --help | -h) awk 'NR > 1 && /^set -euo pipefail/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) die "option inconnue « $1 »" ;;
    esac
done

command -v dpkg-deb >/dev/null || die "dpkg-deb est requis (paquet Debian)"
[[ -f "$ROOT_DIR/Cargo.toml" ]] || die "Cargo.toml introuvable"

if [[ -z "$VERSION" ]]; then
    VERSION="$(mcrs_version_from_manifest "$ROOT_DIR")" || die "version introuvable dans Cargo.toml"
fi
RAW_VERSION="$VERSION"
VERSION="$(mcrs_normalize_version "$RAW_VERSION")" ||
    die "version invalide « ${RAW_VERSION#v} » (attendu : 1.2.3, 1.2.3-rc.1…)"

case "$(uname -m)" in
    x86_64 | amd64) DEB_ARCH=amd64 ;;
    aarch64 | arm64) DEB_ARCH=arm64 ;;
    armv7l | armv7) DEB_ARCH=armhf ;;
    *) DEB_ARCH="$(dpkg --print-architecture)" ;;
esac

cd "$ROOT_DIR"
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

if [[ $SKIP_BUILD -eq 0 ]]; then
    log "Compilation du moteur (release)…"
    cargo build --release --bin minecraft_rs
    log "Compilation du launcher (release)…"
    ( cd launcher && cargo build --release --bin launcher --bin launcher-ui )
    log "Compilation de mcrs-java (release, workspace séparé)…"
    ( cd tools/mcrs-java && cargo build --release -p mcrs-java )
fi
[[ -x target/release/minecraft_rs ]] || die "target/release/minecraft_rs absent (compilez d'abord)"
[[ -x launcher/target/release/launcher ]] || die "launcher absent"
[[ -x launcher/target/release/launcher-ui ]] || die "launcher-ui absent"
[[ -x tools/mcrs-java/target/release/mcrs-java ]] ||
    die "mcrs-java absent (cd tools/mcrs-java && cargo build --release -p mcrs-java)"
[[ -f scripts/fetch_assets.py ]] || die "scripts/fetch_assets.py absent"
command -v strip >/dev/null || die "« strip » est requis (paquet binutils)"
[[ -f minecraft_data_json/data/pc/1.20/blocks.json ]] ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PKG="$WORK/pkg"
APP="$PKG/opt/minecraft-rust"
install -d -m 0755 "$APP" "$APP/scripts" "$PKG/usr/bin" "$PKG/usr/share/applications" \
    "$PKG/usr/share/icons/hicolor/256x256/apps" "$PKG/usr/share/doc/minecraft-rust" \
    "$PKG/DEBIAN"

log "Copie et strip des binaires…"
install -m 0755 target/release/minecraft_rs "$APP/minecraft_rs"
install -m 0755 launcher/target/release/launcher "$APP/launcher"
install -m 0755 launcher/target/release/launcher-ui "$APP/launcher-ui"
# mcrs-java est installé À CÔTÉ du launcher : launcher-cli le résout
# automatiquement (« à côté de l'exécutable »), sans MCRS_JAVA_BIN.
install -m 0755 tools/mcrs-java/target/release/mcrs-java "$APP/mcrs-java"
strip --strip-unneeded "$APP/minecraft_rs" "$APP/launcher" "$APP/launcher-ui" \
    "$APP/mcrs-java" || die "strip des binaires impossible"
log "Copie de scripts/fetch_assets.py…"
install -m 0755 scripts/fetch_assets.py "$APP/scripts/fetch_assets.py"

if [[ $NO_MOJANG_ASSETS -eq 1 ]]; then
    log "Assets Mojang exclus (--no-mojang-assets) : dossier assets/ vide…"
else
    log "Copie des assets (sons exclus par défaut)…"
fi
mcrs_copy_assets "$ROOT_DIR" "$APP" "$WITH_SOUNDS" "$((1 - NO_MOJANG_ASSETS))" ||
    die "copie des assets impossible"

log "Copie des données Prismarine utiles (data/pc/1.20, vanilla, worldgen…)…"
mcrs_copy_game_data "$ROOT_DIR" "$APP/minecraft_data_json" ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"
mcrs_report_game_data "$APP/minecraft_data_json" || true
[[ -f "$APP/minecraft_data_json/data/pc/1.20/blocks.json" ]] ||
    die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"

# Wrapper : le moteur lit assets/ et minecraft_data_json/ depuis le cwd et
# écrit saves/, backups/ et options.txt. `/opt` est en lecture seule pour
# l'utilisateur : on fusionne les données une fois dans XDG_DATA_HOME.
# `@VERSION@` est remplacé plus bas : après une mise à jour du paquet, les
# nouveaux assets/données sont recopiés (sans supprimer les mondes).
cat >"$PKG/usr/bin/minecraft-rust" <<'EOF'
#!/bin/sh
set -eu
INSTALL=/opt/minecraft-rust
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
    # Fusion : on ne supprime jamais un fichier utilisateur (mondes, sons
    # extraits du JAR, ressources ajoutées). `cp -R` (et non `-a`) évite les
    # échecs de préservation du propriétaire depuis /opt (root).
    mkdir -p "$DATA/assets" "$DATA/minecraft_data_json" || exit 1
    cp -R "$INSTALL/assets/." "$DATA/assets/" || exit 1
    cp -R "$INSTALL/minecraft_data_json/." "$DATA/minecraft_data_json/" || exit 1
    printf '%s\n' "$VERSION" >"$STAMP" 2>/dev/null || true
fi
cd "$DATA" || exit 1
exec "$INSTALL/minecraft_rs" "$@"
EOF
sed -i "s|@VERSION@|$VERSION|g" "$PKG/usr/bin/minecraft-rust"
chmod 0755 "$PKG/usr/bin/minecraft-rust"

cat >"$PKG/usr/bin/mcrs-launcher" <<'EOF'
#!/bin/sh
exec /opt/minecraft-rust/launcher-ui "$@"
EOF
chmod 0755 "$PKG/usr/bin/mcrs-launcher"

cat >"$PKG/usr/bin/mcrs-launcher-cli" <<'EOF'
#!/bin/sh
exec /opt/minecraft-rust/launcher "$@"
EOF
chmod 0755 "$PKG/usr/bin/mcrs-launcher-cli"

cat >"$PKG/usr/bin/mcrs-java" <<'EOF'
#!/bin/sh
exec /opt/minecraft-rust/mcrs-java "$@"
EOF
chmod 0755 "$PKG/usr/bin/mcrs-java"

install -m 0644 packaging/minecraft-rust.desktop "$PKG/usr/share/applications/minecraft-rust.desktop"
install -m 0644 packaging/rustasium-launcher.desktop "$PKG/usr/share/applications/rustasium-launcher.desktop"
install -m 0644 packaging/minecraft-rust-256.png "$PKG/usr/share/icons/hicolor/256x256/apps/minecraft-rust.png"
install -m 0644 README.md "$PKG/usr/share/doc/minecraft-rust/README.md"

# Fichiers Debian obligatoires : copyright (licence MIT + mention des assets
# Mojang non redistribués) et changelog.Debian.gz généré depuis CHANGELOG.md.
cat >"$PKG/usr/share/doc/minecraft-rust/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: minecraft-rust (MCRS)
Source: https://github.com/unstasium/Minecraft_Rust

Files: *
Copyright: 2026 MCRS <eliott@localhost>
License: MIT
 Permission is hereby granted, free of charge, to any person obtaining a
 copy of this software and associated documentation files (the "Software"),
 to deal in the Software without restriction, including without limitation
 the rights to use, copy, modify, merge, publish, distribute, sublicense,
 and/or sell copies of the Software, and to permit persons to whom the
 Software is furnished to do so, subject to the following conditions:
 .
 The above copyright notice and this permission notice shall be included
 in all copies or substantial portions of the Software.
 .
 THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
 OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
 MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
 IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
 CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
 TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
 SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

Files: opt/minecraft-rust/minecraft_data_json/*
Copyright: PrismarineJS/minecraft-data contributors
Comment: Données de jeu extraites de PrismarineJS/minecraft-data, sous
 licence MIT (voir la licence amont). Le dépôt complet n'est pas redistribué,
 seuls les dossiers lus par le moteur sont inclus.
License: MIT

Files: opt/minecraft-rust/assets/*
Copyright: Mojang AB / Microsoft
License: LicenseRef-Mojang-EULA
 Aucun asset Mojang n'est redistribué par ce paquet : le dossier
 /opt/minecraft-rust/assets/ est livré vide. Les ressources du client
 Minecraft (textures, sons, modèles, langues) appartiennent à
 Mojang/Microsoft et ne sont couvertes par aucune licence du projet ; elles
 sont extraites de l'installation Minecraft 1.20.1 de l'utilisateur ou
 téléchargées par /opt/minecraft-rust/scripts/fetch_assets.py selon la
 Minecraft EULA. Ce paquet n'en contient aucune.

Files: usr/share/icons/hicolor/256x256/apps/minecraft-rust.png
Copyright: 2026 MCRS <eliott@localhost>
Comment: Illustration originale du projet, aucun asset Mojang.
License: MIT
EOF
chmod 0644 "$PKG/usr/share/doc/minecraft-rust/copyright"

# Changelog Debian depuis CHANGELOG.md : une entrée par version datée
# (la section « Unreleased » est ignorée). Les lignes vides de début/fin de
# corps sont retirées ; les autres deviennent ` .` (format Debian).
mcrs_debian_changelog() {
    local md="${1:?}" maintainer="${2:?}"
    local version="" date="" rfc="" line
    local in_entry=0 body_started=0 pending_blank=0
    while IFS= read -r line || [[ -n "$line" ]]; do
        if [[ "$line" =~ ^##[[:space:]]+\[([^]]+)\][[:space:]]*[-–—][[:space:]]+([0-9]{4}-[0-9]{2}-[0-9]{2}) ]]; then
            if [[ $in_entry -eq 1 ]]; then
                printf '\n -- %s  %s\n\n' "$maintainer" "$rfc"
            fi
            version="${BASH_REMATCH[1]}"
            date="${BASH_REMATCH[2]}"
            rfc="$(LC_ALL=C date -R -d "$date" 2>/dev/null || LC_ALL=C date -R)"
            printf 'minecraft-rust (%s) unstable; urgency=medium\n\n' "$version"
            in_entry=1
            body_started=0
            pending_blank=0
            continue
        fi
        if [[ "$line" =~ ^##[[:space:]] ]]; then
            if [[ $in_entry -eq 1 ]]; then
                printf '\n -- %s  %s\n\n' "$maintainer" "$rfc"
                in_entry=0
            fi
            continue
        fi
        [[ $in_entry -eq 1 ]] || continue
        if [[ -z "$line" ]]; then
            if [[ $body_started -eq 1 ]]; then
                pending_blank=1
            fi
            continue
        fi
        if [[ $pending_blank -eq 1 ]]; then
            printf ' .\n'
            pending_blank=0
        fi
        body_started=1
        if [[ "$line" =~ ^###[[:space:]]+(.*) ]]; then
            printf '  * %s\n' "${BASH_REMATCH[1]}"
        elif [[ "$line" =~ ^-[[:space:]]+(.*) ]]; then
            printf '    - %s\n' "${BASH_REMATCH[1]}"
        else
            printf '  %s\n' "$line"
        fi
    done <"$md"
    if [[ $in_entry -eq 1 ]]; then
        printf '\n -- %s  %s\n' "$maintainer" "$rfc"
    fi
}

[[ -f CHANGELOG.md ]] || die "CHANGELOG.md absent"
CHANGELOG_TXT="$WORK/changelog.Debian"
mcrs_debian_changelog "$ROOT_DIR/CHANGELOG.md" "Eliott <eliott@localhost>" >"$CHANGELOG_TXT"
[[ -s "$CHANGELOG_TXT" ]] || die "changelog Debian vide (CHANGELOG.md sans version datée)"
gzip -9nc "$CHANGELOG_TXT" >"$PKG/usr/share/doc/minecraft-rust/changelog.Debian.gz"
chmod 0644 "$PKG/usr/share/doc/minecraft-rust/changelog.Debian.gz"

# Permissions Debian : dossiers 0755, exécutables 0755, fichiers 0644.
log "Normalisation des permissions…"
find "$APP" -type d -exec chmod 0755 {} +
find "$APP" -type f -exec chmod 0644 {} +
chmod 0755 "$APP/minecraft_rs" "$APP/launcher" "$APP/launcher-ui" "$APP/mcrs-java"
chmod 0755 "$APP/scripts/fetch_assets.py"
chmod 0755 "$PKG/usr/bin/minecraft-rust" "$PKG/usr/bin/mcrs-launcher" \
    "$PKG/usr/bin/mcrs-launcher-cli" "$PKG/usr/bin/mcrs-java"

# Installed-Size : taille du contenu installé, DEBIAN/ exclu.
INSTALLED_SIZE="$(du -sk "$PKG/opt" "$PKG/usr" | awk '{ total += $1 } END { print total }')"
cat >"$PKG/DEBIAN/control" <<EOF
Package: minecraft-rust
Version: $VERSION
Section: games
Priority: optional
Architecture: $DEB_ARCH
Installed-Size: $INSTALLED_SIZE
Maintainer: Eliott <eliott@localhost>
Depends: libasound2 | libasound2t64, zlib1g, libx11-6, libxi6, libxcursor1, libxrandr2,
 libxinerama1, libwayland-client0, libxkbcommon0, libvulkan1, libgl1, libegl1
Recommends: mesa-vulkan-drivers
Description: Client Minecraft Java 1.20.1 en Rust
 Client solo compatible avec les mondes Minecraft Java 1.20.1 :
 import/export Anvil sans perte, entités, block entities, playerdata,
 interface bilingue anglais/français.
EOF

DEB="$OUT_DIR/minecraft-rust_${VERSION}_${DEB_ARCH}.deb"
rm -f "$DEB"
log "Construction de $DEB…"
dpkg-deb --build --root-owner-group "$PKG" "$DEB" >/dev/null

# Vérification du paquet produit. La liste passe par un fichier :
# `grep -q` en tube ferme l'entrée trop tôt et `pipefail` signalerait un faux
# échec (dpkg-deb reçoit SIGPIPE).
dpkg-deb --info "$DEB" >/dev/null || die "paquet Debian illisible"
LISTING="$WORK/listing.txt"
dpkg-deb -c "$DEB" >"$LISTING"

require_entry() {
    # -E : les motifs d'entrée/mode utilisent `+` et les ancres (ERE).
    grep -qE "$1" "$LISTING" || die "$2"
}
require_entry '\./usr/bin/minecraft-rust$' "wrapper /usr/bin/minecraft-rust absent du .deb"
require_entry '\./usr/bin/mcrs-launcher$' "wrapper /usr/bin/mcrs-launcher absent du .deb"
require_entry '\./usr/bin/mcrs-launcher-cli$' "wrapper /usr/bin/mcrs-launcher-cli absent du .deb"
require_entry '\./usr/bin/mcrs-java$' "wrapper /usr/bin/mcrs-java absent du .deb"
require_entry '\./opt/minecraft-rust/minecraft_rs$' "moteur absent du .deb"
require_entry '\./opt/minecraft-rust/mcrs-java$' "binaire mcrs-java absent du .deb"
require_entry '\./opt/minecraft-rust/scripts/fetch_assets\.py$' "scripts/fetch_assets.py absent du .deb"
require_entry '\./opt/minecraft-rust/minecraft_data_json/data/pc/1.20/blocks\.json$' \
    "données Prismarine absentes du .deb"
require_entry '\./usr/share/doc/minecraft-rust/copyright$' "copyright absent du .deb"
require_entry '\./usr/share/doc/minecraft-rust/changelog\.Debian\.gz$' \
    "changelog.Debian.gz absent du .deb"
require_entry '\./usr/share/applications/minecraft-rust\.desktop$' \
    "entrée .desktop du moteur absente du .deb"
require_entry '\./usr/share/applications/rustasium-launcher\.desktop$' \
    "entrée .desktop du launcher absente du .deb"

# Aucun asset Mojang en mode publication.
if [[ $NO_MOJANG_ASSETS -eq 1 ]] && grep -E '\./opt/minecraft-rust/assets/.+' "$LISTING"; then
    die "assets Mojang présents dans le .deb malgré --no-mojang-assets"
fi

# Permissions Debian : dossiers 0755, binaires/wrappers 0755.
for path in './opt/minecraft-rust/$' './opt/minecraft-rust/minecraft_rs$' \
    './opt/minecraft-rust/launcher$' './opt/minecraft-rust/launcher-ui$' \
    './opt/minecraft-rust/mcrs-java$' './opt/minecraft-rust/scripts/fetch_assets.py$' \
    './usr/bin/minecraft-rust$' './usr/bin/mcrs-launcher$' \
    './usr/bin/mcrs-launcher-cli$' './usr/bin/mcrs-java$'; do
    require_entry "^[-d]rwxr-xr-x [^ ]+ .*${path}" "mode incorrect pour ${path%\$} dans le .deb"
done

# Entrée de menu valide (desktop-file-validate toléré s'il est absent).
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$PKG/usr/share/applications/minecraft-rust.desktop" ||
        die "fichier .desktop invalide (desktop-file-validate)"
    desktop-file-validate "$PKG/usr/share/applications/rustasium-launcher.desktop" ||
        die "fichier .desktop du launcher invalide (desktop-file-validate)"
else
    log "desktop-file-validate absent : validation du .desktop ignorée"
fi

SIZE="$(stat -c%s "$DEB")"
SHA="$(sha256sum "$DEB" | awk '{print $1}')"
log "Paquet : $DEB"
log "Taille  : $((SIZE / 1024 / 1024)) MiB ($SIZE octets)"
log "SHA-256 : $SHA"
