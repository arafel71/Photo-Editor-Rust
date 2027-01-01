//! Catalogue de photos, enregistré dans un fichier SQLite. Les photos sont
//! référencées à leur emplacement d'origine ; les fichiers ne sont jamais
//! déplacés ni modifiés.

mod catalog;
mod scan;

pub use catalog::{Catalog, CatalogError, Photo, PhotoId};
pub use scan::{ScanResult, scan_folder};
