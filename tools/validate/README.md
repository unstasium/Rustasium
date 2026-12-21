# Vanilla 1.20.1 server validation harness

`tools/validate/` contains a small, reusable harness that proves an exported
Java world **opens in a real Vanilla 1.20.1 server** and that selected blocks
are where they are expected to be.

It is intentionally independent of the game crate: it only reads a world
directory, copies it to a temporary server directory, and talks to the Vanilla
server console. The source world is never modified.

## Contents

| File | Purpose |
| --- | --- |
| `validate_world.sh` | Copy a world, start a Vanilla server, run probes, save, stop. |
| `probes_chunk_0_0.txt` | Real sample probes from the Java corpus, chunk (0,0). |
| `smoke_export.sh` | Run `mcrs-java export` (if built), then validate the result. |
| `README.md` | This file. |

## Prerequisites

* **Java 17** (required by the Vanilla 1.20.1 server).
* A **Vanilla Minecraft 1.20.1 server jar** (`server.jar`). The harness does
  not download anything and does not bundle the jar.
* Bash 4+ on Linux/macOS. Windows users should run it from WSL/Git Bash.
* Optional: `python3` or `jq` for JSON probe files.

The server jar is searched in this order:

1. `--server-jar <file>`
2. `--server <dir>` → `<dir>/server.jar`, `<dir>/runserver/server.jar`, or
   `<dir>/run/server.jar` (a direct `.jar` path is also accepted)
3. `$MCRS_SERVER_JAR`
4. `$MCRS_SERVER_DIR` (same lookup as `--server`)
5. `./server.jar`, `<repo>/server.jar`,
   `<repo>/mcp_reborn/runserver/server.jar`,
   `<repo>/mcp_reborn/run/server.jar`, `tools/validate/server.jar`

If no jar is found, the script prints a `SKIP` message and exits `0` (so a
checkout without a local server jar does not fail CI). Use
`--require-server` to turn a missing jar into exit code `4`.

## Usage

```bash
# Open-only validation: does the server load every chunk without errors?
tools/validate/validate_world.sh path/to/World --server ~/mc-server

# With block probes
tools/validate/validate_world.sh path/to/World \
    --server ~/mc-server \
    --probes tools/validate/probes_chunk_0_0.txt

# Explicit jar path
tools/validate/validate_world.sh path/to/World \
    --server-jar ~/mc-server/server.jar \
    --probes ./my_probes.txt

# JSON probes, keep the temporary server dir on failure/success
tools/validate/validate_world.sh path/to/World \
    --server ~/mc-server --probes ./my_probes.json --keep
```

`validate_world.sh` works from any current directory. Paths are resolved
relative to the caller's working directory.

### Options

| Option | Meaning |
| --- | --- |
| `--server <dir\|jar>` | Server directory containing `server.jar`, or a jar path. |
| `--server-jar <jar>` | Explicit `server.jar` path. |
| `--probes <file>` | Text or JSON probe file. If omitted, only the world open is checked. |
| `--no-probes` | Explicit open-only validation. Cannot be combined with `--probes`. |
| `--require-server` | Exit `4` instead of skipping when prerequisites are missing. |
| `--keep` | Keep the temporary server directory and print its path. |
| `--java <path>` | Java executable (default `$MCRS_JAVA`, then `java`). |
| `--timeout <seconds>` | Startup timeout (default `$MCRS_START_TIMEOUT` or 180). |
| `-h`, `--help` | Help. |

Useful environment variables: `MCRS_SERVER_JAR`, `MCRS_SERVER_DIR`,
`MCRS_JAVA`, `MCRS_START_TIMEOUT`, `MCRS_PROBE_TIMEOUT` (default 120),
`MCRS_STOP_TIMEOUT` (default 120).

### What the script does

1. Checks `<world-dir>/level.dat`.
2. Copies the world into a fresh `mktemp` directory. Symlinks are dereferenced
   while copying, so a server write can never escape back into the source.
3. Removes `session.lock` from the copy, makes copied files writable, and
   writes `eula.txt` (`eula=true`) and `server.properties` with:

   ```properties
   level-name=world
   online-mode=false
   max-tick-time=-1
   enable-command-block=false
   sync-chunk-writes=true
   ```

   It also binds an ephemeral port (`server-port=0`) to avoid conflicts with a
   server that is already running.
4. Starts `java -Xmx2G -jar server.jar nogui` from the temporary directory.
5. Waits for `Done (` (up to the startup timeout).
6. Sends console commands through stdin:
   `gamerule doDaylightCycle false`, `gamerule doWeatherCycle false`,
   `forceload remove all`, one `forceload add` per probe chunk, the probes,
   a completion sentinel, `save-all flush`, a save sentinel, and `stop`.
7. Verifies the responses, checks for chunk-load errors, waits for the server
   to exit, deletes the temporary directory, and returns a clear exit code.

On failure the last 80 lines of the server log are printed. With `--keep` the
full temporary server directory stays available for inspection.

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success, or skipped because no server jar/Java was available. |
| `1` | World or probe validation failure. |
| `2` | Usage or configuration error (bad path, bad probe file, etc.). |
| `3` | Server lifecycle failure (startup, probe, save, or stop timeout/crash). |
| `4` | Missing prerequisite while `--require-server` was set. |

## Probe formats

### Text

One probe per line. Blank lines and lines starting with `#` are ignored.
Inline trailing comments (`... minecraft:tuff # deep layer`) are also allowed.

```text
x y z minecraft:block
```

Coordinates are block coordinates in the **overworld**. `y` must be in
`-64..319`. Block states are supported; NBT/block-entity data is not:

```text
10 64 -3 minecraft:oak_log[axis=y]
```

Bare ids are accepted and get the `minecraft:` namespace added:

```text
13 -62 0 tuff
```

### JSON

A top-level array, or an object with a `"probes"` array. `"block"` is required;
`"id"`/`"name"` are accepted as aliases. Coordinates must be JSON integers.

```json
[
  {"x": 13, "y": -62, "z": 0, "block": "minecraft:tuff"},
  {"x": 11, "y": 3, "z": 4, "block": "minecraft:diorite"}
]
```

or:

```json
{
  "probes": [
    {"x": 6, "y": -1, "z": 6, "block": "minecraft:granite"}
  ]
}
```

JSON parsing uses `python3` if available, otherwise `jq`.

### Probe semantics

For each normalized probe, the harness sends:

```text
execute if block <x> <y> <z> <block> run say OK <block> probe=<n>
```

* Each probe gets a unique numeric `probe=<n>` marker.
* After all probes, a sentinel `say __MCRS_PROBES_DONE__` is sent. The harness
  waits for it before checking results, so the server has processed every
  probe in order.
* A probe passes only if its exact marker appears **exactly once** in the
  server log. Missing responses, duplicate responses, or a log containing
  `Test failed` fail the run.
* Probe chunks are force-loaded first, so probes outside the spawn area work
  (up to Vanilla's 256-chunk `forceload` limit).
* Block entities and NBT are not compared. Use `minecraft:block[state=value]`
  to check block states.

## Example: corpus chunk (0,0)

`probes_chunk_0_0.txt` contains coordinates read directly from
`test_worlds/Minecraft_Rust/region/r.0.0.mca` (`DataVersion 3465`):

| Coordinate | Block |
| --- | --- |
| `13 -62 0` | `minecraft:tuff` |
| `6 -1 6` | `minecraft:granite` |
| `11 3 4` | `minecraft:diorite` |
| `10 5 15` | `minecraft:andesite` |
| `9 -63 0` | `minecraft:deepslate` |
| `0 38 0` | `minecraft:stone` |

> The illustrative guess “tuff at `(0,38,0)`” does **not** match this corpus.
> `(0,38,0)` is stone; tuff is at `(13,-62,0)`.

Typical run:

```bash
tools/validate/validate_world.sh test_worlds/Minecraft_Rust \
    --server ~/mc-server \
    --probes tools/validate/probes_chunk_0_0.txt
```

Expected final line:

```text
OK: world opened and 6/6 probes matched
```

## Validating an in-place saved world

The game stores Java-format worlds under `saves/<name>` when they were imported
or saved in place. Validate one directly:

```bash
# Quit the world in-game first: the harness copies the files on disk and must
# not race a running game writing the same region files.
tools/validate/validate_world.sh saves/MyWorld \
    --server ~/mc-server \
    --probes tools/validate/probes_chunk_0_0.txt
```

The harness never writes to `saves/MyWorld`, so this is safe even if the save
is read-only. `session.lock` is omitted from the copy.

The game's native `.json` save format (`level.json`, `states.json`, …) is not
a Java world. Export it first:

```bash
tools/mcrs-java/target/release/mcrs-java export saves/MyWorld /tmp/exports
tools/validate/validate_world.sh /tmp/exports/MyWorld_rustexport \
    --server ~/mc-server --probes ./my_probes.txt
```

Or use the smoke script below, which does both steps.

## Smoke export script

`smoke_export.sh` exports a world with `mcrs-java` into a temporary directory,
then calls `validate_world.sh` on the exported copy. It never writes to the
source world.

```bash
# Build mcrs-java on demand (release, offline), then export + validate.
tools/validate/smoke_export.sh test_worlds/Minecraft_Rust \
    --build \
    --server ~/mc-server \
    --probes tools/validate/probes_chunk_0_0.txt

# If mcrs-java is already built, omit --build.
tools/validate/smoke_export.sh saves/MyWorld \
    --server ~/mc-server --no-probes
```

All options except `--build` are forwarded to `validate_world.sh`. If
`mcrs-java` is not built and `--build` was not given, the script prints a
`SKIP` message and exits `0`. Set `MCRS_JAVA_CLI` to use a specific binary.

## Limitations

* **Vanilla 1.20.1 only.** The server jar must be the 1.20.1 server; the world
  must have `DataVersion 3465`.
* **Overworld only.** Probes have no dimension field; they are executed in the
  overworld. Nether/End regions are still loaded as part of the world open
  check if the server touches them, but probes do not target them.
* **Block IDs and block states only.** NBT, block entities, entities, light,
  biomes, and heightmaps are not compared. A wrong chest inventory or a wrong
  biome will not be caught.
* **Console parsing.** Success is detected from the English Vanilla console
  messages `Done (`, the per-probe `OK ... probe=N` lines, and
  `__MCRS_PROBES_DONE__`/`__MCRS_SAVE_DONE__` sentinels. A heavily modified
  server jar that changes those messages is out of scope.
* **Force-load limit.** Vanilla allows at most 256 force-loaded chunks per
  dimension; the harness rejects probe sets crossing more than 256 chunks.
* **Copy cost.** The whole world is copied to the temp directory. Very large
  worlds need enough free space and time; `--server` does not avoid the copy.
* **No network.** The harness neither downloads the server jar nor starts an
  online-mode server. `online-mode=false` is set, and the server binds an
  ephemeral port.
* **No concurrent game writes.** For an in-place `saves/<name>` world, quit the
  world first. The copy is a point-in-time filesystem copy.
* **Server jar not bundled.** The repository deliberately does not include
  Mojang's server jar.
