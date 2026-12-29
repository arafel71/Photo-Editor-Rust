//! Extraction de l'aperçu JPEG intégré aux fichiers Canon CR2.
//!
//! Un CR2 est un TIFF petit-boutiste. Son premier répertoire (IFD0) indique
//! l'emplacement d'un JPEG développé par l'appareil, ainsi que l'orientation.

use std::io::{self, Read, Seek, SeekFrom};

use image::metadata::Orientation;

use crate::DecodeError;

const TAG_STRIP_OFFSET: u16 = 0x0111;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_STRIP_LENGTH: u16 = 0x0117;
const TYPE_SHORT: u16 = 3;

pub struct EmbeddedPreview {
    pub jpeg: Vec<u8>,
    pub orientation: Orientation,
}

/// Ne lit que l'en-tête et l'aperçu, pas les données brutes du capteur.
pub fn read_preview(file: &mut (impl Read + Seek)) -> Result<EmbeddedPreview, DecodeError> {
    let file_length = file.seek(SeekFrom::End(0))?;
    file.rewind()?;

    let header: [u8; 10] = read_array(file)?;
    if &header[..4] != b"II*\0" || &header[8..] != b"CR" {
        return Err(DecodeError::InvalidRaw("en-tête CR2 absent"));
    }
    file.seek(SeekFrom::Start(u32_at(&header, 4).into()))?;

    let (mut offset, mut length) = (None, None);
    let mut orientation = Orientation::NoTransforms;
    let entry_count = u16::from_le_bytes(read_array(file)?);
    for _ in 0..entry_count {
        // Étiquette (2 octets), type (2), nombre de valeurs (4), valeur (4).
        let entry: [u8; 12] = read_array(file)?;
        let value = match u16_at(&entry, 2) {
            TYPE_SHORT => u16_at(&entry, 8).into(),
            _ => u32_at(&entry, 8),
        };
        match u16_at(&entry, 0) {
            TAG_STRIP_OFFSET => offset = Some(u64::from(value)),
            TAG_STRIP_LENGTH => length = Some(u64::from(value)),
            TAG_ORIENTATION => {
                orientation = u8::try_from(value)
                    .ok()
                    .and_then(Orientation::from_exif)
                    .unwrap_or(Orientation::NoTransforms);
            }
            _ => {}
        }
    }

    let (Some(offset), Some(length)) = (offset, length) else {
        return Err(DecodeError::InvalidRaw("aperçu intégré introuvable"));
    };
    // Vérifié avant d'allouer : un fichier abîmé peut annoncer n'importe quoi.
    if offset + length > file_length {
        return Err(DecodeError::InvalidRaw("fichier tronqué"));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut jpeg = vec![0; length as usize];
    file.read_exact(&mut jpeg)?;
    Ok(EmbeddedPreview { jpeg, orientation })
}

fn read_array<const N: usize>(file: &mut impl Read) -> Result<[u8; N], DecodeError> {
    let mut bytes = [0; N];
    file.read_exact(&mut bytes).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => DecodeError::InvalidRaw("fichier tronqué"),
        _ => e.into(),
    })?;
    Ok(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// CR2 minimal : en-tête, IFD0 à l'octet 16, puis l'aperçu.
    fn sample(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let entries: [(u16, u16, u32); 3] = [
            (TAG_STRIP_OFFSET, 4, 16 + 2 + 3 * 12 + 4),
            (TAG_ORIENTATION, TYPE_SHORT, orientation.into()),
            (TAG_STRIP_LENGTH, 4, jpeg.len() as u32),
        ];
        let mut file = b"II*\0\x10\0\0\0CR\x02\0\0\0\0\0".to_vec();
        file.extend((entries.len() as u16).to_le_bytes());
        for (tag, kind, value) in entries {
            file.extend(tag.to_le_bytes());
            file.extend(kind.to_le_bytes());
            file.extend(1u32.to_le_bytes());
            file.extend(value.to_le_bytes());
        }
        file.extend([0; 4]);
        file.extend(jpeg);
        file
    }

    #[test]
    fn extracts_preview_and_orientation() {
        let preview = read_preview(&mut Cursor::new(sample(b"contenu", 8))).unwrap();
        assert_eq!(preview.jpeg, b"contenu");
        assert_eq!(preview.orientation, Orientation::Rotate270);
    }

    #[test]
    fn truncated_file_is_an_error_at_any_length() {
        let file = sample(b"contenu", 1);
        for length in 0..file.len() {
            let result = read_preview(&mut Cursor::new(&file[..length]));
            assert!(
                matches!(result, Err(DecodeError::InvalidRaw(_))),
                "longueur {length}"
            );
        }
    }

    #[test]
    fn rejects_other_files() {
        let result = read_preview(&mut Cursor::new([0xFF; 64]));
        assert!(matches!(result, Err(DecodeError::InvalidRaw(_))));
    }
}
