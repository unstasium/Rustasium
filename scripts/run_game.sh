#!/usr/bin/env bash
# Lance le client en fenêtré depuis la racine du dépôt.
#
#   ./scripts/run_game.sh                 # jeu normal (souris capturée)
#   MC_NO_GRAB=1 ./scripts/run_game.sh    # sans capture souris (bench/tests)
#   MC_NO_AUDIO=1 ./scripts/run_game.sh   # sans sortie audio
#   timeout 120 ./scripts/run_game.sh     # client de test avec limite
#
# Le binaire release est construit s'il est absent.
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIN="${MC_BIN:-target/release/minecraft_rs}"
if [[ ! -x "$BIN" ]]; then
    cargo build --release -p minecraft_rs
fi

exec "$BIN" "$@"
