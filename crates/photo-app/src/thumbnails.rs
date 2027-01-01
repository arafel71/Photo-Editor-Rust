//! Création des vignettes en arrière-plan et affichage de celles visibles.

use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, channel},
    },
};

use eframe::egui;
use photo_catalog::{Catalog, CatalogError, PhotoId};
use photo_core::{create_thumbnail, decode_thumbnail};

/// Assez pour accélérer, sans saturer un disque dur ni gêner l'interface.
const WORKERS: usize = 4;
/// Vignettes décodées par image affichée, pour que le défilement reste fluide.
const DECODED_PER_FRAME: usize = 16;
/// Au-delà, les textures qui ne sont plus à l'écran sont libérées.
const MAX_TEXTURES: usize = 400;

pub enum Thumbnail {
    Ready(egui::TextureHandle),
    Pending,
    Failed,
}

/// Création en arrière-plan. La libérer arrête ses fils après leur photo en
/// cours, car leur canal est alors fermé.
struct Generation<K> {
    /// `None` si la photo n'a pas pu être lue.
    results: Receiver<(K, Option<Vec<u8>>)>,
    total: usize,
    done: usize,
}

impl<K: Clone + Send + Sync + 'static> Generation<K> {
    /// Renvoie `None` s'il n'y a rien à faire.
    fn start(ctx: &egui::Context, jobs: Vec<(K, PathBuf)>) -> Option<Self> {
        if jobs.is_empty() {
            return None;
        }
        let total = jobs.len();
        let jobs: Arc<[(K, PathBuf)]> = jobs.into();
        let next = Arc::new(AtomicUsize::new(0));
        let (sender, results) = channel();
        for _ in 0..WORKERS.min(total) {
            let (jobs, next) = (jobs.clone(), next.clone());
            let (sender, ctx) = (sender.clone(), ctx.clone());
            std::thread::spawn(move || {
                while let Some((key, path)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // Un fichier qui fait planter un décodeur ne doit pas
                    // arrêter la création des autres vignettes.
                    let jpeg = catch_unwind(AssertUnwindSafe(|| create_thumbnail(path).ok()))
                        .unwrap_or(None);
                    if sender.send((key.clone(), jpeg)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Some(Self {
            results,
            total,
            done: 0,
        })
    }

    fn take_finished(&mut self) -> Vec<(K, Option<Vec<u8>>)> {
        let finished: Vec<_> = self.results.try_iter().collect();
        self.done += finished.len();
        finished
    }

    fn is_finished(&self) -> bool {
        self.done == self.total
    }
}

/// Vignettes décodées, prêtes à être dessinées.
struct Textures<K> {
    textures: HashMap<K, egui::TextureHandle>,
    /// Vignettes demandées pendant l'image en cours.
    visible: HashSet<K>,
    decoded: usize,
}

impl<K> Default for Textures<K> {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            visible: HashSet::new(),
            decoded: 0,
        }
    }
}

impl<K: Clone + Eq + Hash> Textures<K> {
    fn begin_frame(&mut self) {
        if self.textures.len() > MAX_TEXTURES {
            self.textures.retain(|key, _| self.visible.contains(key));
        }
        self.visible.clear();
        self.decoded = 0;
    }

    /// `jpeg` n'est appelé que si la vignette n'est pas déjà décodée.
    fn get(
        &mut self,
        ctx: &egui::Context,
        key: &K,
        jpeg: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Thumbnail {
        self.visible.insert(key.clone());
        if let Some(texture) = self.textures.get(key) {
            return Thumbnail::Ready(texture.clone());
        }
        if self.decoded == DECODED_PER_FRAME {
            ctx.request_repaint();
            return Thumbnail::Pending;
        }
        self.decoded += 1;
        let Some(image) = jpeg().and_then(|jpeg| decode_thumbnail(&jpeg).ok()) else {
            return Thumbnail::Failed;
        };
        let texture = ctx.load_texture(
            "thumbnail",
            egui::ColorImage::from_rgb([image.width, image.height], &image.rgb),
            egui::TextureOptions::LINEAR,
        );
        self.textures.insert(key.clone(), texture.clone());
        Thumbnail::Ready(texture)
    }
}

/// Vignettes des photos du catalogue, enregistrées avec lui.
#[derive(Default)]
pub struct CatalogThumbnails {
    generation: Option<Generation<PhotoId>>,
    /// Photos sans vignette possible ; nouvel essai à la prochaine ouverture.
    failed: HashSet<PhotoId>,
    textures: Textures<PhotoId>,
}

impl CatalogThumbnails {
    /// Crée les vignettes manquantes. Remplace la création en cours, dont le
    /// reste est repris.
    pub fn generate_missing(&mut self, ctx: &egui::Context, catalog: &Catalog) {
        let mut jobs = catalog.photos_without_thumbnail();
        jobs.retain(|(id, _)| !self.failed.contains(id));
        self.generation = Generation::start(ctx, jobs);
    }

    /// Enregistre les vignettes terminées. À appeler à chaque image affichée.
    pub fn update(&mut self, catalog: &mut Catalog) -> Result<(), CatalogError> {
        self.textures.begin_frame();
        let Some(generation) = &mut self.generation else {
            return Ok(());
        };
        let mut created = Vec::new();
        for (id, jpeg) in generation.take_finished() {
            match jpeg {
                Some(jpeg) => created.push((id, jpeg)),
                None => {
                    self.failed.insert(id);
                }
            }
        }
        if generation.is_finished() {
            self.generation = None;
        }
        let result = catalog.store_thumbnails(&created);
        if result.is_err() {
            // Inutile de continuer : les suivantes échoueraient aussi.
            self.generation = None;
            self.failed.extend(created.iter().map(|(id, _)| *id));
        }
        result
    }

    /// Nombre de vignettes traitées et total, si une création est en cours.
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.generation.as_ref().map(|g| (g.done, g.total))
    }

    pub fn get(&mut self, ctx: &egui::Context, catalog: &Catalog, id: PhotoId) -> Thumbnail {
        if self.failed.contains(&id) {
            return Thumbnail::Failed;
        }
        if !catalog.photo(id).has_thumbnail() {
            return Thumbnail::Pending;
        }
        let thumbnail = self
            .textures
            .get(ctx, &id, || catalog.thumbnail(id).ok().flatten());
        if matches!(thumbnail, Thumbnail::Failed) {
            self.failed.insert(id);
        }
        thumbnail
    }
}

/// Vignettes de fichiers parcourus sans être au catalogue. Gardées en mémoire
/// jusqu'à la fermeture (environ 20 Ko chacune).
#[derive(Default)]
pub struct FileThumbnails {
    generation: Option<Generation<PathBuf>>,
    /// `None` si la photo n'a pas pu être lue.
    created: HashMap<PathBuf, Option<Vec<u8>>>,
    textures: Textures<PathBuf>,
}

impl FileThumbnails {
    /// Crée les vignettes manquantes de ces photos. Abandonne celles d'une
    /// demande précédente qui ne sont pas terminées.
    pub fn generate<'a>(
        &mut self,
        ctx: &egui::Context,
        photos: impl IntoIterator<Item = &'a PathBuf>,
    ) {
        self.collect();
        let jobs = photos
            .into_iter()
            .filter(|path| !self.created.contains_key(*path))
            .map(|path| (path.clone(), path.clone()))
            .collect();
        self.generation = Generation::start(ctx, jobs);
    }

    /// À appeler à chaque image affichée.
    pub fn update(&mut self) {
        self.textures.begin_frame();
        self.collect();
    }

    fn collect(&mut self) {
        if let Some(generation) = &mut self.generation {
            self.created.extend(generation.take_finished());
            if generation.is_finished() {
                self.generation = None;
            }
        }
    }

    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Thumbnail {
        match self.created.get(path) {
            None => Thumbnail::Pending,
            Some(None) => Thumbnail::Failed,
            Some(Some(jpeg)) => self
                .textures
                .get(ctx, &path.to_owned(), || Some(jpeg.clone())),
        }
    }
}
