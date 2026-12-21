#!/usr/bin/env bash
# =============================================================================
# lib.sh — fonctions communes aux scripts d'empaquetage MCRS
# =============================================================================
# Ce fichier n'est pas exécuté directement : les scripts font
#   . "$SCRIPT_DIR/lib.sh"
# Il suppose que l'appelant a activé `set -euo pipefail`.
# =============================================================================

# Version déclarée dans le Cargo.toml racine (sans préfixe `v`).
mcrs_version_from_manifest() {
    local root="${1:?racine du dépôt requise}" line
    line="$(grep -m1 -E '^version[[:space:]]*=' "$root/Cargo.toml" 2>/dev/null || true)"
    [[ -n "$line" ]] || return 1
    printf '%s\n' "$line" |
        sed -E 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/'
}

# Normalise/valide une version (`v0.1.0` -> `0.1.0`). Échoue si invalide.
# Caractères volontairement restreints : la version finit dans des noms de
# fichiers, des champs Debian et des `sed` de wrappers.
mcrs_normalize_version() {
    local version="${1#v}"
    [[ "$version" =~ ^[0-9]+\.[0-9]+(\.[0-9]+)?([-+][0-9A-Za-z][0-9A-Za-z.+-]*)?$ ]] || return 1
    printf '%s\n' "$version"
}

# Architecture normalisée pour les noms d'artefacts.
mcrs_detect_arch() {
    case "$(uname -m)" in
        x86_64 | amd64) echo x86_64 ;;
        aarch64 | arm64) echo aarch64 ;;
        armv7l | armv7) echo armv7 ;;
        i686 | i386) echo x86 ;;
        *) uname -m ;;
    esac
}

# Vrai (0) si <dir> est un dossier assets vide, c'est-à-dire sans aucune entrée
# (fichier ou sous-dossier). Utilisé pour garantir qu'un paquet construit sans
# assets Mojang n'en contient réellement aucun. `-maxdepth 1` et `wc -l` sont
# portables (BSD/macOS + GNU) et évitent le SIGPIPE de `head` sous pipefail.
mcrs_assert_no_mojang_assets() {
    local dir="${1:?}" count
    [[ -d "$dir" ]] || return 1
    count="$(find "$dir" -mindepth 1 -maxdepth 1 -print 2>/dev/null | wc -l)"
    [[ "$(printf '%s' "$count" | tr -d '[:space:]')" == "0" ]]
}

# Copie assets/ vers <dest>/assets. `with_sounds=0` exclut
# assets/minecraft/sounds (529 Mo, ré-extractibles du .minecraft).
# `include_mojang=0` (option --no-mojang-assets) ne copie AUCUN asset Mojang :
# un dossier assets/ vide est créé (et vérifié vide) pour que les wrappers
# restent valides et que le moteur génère ses textures de secours. Les assets
# doivent alors être extraits de l'installation Minecraft de l'utilisateur
# (licence Mojang).
mcrs_copy_assets() {
    local root="${1:?}" dest="${2:?}" with_sounds="${3:-0}" include_mojang="${4:-1}"
    mkdir -p "$dest" || return 1
    if [[ "$include_mojang" == "0" ]]; then
        # `rm -rf` rend l'appel idempotent même si <dest> est réutilisé.
        rm -rf "$dest/assets" || return 1
        mkdir -p "$dest/assets" || return 1
        mcrs_assert_no_mojang_assets "$dest/assets" || return 1
        return 0
    fi
    [[ -d "$root/assets" ]] || return 1
    rm -rf "$dest/assets" || return 1
    if [[ "$with_sounds" == "1" ]]; then
        cp -a "$root/assets" "$dest/assets" || return 1
    else
        # tar préserve les permissions et évite de copier puis supprimer 529 Mo.
        tar -C "$root" --exclude='assets/minecraft/sounds' -cf - assets |
            tar -C "$dest" -xf - || return 1
    fi
    [[ -d "$dest/assets" ]]
}

# Copie uniquement les données Prismarine lues par le moteur :
#   data/pc/1.20, vanilla, worldgen, loot_tables, advancements.
# Évite d'embarquer les ~436 Mo du dépôt minecraft-data complet (toutes les
# versions Java/Bedrock), dont le jeu ne se sert jamais.
mcrs_copy_game_data() {
    local root="${1:?}" dest="${2:?}"
    local src="$root/minecraft_data_json" rel
    [[ -f "$src/data/pc/1.20/blocks.json" ]] || return 1
    mkdir -p "$dest/data/pc" || return 1
    for rel in data/pc/1.20 vanilla worldgen loot_tables advancements; do
        [[ -e "$src/$rel" ]] || continue
        mkdir -p "$dest/$(dirname "$rel")" || return 1
        cp -a "$src/$rel" "$dest/$(dirname "$rel")/" || return 1
    done
    [[ -f "$dest/data/pc/1.20/blocks.json" ]]
}

# Avertit (sans échouer) si un dossier de données optionnel manque : la CI
# clone parfois un miroir Prismarine sans les extras extraits du client.jar.
mcrs_report_game_data() {
    local dest="${1:?}" rel missing=0
    for rel in vanilla worldgen loot_tables advancements; do
        if [[ ! -e "$dest/$rel" ]]; then
            echo "avertissement : données absentes du paquet : minecraft_data_json/$rel" >&2
            missing=1
        fi
    done
    return "$missing"
}
