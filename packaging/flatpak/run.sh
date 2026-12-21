#!/bin/sh
# Lanceur Flatpak : copie les données en lecture seule une fois dans le dossier
# de données privé du sandbox (XDG_DATA_HOME), puis lance le moteur depuis ce
# dossier inscriptible (saves/, backups/, options.txt).
#
# `@VERSION@` est remplacé par build_flatpak.sh : après une mise à jour de
# l'application, les assets/données sont fusionnés à nouveau. La fusion ne
# supprime jamais les fichiers utilisateur.
set -eu
INSTALL=/app/share/minecraft-rust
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
    mkdir -p "$DATA/assets" "$DATA/minecraft_data_json" || exit 1
    cp -R "$INSTALL/assets/." "$DATA/assets/" || exit 1
    cp -R "$INSTALL/minecraft_data_json/." "$DATA/minecraft_data_json/" || exit 1
    printf '%s\n' "$VERSION" >"$STAMP" 2>/dev/null || true
fi
cd "$DATA"
exec "$INSTALL/minecraft_rs" "$@"
