//! Parcours des dossiers du disque, sans rien ajouter au catalogue.

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
};

use eframe::egui::{self, WidgetInfo};
use photo_catalog::{Catalog, FolderContent, drives, list_folder};

use crate::{
    grid::{self, GridAction, GridItem},
    task::{Poll, Task},
    thumbnails::{CatalogThumbnails, FileThumbnails, Thumbnail},
};

const INDENT: f32 = 14.0;
const ARROW_WIDTH: f32 = 18.0;

#[derive(Default)]
pub struct Explorer {
    drives: Vec<PathBuf>,
    drives_task: Option<Task<Vec<PathBuf>>>,
    /// Dossiers déjà lus ; l'erreur est gardée sous forme de texte.
    folders: HashMap<PathBuf, Result<FolderContent, String>>,
    /// Lectures en cours. L'ancien contenu reste affiché en attendant.
    reading: HashMap<PathBuf, Task<io::Result<FolderContent>>>,
    expanded: HashSet<PathBuf>,
    /// Dossier dont les photos sont affichées.
    folder: Option<PathBuf>,
    photo: Option<PathBuf>,
    /// Le dossier affiché doit être amené à l'écran dans l'arborescence.
    scroll_to_folder: bool,
    thumbnails: FileThumbnails,
}

/// Ligne visible de l'arborescence.
struct TreeRow {
    path: PathBuf,
    depth: usize,
    expanded: bool,
    /// Faux si le dossier a été lu et ne contient pas de sous-dossier.
    expandable: bool,
}

impl Explorer {
    /// À appeler quand la vue est affichée. La première fois, ouvre le dossier
    /// de `photo`.
    pub fn open(&mut self, ctx: &egui::Context, catalog: &Catalog, photo: Option<&Path>) {
        if self.drives.is_empty() && self.drives_task.is_none() {
            self.drives_task = Some(Task::spawn(ctx, drives));
        }
        if self.folder.is_none()
            && let Some(photo) = photo
            && let Some(folder) = photo.parent()
        {
            for ancestor in folder.ancestors().skip(1) {
                self.expand(ctx, ancestor);
            }
            self.select_folder(ctx, catalog, folder);
            self.photo = Some(photo.to_owned());
            self.scroll_to_folder = true;
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn photo(&self) -> Option<&Path> {
        self.photo.as_deref()
    }

    fn photos(&self) -> &[PathBuf] {
        match self.folder.as_ref().and_then(|f| self.folders.get(f)) {
            Some(Ok(content)) => &content.photos,
            _ => &[],
        }
    }

    fn read(&mut self, ctx: &egui::Context, folder: &Path) {
        if !self.reading.contains_key(folder) {
            let wanted = folder.to_owned();
            let task = Task::spawn(ctx, move || list_folder(&wanted));
            self.reading.insert(folder.to_owned(), task);
        }
    }

    fn expand(&mut self, ctx: &egui::Context, folder: &Path) {
        self.expanded.insert(folder.to_owned());
        self.read(ctx, folder);
    }

    /// Affiche un dossier, relu à chaque fois pour voir les nouveaux fichiers.
    fn select_folder(&mut self, ctx: &egui::Context, catalog: &Catalog, folder: &Path) {
        if self.folder.as_deref() != Some(folder) {
            self.folder = Some(folder.to_owned());
            self.photo = None;
            self.show_photos(ctx, catalog);
        }
        self.read(ctx, folder);
    }

    /// Sélectionne une photo si besoin et crée les vignettes manquantes.
    fn show_photos(&mut self, ctx: &egui::Context, catalog: &Catalog) {
        if self
            .photo
            .as_ref()
            .is_none_or(|p| !self.photos().contains(p))
        {
            self.photo = self.photos().first().cloned();
        }
        let Some(Ok(content)) = self.folder.as_ref().and_then(|f| self.folders.get(f)) else {
            // Rien à afficher, mais la création précédente doit s'arrêter.
            self.thumbnails.generate(ctx, []);
            return;
        };
        let without_thumbnail = content
            .photos
            .iter()
            .filter(|path| catalog_thumbnail(catalog, path).is_none());
        self.thumbnails.generate(ctx, without_thumbnail);
    }

    /// Récupère les lectures terminées. À appeler à chaque image affichée.
    pub fn update(&mut self, ctx: &egui::Context, catalog: &Catalog) {
        self.thumbnails.update();

        if let Some(task) = &self.drives_task {
            match task.poll() {
                Poll::Pending => {}
                Poll::Done(drives) => {
                    self.drives = drives;
                    self.drives_task = None;
                }
                Poll::Crashed => self.drives_task = None,
            }
        }

        let mut finished = Vec::new();
        self.reading.retain(|folder, task| {
            let content = match task.poll() {
                Poll::Pending => return true,
                Poll::Done(content) => content.map_err(|e| e.to_string()),
                Poll::Crashed => Err("lecture interrompue".to_owned()),
            };
            finished.push((folder.clone(), content));
            false
        });
        for (folder, content) in finished {
            let is_shown = self.folder.as_ref() == Some(&folder);
            self.folders.insert(folder, content);
            if is_shown {
                self.show_photos(ctx, catalog);
            }
        }
    }

    pub fn tree(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        ui.heading("Dossiers");
        ui.separator();
        if self.drives_task.is_some() {
            ui.spinner();
        }

        let rows = self.rows();
        let row_height = ui.spacing().interact_size.y;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("folder_tree")
            .auto_shrink(false);
        // Les dossiers parents se chargent l'un après l'autre : on attend qu'ils
        // soient tous là pour que la position soit définitive.
        if self.scroll_to_folder && self.reading.is_empty() && self.drives_task.is_none() {
            self.scroll_to_folder = false;
            let position = rows
                .iter()
                .position(|row| self.folder.as_ref() == Some(&row.path));
            if let Some(position) = position {
                let offset = position as f32 * (row_height + ui.spacing().item_spacing.y);
                let margin = ui.available_height() / 3.0;
                scroll = scroll.vertical_scroll_offset((offset - margin).max(0.0));
            }
        }
        scroll.show_rows(ui, row_height, rows.len(), |ui, visible| {
            for row in &rows[visible] {
                self.tree_row(ui, catalog, row, row_height);
            }
        });
    }

    fn tree_row(&mut self, ui: &mut egui::Ui, catalog: &Catalog, row: &TreeRow, height: f32) {
        let name = display_name(&row.path);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(row.depth as f32 * INDENT);
            let arrow_size = egui::vec2(ARROW_WIDTH, height);
            if row.expandable {
                let (rect, response) = ui.allocate_exact_size(arrow_size, egui::Sense::click());
                response.widget_info(|| {
                    let action = if row.expanded { "Replier" } else { "Déplier" };
                    WidgetInfo::labeled(egui::Role::Button, true, format!("{action} {name}"))
                });
                let openness = if row.expanded { 1.0 } else { 0.0 };
                let icon = response.clone().with_new_rect(rect.shrink(4.0));
                egui::collapsing_header::paint_default_icon(ui, openness, &icon);
                if response.clicked() {
                    if row.expanded {
                        self.expanded.remove(&row.path);
                    } else {
                        self.expand(ui.ctx(), &row.path);
                    }
                }
            } else {
                ui.add_space(ARROW_WIDTH);
            }

            let selected = self.folder.as_ref() == Some(&row.path);
            let label = egui::Button::selectable(selected, (name.as_str(), egui::Atom::grow()))
                .truncate()
                .min_size(egui::vec2(ui.available_width(), height));
            let response = ui.add(label);
            if response.clicked() {
                self.select_folder(ui.ctx(), catalog, &row.path);
            }
            if response.double_clicked() && !row.expanded {
                self.expand(ui.ctx(), &row.path);
            }
        });
    }

    fn rows(&self) -> Vec<TreeRow> {
        let mut rows = Vec::new();
        let mut remaining: Vec<_> = self.drives.iter().rev().map(|path| (path, 0)).collect();
        while let Some((path, depth)) = remaining.pop() {
            let expanded = self.expanded.contains(path);
            let content = self.folders.get(path);
            let folders: &[PathBuf] = match content {
                Some(Ok(content)) => &content.folders,
                _ => &[],
            };
            rows.push(TreeRow {
                path: path.clone(),
                depth,
                expanded,
                expandable: content.is_none() || !folders.is_empty(),
            });
            if expanded {
                remaining.extend(folders.iter().rev().map(|path| (path, depth + 1)));
            }
        }
        rows
    }

    /// Grille des photos du dossier. Un clic sélectionne ; renvoie la photo à
    /// ouvrir en cas de double-clic.
    pub fn grid(
        &mut self,
        ui: &mut egui::Ui,
        catalog: &Catalog,
        catalog_thumbnails: &mut CatalogThumbnails,
    ) -> Option<PathBuf> {
        let message = match self.folder.as_ref().map(|f| (self.folders.get(f), f)) {
            None => Some("Choisissez un dossier.".to_owned()),
            Some((None, _)) => Some("Lecture du dossier…".to_owned()),
            Some((Some(Err(e)), _)) => Some(format!("Dossier illisible : {e}")),
            Some((Some(Ok(content)), _)) if content.photos.is_empty() => {
                Some("Aucune photo dans ce dossier.".to_owned())
            }
            Some(_) => None,
        };
        if let Some(message) = message {
            ui.centered_and_justified(|ui| ui.label(message));
            return None;
        }

        let Some(Ok(content)) = self.folder.as_ref().and_then(|f| self.folders.get(f)) else {
            return None;
        };
        let photos = &content.photos;
        let (selected, thumbnails) = (self.photo.as_ref(), &mut self.thumbnails);
        // Un identifiant par dossier : chacun garde sa position de défilement.
        let action = grid::show(ui, &self.folder, photos.len(), |ctx, index| {
            let path = &photos[index];
            GridItem {
                name: display_name(path),
                selected: selected == Some(path),
                thumbnail: thumbnail(ctx, catalog, catalog_thumbnails, thumbnails, path),
            }
        });
        match action? {
            GridAction::Select(index) => {
                self.photo = Some(photos[index].clone());
                None
            }
            GridAction::Open(index) => {
                self.photo = Some(photos[index].clone());
                self.photo.clone()
            }
        }
    }

    /// Vignette de la photo sélectionnée, si elle est prête.
    pub fn photo_thumbnail(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        catalog_thumbnails: &mut CatalogThumbnails,
    ) -> Option<egui::TextureHandle> {
        let photo = self.photo.as_ref()?;
        let files = &mut self.thumbnails;
        match thumbnail(ctx, catalog, catalog_thumbnails, files, photo) {
            Thumbnail::Ready(texture) => Some(texture),
            _ => None,
        }
    }
}

/// Réutilise la vignette du catalogue si la photo s'y trouve.
fn thumbnail(
    ctx: &egui::Context,
    catalog: &Catalog,
    catalog_thumbnails: &mut CatalogThumbnails,
    files: &mut FileThumbnails,
    path: &Path,
) -> Thumbnail {
    match catalog_thumbnail(catalog, path) {
        Some(id) => catalog_thumbnails.get(ctx, catalog, id),
        None => files.get(ctx, path),
    }
}

fn catalog_thumbnail(catalog: &Catalog, path: &Path) -> Option<photo_catalog::PhotoId> {
    let id = catalog.id_of(path)?;
    catalog.photo(id).has_thumbnail().then_some(id)
}

/// Nom du fichier ou du dossier ; un lecteur n'en a pas, on montre son chemin.
fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
