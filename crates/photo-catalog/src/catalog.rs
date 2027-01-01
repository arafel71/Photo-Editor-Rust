use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
    path::{Path, PathBuf},
};

use photo_core::DevelopSettings;
use rusqlite::{Connection, OptionalExtension, params};

/// Version de la structure du fichier, à augmenter à chaque changement de
/// tables (avec la conversion correspondante dans `prepare`).
const SCHEMA_VERSION: i64 = 2;

#[derive(Debug)]
pub enum CatalogError {
    Folder(std::io::Error),
    Database(rusqlite::Error),
    Settings(serde_json::Error),
    /// Fichier créé par une version plus récente du logiciel.
    TooRecent,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder(e) => write!(f, "dossier du catalogue inaccessible : {e}"),
            Self::Database(e) => write!(f, "fichier du catalogue : {e}"),
            Self::Settings(e) => write!(f, "réglages illisibles : {e}"),
            Self::TooRecent => write!(f, "catalogue créé par une version plus récente"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<rusqlite::Error> for CatalogError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

impl From<serde_json::Error> for CatalogError {
    fn from(e: serde_json::Error) -> Self {
        Self::Settings(e)
    }
}

/// Position de la photo dans le catalogue ouvert. Stable tant qu'il le reste :
/// rien n'est supprimé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PhotoId(usize);

#[derive(Clone, Debug)]
pub struct Photo {
    row_id: i64,
    has_thumbnail: bool,
    pub path: PathBuf,
    pub settings: DevelopSettings,
}

impl Photo {
    pub fn has_thumbnail(&self) -> bool {
        self.has_thumbnail
    }

    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

/// Tout est gardé en mémoire pour l'affichage ; SQLite sert à conserver.
pub struct Catalog {
    database: Connection,
    photos: Vec<Photo>,
    ids: HashMap<PathBuf, PhotoId>,
    /// Photos dont les réglages ne sont pas encore enregistrés.
    unsaved: BTreeSet<usize>,
}

impl Catalog {
    /// Ouvre le catalogue, ou le crée s'il n'existe pas.
    pub fn open(file: &Path) -> Result<Self, CatalogError> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(CatalogError::Folder)?;
        }
        let database = Connection::open(file)?;
        // Écritures rapides, et fichier cohérent même après une coupure.
        database.pragma_update(None, "journal_mode", "WAL")?;
        database.pragma_update(None, "synchronous", "NORMAL")?;
        Self::load(database)
    }

    /// Catalogue temporaire, perdu à la fermeture.
    pub fn in_memory() -> Result<Self, CatalogError> {
        Self::load(Connection::open_in_memory()?)
    }

    fn load(mut database: Connection) -> Result<Self, CatalogError> {
        prepare(&mut database)?;
        let mut photos = Vec::new();
        {
            let mut query = database.prepare(
                "SELECT id, path, settings,
                        EXISTS (SELECT 1 FROM thumbnails WHERE photo_id = photos.id)
                 FROM photos ORDER BY id",
            )?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                photos.push(Photo {
                    row_id: row.get(0)?,
                    has_thumbnail: row.get(3)?,
                    path: row.get::<_, String>(1)?.into(),
                    settings: serde_json::from_str(row.get_ref(2)?.as_str().map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            2,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })?)?,
                });
            }
        }
        Ok(Self {
            ids: ids_from(&photos, 0).collect(),
            database,
            photos,
            unsaved: BTreeSet::new(),
        })
    }

    /// Ajoute et enregistre les photos absentes du catalogue, puis renvoie leur
    /// nombre. En cas d'erreur, rien n'est ajouté.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Result<usize, CatalogError> {
        let mut added: Vec<Photo> = Vec::new();
        let mut added_paths = HashSet::new();
        let transaction = self.database.transaction()?;
        {
            // Si une autre fenêtre a déjà ajouté la photo, on reprend sa ligne.
            let mut insert = transaction.prepare(
                "INSERT INTO photos (path, settings) VALUES (?1, ?2)
                 ON CONFLICT (path) DO UPDATE SET path = excluded.path
                 RETURNING id, settings",
            )?;
            let defaults = serde_json::to_string(&DevelopSettings::default())?;
            for path in paths {
                // Les chemins non Unicode sont déjà écartés par `scan_folder`.
                let Some(text) = path.to_str() else { continue };
                if self.ids.contains_key(&path) || !added_paths.insert(path.clone()) {
                    continue;
                }
                let (row_id, settings): (i64, String) = insert
                    .query_row(params![text, defaults], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?;
                added.push(Photo {
                    row_id,
                    has_thumbnail: false,
                    path,
                    settings: serde_json::from_str(&settings)?,
                });
            }
        }
        transaction.commit()?;

        let count = added.len();
        self.ids.extend(ids_from(&added, self.photos.len()));
        self.photos.append(&mut added);
        Ok(count)
    }

    /// Change les réglages en mémoire ; `save` les enregistre.
    pub fn set_settings(&mut self, id: PhotoId, settings: DevelopSettings) {
        let photo = &mut self.photos[id.0];
        if photo.settings != settings {
            photo.settings = settings;
            self.unsaved.insert(id.0);
        }
    }

    pub fn has_unsaved_changes(&self) -> bool {
        !self.unsaved.is_empty()
    }

    /// Enregistre les réglages modifiés. En cas d'erreur, ils restent à
    /// enregistrer.
    pub fn save(&mut self) -> Result<(), CatalogError> {
        if self.unsaved.is_empty() {
            return Ok(());
        }
        let transaction = self.database.transaction()?;
        {
            let mut update =
                transaction.prepare_cached("UPDATE photos SET settings = ?1 WHERE id = ?2")?;
            for &index in &self.unsaved {
                let photo = &self.photos[index];
                update.execute(params![
                    serde_json::to_string(&photo.settings)?,
                    photo.row_id
                ])?;
            }
        }
        transaction.commit()?;
        self.unsaved.clear();
        Ok(())
    }

    pub fn photos_without_thumbnail(&self) -> Vec<(PhotoId, PathBuf)> {
        let photos = self.photos.iter().enumerate();
        photos
            .filter(|(_, photo)| !photo.has_thumbnail)
            .map(|(index, photo)| (PhotoId(index), photo.path.clone()))
            .collect()
    }

    /// Enregistre des vignettes au format JPEG.
    pub fn store_thumbnails(&mut self, created: &[(PhotoId, Vec<u8>)]) -> Result<(), CatalogError> {
        if created.is_empty() {
            return Ok(());
        }
        let transaction = self.database.transaction()?;
        {
            let mut insert = transaction.prepare_cached(
                "INSERT OR REPLACE INTO thumbnails (photo_id, jpeg) VALUES (?1, ?2)",
            )?;
            for (id, jpeg) in created {
                insert.execute(params![self.photos[id.0].row_id, jpeg])?;
            }
        }
        transaction.commit()?;
        for (id, _) in created {
            self.photos[id.0].has_thumbnail = true;
        }
        Ok(())
    }

    /// Lit une vignette enregistrée, au format JPEG.
    pub fn thumbnail(&self, id: PhotoId) -> Result<Option<Vec<u8>>, CatalogError> {
        let mut query = self
            .database
            .prepare_cached("SELECT jpeg FROM thumbnails WHERE photo_id = ?1")?;
        Ok(query
            .query_row([self.photo(id).row_id], |row| row.get(0))
            .optional()?)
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

    /// Cherche une photo par son chemin absolu.
    pub fn id_of(&self, path: &Path) -> Option<PhotoId> {
        self.ids.get(path).copied()
    }

    pub fn photo(&self, id: PhotoId) -> &Photo {
        &self.photos[id.0]
    }
}

/// Identifiants de photos dont la première est à la position `start`.
fn ids_from(photos: &[Photo], start: usize) -> impl Iterator<Item = (PathBuf, PhotoId)> {
    let photos = photos.iter().enumerate();
    photos.map(move |(index, photo)| (photo.path.clone(), PhotoId(start + index)))
}

/// Crée les tables d'un nouveau fichier, ou met à jour celles d'un ancien.
fn prepare(database: &mut Connection) -> Result<(), CatalogError> {
    let transaction =
        database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(0..=SCHEMA_VERSION).contains(&version) {
        return Err(CatalogError::TooRecent);
    }
    // Chaque étape part de la version précédente : ne pas modifier les anciennes.
    if version < 1 {
        // Réglages en JSON : en ajouter un ne change pas la structure.
        transaction.execute_batch(
            "CREATE TABLE photos (
                 id       INTEGER PRIMARY KEY,
                 path     TEXT NOT NULL UNIQUE,
                 settings TEXT NOT NULL
             ) STRICT;",
        )?;
    }
    if version < 2 {
        transaction.execute_batch(
            "CREATE TABLE thumbnails (
                 photo_id INTEGER PRIMARY KEY REFERENCES photos (id) ON DELETE CASCADE,
                 jpeg     BLOB NOT NULL
             ) STRICT;",
        )?;
    }
    if version < SCHEMA_VERSION {
        transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fichier de catalogue dans un dossier propre au test, supprimé à la fin.
    struct TestFile(PathBuf);

    impl TestFile {
        fn new(name: &str) -> Self {
            let folder = format!("photo-catalog-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(folder))
        }

        fn path(&self) -> PathBuf {
            self.0.join("sous-dossier").join("catalogue.db")
        }
    }

    impl Drop for TestFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const EDITED: DevelopSettings = DevelopSettings {
        exposure: -1.5,
        contrast: 20.0,
        saturation: -35.0,
    };

    #[test]
    fn ignores_photos_already_in_catalog() {
        let mut catalog = Catalog::in_memory().unwrap();
        let add = |catalog: &mut Catalog, names: [&str; 2]| {
            catalog.add(names.map(PathBuf::from)).unwrap()
        };
        assert_eq!(add(&mut catalog, ["a.jpg", "b.jpg"]), 2);
        assert_eq!(add(&mut catalog, ["b.jpg", "c.jpg"]), 1);
        assert_eq!(add(&mut catalog, ["d.jpg", "d.jpg"]), 1);
        assert_eq!(catalog.len(), 4);
        for index in 0..4 {
            let id = PhotoId(index);
            assert_eq!(catalog.id_of(&catalog.photo(id).path), Some(id));
        }
        assert_eq!(catalog.id_of(Path::new("z.jpg")), None);
    }

    #[test]
    fn photos_and_settings_survive_reopening() {
        let file = TestFile::new("reopen");
        let mut catalog = Catalog::open(&file.path()).unwrap();
        catalog.add(["été.jpg".into(), "b.jpg".into()]).unwrap();
        catalog.set_settings(PhotoId(1), EDITED);
        assert!(catalog.has_unsaved_changes());
        catalog.save().unwrap();
        assert!(!catalog.has_unsaved_changes());
        drop(catalog);

        let mut catalog = Catalog::open(&file.path()).unwrap();
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog.photo(PhotoId(0)).path, Path::new("été.jpg"));
        assert_eq!(
            catalog.photo(PhotoId(0)).settings,
            DevelopSettings::default()
        );
        assert_eq!(catalog.photo(PhotoId(1)).settings, EDITED);
        assert_eq!(catalog.add(["b.jpg".into()]).unwrap(), 0);
    }

    #[test]
    fn two_windows_share_the_same_file() {
        let file = TestFile::new("shared");
        let mut first = Catalog::open(&file.path()).unwrap();
        let mut second = Catalog::open(&file.path()).unwrap();
        first.add(["a.jpg".into()]).unwrap();
        first.set_settings(PhotoId(0), EDITED);
        first.save().unwrap();

        // La deuxième reprend les réglages au lieu de les écraser.
        assert_eq!(second.add(["a.jpg".into()]).unwrap(), 1);
        assert_eq!(second.photo(PhotoId(0)).settings, EDITED);
    }

    #[test]
    fn settings_missing_from_an_old_file_take_their_default() {
        let file = TestFile::new("old");
        drop(Catalog::open(&file.path()).unwrap());
        Connection::open(file.path())
            .unwrap()
            .execute(
                "INSERT INTO photos (path, settings) VALUES ('a.jpg', '{\"exposure\":1.0}')",
                [],
            )
            .unwrap();
        let catalog = Catalog::open(&file.path()).unwrap();
        let expected = DevelopSettings {
            exposure: 1.0,
            ..Default::default()
        };
        assert_eq!(catalog.photo(PhotoId(0)).settings, expected);
    }

    #[test]
    fn thumbnails_survive_reopening() {
        let file = TestFile::new("thumbnails");
        let mut catalog = Catalog::open(&file.path()).unwrap();
        catalog.add(["a.jpg".into(), "b.jpg".into()]).unwrap();
        assert_eq!(catalog.photos_without_thumbnail().len(), 2);
        catalog
            .store_thumbnails(&[(PhotoId(1), b"jpeg".to_vec())])
            .unwrap();
        drop(catalog);

        let catalog = Catalog::open(&file.path()).unwrap();
        let missing = catalog.photos_without_thumbnail();
        assert_eq!(missing, [(PhotoId(0), "a.jpg".into())]);
        assert_eq!(catalog.thumbnail(PhotoId(0)).unwrap(), None);
        assert_eq!(catalog.thumbnail(PhotoId(1)).unwrap().unwrap(), b"jpeg");
    }

    #[test]
    fn version_1_catalog_is_upgraded_without_loss() {
        let file = TestFile::new("upgrade");
        std::fs::create_dir_all(file.path().parent().unwrap()).unwrap();
        Connection::open(file.path())
            .unwrap()
            .execute_batch(
                "CREATE TABLE photos (
                     id       INTEGER PRIMARY KEY,
                     path     TEXT NOT NULL UNIQUE,
                     settings TEXT NOT NULL
                 ) STRICT;
                 INSERT INTO photos (path, settings) VALUES ('a.jpg', '{\"contrast\":12.0}');
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        let mut catalog = Catalog::open(&file.path()).unwrap();
        assert_eq!(catalog.photo(PhotoId(0)).settings.contrast, 12.0);
        catalog.store_thumbnails(&[(PhotoId(0), vec![1])]).unwrap();
        drop(catalog);
        assert!(
            Catalog::open(&file.path())
                .unwrap()
                .photo(PhotoId(0))
                .has_thumbnail()
        );
    }

    #[test]
    fn unusable_files_are_refused_and_left_untouched() {
        let file = TestFile::new("refused");
        drop(Catalog::open(&file.path()).unwrap());
        Connection::open(file.path())
            .unwrap()
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert!(matches!(
            Catalog::open(&file.path()),
            Err(CatalogError::TooRecent)
        ));

        let damaged = file.0.join("abime.db");
        let content = vec![b'x'; 5000];
        std::fs::write(&damaged, &content).unwrap();
        assert!(Catalog::open(&damaged).is_err());
        assert_eq!(std::fs::read(&damaged).unwrap(), content);
    }
}
