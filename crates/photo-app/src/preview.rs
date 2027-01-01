//! Grand aperçu d'une photo, chargé en arrière-plan.

use std::path::{Path, PathBuf};

use eframe::egui;
use photo_core::{DecodeError, DevelopSettings, LinearImage, LoadedPhoto, load_preview, render};

use crate::task::{Poll, Task};

const MAX_SIDE: u32 = 1600;

#[derive(Default)]
pub struct Preview(State);

#[derive(Default)]
enum State {
    #[default]
    Empty,
    Loading(PathBuf, Task<Result<LoadedPhoto, DecodeError>>),
    Ready(PathBuf, Box<Ready>),
    Failed(PathBuf, String),
}

struct Ready {
    source: LinearImage,
    warning: Option<String>,
    texture: egui::TextureHandle,
    /// Réglages utilisés pour la texture actuelle.
    rendered_with: DevelopSettings,
}

impl Preview {
    /// Fait avancer le chargement de la photo demandée, puis recalcule le rendu
    /// si ses réglages ont changé.
    pub fn update(&mut self, ctx: &egui::Context, path: &Path, settings: DevelopSettings) {
        if let State::Loading(loading, task) = &self.0 {
            let loading = loading.clone();
            self.0 = match task.poll() {
                // Un seul décodage à la fois : on laisse finir celui en cours
                // même si la sélection a changé entre-temps.
                Poll::Pending => return,
                Poll::Crashed => State::Failed(loading, "le décodeur s'est interrompu".to_owned()),
                Poll::Done(Err(e)) => State::Failed(loading, e.to_string()),
                Poll::Done(Ok(LoadedPhoto { image, warning })) => {
                    let texture = ctx.load_texture(
                        "preview",
                        render_color_image(&image, &settings),
                        egui::TextureOptions::LINEAR,
                    );
                    let ready = Ready {
                        source: image,
                        warning,
                        texture,
                        rendered_with: settings,
                    };
                    State::Ready(loading, Box::new(ready))
                }
            };
        }

        if self.path() != Some(path) {
            let wanted = path.to_owned();
            let task = Task::spawn(ctx, move || load_preview(&wanted, MAX_SIDE));
            self.0 = State::Loading(path.to_owned(), task);
        } else if let State::Ready(_, ready) = &mut self.0
            && ready.rendered_with != settings
        {
            ready.texture.set(
                render_color_image(&ready.source, &settings),
                egui::TextureOptions::LINEAR,
            );
            ready.rendered_with = settings;
        }
    }

    fn path(&self) -> Option<&Path> {
        match &self.0 {
            State::Empty => None,
            State::Loading(path, _) | State::Ready(path, _) | State::Failed(path, _) => Some(path),
        }
    }

    pub fn is_ready(&self, path: &Path) -> bool {
        matches!(&self.0, State::Ready(ready, _) if ready == path)
    }

    /// Avertissement à montrer si l'image vient d'une solution de secours.
    pub fn warning(&self, path: &Path) -> Option<&str> {
        match &self.0 {
            State::Ready(ready, preview) if ready == path => preview.warning.as_deref(),
            _ => None,
        }
    }

    /// Affiche la photo. `placeholder` la remplace pendant le chargement.
    pub fn show(&self, ui: &mut egui::Ui, path: &Path, placeholder: Option<&egui::TextureHandle>) {
        ui.centered_and_justified(|ui| match &self.0 {
            State::Ready(ready, preview) if ready == path => {
                ui.add(egui::Image::new(&preview.texture).shrink_to_fit());
            }
            State::Failed(failed, message) if failed == path => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                ui.label(format!("{name}\n{message}"));
            }
            _ => match placeholder {
                Some(texture) => {
                    ui.add(egui::Image::new(texture).shrink_to_fit());
                }
                None => {
                    ui.label("Chargement…");
                }
            },
        });
    }
}

fn render_color_image(source: &LinearImage, settings: &DevelopSettings) -> egui::ColorImage {
    let image = render(source, settings);
    egui::ColorImage::from_rgb([image.width, image.height], &image.rgb)
}
