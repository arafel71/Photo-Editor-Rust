use std::path::Path;

/// Famille de fichier, déduite de l'extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoFormat {
    /// JPEG, PNG ou TIFF : décodable dès maintenant.
    Standard,
    /// Brut Canon : affiché grâce à son aperçu JPEG intégré.
    Cr2,
    /// Autre fichier brut : catalogué, mais pas encore affichable.
    Raw,
}

impl PhotoFormat {
    /// Renvoie `None` si le fichier n'est pas une photo prise en charge.
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "jpg" | "jpeg" | "png" | "tif" | "tiff" => Some(Self::Standard),
            "cr2" => Some(Self::Cr2),
            "cr3" | "nef" | "arw" | "raf" | "orf" | "rw2" | "dng" => Some(Self::Raw),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats_ignoring_case() {
        let format = |name: &str| PhotoFormat::from_path(Path::new(name));
        assert_eq!(format("1A4A5620.CR2"), Some(PhotoFormat::Cr2));
        assert_eq!(format("a.nef"), Some(PhotoFormat::Raw));
        assert_eq!(format("a.JPeG"), Some(PhotoFormat::Standard));
        assert_eq!(format("notes.txt"), None);
        assert_eq!(format("sans_extension"), None);
    }
}
