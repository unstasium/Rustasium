#!/usr/bin/env python3
"""Extrait les assets Minecraft 1.20.1 depuis l'index officiel Mojang.

Depuis 1.19, les sons, les langues et plusieurs ressources (unifont, panoramas
du menu, icônes) ne sont plus dans le client JAR : ils vivent dans les objets
de l'index d'assets. Ce script télécharge donc les objets de l'index et les
copie vers les chemins **exacts** lus par le moteur :

    assets/minecraft/textures/...
    assets/minecraft/models/...
    assets/minecraft/blockstates/...
    assets/minecraft/font/...
    assets/minecraft/texts/...
    assets/minecraft/shaders/...
    assets/minecraft/particles/...
    assets/minecraft/atlases/...
    assets/minecraft/lang/...
    assets/minecraft/sounds/...
    assets/minecraft/sounds.json

Les objets sont mis en cache dans ``assets/objects/<2 premiers hex>/<hash>``
(comme le launcher officiel) et vérifiés par SHA-1 avant copie.

Options :
    --version <v>   version Minecraft (défaut : 1.20.1)
    --no-sounds     n'extrait pas minecraft/sounds/ (529 Mo)
    --force         recopie même si la destination existe déjà à la bonne taille
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import sys
import urllib.request
from pathlib import Path, PurePosixPath
from typing import Dict, Iterable, Optional

ROOT = Path(__file__).resolve().parent.parent
ASSETS_DIR = ROOT / "assets"
OBJECTS_DIR = ASSETS_DIR / "objects"
INDEXES_DIR = ASSETS_DIR / "indexes"

VERSION_MANIFEST_URL = "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json"
CDN = "https://resources.download.minecraft.net"

# Préfixes d'objets copiés vers assets/<clé sans le préfixe « minecraft/ »>.
ASSET_PREFIXES = (
    "minecraft/textures/",
    "minecraft/models/",
    "minecraft/blockstates/",
    "minecraft/font/",
    "minecraft/texts/",
    "minecraft/shaders/",
    "minecraft/particles/",
    "minecraft/atlases/",
    "minecraft/lang/",
    "minecraft/sounds/",
    "minecraft/icons/",
)
ASSET_EXACT = ("minecraft/sounds.json",)


def fetch_json(url: str) -> Dict:
    with urllib.request.urlopen(url, timeout=60) as response:
        return json.load(response)


def download_object(obj_hash: str, size: int, desc: str) -> Optional[Path]:
    """Télécharge un objet dans le cache et vérifie son SHA-1."""
    if len(obj_hash) != 40 or any(c not in "0123456789abcdef" for c in obj_hash.lower()):
        print(f"⚠️ hash invalide pour {desc}, ignoré", file=sys.stderr)
        return None
    obj_hash = obj_hash.lower()
    prefix = obj_hash[:2]
    dest = OBJECTS_DIR / prefix / obj_hash
    if dest.exists() and dest.stat().st_size == size and _sha1(dest) == obj_hash.lower():
        return dest

    dest.parent.mkdir(parents=True, exist_ok=True)
    url = f"{CDN}/{prefix}/{obj_hash}"
    tmp = dest.with_suffix(dest.suffix + ".part")
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, timeout=120) as response, tmp.open("wb") as out:
                shutil.copyfileobj(response, out, length=1024 * 1024)
            if tmp.stat().st_size != size:
                raise IOError(f"taille {tmp.stat().st_size} != {size}")
            if _sha1(tmp) != obj_hash.lower():
                raise IOError("SHA-1 invalide")
            tmp.replace(dest)
            return dest
        except Exception as exc:  # noqa: BLE001
            tmp.unlink(missing_ok=True)
            if attempt == 2:
                print(f"❌ {desc} : {exc}", file=sys.stderr)
                return None
    return None


def _sha1(path: Path) -> str:
    digest = hashlib.sha1()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def safe_relative(name: str) -> Optional[PurePosixPath]:
    """Refuse les clés absolues ou contenant ``..`` (traversée)."""
    rel = PurePosixPath(name)
    if rel.is_absolute() or not rel.parts:
        return None
    if any(part in ("..", "") for part in rel.parts):
        return None
    return rel


def selected(name: str, include_sounds: bool) -> bool:
    if name in ASSET_EXACT:
        return True
    if not any(name.startswith(prefix) for prefix in ASSET_PREFIXES):
        return False
    if not include_sounds and name.startswith("minecraft/sounds/"):
        return False
    return True


def get_version(version_id: str) -> Dict:
    manifest = fetch_json(VERSION_MANIFEST_URL)
    for version in manifest.get("versions", []):
        if version.get("id") == version_id:
            return version
    raise RuntimeError(f"version introuvable dans le manifeste : {version_id}")


def get_index(version: Dict, version_id: str) -> Dict:
    version_url = version["url"]
    metadata = fetch_json(version_url)
    index = metadata.get("assetIndex")
    if not index or "url" not in index:
        raise RuntimeError("assetIndex absent du manifeste de version")
    index_data = fetch_json(index["url"])
    INDEXES_DIR.mkdir(parents=True, exist_ok=True)
    for filename in {f"{version_id}.json", f"{index.get('id', version_id)}.json"}:
        (INDEXES_DIR / filename).write_text(
            json.dumps(index_data, separators=(",", ":")), encoding="utf-8"
        )
    return index_data


def copy_object(source: Path, name: str, size: int, force: bool) -> bool:
    rel = safe_relative(name)
    if rel is None or rel.parts[0] != "minecraft":
        print(f"⚠️ chemin d'asset refusé : {name}", file=sys.stderr)
        return False
    dest = ASSETS_DIR.joinpath(*rel.parts)
    if not force and dest.exists() and dest.stat().st_size == size:
        return False
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, dest)
    return True


def generate_atlas_manifest(textures_dir: Path, output: Path) -> None:
    manifest = {"version": "1.20.1", "atlas_size": 1024, "textures": {}}
    for category in ("block", "item", "gui"):
        cat_dir = textures_dir / category
        if not cat_dir.exists():
            continue
        for texture in cat_dir.rglob("*.png"):
            rel = texture.relative_to(textures_dir)
            manifest["textures"][str(rel).replace(".png", "")] = {
                "path": str(rel),
                "category": category,
            }
    output.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"📋 Manifeste d'atlas : {len(manifest['textures'])} textures")


def main(argv: Optional[Iterable[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", default="1.20.1", help="version Minecraft")
    parser.add_argument(
        "--no-sounds", action="store_true", help="ne pas extraire minecraft/sounds/"
    )
    parser.add_argument(
        "--force", action="store_true", help="recopier les fichiers déjà présents"
    )
    args = parser.parse_args(argv)

    include_sounds = not args.no_sounds
    print(f"🚀 Assets Minecraft {args.version}")
    print("=" * 50)

    try:
        version = get_version(args.version)
        index = get_index(version, args.version)
    except Exception as exc:  # noqa: BLE001
        print(f"❌ Manifeste/index Mojang indisponible : {exc}", file=sys.stderr)
        return 1

    objects = index.get("objects", {})
    wanted = {name: obj for name, obj in objects.items() if selected(name, include_sounds)}
    print(f"📦 {len(wanted)} objets à extraire ({len(objects)} dans l'index)")

    downloaded = copied = 0
    for position, (name, obj) in enumerate(wanted.items(), 1):
        obj_hash = obj.get("hash")
        size = obj.get("size")
        if not obj_hash or not isinstance(size, int):
            continue
        source = download_object(obj_hash, size, name)
        if source is None:
            continue
        downloaded += 1
        if copy_object(source, name, size, args.force):
            copied += 1
        if position % 500 == 0:
            print(f"  {position}/{len(wanted)} traités", flush=True)

    print(f"✅ {copied} fichier(s) copié(s), {downloaded} objet(s) en cache")
    textures = ASSETS_DIR / "minecraft" / "textures"
    if textures.exists():
        generate_atlas_manifest(textures, ASSETS_DIR / "minecraft" / "atlas_manifest.json")
    print(f"   Textures : {textures}")
    print(f"   Sons     : {ASSETS_DIR / 'minecraft' / 'sounds'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
