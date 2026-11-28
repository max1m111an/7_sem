use crate::model::{Discipline, WarehouseState};
use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Shape, Stroke, StrokeKind, Ui, Vec2,
};

pub const BACKGROUND: Color32 = Color32::from_rgb(22, 24, 28);
pub const PANEL: Color32 = Color32::from_rgb(32, 35, 40);
pub const BORDER: Color32 = Color32::from_rgb(57, 61, 69);
pub const MUTED: Color32 = Color32::from_rgb(166, 172, 181);
pub const TEXT: Color32 = Color32::from_rgb(240, 239, 234);
pub const AMBER: Color32 = Color32::from_rgb(250, 188, 85);
const DARK_TEXT: Color32 = Color32::from_rgb(35, 29, 20);
const SERIES_COLORS: [Color32; 8] = [
    AMBER,
    Color32::from_rgb(102, 204, 221),
    Color32::from_rgb(249, 133, 127),
    Color32::from_rgb(136, 210, 145),
    Color32::from_rgb(183, 156, 247),
    Color32::from_rgb(130, 166, 245),
    Color32::from_rgb(230, 143, 188),
    Color32::from_rgb(213, 213, 145),
];

pub fn theme(ctx: &egui::Context) {
    let mut style = egui::Style::default();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BACKGROUND;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = BACKGROUND;
    style.visuals.faint_bg_color = PANEL;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = Color32::from_rgb(85, 63, 36);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, AMBER);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.inactive.bg_fill = PANEL;
    style.visuals.widgets.inactive.weak_bg_fill = PANEL;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(61, 51, 37);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(61, 51, 37);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, AMBER);
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    ctx.set_style(style);
}

pub fn display(value: Option<f64>) -> String {
    value.map_or_else(|| "нет данных".into(), format_number)
}

pub fn format_number(value: f64) -> String {
    format!("{value:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', ",")
}

pub fn primary(title: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(title).strong().color(DARK_TEXT))
        .fill(AMBER)
        .stroke(Stroke::NONE)
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .inner_margin(egui::Margin::same(11))
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(5)
}

pub struct Line {
    pub label: String,
    pub values: Vec<(f64, f64)>,
}

pub fn draw_chart(ui: &mut Ui, lines: &[Line], steps: bool, x_label: &str, y_label: &str) {
    if lines.iter().any(|line| !line.label.is_empty()) {
        ui.horizontal_wrapped(|ui| {
            for (index, line) in lines
                .iter()
                .enumerate()
                .filter(|(_, line)| !line.label.is_empty())
            {
                ui.label(
                    RichText::new(&line.label)
                        .color(SERIES_COLORS[index % SERIES_COLORS.len()])
                        .small(),
                );
            }
        });
    }
    let height = if steps { 160.0 } else { 222.0 };
    let (response, painter) = ui.allocate_painter(
        Vec2::new(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let area = response.rect;
    painter.rect_filled(area, 4, BACKGROUND);
    if lines.is_empty() {
        painter.text(
            area.center(),
            Align2::CENTER_CENTER,
            "Нет данных для графика",
            FontId::proportional(14.0),
            MUTED,
        );
        return;
    }
    let plot = Rect::from_min_max(
        area.left_top() + Vec2::new(44.0, 25.0),
        area.right_bottom() - Vec2::new(33.0, 32.0),
    );
    let max_x = lines
        .iter()
        .flat_map(|line| line.values.iter())
        .map(|&(x, _)| x)
        .fold(0.0, f64::max);
    let max_y = lines
        .iter()
        .flat_map(|line| line.values.iter())
        .map(|&(_, y)| y)
        .fold(0.0, f64::max);
    let x_scale = if max_x > 0.0 { max_x } else { 1.0 };
    let y_scale = if max_y > 0.0 { max_y } else { 1.0 };
    let point = |x: f64, y: f64| {
        Pos2::new(
            plot.left() + (x / x_scale) as f32 * plot.width(),
            plot.bottom() - (y / y_scale) as f32 * plot.height(),
        )
    };
    for tick in 0..=4 {
        let fraction = tick as f64 / 4.0;
        let position = point(x_scale * fraction, y_scale * fraction);
        painter.hline(plot.x_range(), position.y, Stroke::new(1.0_f32, BORDER));
        painter.text(
            Pos2::new(plot.left() - 7.0, position.y),
            Align2::RIGHT_CENTER,
            format_number(y_scale * fraction),
            FontId::monospace(10.0),
            MUTED,
        );
        painter.text(
            Pos2::new(position.x, plot.bottom() + 5.0),
            Align2::CENTER_TOP,
            format_number(x_scale * fraction),
            FontId::monospace(10.0),
            MUTED,
        );
    }
    painter.text(
        area.left_top() + Vec2::new(9.0, 6.0),
        Align2::LEFT_TOP,
        y_label,
        FontId::proportional(11.0),
        MUTED,
    );
    painter.text(
        area.center_bottom() - Vec2::new(0.0, 4.0),
        Align2::CENTER_BOTTOM,
        x_label,
        FontId::proportional(11.0),
        MUTED,
    );
    for (index, line) in lines.iter().enumerate() {
        let mut path: Vec<Pos2> = Vec::new();
        let color = SERIES_COLORS[index % SERIES_COLORS.len()];
        for &(x, y) in &line.values {
            let position = point(x, y);
            if steps {
                if let Some(last) = path.last() {
                    path.push(Pos2::new(position.x, last.y));
                }
            } else {
                painter.circle_filled(position, 3.0, color);
            }
            path.push(position);
        }
        if path.len() > 1 {
            painter.add(Shape::line(path, Stroke::new(2.0_f32, color)));
        }
    }
}

pub fn draw_warehouse(ui: &mut Ui, state: &WarehouseState, discipline: Discipline) {
    ui.horizontal_wrapped(|ui| {
        for (index, active) in state.active.iter().enumerate() {
            let title = active.map_or_else(
                || format!("{} · свободен", index + 1),
                |id| format!("{} · деталь №{id}", index + 1),
            );
            egui::Frame::new()
                .fill(BACKGROUND)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.label(RichText::new(title).color(if active.is_some() {
                        AMBER
                    } else {
                        MUTED
                    }))
                });
        }
    });
    let (response, painter) =
        ui.allocate_painter(Vec2::new(ui.available_width(), 96.0), egui::Sense::hover());
    let area = response.rect;
    let waiting = area;
    painter.rect(
        waiting,
        4,
        BACKGROUND,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let title = |left_top, text| {
        painter.text(
            left_top + Vec2::new(10.0, 6.0),
            Align2::LEFT_TOP,
            text,
            FontId::proportional(12.0),
            MUTED,
        );
    };
    title(
        waiting.left_top(),
        if discipline == Discipline::Fifo {
            "Ряд FIFO"
        } else {
            "Стопка FILO"
        },
    );
    let Some(&next) = (match discipline {
        Discipline::Fifo => state.queue.first(),
        Discipline::Filo => state.queue.last(),
    }) else {
        painter.text(
            waiting.center() + Vec2::new(0.0, 5.0),
            Align2::CENTER_CENTER,
            "Очередь пуста",
            FontId::proportional(14.0),
            MUTED,
        );
        return;
    };
    let unit_width = 62.0;
    let limit = match discipline {
        Discipline::Fifo => ((waiting.width() - 20.0) / (unit_width + 6.0))
            .floor()
            .max(1.0) as usize,
        Discipline::Filo => 4,
    };
    let count = state.queue.len().min(limit);
    let unit_height = if discipline == Discipline::Filo {
        13.0
    } else {
        25.0
    };
    for index in 0..count {
        let (id, offset) = match discipline {
            Discipline::Fifo => (
                state.queue[index],
                Vec2::new(10.0 + index as f32 * (unit_width + 6.0), 28.0),
            ),
            Discipline::Filo => {
                let id = state.queue[state.queue.len() - count + index];
                (
                    id,
                    Vec2::new(10.0 + index as f32 * 13.0, 59.0 - index as f32 * 12.0),
                )
            }
        };
        let block = Rect::from_min_size(
            waiting.left_top() + offset,
            Vec2::new(unit_width, unit_height),
        );
        let (fill, foreground) = if id == next {
            (AMBER, DARK_TEXT)
        } else {
            (BORDER, TEXT)
        };
        painter.rect_filled(block, 3, fill);
        painter.text(
            block.center(),
            Align2::CENTER_CENTER,
            format!("№{id}"),
            FontId::monospace(11.0),
            foreground,
        );
    }
    painter.text(
        waiting.left_bottom() + Vec2::new(10.0, -4.0),
        Align2::LEFT_BOTTOM,
        format!(
            "Следующая №{next}   ·   Всего в очереди: {}",
            state.queue.len()
        ),
        FontId::proportional(12.0),
        AMBER,
    );
}
