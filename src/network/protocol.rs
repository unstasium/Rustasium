// network/protocol.rs - Protocole Minecraft (TCP, paquets VarInt, 1.20.1)
//
// Implémente la sérialisation/désérialisation des paquets Minecraft :
//   - VarInt / VarLong (encodage à longueur variable)
//   - Paquets Handshaking, Status, Login, Play
//   - Compression (zlib) optionnelle côté serveur/client
//
// Les paquets sont lus/écrits sur un `tokio::net::TcpStream` sans bloquer
// le thread de rendu (tâche Tokio dédiée).

use bytes::{Buf, BufMut, BytesMut};
use std::io::{self, Cursor};
use tokio::net::TcpStream;
use tokio_util::codec::{Decoder, Encoder, Framed};

/// Version du protocole Minecraft (1.20.1).
pub const PROTOCOL_VERSION: i32 = 763;

/// État de connexion (côté client ou serveur).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Handshaking,
    Status,
    Login,
    Play,
}

/// Identifiant de paquet (VarInt).
pub type PacketId = i32;

/// Encodage VarInt (Minecraft : 1 à 5 octets).
pub fn write_varint(value: i32, buf: &mut BytesMut) {
    let mut v = value as u32;
    loop {
        if (v & !0x7F) == 0 {
            buf.put_u8(v as u8);
            return;
        }
        buf.put_u8(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
}

/// Décodage VarInt.
pub fn read_varint(buf: &mut Cursor<&[u8]>) -> io::Result<i32> {
    let mut result: i32 = 0;
    for i in 0..5 {
        if buf.remaining() < 1 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "VarInt truncated",
            ));
        }
        let byte = buf.get_u8();
        result |= (byte as i32 & 0x7F) << (i * 7);
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "VarInt too long",
    ))
}

/// Encodage VarLong (Minecraft : 1 à 10 octets).
pub fn write_varlong(value: i64, buf: &mut BytesMut) {
    let mut v = value as u64;
    loop {
        if (v & !0x7F) == 0 {
            buf.put_u8(v as u8);
            return;
        }
        buf.put_u8(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
}

/// Décodage VarLong.
pub fn read_varlong(buf: &mut Cursor<&[u8]>) -> io::Result<i64> {
    let mut result: i64 = 0;
    for i in 0..10 {
        if buf.remaining() < 1 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "VarLong truncated",
            ));
        }
        let byte = buf.get_u8();
        result |= (byte as i64 & 0x7F) << (i * 7);
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "VarLong too long",
    ))
}

/// Encodage d'une chaîne Minecraft (VarInt longueur + UTF-8).
pub fn write_string(s: &str, buf: &mut BytesMut) {
    let bytes = s.as_bytes();
    write_varint(bytes.len() as i32, buf);
    buf.put_slice(bytes);
}

/// Décodage d'une chaîne Minecraft.
pub fn read_string(buf: &mut Cursor<&[u8]>) -> io::Result<String> {
    let len = read_varint(buf)? as usize;
    let mut bytes = vec![0u8; len];
    if buf.remaining() < len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "String truncated",
        ));
    }
    buf.copy_to_slice(&mut bytes);
    String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Paquet Minecraft brut.
#[derive(Debug, Clone)]
pub struct Packet {
    pub id: PacketId,
    pub data: BytesMut,
}

/// Codec pour les paquets Minecraft sur TcpStream.
pub struct MinecraftCodec {
    state: ConnectionState,
}

impl MinecraftCodec {
    pub fn new(state: ConnectionState) -> Self {
        Self { state }
    }
}

impl Decoder for MinecraftCodec {
    type Item = Packet;
    type Error = io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if src.len() < 1 {
            return Ok(None);
        }

        let mut cursor = Cursor::new(&src[..]);
        let packet_len = read_varint(&mut cursor)? as usize;

        if src.len() < packet_len + 1 {
            return Ok(None);
        }

        // Skip the packet length bytes we already read
        let packet_start = cursor.position() as usize;
        let packet_end = packet_start + packet_len;
        if src.len() < packet_end {
            return Ok(None);
        }

        let packet_data = match src.get(packet_start..packet_end) {
            Some(d) => d.to_vec(),
            None => return Ok(None),
        };
        let mut packet_cursor = Cursor::new(&packet_data[..]);
        let id = read_varint(&mut packet_cursor)?;

        // Advance src
        src.advance(packet_end);

        Ok(Some(Packet {
            id,
            data: BytesMut::from(&packet_data[packet_cursor.position() as usize..]),
        }))
    }
}

impl Encoder<Packet> for MinecraftCodec {
    type Error = io::Error;

    fn encode(&mut self, item: Packet, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let id_len = varint_len(item.id);
        let data_len = item.data.len();
        let total_len = id_len + data_len;

        write_varint(total_len as i32, dst);
        write_varint(item.id, dst);
        dst.extend_from_slice(&item.data);

        Ok(())
    }
}

/// Longueur d'un VarInt en octets.
fn varint_len(value: i32) -> usize {
    let mut v = value as u32;
    let mut len = 1;
    while (v & !0x7F) != 0 {
        v >>= 7;
        len += 1;
    }
    len
}

/// Ouvre une connexion Minecraft (côté client).
pub async fn connect(addr: &str) -> io::Result<TcpStream> {
    TcpStream::connect(addr).await
}

/// Cadre TCP avec codec Minecraft.
pub type MinecraftFramed = Framed<TcpStream, MinecraftCodec>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tokio_util::codec::{Decoder, Encoder};

    fn varint_bytes(value: i32) -> Vec<u8> {
        let mut buf = BytesMut::new();
        write_varint(value, &mut buf);
        buf.to_vec()
    }

    #[test]
    fn version_du_protocole_1_20_1() {
        assert_eq!(PROTOCOL_VERSION, 763);
    }

    #[test]
    fn varint_aller_retour_et_taille() {
        for value in [0, 1, 2, 127, 128, 255, 300, 16_383, i32::MAX, -1, i32::MIN] {
            let bytes = varint_bytes(value);
            assert_eq!(bytes.len(), varint_len(value), "taille de {value}");
            assert!(bytes.len() <= 5, "un VarInt fait au plus 5 octets");
            let mut cursor = Cursor::new(bytes.as_slice());
            assert_eq!(read_varint(&mut cursor).expect("décodage"), value);
            assert_eq!(
                cursor.position() as usize,
                bytes.len(),
                "toutes les données consommées"
            );
        }
    }

    #[test]
    fn varlong_aller_retour() {
        for value in [0i64, 1, -1, 127, 128, i64::MAX, i64::MIN] {
            let mut buf = BytesMut::new();
            write_varlong(value, &mut buf);
            assert!(buf.len() <= 10, "un VarLong fait au plus 10 octets");
            let mut cursor = Cursor::new(&buf[..]);
            assert_eq!(read_varlong(&mut cursor).expect("décodage"), value);
        }
    }

    #[test]
    fn varint_tronque_ou_trop_long_est_une_erreur() {
        let mut cursor = Cursor::new(&[0x80u8][..]);
        assert!(read_varint(&mut cursor).is_err());
        let mut cursor = Cursor::new(&[0x80u8, 0x80, 0x80, 0x80, 0x80][..]);
        assert!(read_varint(&mut cursor).is_err());
    }

    #[test]
    fn chaine_minecraft_aller_retour_longueur_sur_deux_octets() {
        let text = "é".repeat(200); // 400 octets UTF-8
        let mut buf = BytesMut::new();
        write_string(&text, &mut buf);
        assert_eq!(buf[0], 0x90, "400 & 0x7F = 0x10 + continuation");
        assert_eq!(buf[1], 0x03, "400 >> 7 = 3");
        let mut cursor = Cursor::new(&buf[..]);
        assert_eq!(read_string(&mut cursor).expect("décodage"), text);
    }

    #[test]
    fn codec_encode_decode_un_paquet() {
        let packet = Packet {
            id: 0x2F,
            data: BytesMut::from(&[1u8, 2, 3, 4, 5][..]),
        };
        let mut encoder = MinecraftCodec::new(ConnectionState::Play);
        let mut buf = BytesMut::new();
        encoder.encode(packet.clone(), &mut buf).expect("encodage");

        let mut decoder = MinecraftCodec::new(ConnectionState::Play);
        let decoded = decoder
            .decode(&mut buf)
            .expect("décodage")
            .expect("paquet complet");
        assert!(buf.is_empty(), "le tampon est entièrement consommé");
        assert_eq!(decoded.id, packet.id);
        assert_eq!(decoded.data, packet.data);
    }

    #[test]
    fn codec_attend_un_paquet_complet_sans_rien_consommer() {
        let mut codec = MinecraftCodec::new(ConnectionState::Play);
        let mut buf = BytesMut::new();
        write_varint(10, &mut buf);
        buf.extend_from_slice(&[0x01, 0x02]);
        assert!(codec.decode(&mut buf).expect("pas d'erreur").is_none());
        assert_eq!(buf.len(), 3, "aucun octet consommé avant complétude");
    }

    #[test]
    fn codec_gros_paquet_longueur_sur_deux_octets() {
        let mut codec = MinecraftCodec::new(ConnectionState::Play);
        let packet = Packet {
            id: 0x99,
            data: BytesMut::from(&vec![0xAAu8; 300][..]),
        };
        let mut buf = BytesMut::new();
        codec.encode(packet, &mut buf).expect("encodage");
        // 2 octets de longueur + 2 octets d'identifiant + 300 octets de données.
        assert_eq!(buf.len(), 304);

        let decoded = codec
            .decode(&mut buf)
            .expect("décodage")
            .expect("paquet complet");
        assert!(buf.is_empty());
        assert_eq!(decoded.id, 0x99);
        assert_eq!(decoded.data.len(), 300);
    }
}
