use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, TextStyle, WidgetInfo};

use crate::thumbnails::Thumbnail;

const CELL_SIZE: egui::Vec2 = egui::vec2(190.0, 180.0);
const PADDING: f32 = 10.0;
const CAPTION_HEIGHT: f32 = 20.0;

/// Ce que l'utilisateur vient de faire, avec la position de la photo.
pub enum GridAction {
    Select(usize),
    Open(usize),
}

pub struct GridItem {
    pub name: String,
    pub selected: bool,
    pub thumbnail: Thumbnail,
}

/// Grille de vignettes. Seules les lignes visibles sont dessinées : `item`
/// n'est appelé que pour elles.
pub fn show(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    count: usize,
    mut item: impl FnMut(&egui::Context, usize) -> GridItem,
) -> Option<GridAction> {
    let mut action = None;
    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
    let gap = ui.spacing().item_spacing.x;
    let width = ui.available_width() - ui.spacing().scroll.allocated_width();
    let columns = (((width + gap) / (CELL_SIZE.x + gap)) as usize).max(1);

    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink(false)
        .show_rows(ui, CELL_SIZE.y, count.div_ceil(columns), |ui, rows| {
            for row in rows {
                ui.horizontal(|ui| {
                    for index in row * columns..((row + 1) * columns).min(count) {
                        let item = item(ui.ctx(), index);
                        let response = cell(ui, item);
                        if response.double_clicked() {
                            action = Some(GridAction::Open(index));
                        } else if response.clicked() {
                            action = Some(GridAction::Select(index));
                        }
                    }
                });
            }
        });
    action
}

fn cell(ui: &mut egui::Ui, item: GridItem) -> egui::Response {
    let GridItem {
        name,
        selected,
        thumbnail,
    } = item;
    let (rect, response) = ui.allocate_exact_size(CELL_SIZE, Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &name));

    let background = match (selected, response.hovered()) {
        (true, _) => Color32::from_gray(110),
        (false, true) => Color32::from_gray(65),
        (false, false) => Color32::from_gray(50),
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, background);
    if response.has_focus() {
        let stroke = Stroke::new(2.0, ui.visuals().selection.stroke.color);
        painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    }

    let mut frame = rect.shrink(PADDING);
    frame.max.y -= CAPTION_HEIGHT;
    let message = match thumbnail {
        Thumbnail::Ready(texture) => {
            let size = texture.resolution_vec2();
            // Une petite photo n'est pas agrandie.
            let scale = (frame.width() / size.x)
                .min(frame.height() / size.y)
                .min(1.0);
            let full_image = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(
                texture.id(),
                Rect::from_center_size(frame.center(), size * scale),
                full_image,
                Color32::WHITE,
            );
            None
        }
        Thumbnail::Pending => Some("…"),
        Thumbnail::Failed => Some("Aperçu indisponible"),
    };
    if let Some(message) = message {
        let font = TextStyle::Body.resolve(ui.style());
        painter.text(
            frame.center(),
            Align2::CENTER_CENTER,
            message,
            font,
            Color32::from_gray(150),
        );
    }
    painter.text(
        egui::pos2(rect.center().x, rect.max.y - CAPTION_HEIGHT / 2.0 - 2.0),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(12.0),
        Color32::from_gray(220),
    );
    response
}
