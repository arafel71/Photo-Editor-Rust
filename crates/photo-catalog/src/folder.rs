use std::{
    fs::DirEntry,
    io,
    path::{Path, PathBuf},
};

use photo_core::PhotoFormat;

/// Contenu direct d'un dossier, sans ses sous-dossiers.
#[derive(Debug, Default)]
pub struct FolderContent {
    pub folders: Vec<PathBuf>,
    pub photos: Vec<PathBuf>,
}

/// Liste les sous-dossiers et les photos d'un dossier, triés par nom. Les
/// éléments cachés, les liens symboliques et les entrées illisibles sont
/// ignorés.
pub fn list_folder(folder: &Path) -> io::Result<FolderContent> {
    let mut content = FolderContent::default();
    for entry in std::fs::read_dir(folder)?.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if is_hidden(&entry) {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            content.folders.push(path);
        } else if kind.is_file() && PhotoFormat::from_path(&path).is_some() {
            content.photos.push(path);
        }
    }
    let by_name = |path: &PathBuf| path.to_string_lossy().to_lowercase();
    content.folders.sort_by_cached_key(by_name);
    content.photos.sort_by_cached_key(by_name);
    Ok(content)
}

/// Racines de l'arborescence : les lecteurs accessibles. Peut être lent avec
/// un lecteur réseau déconnecté.
#[cfg(windows)]
pub fn drives() -> Vec<PathBuf> {
    (b'A'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", char::from(letter))))
        .filter(|drive| drive.is_dir())
        .collect()
}

#[cfg(not(windows))]
pub fn drives() -> Vec<PathBuf> {
    vec![PathBuf::from("/")]
}

#[cfg(windows)]
fn is_hidden(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    entry
        .metadata()
        .is_ok_and(|metadata| metadata.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

#[cfg(not(windows))]
fn is_hidden(entry: &DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().starts_with(b".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_direct_content_sorted_ignoring_case() {
        let root = std::env::temp_dir().join(format!("photo-folder-{}", std::process::id()));
        for folder in ["Zoo", "alpes"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in ["b.CR2", "A.jpg", "notes.txt", "alpes/c.jpg"] {
            std::fs::write(root.join(file), b"").unwrap();
        }
        let content = list_folder(&root);
        std::fs::remove_dir_all(&root).unwrap();

        let content = content.unwrap();
        assert_eq!(content.folders, [root.join("alpes"), root.join("Zoo")]);
        assert_eq!(content.photos, [root.join("A.jpg"), root.join("b.CR2")]);
    }

    #[test]
    fn missing_folder_is_an_error() {
        assert!(list_folder(Path::new("dossier-inexistant-xyz")).is_err());
    }

    #[test]
    fn at_least_one_drive_is_found() {
        assert!(!drives().is_empty());
    }
}
