#!/usr/bin/env python3
"""Télécharge les SONS 1.20.1 depuis l'index d'assets Mojang (les .ogg ne sont
pas dans le client.jar depuis 1.19) vers assets/minecraft/sounds/..."""
import json
import os
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor

VERSION_URL = "https://piston-meta.mojang.com/v1/packages/a5cf661d31d9dfcd3d1645be80f43954f63f63b0/1.20.1.json"
CDN = "https://resources.download.minecraft.net"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEST = os.path.join(ROOT, "assets")


def fetch_json(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return json.load(r)


def download(obj_name, obj):
    dest = os.path.join(DEST, obj_name)
    if os.path.exists(dest) and os.path.getsize(dest) == obj["size"]:
        return 0
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    h = obj["hash"]
    url = f"{CDN}/{h[:2]}/{h}"
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, timeout=120) as r, open(dest, "wb") as f:
                f.write(r.read())
            if os.path.getsize(dest) != obj["size"]:
                raise IOError(f"taille {obj_name}")
            return 1
        except Exception as e:  # noqa: BLE001
            if attempt == 2:
                print(f"ECHEC {obj_name}: {e}", file=sys.stderr)
                return 0
    return 0


def count_ogg(base):
    n = 0
    for dirpath, _, files in os.walk(base):
        n += sum(1 for f in files if f.endswith(".ogg"))
    return n


def main():
    version = fetch_json(VERSION_URL)
    index = fetch_json(version["assetIndex"]["url"])
    sounds = {
        k: v
        for k, v in index["objects"].items()
        if k.startswith("minecraft/sounds/") or k == "minecraft/sounds.json"
    }
    total = len(sounds)
    print(f"{total} objets audio à télécharger…", flush=True)
    done = 0
    with ThreadPoolExecutor(max_workers=16) as ex:
        for n, ok in enumerate(ex.map(lambda kv: download(*kv), sounds.items()), 1):
            done += ok
            if n % 200 == 0:
                print(f"  {n}/{total}", flush=True)
    ogg = count_ogg(os.path.join(DEST, "minecraft", "sounds"))
    print(f"Terminé : {done} téléchargés, {ogg} .ogg sous assets/minecraft/sounds", flush=True)


if __name__ == "__main__":
    main()
