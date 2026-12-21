#!/usr/bin/env bash
# Publie ce dépôt local dans un dépôt GitHub **privé**.
#
# Prérequis (une seule fois) :
#   gh auth login          # GitHub.com → HTTPS → login navigateur/token
#
# Usage :
#   scripts/publish_private_github.sh [nom-du-depot]
#
# Par défaut : nom du dossier courant (Minecraft_Rust).
set -euo pipefail

REPO_NAME="${1:-$(basename "$(git rev-parse --show-toplevel)")}"

if ! command -v gh >/dev/null 2>&1; then
    echo "Erreur : GitHub CLI (gh) n'est pas installé." >&2
    exit 1
fi

if ! gh auth status >/dev/null 2>&1; then
    cat >&2 <<'EOF'
Erreur : gh n'est pas authentifié.

Lance d'abord :
    gh auth login
(choisir GitHub.com, HTTPS, puis « Login with a web browser » ou un token
avec les droits « repo »).

Ensuite relance ce script.
EOF
    exit 1
fi

cd "$(git rev-parse --show-toplevel)"

if git remote get-url origin >/dev/null 2>&1; then
    echo "→ origin existe déjà : $(git remote get-url origin)"
else
    echo "→ Création du dépôt privé « $REPO_NAME »…"
    gh repo create "$REPO_NAME" --private --source=. --remote=origin --push
    echo "✓ Dépôt créé et poussé."
    gh repo view --web >/dev/null 2>&1 || true
    exit 0
fi

echo "→ Push de la branche $(git branch --show-current)…"
git push -u origin "$(git branch --show-current)"
echo "✓ Terminé : $(git remote get-url origin)"
