#!/bin/sh
# Lance l'interface du launcher MCRS dans le sandbox Flatpak.
set -eu
exec /app/share/minecraft-rust/launcher-ui "$@"
