use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, TextStyle, WidgetInfo};
use photo_catalog::{Catalog, PhotoId};

use crate::thumbnails::{Thumbnail, Thumbnails};

const CELL_SIZE: egui::Vec2 = egui::vec2(190.0, 180.0);
const PADDING: f32 = 10.0;
const CAPTION_HEIGHT: f32 = 20.0;

/// Ce que l'utilisateur vient de faire dans la grille.
pub enum GridAction {
    Select(PhotoId),
    Open(PhotoId),
}

/// Grille de vignettes. Seules les lignes visibles sont dessinées.
pub fn show(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    thumbnails: &mut Thumbnails,
    selected: Option<PhotoId>,
) -> Option<GridAction> {
    let mut action = None;
    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
    let gap = ui.spacing().item_spacing.x;
    let width = ui.available_width() - ui.spacing().scroll.allocated_width();
    let columns = (((width + gap) / (CELL_SIZE.x + gap)) as usize).max(1);

    egui::ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        CELL_SIZE.y,
        catalog.len().div_ceil(columns),
        |ui, rows| {
            for row in rows {
                ui.horizontal(|ui| {
                    for id in (row * columns..(row + 1) * columns).filter_map(|i| catalog.id_at(i))
                    {
                        let response = cell(ui, catalog, thumbnails, id, selected == Some(id));
                        if response.double_clicked() {
                            action = Some(GridAction::Open(id));
                        } else if response.clicked() {
                            action = Some(GridAction::Select(id));
                        }
                    }
                });
            }
        },
    );
    action
}

fn cell(
    ui: &mut egui::Ui,
    catalog: &Catalog,
    thumbnails: &mut Thumbnails,
    id: PhotoId,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(CELL_SIZE, Sense::click());
    let name = catalog.photo(id).file_name();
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
    let message = match thumbnails.get(ui.ctx(), catalog, id) {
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
