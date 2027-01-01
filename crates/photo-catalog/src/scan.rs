use std::{
    io,
    path::{Path, PathBuf},
};

use photo_core::PhotoFormat;

/// Résultat du parcours d'un dossier.
#[derive(Debug, Default)]
pub struct ScanResult {
    /// Chemins absolus des photos trouvées, triés.
    pub photos: Vec<PathBuf>,
    /// Entrées ignorées : illisibles, ou dont le nom n'est pas de l'Unicode
    /// valide et ne peut donc pas être enregistré.
    pub skipped: usize,
}

/// Cherche les photos d'un dossier et de ses sous-dossiers. Échoue seulement
/// si le dossier racine est illisible. Les liens symboliques sont ignorés.
pub fn scan_folder(root: &Path) -> io::Result<ScanResult> {
    // Un chemin relatif ne voudrait plus rien dire à la prochaine ouverture.
    let root = std::path::absolute(root)?;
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
                if path.to_str().is_some() {
                    result.photos.push(path);
                } else {
                    result.skipped += 1;
                }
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
    fn scans_subfolders_and_filters_files() {
        let root = std::env::temp_dir().join(format!("photo-scan-{}", std::process::id()));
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
    fn relative_root_gives_absolute_paths() {
        // Les tests s'exécutent dans le dossier de la crate.
        let file = Path::new("target-test-relatif");
        std::fs::create_dir_all(file).unwrap();
        std::fs::write(file.join("a.jpg"), b"").unwrap();
        let result = scan_folder(file);
        std::fs::remove_dir_all(file).unwrap();
        assert!(result.unwrap().photos[0].is_absolute());
    }

    #[test]
    fn missing_root_is_an_error() {
        assert!(scan_folder(Path::new("dossier-inexistant-xyz")).is_err());
    }
}
