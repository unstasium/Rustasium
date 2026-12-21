#!/usr/bin/env bash
# =============================================================================
# package.sh — construit et empaquette le ZIP portable MCRS (moteur + launcher)
# =============================================================================
#
# Produit dist/minecraft_rs-portable-<version>-<os>-<arch>.zip contenant :
#   - minecraft_rs            moteur Rust (lit assets/ et minecraft_data_json/)
#   - launcher / launcher-ui  launcher CLI et interface graphique
#   - mcrs-java               outil d'import/export de mondes Anvil
#   - README.txt              prérequis et lancement
#   - run.sh / run.bat        scripts de lancement multiplateformes
#   - scripts/fetch_assets.py aide au remplissage des assets (mode complet)
#   - assets/ et minecraft_data_json/  données du moteur (mode complet)
#     (minecraft_data_json limité à data/pc/1.20, vanilla, worldgen,
#      loot_tables et advancements — pas tout le dépôt Prismarine)
#
# Le script est idempotent : le ZIP de destination est remplacé et le dossier
# de travail temporaire est nettoyé, y compris en cas d'erreur.
#
# Options :
#   --version <v>   version publiée (défaut : celle du Cargo.toml racine)
#   --out <dir>     dossier de sortie (défaut : dist/ à la racine)
#   --skip-build    ne compile pas, réutilise les binaires release existants
#   --with-mojang-assets  inclut assets/ local (doit être fourni explicitement ;
#                   réservé au développement/test, JAMAIS pour publier)
#   --minimal       launcher seul (il téléchargera Minecraft et ses données)
#   --no-sounds     exclut assets/minecraft/sounds (529 Mo, re-téléchargeables)
#   --no-mojang-assets  n'inclut aucun asset Mojang (défaut ; recommandé pour
#                   publier : les assets ne sont pas redistribuables ; le moteur
#                   les extrait de l'installation Minecraft de l'utilisateur)
#   --help          affiche cette aide
#
# Par défaut (`--no-mojang-assets`), un dossier assets/ vide est créé : le
# paquet reste valide et le moteur extrait les ressources de l'utilisateur ou
# génère ses textures de secours au premier lancement.
# =============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
# shellcheck source=lib.sh
# shellcheck disable=SC1091
. "$SCRIPT_DIR/lib.sh"

VERSION=""
OUT_DIR="$ROOT_DIR/dist"
SKIP_BUILD=0
MINIMAL=0
WITH_ASSETS=0
NO_SOUNDS=0
NO_MOJANG_ASSETS=1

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
        --with-assets | --with-mojang-assets)
            # Opt-in explicite : inclut les assets Mojang locaux (développement
            # local uniquement, jamais pour une publication).
            WITH_ASSETS=1
            NO_MOJANG_ASSETS=0
            shift
            ;;
        --no-sounds)
            # Les sons (529 Mo) sont extraits du .minecraft de l'utilisateur.
            NO_SOUNDS=1
            shift
            ;;
        --no-mojang-assets)
            # Aucun asset Mojang dans le paquet (licence) : ils seront extraits
            # de l'installation de l'utilisateur au lancement. C'est le défaut.
            NO_MOJANG_ASSETS=1
            shift
            ;;
        --minimal)
            MINIMAL=1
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

[[ $MINIMAL -eq 0 || $WITH_ASSETS -eq 0 ]] ||
    die "--minimal et --with-assets sont contradictoires"

# -----------------------------------------------------------------------------
# Détection de la version et de la plateforme
# -----------------------------------------------------------------------------

detect_os() {
    case "$(uname -s)" in
        Linux*) echo linux ;;
        Darwin*) echo macos ;;
        MINGW* | MSYS* | CYGWIN* | Windows*) echo windows ;;
        *) uname -s | tr '[:upper:]' '[:lower:]' ;;
    esac
}

if [[ -z "$VERSION" ]]; then
    VERSION="$(mcrs_version_from_manifest "$ROOT_DIR")" ||
        die "version introuvable dans $ROOT_DIR/Cargo.toml"
fi
RAW_VERSION="$VERSION"
VERSION="$(mcrs_normalize_version "$RAW_VERSION")" ||
    die "version invalide « ${RAW_VERSION#v} » (attendu : 1.2.3, 1.2.3-rc.1…)"

OS="$(detect_os)"
ARCH="$(mcrs_detect_arch)"
EXE=""
[[ "$OS" == windows ]] && EXE=".exe"
PLATFORM="$OS-$ARCH"

# -----------------------------------------------------------------------------
# Outils requis
# -----------------------------------------------------------------------------

command -v zip >/dev/null 2>&1 || die "« zip » est requis (paquet zip)"
command -v unzip >/dev/null 2>&1 || die "« unzip » est requis (paquet unzip)"

# -----------------------------------------------------------------------------
# Compilation
# -----------------------------------------------------------------------------

ENGINE_BIN="$ROOT_DIR/target/release/minecraft_rs$EXE"
LAUNCHER_BIN="$ROOT_DIR/launcher/target/release/launcher$EXE"
LAUNCHER_UI_BIN="$ROOT_DIR/launcher/target/release/launcher-ui$EXE"
# Workspace séparé : ne dépend pas du moteur, se compile seul.
MCRS_JAVA_BIN="$ROOT_DIR/tools/mcrs-java/target/release/mcrs-java$EXE"

if [[ $SKIP_BUILD -eq 0 ]]; then
    log "Compilation du moteur (cargo build --release)…"
    (cd "$ROOT_DIR" && cargo build --release)
    log "Compilation du launcher (launcher-ui + launcher)…"
    (cd "$ROOT_DIR/launcher" && cargo build --release --bin launcher-ui --bin launcher)
    log "Compilation de mcrs-java (workspace séparé)…"
    (cd "$ROOT_DIR/tools/mcrs-java" && cargo build --release -p mcrs-java)
else
    log "Compilation ignorée (--skip-build)"
fi

[[ -f "$LAUNCHER_BIN" ]] || die "binaire absent : $LAUNCHER_BIN (lancez sans --skip-build)"
[[ -f "$LAUNCHER_UI_BIN" ]] || die "binaire absent : $LAUNCHER_UI_BIN (lancez sans --skip-build)"
[[ -f "$MCRS_JAVA_BIN" ]] ||
    die "binaire absent : $MCRS_JAVA_BIN (cd tools/mcrs-java && cargo build --release -p mcrs-java)"
if [[ $MINIMAL -eq 0 ]]; then
    [[ -f "$ENGINE_BIN" ]] || die "binaire absent : $ENGINE_BIN (lancez sans --skip-build)"
    if [[ $NO_MOJANG_ASSETS -eq 0 ]]; then
        [[ -d "$ROOT_DIR/assets" ]] ||
            die "dossier absent : $ROOT_DIR/assets (utilisez --minimal ou --no-mojang-assets)"
    fi
    [[ -d "$ROOT_DIR/minecraft_data_json" ]] ||
        die "dossier absent : $ROOT_DIR/minecraft_data_json (utilisez --minimal pour l'exclure)"
fi

# -----------------------------------------------------------------------------
# Assemblage du contenu
# -----------------------------------------------------------------------------

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
ZIP_NAME="minecraft_rs-portable-${VERSION}-${PLATFORM}.zip"
ZIP_PATH="$OUT_DIR/$ZIP_NAME"
STAGE="$(mktemp -d "$OUT_DIR/.stage-mcrs-XXXXXX")"
CHECK_DIR=""
LIST_FILE=""

cleanup() {
    rm -rf "$STAGE"
    if [[ -n "$CHECK_DIR" ]]; then
        rm -rf "$CHECK_DIR"
    fi
    if [[ -n "$LIST_FILE" ]]; then
        rm -f "$LIST_FILE"
    fi
}
trap cleanup EXIT

if [[ $MINIMAL -eq 1 ]]; then
    MODE_LABEL="minimal (launcher + mcrs-java)"
    log "Mode minimal : launcher uniquement (télécharge Minecraft et ses données)"
    cp -a "$LAUNCHER_BIN" "$STAGE/launcher$EXE"
    cp -a "$LAUNCHER_UI_BIN" "$STAGE/launcher-ui$EXE"
    cp -a "$MCRS_JAVA_BIN" "$STAGE/mcrs-java$EXE"
else
    MODE_LABEL="complet (moteur + assets)"
    cp -a "$ENGINE_BIN" "$STAGE/minecraft_rs$EXE"
    cp -a "$LAUNCHER_BIN" "$STAGE/launcher$EXE"
    cp -a "$LAUNCHER_UI_BIN" "$STAGE/launcher-ui$EXE"
    cp -a "$MCRS_JAVA_BIN" "$STAGE/mcrs-java$EXE"
    if [[ $NO_MOJANG_ASSETS -eq 1 ]]; then
        MODE_LABEL="complet sans assets Mojang (extraits de l'installation utilisateur)"
        log "Assets Mojang exclus (--no-mojang-assets) : dossier assets/ vide…"
    else
        log "Copie de assets/ et minecraft_data_json/ (données utiles seulement)…"
    fi
    mcrs_copy_assets "$ROOT_DIR" "$STAGE" "$((1 - NO_SOUNDS))" "$((1 - NO_MOJANG_ASSETS))" ||
        die "copie des assets impossible"
    mcrs_copy_game_data "$ROOT_DIR" "$STAGE/minecraft_data_json" ||
        die "données Prismarine absentes (minecraft_data_json/data/pc/1.20)"
    mcrs_report_game_data "$STAGE/minecraft_data_json" || true
    if [[ -f "$ROOT_DIR/scripts/fetch_assets.py" ]]; then
        mkdir -p "$STAGE/scripts"
        cp -a "$ROOT_DIR/scripts/fetch_assets.py" "$STAGE/scripts/fetch_assets.py"
    fi
fi

# Scripts de lancement (moteur si présent, sinon launcher).
cat >"$STAGE/run.sh" <<'EOF'
#!/usr/bin/env bash
# Lance le moteur MCRS (ou le launcher en mode minimal).
set -euo pipefail
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ -x ./minecraft_rs ]]; then
    exec ./minecraft_rs "$@"
fi
if [[ -x ./launcher-ui ]]; then
    exec ./launcher-ui "$@"
fi
echo "aucun binaire exécutable dans ce dossier" >&2
exit 1
EOF
chmod 0755 "$STAGE/run.sh"

cat >"$STAGE/run.bat" <<'EOF'
@echo off
rem Lance le moteur MCRS (ou le launcher en mode minimal).
setlocal
cd /d "%~dp0"
if exist minecraft_rs.exe goto engine
if exist launcher-ui.exe goto ui
echo aucun binaire executable dans ce dossier 1>&2
exit /b 1
:engine
minecraft_rs.exe %*
exit /b %errorlevel%
:ui
launcher-ui.exe %*
exit /b %errorlevel%
EOF

# Notice d'utilisation.
BUILD_DATE="$(date -u +%Y-%m-%d)"
{
    echo "MCRS — paquet portable ${VERSION} (${PLATFORM})"
    echo "Généré le ${BUILD_DATE} — mode : ${MODE_LABEL}"
    echo "=========================================================================="
    echo
    if [[ $MINIMAL -eq 1 ]]; then
        echo "Contient :"
        echo "  launcher${EXE}       lanceur en ligne de commande (installation, jeu, mises à jour)"
        echo "  launcher-ui${EXE}    interface graphique"
        echo "  mcrs-java${EXE}      import/export de mondes Minecraft Java (Anvil)"
        echo "  run.sh / run.bat     lance l'interface graphique"
        echo
        echo "Prérequis :"
        echo "  - connexion Internet (manifestes Mojang, JRE et fichiers de jeu) ;"
        echo "  - aucune installation de Java requise (le JRE est téléchargé) ;"
        echo "  - Windows : exécuter run.bat ; Linux/macOS : ./run.sh"
        echo
        echo "Lancement :"
        echo "  ./launcher install    installe Minecraft 1.20.1 (libs, assets, JRE)"
        echo "  ./launcher run        lance le jeu"
        echo "  ./launcher update check   vérifie les mises à jour du launcher"
        echo "  ./launcher update apply   les télécharge et les applique"
        echo "  ./launcher-ui         interface graphique (onglets Jouer/Réglages/Comptes)"
        echo
        echo "  Le dossier de données par défaut est <dossier utilisateur>/mcrs-launcher ;"
        echo "  la variable MCRS_LAUNCHER_DIR le remplace."
    else
        echo "Contient :"
        echo "  minecraft_rs${EXE}   moteur Rust (jeu autonome)"
        echo "  launcher${EXE}       launcher en ligne de commande"
        echo "  launcher-ui${EXE}    interface graphique du launcher"
        echo "  mcrs-java${EXE}      import/export de mondes Minecraft Java (Anvil)"
        echo "  run.sh / run.bat     lance le moteur (le launcher en l'absence de moteur)"
        if [[ $NO_MOJANG_ASSETS -eq 1 ]]; then
            echo "  assets/              dossier vide : assets Mojang non redistribués"
            echo "                       (extraits de VOTRE installation Minecraft 1.20.1"
            echo "                       par le moteur au lancement, ou via scripts/fetch_assets.py)"
        else
            echo "  assets/              ressources (textures, sons, modèles…)"
        fi
        echo "  minecraft_data_json/ données de jeu (blocs, recettes, tables de butin…)"
        echo "  scripts/             aide au téléchargement des assets"
        echo
        echo "Prérequis :"
        echo "  - moteur : pilote Vulkan/OpenGL à jour ; les dossiers assets/ et"
        echo "    minecraft_data_json/ doivent rester à côté du binaire ;"
        echo "  - launcher : connexion Internet pour Minecraft 1.20.1 (JRE inclus au"
        echo "    premier lancement) ; aucune installation de Java requise."
        echo
        echo "Lancement :"
        echo "  ./run.sh              moteur (équivaut à ./minecraft_rs${EXE})"
        echo "  ./minecraft_rs${EXE}  options du moteur (voir --help s'il existe)"
        echo "  ./launcher-ui         interface graphique du launcher"
        echo "  ./launcher run        lance Minecraft 1.20.1 via le launcher"
        echo "  ./launcher update check|apply   mises à jour du launcher (latest.json)"
        echo "  ./mcrs-java info|import|export  mondes Anvil (voir ./mcrs-java --help)"
        echo
        echo "  Windows : double-cliquer run.bat (ou lancer l'exécutable directement)."
    fi
    echo
    echo "Vérification du paquet :"
    echo "  sha256 : voir la sortie de scripts/package/package.sh"
} >"$STAGE/README.txt"

# -----------------------------------------------------------------------------
# Création du ZIP
# -----------------------------------------------------------------------------

ZIP_ITEMS=("run.sh" "run.bat" "README.txt" "launcher$EXE" "launcher-ui$EXE" "mcrs-java$EXE")
if [[ $MINIMAL -eq 0 ]]; then
    ZIP_ITEMS+=("minecraft_rs$EXE" "assets" "minecraft_data_json")
    if [[ -d "$STAGE/scripts" ]]; then
        ZIP_ITEMS+=("scripts")
    fi
fi

rm -f "$ZIP_PATH"
log "Création de $ZIP_PATH…"
(
    cd "$STAGE"
    zip -r -q -6 -X "$ZIP_PATH" "${ZIP_ITEMS[@]}" \
        -x 'minecraft_data_json/.git/*' \
        -x 'minecraft_data_json/.github/*' \
        -x '*/__pycache__/*' \
        -x '*.pyc' \
        -x '*.tmp'
)

# -----------------------------------------------------------------------------
# Vérification du ZIP
# -----------------------------------------------------------------------------

file_size() {
    if stat -c%s "$1" >/dev/null 2>&1; then
        stat -c%s "$1"
    else
        stat -f%z "$1"
    fi
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

human_size() {
    awk -v bytes="$1" 'BEGIN {
        split("octets Kio Mio Gio Tio", unit, " ");
        value = bytes + 0; unit_index = 1;
        while (value >= 1024 && unit_index < 5) { value /= 1024; unit_index++ }
        if (unit_index == 1) printf "%d %s", value, unit[unit_index];
        else printf "%.1f %s", value, unit[unit_index];
    }'
}

[[ -f "$ZIP_PATH" ]] || die "le ZIP n'a pas été produit"

REQUIRED=("README.txt" "run.sh" "run.bat" "launcher$EXE" "launcher-ui$EXE" "mcrs-java$EXE")
BINARIES=("launcher$EXE" "launcher-ui$EXE" "mcrs-java$EXE")
if [[ $MINIMAL -eq 0 ]]; then
    REQUIRED+=("minecraft_rs$EXE" "assets" "minecraft_data_json")
    BINARIES+=("minecraft_rs$EXE")
fi

log "Vérification du ZIP (intégrité, contenu, binaires)…"
unzip -tq "$ZIP_PATH" >/dev/null || die "archive corrompue : $ZIP_PATH"

# La liste passe par un fichier : `grep -q` en tube ferme l'entrée trop tôt
# et `pipefail` signalerait alors un faux échec sur les grosses archives.
LIST_FILE="$OUT_DIR/.listing-mcrs-$$.txt"
unzip -Z1 "$ZIP_PATH" >"$LIST_FILE"
ENTRIES="$(wc -l <"$LIST_FILE" | tr -d ' ')"

has_entry() {
    local item="$1"
    grep -qxF "$item" "$LIST_FILE" && return 0
    grep -qxF "$item/" "$LIST_FILE" && return 0
    return 1
}

for item in "${REQUIRED[@]}"; do
    has_entry "$item" || die "élément manquant dans le ZIP : $item"
done

CHECK_DIR="$(mktemp -d "$OUT_DIR/.verify-mcrs-XXXXXX")"
for bin in "${BINARIES[@]}"; do
    unzip -o -q "$ZIP_PATH" "$bin" -d "$CHECK_DIR" || die "extraction impossible : $bin"
    cmp -s "$CHECK_DIR/$bin" "$STAGE/$bin" || die "binaire altéré dans le ZIP : $bin"
done
rm -rf "$CHECK_DIR"
CHECK_DIR=""

TOTALS="$(unzip -Zt "$ZIP_PATH" | tail -n1)"
ZIP_BYTES="$(file_size "$ZIP_PATH")"
ZIP_HASH="$(sha256_of "$ZIP_PATH")"

# -----------------------------------------------------------------------------
# Récapitulatif
# -----------------------------------------------------------------------------

echo
echo "=========================================================================="
echo "  ZIP portable MCRS — ${VERSION} (${PLATFORM})"
echo "=========================================================================="
printf '  Fichier    : %s\n' "$ZIP_PATH"
printf '  Mode       : %s\n' "$MODE_LABEL"
printf '  Taille     : %s (%s octets)\n' "$(human_size "$ZIP_BYTES")" "$ZIP_BYTES"
printf '  SHA-256    : %s\n' "$ZIP_HASH"
printf '  Entrées    : %s fichiers\n' "$ENTRIES"
printf '  Archives   : %s\n' "$TOTALS"
BINARY_LIST="$(printf '%s ' "${BINARIES[@]}")"
printf '  Binaires   : %s\n' "${BINARY_LIST% }"
printf '  Vérifié    : intégrité CRC, binaires identiques aux originaux\n'
echo "=========================================================================="
echo
echo "Pour publier une mise à jour, reportez ce SHA-256 et la taille dans"
echo "latest.json (voir docs/PACKAGING.md)."
