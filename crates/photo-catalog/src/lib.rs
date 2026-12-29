//! Catalogue en mémoire. Les photos sont référencées à leur emplacement
//! d'origine ; les fichiers ne sont jamais déplacés ni modifiés.

use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

use photo_core::{DevelopSettings, PhotoFormat};

/// Position de la photo dans le catalogue (stable : rien n'est supprimé).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhotoId(usize);

#[derive(Clone, Debug)]
pub struct Photo {
    pub path: PathBuf,
    pub settings: DevelopSettings,
}

impl Photo {
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Default)]
pub struct Catalog {
    photos: Vec<Photo>,
    known_paths: HashSet<PathBuf>,
}

impl Catalog {
    /// Ajoute les photos absentes du catalogue et renvoie leur nombre.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let before = self.photos.len();
        for path in paths {
            if self.known_paths.insert(path.clone()) {
                self.photos.push(Photo {
                    path,
                    settings: DevelopSettings::default(),
                });
            }
        }
        self.photos.len() - before
    }

    pub fn len(&self) -> usize {
        self.photos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.photos.is_empty()
    }

    pub fn id_at(&self, index: usize) -> Option<PhotoId> {
        (index < self.photos.len()).then_some(PhotoId(index))
    }

    pub fn photo(&self, id: PhotoId) -> &Photo {
        &self.photos[id.0]
    }

    pub fn photo_mut(&mut self, id: PhotoId) -> &mut Photo {
        &mut self.photos[id.0]
    }
}

/// Résultat du parcours d'un dossier.
#[derive(Debug, Default)]
pub struct ScanResult {
    /// Photos trouvées, triées par chemin.
    pub photos: Vec<PathBuf>,
    /// Sous-dossiers ou entrées illisibles, ignorés.
    pub skipped: usize,
}

/// Cherche les photos d'un dossier et de ses sous-dossiers. Échoue seulement
/// si le dossier racine est illisible. Les liens symboliques sont ignorés.
pub fn scan_folder(root: &Path) -> io::Result<ScanResult> {
    let mut result = ScanResult::default();
    let mut pending = vec![std::fs::read_dir(root)?];
    while let Some(entries) = pending.pop() {
        for entry in entries {
            let Ok((path, kind)) = entry.and_then(|e| Ok((e.path(), e.file_type()?))) else {
                result.skipped += 1;
                continue;
            };
            if kind.is_dir() {
                match std::fs::read_dir(&path) {
                    Ok(children) => pending.push(children),
                    Err(_) => result.skipped += 1,
                }
            } else if kind.is_file() && PhotoFormat::from_path(&path).is_some() {
                result.photos.push(path);
            }
        }
    }
    result.photos.sort();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_photos_already_in_catalog() {
        let mut catalog = Catalog::default();
        assert_eq!(catalog.add(["a.jpg".into(), "b.jpg".into()]), 2);
        assert_eq!(catalog.add(["b.jpg".into(), "c.jpg".into()]), 1);
        assert_eq!(catalog.len(), 3);
    }

    #[test]
    fn scans_subfolders_and_filters_files() {
        let root = std::env::temp_dir().join(format!("photo-catalog-{}", std::process::id()));
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        for file in [
            root.join("b.CR2"),
            root.join("notes.txt"),
            sub.join("a.jpg"),
        ] {
            std::fs::write(file, b"").unwrap();
        }

        let result = scan_folder(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(result.photos, [root.join("b.CR2"), sub.join("a.jpg")]);
        assert_eq!(result.skipped, 0);
    }

    #[test]
    fn missing_root_is_an_error() {
        assert!(scan_folder(Path::new("dossier-inexistant-xyz")).is_err());
    }
}
