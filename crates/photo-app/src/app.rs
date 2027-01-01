use std::{io, path::PathBuf};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use photo_catalog::{Catalog, CatalogError, PhotoId, ScanResult, scan_folder};
use photo_core::{DecodeError, DevelopSettings, LinearImage, LoadedPhoto, load_preview, render};

use crate::{
    grid::{self, GridAction},
    task::{Poll, Task},
    thumbnails::Thumbnails,
};

const PREVIEW_MAX_SIDE: u32 = 1600;
const IMPORT_SHORTCUT: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::I);

#[derive(Clone, Copy, PartialEq)]
enum View {
    /// Grille de vignettes.
    Library,
    /// Une photo et ses réglages.
    Develop,
}

/// Aperçu de la photo sélectionnée.
enum Preview {
    Empty,
    Loading(PhotoId, Task<Result<LoadedPhoto, DecodeError>>),
    Ready(PhotoId, Box<ReadyPreview>),
    Failed(PhotoId, String),
}

struct ReadyPreview {
    source: LinearImage,
    warning: Option<String>,
    texture: egui::TextureHandle,
    /// Réglages utilisés pour la texture actuelle.
    rendered_with: DevelopSettings,
}

pub struct PhotoApp {
    catalog: Catalog,
    /// Renseigné si rien ne peut être enregistré pendant cette session.
    catalog_error: Option<String>,
    /// Évite de réessayer en boucle une sauvegarde qui échoue.
    save_failed: bool,
    view: View,
    thumbnails: Thumbnails,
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
            thumbnails: Thumbnails::default(),
            preview: Preview::Empty,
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

    /// Fait avancer le chargement, puis recalcule le rendu si nécessaire.
    fn update_preview(&mut self, ctx: &egui::Context) {
        if let Preview::Loading(id, task) = &self.preview {
            let id = *id;
            self.preview = match task.poll() {
                // Un seul décodage à la fois : on laisse finir celui en cours
                // même si la sélection a changé entre-temps.
                Poll::Pending => return,
                Poll::Crashed => Preview::Failed(id, "le décodeur s'est interrompu".to_owned()),
                Poll::Done(Err(e)) => Preview::Failed(id, e.to_string()),
                Poll::Done(Ok(LoadedPhoto { image, warning })) => {
                    let settings = self.catalog.photo(id).settings;
                    let texture = ctx.load_texture(
                        "preview",
                        render_color_image(&image, &settings),
                        egui::TextureOptions::LINEAR,
                    );
                    Preview::Ready(
                        id,
                        Box::new(ReadyPreview {
                            source: image,
                            warning,
                            texture,
                            rendered_with: settings,
                        }),
                    )
                }
            };
        }

        let Some(selected) = self.selected else {
            return;
        };
        let current = match &self.preview {
            Preview::Empty => None,
            Preview::Loading(id, _) | Preview::Ready(id, _) | Preview::Failed(id, _) => Some(*id),
        };
        if current != Some(selected) {
            let path = self.catalog.photo(selected).path.clone();
            let task = Task::spawn(ctx, move || load_preview(&path, PREVIEW_MAX_SIDE));
            self.preview = Preview::Loading(selected, task);
        } else if let Preview::Ready(_, preview) = &mut self.preview {
            let settings = self.catalog.photo(selected).settings;
            if preview.rendered_with != settings {
                preview.texture.set(
                    render_color_image(&preview.source, &settings),
                    egui::TextureOptions::LINEAR,
                );
                preview.rendered_with = settings;
            }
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

    fn library_panel(&mut self, ui: &mut egui::Ui) {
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
        let ready = match &self.preview {
            Preview::Ready(current, preview) if *current == id => Some(preview),
            _ => None,
        };
        if let Some(warning) = ready.and_then(|preview| preview.warning.as_ref()) {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
        let ready = ready.is_some();
        let mut settings = self.catalog.photo(id).settings;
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
        match grid::show(ui, &self.catalog, &mut self.thumbnails, self.selected) {
            Some(GridAction::Select(id)) => self.selected = Some(id),
            Some(GridAction::Open(id)) => {
                self.selected = Some(id);
                self.view = View::Develop;
            }
            None => {}
        }
    }

    /// Mêmes touches que Lightroom : G pour la grille, D pour développer.
    fn handle_view_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        ctx.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::G) {
                self.view = View::Library;
            }
            if input.consume_key(Modifiers::NONE, Key::D) {
                self.view = View::Develop;
            }
        });
    }

    fn photo_view(&self, ui: &mut egui::Ui) {
        ui.centered_and_justified(|ui| match (&self.preview, self.selected) {
            (_, None) => {
                ui.label("Aucune photo sélectionnée.\nFichier > Importer des photos…");
            }
            (Preview::Ready(id, preview), Some(selected)) if *id == selected => {
                ui.add(egui::Image::new(&preview.texture).shrink_to_fit());
            }
            (Preview::Failed(id, message), Some(selected)) if *id == selected => {
                let name = self.catalog.photo(selected).file_name();
                ui.label(format!("{name}\n{message}"));
            }
            _ => {
                ui.label("Chargement…");
            }
        });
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
        egui::Panel::left("library")
            .default_size(240.0)
            .show(ui, |ui| self.library_panel(ui));
        match self.view {
            View::Library => {
                egui::CentralPanel::default().show(ui, |ui| self.photo_grid(ui));
            }
            View::Develop => {
                egui::Panel::right("develop")
                    .default_size(260.0)
                    .show(ui, |ui| self.develop_panel(ui));
                // Après les panneaux : la sélection et les réglages sont à jour.
                self.update_preview(&ctx);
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

fn render_color_image(source: &LinearImage, settings: &DevelopSettings) -> egui::ColorImage {
    let image = render(source, settings);
    egui::ColorImage::from_rgb([image.width, image.height], &image.rgb)
}
