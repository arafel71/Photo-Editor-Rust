use std::{
    io,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use photo_catalog::{Catalog, CatalogError, PhotoId, ScanResult, scan_folder};
use photo_core::DevelopSettings;

use crate::{
    explorer::Explorer,
    grid::{self, GridAction, GridItem},
    preview::Preview,
    task::{Poll, Task},
    thumbnails::{CatalogThumbnails, Thumbnail},
};

const IMPORT_SHORTCUT: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::I);

#[derive(Clone, Copy, PartialEq)]
enum View {
    /// Dossiers du disque.
    Explorer,
    /// Grille de vignettes.
    Library,
    /// Une photo et ses réglages.
    Develop,
}

pub struct PhotoApp {
    catalog: Catalog,
    /// Renseigné si rien ne peut être enregistré pendant cette session.
    catalog_error: Option<String>,
    /// Évite de réessayer en boucle une sauvegarde qui échoue.
    save_failed: bool,
    view: View,
    thumbnails: CatalogThumbnails,
    explorer: Explorer,
    selected: Option<PhotoId>,
    preview: Preview,
    import: Option<Task<io::Result<ScanResult>>>,
    status: String,
}

impl PhotoApp {
    /// `initial_folder` : dossier à importer dès l'ouverture.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_folder: Option<PathBuf>,
    ) -> Result<Self, CatalogError> {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let (catalog, catalog_error) = match open_catalog() {
            Ok(catalog) => (catalog, None),
            // Le fichier en cause est laissé intact.
            Err(e) => (Catalog::in_memory()?, Some(e.to_string())),
        };
        let mut app = Self {
            selected: catalog.id_at(0),
            catalog,
            catalog_error,
            save_failed: false,
            view: View::Library,
            thumbnails: CatalogThumbnails::default(),
            explorer: Explorer::default(),
            preview: Preview::default(),
            import: None,
            status: "Prêt".to_owned(),
        };
        // Reprend aussi une création interrompue par la fermeture.
        app.thumbnails.generate_missing(&cc.egui_ctx, &app.catalog);
        if let Some(folder) = initial_folder {
            app.start_import(&cc.egui_ctx, folder);
        }
        Ok(app)
    }

    fn choose_import_folder(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.import.is_some() {
            return;
        }
        let folder = rfd::FileDialog::new()
            .set_title("Importer un dossier de photos")
            .set_parent(frame)
            .pick_folder();
        if let Some(folder) = folder {
            self.start_import(ctx, folder);
        }
    }

    fn start_import(&mut self, ctx: &egui::Context, folder: PathBuf) {
        self.status = format!("Analyse de {}…", folder.display());
        self.import = Some(Task::spawn(ctx, move || scan_folder(&folder)));
    }

    fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.import else { return };
        self.status = match task.poll() {
            Poll::Pending => return,
            Poll::Crashed => "L'import s'est interrompu de façon inattendue".to_owned(),
            Poll::Done(Err(e)) => format!("Import impossible : {e}"),
            Poll::Done(Ok(scan)) => {
                let found = scan.photos.len();
                match self.catalog.add(scan.photos) {
                    Err(e) => format!("Import impossible : {e}"),
                    Ok(added) => {
                        if added > 0 {
                            self.thumbnails.generate_missing(ctx, &self.catalog);
                        }
                        let mut status = format!("{added} photo(s) ajoutée(s)");
                        if found > added {
                            status += &format!(", {} déjà présente(s)", found - added);
                        }
                        if scan.skipped > 0 {
                            status += &format!(", {} élément(s) illisible(s)", scan.skipped);
                        }
                        status
                    }
                }
            }
        };
        self.import = None;
        if self.selected.is_none() {
            self.selected = self.catalog.id_at(0);
        }
    }

    /// Enregistre les réglages dès que la souris est relâchée, et non à chaque
    /// étape du déplacement d'un curseur.
    fn save_when_idle(&mut self, ctx: &egui::Context) {
        if self.save_failed
            || !self.catalog.has_unsaved_changes()
            || ctx.input(|input| input.pointer.any_down())
        {
            return;
        }
        if let Err(e) = self.catalog.save() {
            self.save_failed = true;
            self.status = format!("Réglages non enregistrés : {e}");
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Fichier", |ui| {
                let import = egui::Button::new("Importer des photos…")
                    .shortcut_text(ui.ctx().format_shortcut(&IMPORT_SHORTCUT));
                if ui.add_enabled(self.import.is_none(), import).clicked() {
                    ui.close();
                    self.choose_import_folder(ui.ctx(), frame);
                }
                ui.separator();
                if ui.button("Quitter").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.separator();
            ui.selectable_value(&mut self.view, View::Explorer, "Explorateur")
                .on_hover_text("Touche E");
            ui.selectable_value(&mut self.view, View::Library, "Bibliothèque")
                .on_hover_text("Touche G");
            ui.selectable_value(&mut self.view, View::Develop, "Développement")
                .on_hover_text("Touche D");
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.import.is_some() {
                ui.spinner();
            }
            ui.label(&self.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("{} photo(s)", self.catalog.len()));
                if let Some((done, total)) = self.thumbnails.progress() {
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .desired_width(200.0)
                            .text(format!("Vignettes : {done} / {total}")),
                    );
                }
            });
        });
    }

    fn catalog_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("library")
            .default_size(240.0)
            .show(ui, |ui| self.photo_list(ui));
    }

    fn photo_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Catalogue");
        ui.separator();
        let row_height = ui.spacing().interact_size.y;
        // Seules les lignes visibles sont dessinées.
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            row_height,
            self.catalog.len(),
            |ui, rows| {
                for id in rows.filter_map(|row| self.catalog.id_at(row)) {
                    let photo = self.catalog.photo(id);
                    let row =
                        egui::Button::selectable(self.selected == Some(id), photo.file_name())
                            .truncate()
                            .min_size(egui::vec2(ui.available_width(), row_height));
                    let response = ui.add(row).on_hover_text(photo.path.display().to_string());
                    if response.clicked() {
                        self.selected = Some(id);
                    }
                }
            },
        );
    }

    fn develop_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Développement");
        ui.separator();
        let Some(id) = self.selected else {
            ui.weak("Aucune photo sélectionnée");
            return;
        };
        let photo = self.catalog.photo(id);
        if let Some(warning) = self.preview.warning(&photo.path) {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
        let ready = self.preview.is_ready(&photo.path);
        let mut settings = photo.settings;
        ui.add_enabled_ui(ready, |ui| {
            ui.label("Exposition");
            ui.add(egui::Slider::new(&mut settings.exposure, -5.0..=5.0).fixed_decimals(2));
            ui.label("Contraste");
            ui.add(egui::Slider::new(&mut settings.contrast, -100.0..=100.0).fixed_decimals(0));
            ui.label("Saturation");
            ui.add(egui::Slider::new(&mut settings.saturation, -100.0..=100.0).fixed_decimals(0));
            ui.add_space(8.0);
            if ui.button("Réinitialiser").clicked() {
                settings = DevelopSettings::default();
            }
        });
        if settings != self.catalog.photo(id).settings {
            self.catalog.set_settings(id, settings);
            self.save_failed = false;
        }
    }

    fn photo_grid(&mut self, ui: &mut egui::Ui) {
        if self.catalog.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label("Aucune photo.\nFichier > Importer des photos…");
            });
            return;
        }
        let (catalog, thumbnails) = (&self.catalog, &mut self.thumbnails);
        let action = grid::show(ui, "library", catalog.len(), |ctx, index| {
            let id = catalog.id_at(index).expect("position dans le catalogue");
            GridItem {
                name: catalog.photo(id).file_name(),
                selected: self.selected == Some(id),
                thumbnail: thumbnails.get(ctx, catalog, id),
            }
        });
        match action {
            Some(GridAction::Select(index)) => self.selected = catalog.id_at(index),
            Some(GridAction::Open(index)) => {
                self.selected = catalog.id_at(index);
                self.view = View::Develop;
            }
            None => {}
        }
    }

    /// E pour l'explorateur et, comme dans Lightroom, G pour la grille, D pour développer.
    fn handle_view_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        ctx.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::E) {
                self.view = View::Explorer;
            }
            if input.consume_key(Modifiers::NONE, Key::G) {
                self.view = View::Library;
            }
            if input.consume_key(Modifiers::NONE, Key::D) {
                self.view = View::Develop;
            }
        });
    }

    fn photo_view(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected else {
            ui.centered_and_justified(|ui| {
                ui.label("Aucune photo sélectionnée.\nFichier > Importer des photos…");
            });
            return;
        };
        let placeholder = match self.thumbnails.get(ui.ctx(), &self.catalog, id) {
            Thumbnail::Ready(texture) => Some(texture),
            _ => None,
        };
        let photo = self.catalog.photo(id);
        self.preview.update(ui.ctx(), &photo.path, photo.settings);
        self.preview.show(ui, &photo.path, placeholder.as_ref());
    }

    fn explorer_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let current = self
            .selected
            .map(|id| self.catalog.photo(id).path.as_path());
        self.explorer.open(&ctx, &self.catalog, current);

        egui::Panel::left("explorer_tree")
            .default_size(280.0)
            .show(ui, |ui| self.explorer.tree(ui, &self.catalog));
        let height = ui.available_height();
        egui::Panel::top("explorer_photo")
            .resizable(true)
            .default_size(height * 0.5)
            .size_range(100.0..=(height - 120.0).max(100.0))
            .show(ui, |ui| self.explorer_photo(ui));
        egui::CentralPanel::default().show(ui, |ui| self.explorer_folder(ui));
    }

    /// Photo sélectionnée, avec ses réglages si elle est au catalogue.
    fn explorer_photo(&mut self, ui: &mut egui::Ui) {
        let placeholder =
            self.explorer
                .photo_thumbnail(ui.ctx(), &self.catalog, &mut self.thumbnails);
        let Some(path) = self.explorer.photo() else {
            ui.centered_and_justified(|ui| ui.label("Aucune photo sélectionnée"));
            return;
        };
        let id = self.catalog.id_of(path);
        let settings = id.map(|id| self.catalog.photo(id).settings);
        self.preview
            .update(ui.ctx(), path, settings.unwrap_or_default());
        self.preview.show(ui, path, placeholder.as_ref());
        // Passer ensuite en développement ouvre cette même photo.
        if id.is_some() {
            self.selected = id;
        }
    }

    /// Dossier affiché et vignettes de ses photos.
    fn explorer_folder(&mut self, ui: &mut egui::Ui) {
        if let Some(folder) = self.explorer.folder().map(Path::to_owned) {
            ui.horizontal(|ui| {
                let import = ui
                    .add_enabled(self.import.is_none(), egui::Button::new("Importer"))
                    .on_hover_text("Ajoute ce dossier et ses sous-dossiers au catalogue");
                if import.clicked() {
                    self.start_import(ui.ctx(), folder.clone());
                }
                ui.add(egui::Label::new(folder.display().to_string()).truncate());
            });
        }
        let opened = self.explorer.grid(ui, &self.catalog, &mut self.thumbnails);
        if let Some(path) = opened {
            match self.catalog.id_of(&path) {
                Some(id) => {
                    self.selected = Some(id);
                    self.view = View::Develop;
                }
                None => {
                    self.status = "Importez ce dossier pour développer cette photo".to_owned();
                }
            }
        }
    }
}

impl eframe::App for PhotoApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|input| input.consume_shortcut(&IMPORT_SHORTCUT)) {
            self.choose_import_folder(&ctx, frame);
        }
        self.poll_import(&ctx);
        if let Err(e) = self.thumbnails.update(&mut self.catalog) {
            self.status = format!("Vignettes non enregistrées : {e}");
        }

        self.explorer.update(&ctx, &self.catalog);
        self.handle_view_keys(&ctx);

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui, frame));
        if let Some(error) = &self.catalog_error {
            egui::Panel::top("catalog_error").show(ui, |ui| {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Rien ne sera enregistré pendant cette session ({error})"),
                );
            });
        }
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        match self.view {
            View::Explorer => self.explorer_view(ui),
            View::Library => {
                self.catalog_panel(ui);
                egui::CentralPanel::default().show(ui, |ui| self.photo_grid(ui));
            }
            View::Develop => {
                self.catalog_panel(ui);
                egui::Panel::right("develop")
                    .default_size(260.0)
                    .show(ui, |ui| self.develop_panel(ui));
                // En dernier : la sélection et les réglages sont à jour.
                egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
            }
        }
        self.save_when_idle(&ctx);
    }

    fn on_exit(&mut self) {
        // Dernière chance ; la fenêtre est fermée, l'erreur ne peut qu'être tracée.
        if let Err(e) = self.catalog.save() {
            eprintln!("Réglages non enregistrés : {e}");
        }
    }
}

/// `%LOCALAPPDATA%\editeur-photo\catalogue.db`, sauf si la variable
/// d'environnement `EDITEUR_PHOTO_CATALOGUE` désigne un autre fichier.
fn open_catalog() -> Result<Catalog, CatalogError> {
    let file = match std::env::var_os("EDITEUR_PHOTO_CATALOGUE") {
        Some(file) => PathBuf::from(file),
        None => dirs::data_local_dir()
            .ok_or_else(|| CatalogError::Folder(io::ErrorKind::NotFound.into()))?
            .join("editeur-photo")
            .join("catalogue.db"),
    };
    Catalog::open(&file)
}
