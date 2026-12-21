#!/usr/bin/env bash
# Valide un monde avec le serveur Vanilla 1.20.1.
#
# Usage :
#   ./validate_server.sh <monde> <server.jar> [x y z bloc]
#
# Sans coordonnées : vérifie seulement que le serveur ouvre le monde sans
# erreur de chunk. Avec coordonnées : exécute `execute if block` et exige que
# le bloc soit celui attendu.
set -euo pipefail

if [ $# -lt 2 ]; then
  echo "usage: $0 <monde> <server.jar> [x y z bloc]" >&2
  exit 2
fi

WORLD=$1
SERVER_JAR=$2
shift 2
CHECK=("$@")

WORK=$(mktemp -d "${TMPDIR:-/tmp}/mc-anvil-server.XXXXXX")
KEEPER=""
PID=""
cleanup() {
  [ -n "$KEEPER" ] && kill "$KEEPER" 2>/dev/null || true
  [ -n "$PID" ] && kill "$PID" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

cp -a "$WORLD" "$WORK/world"
chmod -R u+w "$WORK/world"
ln -s "$(realpath "$SERVER_JAR")" "$WORK/server.jar"
printf 'eula=true\n' > "$WORK/eula.txt"
cat > "$WORK/server.properties" <<'EOF'
level-name=world
online-mode=false
server-port=25597
max-tick-time=-1
view-distance=6
simulation-distance=4
spawn-protection=0
allow-nether=false
difficulty=peaceful
gamemode=creative
EOF

cd "$WORK"
mkfifo cmd.in
tail -f /dev/null > cmd.in &
KEEPER=$!
java -Xmx1G -jar server.jar nogui < cmd.in > server.log 2>&1 &
PID=$!

for _ in $(seq 1 90); do
  grep -q 'Done (' server.log && break
  sleep 1
done

if ! grep -q 'Done (' server.log; then
  echo "ÉCHEC : le serveur n'a pas démarré" >&2
  tail -30 server.log >&2
  exit 1
fi

if grep -Eq 'Ignoring chunk|Failed to load chunk|corrupt|Chunk file at' server.log; then
  echo "ÉCHEC : erreurs de chunk dans le log" >&2
  grep -E 'Ignoring chunk|Failed to load chunk|corrupt|Chunk file at' server.log >&2
  exit 1
fi

if [ ${#CHECK[@]} -ge 4 ]; then
  printf 'execute if block %s %s %s %s run say CHECK_OK\n' \
    "${CHECK[0]}" "${CHECK[1]}" "${CHECK[2]}" "${CHECK[3]}" > cmd.in
  sleep 2
fi

printf 'stop\n' > cmd.in
wait "$PID" || true
kill "$KEEPER" 2>/dev/null || true
KEEPER=""

if [ ${#CHECK[@]} -ge 4 ]; then
  if grep -q 'CHECK_OK' server.log; then
    echo "OK : (${CHECK[0]},${CHECK[1]},${CHECK[2]}) = ${CHECK[3]}"
  else
    echo "ÉCHEC : le bloc attendu (${CHECK[0]},${CHECK[1]},${CHECK[2]}) = ${CHECK[3]} est absent" >&2
    tail -20 server.log >&2
    exit 1
  fi
else
  echo "OK : monde ouvert par le serveur Vanilla"
fi
