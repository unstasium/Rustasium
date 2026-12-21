#!/usr/bin/env bash
# Lance Minecraft Rust en mode release.
#
#   ./run_game.sh                     # jeu normal (menu principal)
#   ./run_game.sh --build             # reconstruit avant de lancer
#   ./run_game.sh --save New_World    # ouvre le monde saves/New_World
#   ./run_game.sh --save "Mon monde" -- --render out.wav
#
# Variables utiles :
#   MC_BIN=target/debug/minecraft_rs ./run_game.sh
#   MC_NO_AUDIO=1 ./run_game.sh
#   MC_NO_GRAB=1  ./run_game.sh
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

BUILD=0
SAVE="${MC_OPEN_SAVE:-}"
EXTRA=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        -h|--help)
            sed -n '2,14p' "$0"
            exit 0
            ;;
        --build) BUILD=1; shift ;;
        --save)
            [[ $# -ge 2 ]] || { echo "--save attend un nom de monde" >&2; exit 1; }
            SAVE="$2"; shift 2 ;;
        --) shift; EXTRA+=("$@"); break ;;
        *) EXTRA+=("$1"); shift ;;
    esac
done

BIN="${MC_BIN:-target/release/minecraft_rs}"

if [[ "$BUILD" == 1 || ! -x "$BIN" ]]; then
    echo "Construction de la release…"
    cargo build --release -p minecraft_rs
fi

# Les assets Mojang ne sont pas versionnés : le moteur les extrait de
# l'installation Java au premier lancement. On prévient seulement.
if [[ ! -f assets/minecraft/textures/gui/widgets.png ]]; then
    echo "Note : assets/ absent — le moteur tentera de les extraire de Minecraft 1.20.1." >&2
fi

if [[ -n "$SAVE" ]]; then
    export MC_OPEN_SAVE="$SAVE"
fi

echo "Lancement de $BIN${SAVE:+ (monde: $SAVE)}"
exec "$BIN" ${EXTRA[@]+"${EXTRA[@]}"}
