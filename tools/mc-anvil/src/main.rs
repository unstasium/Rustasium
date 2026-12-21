//! CLI de compatibilité des mondes Minecraft Java 1.20.1.
//!
//! Usage :
//!   mc-anvil info      <monde>
//!   mc-anvil verify    <monde>
//!   mc-anvil roundtrip <monde> <sortie>
//!   mc-anvil patch     <monde> <sortie> <x> <y> <z> <bloc>
//!   mc-anvil block     <monde> <x> <y> <z>
//!   mc-anvil chunk     <monde> <cx> <cz>
//!
//! Aucune commande n'écrit dans le monde source.

use std::process::ExitCode;

use mc_anvil::chunk::{self, Chunk};
use mc_anvil::region::{self, RegionFile};
use mc_anvil::world::World;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        usage();
        return ExitCode::from(2);
    }

    let result: Result<(), String> = match args[1].as_str() {
        "info" => {
            if args.len() < 3 {
                usage();
                return ExitCode::from(2);
            }
            World::open(&args[2]).and_then(|w| w.info())
        }
        "verify" => {
            if args.len() < 3 {
                usage();
                return ExitCode::from(2);
            }
            World::open(&args[2]).and_then(|w| {
                let report = w.verify()?;
                report.print();
                if report.errors.is_empty() {
                    Ok(())
                } else {
                    Err(format!("{} erreur(s) détectée(s)", report.errors.len()))
                }
            })
        }
        "roundtrip" => {
            if args.len() < 4 {
                usage();
                return ExitCode::from(2);
            }
            World::open(&args[2]).and_then(|w| w.roundtrip(&args[3]).map(|_| ()))
        }
        "patch" => {
            if args.len() < 8 {
                usage();
                return ExitCode::from(2);
            }
            parse_coords(&args[4..7]).and_then(|[x, y, z]| {
                World::open(&args[2]).and_then(|w| w.patch(&args[3], x, y, z, &args[7]))
            })
        }
        "block" => {
            if args.len() < 6 {
                usage();
                return ExitCode::from(2);
            }
            parse_coords(&args[3..6]).and_then(|[x, y, z]| {
                let name = World::open(&args[2])?.block(x, y, z)?;
                println!("({x},{y},{z}) = {name}");
                Ok(())
            })
        }
        "chunk" => {
            if args.len() < 5 {
                usage();
                return ExitCode::from(2);
            }
            (|| {
                let cx = parse_i32(&args[3], "cx")?;
                let cz = parse_i32(&args[4], "cz")?;
                chunk_info(&args[2], cx, cz)
            })()
        }
        other => {
            eprintln!("commande inconnue : {other}");
            usage();
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erreur : {e}");
            ExitCode::from(1)
        }
    }
}

fn parse_i32(s: &str, name: &str) -> Result<i32, String> {
    s.parse().map_err(|_| format!("{name} invalide : « {s} »"))
}

fn parse_coords(args: &[String]) -> Result<[i32; 3], String> {
    if args.len() < 3 {
        return Err("coordonnées manquantes".to_string());
    }
    Ok([
        parse_i32(&args[0], "x")?,
        parse_i32(&args[1], "y")?,
        parse_i32(&args[2], "z")?,
    ])
}

fn chunk_info(world_dir: &str, cx: i32, cz: i32) -> Result<(), String> {
    let world = World::open(world_dir)?;
    let path = region::region_path(&world.dir.join("region"), cx, cz);
    let rf = RegionFile::open(&path)?;
    let lx = cx.rem_euclid(32) as usize;
    let lz = cz.rem_euclid(32) as usize;
    let rec = rf
        .read_chunk(lx, lz)?
        .ok_or_else(|| format!("chunk ({cx},{cz}) absent de {}", path.display()))?;
    let chunk = Chunk::new(rec.nbt);

    println!("Chunk           : ({cx},{cz})");
    println!("Statut          : {:?}", chunk.status());
    println!("DataVersion     : {:?}", chunk.data_version());
    println!("Sections        : {}", chunk.sections().len());
    let palettes: Vec<usize> = chunk
        .sections()
        .iter()
        .filter_map(|s| s.get("block_states"))
        .filter_map(|bs| chunk::palette(bs).map(|p| p.len()))
        .collect();
    println!("Tailles palette : {palettes:?}");
    println!("Block entities  : {}", chunk.block_entity_count());
    for be in chunk.block_entities().iter().take(12) {
        println!(
            "  {:?} @ {:?}",
            be.get("id").and_then(|t| t.as_str()),
            (
                be.get("x").and_then(|t| t.as_i32()),
                be.get("y").and_then(|t| t.as_i32()),
                be.get("z").and_then(|t| t.as_i32())
            )
        );
    }
    println!(
        "Ticks           : {} block, {} fluid",
        chunk.block_ticks_count(),
        chunk.fluid_ticks_count()
    );
    let (sky, block) = chunk.light_sections();
    println!("Lumière         : {sky} sections sky, {block} sections block");
    if let Some(hm) = chunk.heightmaps().and_then(|t| t.as_compound()) {
        let keys: Vec<&str> = hm.iter().map(|(k, _)| k.as_str()).collect();
        println!("Heightmaps      : {keys:?}");
    }
    Ok(())
}

fn usage() {
    eprintln!(
        "Usage:
  mc-anvil info      <monde>
  mc-anvil verify    <monde>
  mc-anvil roundtrip <monde> <sortie>
  mc-anvil patch     <monde> <sortie> <x> <y> <z> <bloc>
  mc-anvil block     <monde> <x> <y> <z>
  mc-anvil chunk     <monde> <cx> <cz>"
    );
}
