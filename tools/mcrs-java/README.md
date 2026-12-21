# mcrs-java

Standalone CLI for importing and exporting **Minecraft Java 1.20.1** worlds
(`DataVersion 3465`). It has no UI and does not link the game crates.

> **This CLI is the supported path for Java world import/export.** The in-game
> world-selection UI is intentionally kept 1:1 Vanilla and does not expose
> Rust-specific import/export controls.

## Build

```bash
cd tools/mcrs-java
cargo build
cargo test
```

The crate is a standalone workspace. It reuses `tools/mc-anvil` through a path
dependency (`../mc-anvil`) and the `zip` crate. `cargo build --offline` works
when those dependencies are already in the local Cargo cache.

## Usage

```bash
mcrs-java info <world-dir>

mcrs-java import <src-dir|src.zip> [--saves <dir>]

mcrs-java export <world-dir> <dest-dir>

mcrs-java --help
mcrs-java --version
```

### `info`

Reads `level.dat` through `mc-anvil` and prints the world name, `DataVersion`,
seed, game mode, declared dimensions and the region folders present. A missing
or unreadable `level.dat`, or any `DataVersion` other than `3465`, produces a
clear error and a nonzero exit code.

### `import`

```bash
# Directory → ./saves/<LevelName>
mcrs-java import /path/to/MyWorld

# ZIP → ./saves/<LevelName>
mcrs-java import /path/to/MyWorld.zip

# Custom saves directory
mcrs-java import /path/to/MyWorld.zip --saves ~/.minecraft/saves
```

* Accepts a world directory or a ZIP archive. A ZIP may contain a single
  wrapping root folder (`MyWorld/level.dat`); that folder is stripped.
* The destination is `<saves>/<LevelName>`. If it already exists, the CLI uses
  `<LevelName> (1)`, `<LevelName> (2)`, … and never overwrites.
* `session.lock` is skipped. All copied files/directories are made writable, so
  a read-only corpus can be imported safely.
* The source is only ever read; it is never modified.

### `export`

```bash
mcrs-java export /path/to/MyWorld ./exports
# → ./exports/MyWorld_rustexport
```

The world is copied to `dest-dir/<LevelName>_rustexport`. On collision the CLI
uses `_rustexport_1`, `_rustexport_2`, … and never overwrites an existing
directory. `session.lock` is skipped and the destination files are made
writable.

## Safety rules

* A readable `level.dat` with `DataVersion 3465` is required before any copy.
* Symlinks are refused everywhere (source tree and ZIP entries).
* ZIP entries with absolute paths, `..`, Windows drive letters or alternate
  data streams are rejected before the destination is created.
* `session.lock` is never copied.
* Destination names come from `LevelName`, sanitized to one portable path
  component (separators, control characters and Windows-reserved names).
* Existing destinations are never overwritten; imports/exports use fresh
  unique directories.
* Import/export refuse a destination located inside the source world.
* A partially copied destination is removed on error.

## Limitations

* Export is a **filesystem copy** of the world as it exists on disk. It does not
  serialize in-memory game state or apply edits that only exist in a running
  game process.
* Only Java worlds with `DataVersion 3465` (1.20.1) are accepted.
* The CLI does not convert Bedrock worlds or upgrade/downgrade world versions.
