#!/usr/bin/env bash
# =============================================================================
# release_all.sh — construit les artefacts Linux locaux (ZIP + .deb + Flatpak + AppImage)
# =============================================================================
# Usage : ./scripts/package/release_all.sh [--version <v>] [--no-appimage]
#         [--no-mojang-assets | --with-mojang-assets]
#
# Par défaut, les assets Mojang sont EXCLUS de chaque paquet : c'est le mode de
# publication obligatoire (licence). `--no-mojang-assets` est donc le défaut et
# reste accepté explicitement. `--with-mojang-assets` est l'opt-in réservé au
# développement local et ne doit jamais servir pour une publication.
# Le Flatpak n'est tenté que si flatpak-builder est installé.
# L'AppImage est tenté si mksquashfs est présent ; appimagetool est téléchargé
# au besoin. Un échec AppImage/Flatpak n'interrompt pas les autres formats
# (relancer le script est sans danger).
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT_DIR"

VERSION_VALUE=""
BUILD_APPIMAGE=1
EXCLUDE_MOJANG=1
while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)
            [[ $# -ge 2 ]] || {
                echo "erreur : --version attend une valeur" >&2
                exit 1
            }
            VERSION_VALUE="$2"
            shift 2
            ;;
        --no-appimage) BUILD_APPIMAGE=0; shift ;;
        --no-mojang-assets) EXCLUDE_MOJANG=1; shift ;;
        --with-mojang-assets) EXCLUDE_MOJANG=0; shift ;;
        --help | -h) awk 'NR > 1 && /^set -euo pipefail/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "${BASH_SOURCE[0]}"; exit 0 ;;
        *)
            echo "option inconnue « $1 »" >&2
            exit 1
            ;;
    esac
done

# Évite `"${ARRAY[@]}"` vide avec `set -u` sous bash 3.2.
run_pkg() {
    if [[ -n "$VERSION_VALUE" ]]; then
        "$@" --version "$VERSION_VALUE"
    else
        "$@"
    fi
}

# Ajoute l'option d'assets Mojang explicite à chaque script.
run_pkg_assets() {
    local args=("$@")
    if [[ "$EXCLUDE_MOJANG" -eq 1 ]]; then
        args+=("--no-mojang-assets")
    else
        args+=("--with-mojang-assets")
    fi
    run_pkg "${args[@]}"
}

echo "==> Paquet portable ZIP"
run_pkg_assets ./scripts/package/package.sh --no-sounds

echo "==> Paquet Debian"
run_pkg_assets ./scripts/package/build_deb.sh --skip-build

if command -v flatpak-builder >/dev/null 2>&1; then
    echo "==> Bundle Flatpak"
    if ! run_pkg_assets ./scripts/package/build_flatpak.sh --skip-build; then
        echo "avertissement : Flatpak non produit (runtime/outillage indisponible)" >&2
    fi
else
    echo "==> Flatpak ignoré (flatpak-builder absent)"
fi

if [[ $BUILD_APPIMAGE -eq 1 ]] && command -v mksquashfs >/dev/null 2>&1; then
    echo "==> AppImage"
    if ! run_pkg_assets ./scripts/package/build_appimage.sh --skip-build; then
        echo "avertissement : AppImage non produit (appimagetool absent ou réseau indisponible)" >&2
    fi
else
    echo "==> AppImage ignoré (--no-appimage ou mksquashfs absent)"
fi

echo
echo "Artefacts dans dist/ :"
# shellcheck disable=SC2012
ls -lh dist/ | tail -n +2
