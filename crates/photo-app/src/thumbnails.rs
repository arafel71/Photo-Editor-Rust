//! Création des vignettes en arrière-plan et affichage de celles visibles.

use std::{
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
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

type Created = (PhotoId, Option<Vec<u8>>);

struct Generation {
    results: Receiver<Created>,
    total: usize,
    done: usize,
}

#[derive(Default)]
pub struct Thumbnails {
    generation: Option<Generation>,
    /// Photos sans vignette possible ; nouvel essai à la prochaine ouverture.
    failed: HashSet<PhotoId>,
    textures: HashMap<PhotoId, egui::TextureHandle>,
    /// Photos demandées pendant l'image en cours.
    visible: HashSet<PhotoId>,
    decoded: usize,
}

pub enum Thumbnail {
    Ready(egui::TextureHandle),
    Pending,
    Failed,
}

impl Thumbnails {
    /// Crée les vignettes manquantes. Remplace la création en cours, dont le
    /// reste est repris : ses fils s'arrêtent dès que leur canal est fermé.
    pub fn generate_missing(&mut self, ctx: &egui::Context, catalog: &Catalog) {
        let mut jobs = catalog.photos_without_thumbnail();
        jobs.retain(|(id, _)| !self.failed.contains(id));
        self.generation = None;
        if jobs.is_empty() {
            return;
        }

        let total = jobs.len();
        let jobs: Arc<[(PhotoId, PathBuf)]> = jobs.into();
        let next = Arc::new(AtomicUsize::new(0));
        let (sender, results) = channel();
        for _ in 0..WORKERS.min(total) {
            let (jobs, next) = (jobs.clone(), next.clone());
            let (sender, ctx) = (sender.clone(), ctx.clone());
            std::thread::spawn(move || {
                while let Some((id, path)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // Un fichier qui fait planter un décodeur ne doit pas
                    // arrêter la création des autres vignettes.
                    let jpeg = catch_unwind(AssertUnwindSafe(|| create_thumbnail(path).ok()))
                        .unwrap_or(None);
                    if sender.send((*id, jpeg)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        self.generation = Some(Generation {
            results,
            total,
            done: 0,
        });
    }

    /// Enregistre les vignettes terminées. À appeler à chaque image affichée.
    pub fn update(&mut self, catalog: &mut Catalog) -> Result<(), CatalogError> {
        if self.textures.len() > MAX_TEXTURES {
            self.textures.retain(|id, _| self.visible.contains(id));
        }
        self.visible.clear();
        self.decoded = 0;

        let Some(generation) = &mut self.generation else {
            return Ok(());
        };
        let mut created = Vec::new();
        for (id, jpeg) in generation.results.try_iter() {
            generation.done += 1;
            match jpeg {
                Some(jpeg) => created.push((id, jpeg)),
                None => {
                    self.failed.insert(id);
                }
            }
        }
        if generation.done == generation.total {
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
        self.visible.insert(id);
        if let Some(texture) = self.textures.get(&id) {
            return Thumbnail::Ready(texture.clone());
        }
        if self.failed.contains(&id) {
            return Thumbnail::Failed;
        }
        if !catalog.photo(id).has_thumbnail() {
            return Thumbnail::Pending;
        }
        if self.decoded == DECODED_PER_FRAME {
            ctx.request_repaint();
            return Thumbnail::Pending;
        }
        self.decoded += 1;
        let image = catalog
            .thumbnail(id)
            .ok()
            .flatten()
            .and_then(|jpeg| decode_thumbnail(&jpeg).ok());
        let Some(image) = image else {
            self.failed.insert(id);
            return Thumbnail::Failed;
        };
        let texture = ctx.load_texture(
            "thumbnail",
            egui::ColorImage::from_rgb([image.width, image.height], &image.rgb),
            egui::TextureOptions::LINEAR,
        );
        self.textures.insert(id, texture.clone());
        Thumbnail::Ready(texture)
    }
}
