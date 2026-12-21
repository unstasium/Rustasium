//! Format de région Anvil (`.mca`) — lecture et écriture.
//!
//! Structure : en-tête de 8 Kio (1024 entrées de localisation + 1024
//! timestamps), puis des chunks compressés alignés sur 4 Kio.
//!
//! L'écriture reconstruit la région entière (offsets recalculés, secteurs
//! inutilisés supprimés). C'est volontairement simple et sûr pour un outil de
//! conversion ; le moteur pourra plus tard écrire uniquement les chunks sales.

use std::fs;
use std::path::{Path, PathBuf};

use flate2::read::{GzDecoder, ZlibDecoder};
use std::io::Read;

use crate::nbt;

pub const SECTOR: usize = 4096;
pub const HEADER_SECTORS: usize = 2;
const MAX_SECTORS_PER_CHUNK: usize = 255;

/// Une entrée lue d'une région.
#[derive(Clone, Debug)]
pub struct ChunkRecord {
    pub local_x: usize,
    pub local_z: usize,
    pub timestamp: u32,
    pub nbt: nbt::Root,
}

pub struct RegionFile {
    pub path: PathBuf,
    data: Vec<u8>,
}

impl RegionFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        let data = fs::read(&path).map_err(|e| format!("région {} : {e}", path.display()))?;
        if data.len() < SECTOR * HEADER_SECTORS {
            return Err(format!(
                "région {} : fichier trop court ({} octets)",
                path.display(),
                data.len()
            ));
        }
        Ok(Self { path, data })
    }

    pub fn region_coords(&self) -> Option<(i32, i32)> {
        parse_region_name(&self.path)
    }

    /// Nombre d'entrées non vides dans l'en-tête.
    pub fn chunk_count(&self) -> usize {
        (0..1024).filter(|&i| self.data[i * 4 + 3] != 0).count()
    }

    pub fn timestamp(&self, local_x: usize, local_z: usize) -> u32 {
        let idx = local_z * 32 + local_x;
        let p = SECTOR + idx * 4;
        u32::from_be_bytes([
            self.data[p],
            self.data[p + 1],
            self.data[p + 2],
            self.data[p + 3],
        ])
    }

    /// Lit et décompresse un chunk. Retourne `None` si l'entrée est vide.
    pub fn read_raw(&self, local_x: usize, local_z: usize) -> Result<Option<Vec<u8>>, String> {
        let idx = local_z * 32 + local_x;
        let hp = idx * 4;
        let offset = ((self.data[hp] as usize) << 16)
            | ((self.data[hp + 1] as usize) << 8)
            | self.data[hp + 2] as usize;
        let sectors = self.data[hp + 3] as usize;
        if offset == 0 || sectors == 0 {
            return Ok(None);
        }
        if offset < HEADER_SECTORS {
            return Err(format!(
                "région {} chunk {local_x},{local_z} : offset invalide {offset}",
                self.path.display()
            ));
        }
        let start = offset * SECTOR;
        if start + 5 > self.data.len() {
            return Err(format!(
                "région {} chunk {local_x},{local_z} : offset {offset} hors fichier",
                self.path.display()
            ));
        }
        let raw_len = u32::from_be_bytes([
            self.data[start],
            self.data[start + 1],
            self.data[start + 2],
            self.data[start + 3],
        ]);
        let external = raw_len & 0x8000_0000 != 0;
        let len = (raw_len & 0x7fff_ffff) as usize;
        if external {
            let ext = self.external_path(local_x, local_z);
            let bytes =
                fs::read(&ext).map_err(|e| format!("chunk externe {} : {e}", ext.display()))?;
            return decompress(&bytes, 2).map(Some);
        }
        if len == 0 {
            return Ok(None);
        }
        let comp = self.data[start + 4];
        let end = start + 4 + len;
        if end > self.data.len() {
            return Err(format!(
                "région {} chunk {local_x},{local_z} : payload tronqué",
                self.path.display()
            ));
        }
        decompress(&self.data[start + 5..end], comp).map(Some)
    }

    pub fn read_chunk(
        &self,
        local_x: usize,
        local_z: usize,
    ) -> Result<Option<ChunkRecord>, String> {
        let Some(raw) = self.read_raw(local_x, local_z)? else {
            return Ok(None);
        };
        let nbt = nbt::parse(&raw).map_err(|e| {
            format!(
                "région {} chunk {local_x},{local_z} : {e}",
                self.path.display()
            )
        })?;
        Ok(Some(ChunkRecord {
            local_x,
            local_z,
            timestamp: self.timestamp(local_x, local_z),
            nbt,
        }))
    }

    pub fn read_all(&self) -> Result<Vec<ChunkRecord>, String> {
        let mut out = Vec::new();
        for lz in 0..32 {
            for lx in 0..32 {
                if let Some(rec) = self.read_chunk(lx, lz)? {
                    out.push(rec);
                }
            }
        }
        Ok(out)
    }

    fn external_path(&self, local_x: usize, local_z: usize) -> PathBuf {
        let stem = self
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "region".to_string());
        self.path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(stem)
            .join(format!("c.{local_x}.{local_z}.mcc"))
    }
}

fn decompress(bytes: &[u8], comp: u8) -> Result<Vec<u8>, String> {
    match comp {
        1 => {
            let mut out = Vec::new();
            GzDecoder::new(bytes)
                .read_to_end(&mut out)
                .map_err(|e| format!("gzip : {e}"))?;
            Ok(out)
        }
        2 => {
            let mut out = Vec::new();
            ZlibDecoder::new(bytes)
                .read_to_end(&mut out)
                .map_err(|e| format!("zlib : {e}"))?;
            Ok(out)
        }
        3 => Ok(bytes.to_vec()),
        other => Err(format!("compression inconnue : {other}")),
    }
}

/// Encode une région complète en mémoire (reconstruite, offsets recalculés).
///
/// Aucun fichier n'est touché : l'appelant peut valider/mettre en attente les
/// octets avant un commit transactionnel. `path` ne sert qu'aux messages
/// d'erreur et à la limite de taille des chunks.
pub fn encode_region(path: impl AsRef<Path>, records: &[ChunkRecord]) -> Result<Vec<u8>, String> {
    let path = path.as_ref();
    let mut header = vec![0u8; SECTOR * HEADER_SECTORS];
    let mut body: Vec<u8> = Vec::new();
    let mut next_sector = HEADER_SECTORS;

    let mut sorted: Vec<&ChunkRecord> = records.iter().collect();
    sorted.sort_by_key(|r| (r.local_z, r.local_x));

    for rec in sorted {
        if rec.local_x >= 32 || rec.local_z >= 32 {
            return Err(format!(
                "chunk local hors région : {},{},{}",
                rec.local_x,
                rec.local_z,
                path.display()
            ));
        }
        let compressed = nbt::write_zlib(&rec.nbt)?;
        let payload_len = 1 + compressed.len();
        let total = 4 + payload_len;
        let sectors = (total + SECTOR - 1) / SECTOR;
        if sectors > MAX_SECTORS_PER_CHUNK {
            return Err(format!(
                "chunk {},{},{} : {} secteurs (max {}) — chunk externe non écrit",
                rec.local_x,
                rec.local_z,
                path.display(),
                sectors,
                MAX_SECTORS_PER_CHUNK
            ));
        }
        if next_sector + sectors > 0xFF_FFFF {
            return Err(format!(
                "région {} : dépassement de l'offset 24 bits",
                path.display()
            ));
        }
        let idx = rec.local_z * 32 + rec.local_x;
        let hp = idx * 4;
        header[hp] = ((next_sector >> 16) & 0xFF) as u8;
        header[hp + 1] = ((next_sector >> 8) & 0xFF) as u8;
        header[hp + 2] = (next_sector & 0xFF) as u8;
        header[hp + 3] = sectors as u8;

        let tp = SECTOR + idx * 4;
        header[tp..tp + 4].copy_from_slice(&rec.timestamp.to_be_bytes());

        body.extend_from_slice(&(payload_len as u32).to_be_bytes());
        body.push(2); // zlib
        body.extend_from_slice(&compressed);
        body.resize(body.len() + (sectors * SECTOR - total), 0);

        next_sector += sectors;
    }

    let mut out = header;
    out.extend_from_slice(&body);
    Ok(out)
}

/// Écrit une région complète (reconstruite, offsets recalculés).
pub fn write_region(path: impl AsRef<Path>, records: &[ChunkRecord]) -> Result<(), String> {
    let path = path.as_ref();
    let out = encode_region(path, records)?;

    let tmp = path.with_extension("mca.tmp");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{} : {e}", parent.display()))?;
    }
    fs::write(&tmp, &out).map_err(|e| format!("écriture {} : {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("renommage {} : {e}", path.display()))?;
    Ok(())
}

/// `r.<x>.<z>.mca` → `(x, z)`.
pub fn parse_region_name(path: &Path) -> Option<(i32, i32)> {
    let name = path.file_name()?.to_str()?;
    let rest = name.strip_prefix("r.")?.strip_suffix(".mca")?;
    let (x, z) = rest.split_once('.')?;
    Some((x.parse().ok()?, z.parse().ok()?))
}

/// Chemin de la région contenant un chunk global.
pub fn region_path(dir: &Path, chunk_x: i32, chunk_z: i32) -> PathBuf {
    let rx = chunk_x.div_euclid(32);
    let rz = chunk_z.div_euclid(32);
    dir.join(format!("r.{rx}.{rz}.mca"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_chunk(x: i32, z: i32, marker: i32) -> nbt::Root {
        nbt::Root::new(nbt::Tag::Compound(vec![
            ("xPos".to_string(), nbt::Tag::Int(x)),
            ("zPos".to_string(), nbt::Tag::Int(z)),
            ("DataVersion".to_string(), nbt::Tag::Int(3465)),
            ("marker".to_string(), nbt::Tag::Int(marker)),
            (
                "sections".to_string(),
                nbt::Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
        ]))
    }

    #[test]
    fn region_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.0.0.mca");

        let records = vec![
            ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 111,
                nbt: sample_chunk(0, 0, 42),
            },
            ChunkRecord {
                local_x: 31,
                local_z: 31,
                timestamp: 222,
                nbt: sample_chunk(31, 31, 7),
            },
        ];
        write_region(&path, &records).unwrap();
        assert_eq!(
            encode_region(&path, &records).unwrap(),
            fs::read(&path).unwrap(),
            "encode_region doit produire exactement les octets écrits"
        );

        let rf = RegionFile::open(&path).unwrap();
        assert_eq!(rf.chunk_count(), 2);
        let back = rf.read_all().unwrap();
        assert_eq!(back.len(), 2);
        let a = back
            .iter()
            .find(|r| r.local_x == 0 && r.local_z == 0)
            .unwrap();
        assert_eq!(a.timestamp, 111);
        assert_eq!(a.nbt, records[0].nbt);
        let b = back
            .iter()
            .find(|r| r.local_x == 31 && r.local_z == 31)
            .unwrap();
        assert_eq!(b.timestamp, 222);
        assert_eq!(b.nbt, records[1].nbt);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn region_name_parsing() {
        assert_eq!(
            parse_region_name(Path::new("/x/r.-2.13.mca")),
            Some((-2, 13))
        );
        assert_eq!(parse_region_name(Path::new("/x/r.0.0.mcc")), None);
    }
}
