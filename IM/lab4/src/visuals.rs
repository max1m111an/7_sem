use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Shape, Stroke, Ui, Vec2};

pub const BACKGROUND: Color32 = Color32::from_rgb(22, 24, 28);
pub const PANEL: Color32 = Color32::from_rgb(32, 35, 40);
pub const BORDER: Color32 = Color32::from_rgb(57, 61, 69);
pub const MUTED: Color32 = Color32::from_rgb(166, 172, 181);
pub const TEXT: Color32 = Color32::from_rgb(240, 239, 234);
pub const AMBER: Color32 = Color32::from_rgb(250, 188, 85);
pub const DARK_TEXT: Color32 = Color32::from_rgb(35, 29, 20);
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

fn integer_tick_step(max: f64) -> f64 {
    if !(max > 0.0) {
        return 1.0;
    }
    let raw = (max / 8.0).ceil().max(1.0);
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let nice = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    (nice * magnitude).max(1.0)
}

/// Шаг подписей по оси X: подбираем «круглый» интервал, чтобы на графике
/// было около 6–8 отметок, но не реже чем через 1–2 единицы для малых
/// диапазонов вроде числа каналов.
fn x_tick_step(max: f64) -> f64 {
    if !(max > 0.0) {
        return 1.0;
    }
    let raw = (max / 8.0).max(f64::EPSILON);
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let nice = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * magnitude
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
    if lines.is_empty() || lines.iter().all(|line| line.values.is_empty()) {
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
    let y_step = integer_tick_step(max_y);
    let y_scale = if max_y > 0.0 {
        (max_y / y_step).ceil() * y_step
    } else {
        y_step
    };
    let point = |x: f64, y: f64| {
        Pos2::new(
            plot.left() + (x / x_scale) as f32 * plot.width(),
            plot.bottom() - (y / y_scale) as f32 * plot.height(),
        )
    };
    let y_ticks = (y_scale / y_step).round() as usize;
    for tick in 0..=y_ticks {
        let value = tick as f64 * y_step;
        let position = point(0.0, value);
        painter.hline(plot.x_range(), position.y, Stroke::new(1.0_f32, BORDER));
        painter.text(
            Pos2::new(plot.left() - 7.0, position.y),
            Align2::RIGHT_CENTER,
            format_number(value),
            FontId::monospace(10.0),
            MUTED,
        );
    }
    let x_step = x_tick_step(x_scale);
    let x_ticks = (x_scale / x_step).floor() as usize;
    for tick in 0..=x_ticks {
        let value = tick as f64 * x_step;
        painter.text(
            Pos2::new(
                plot.left() + (value / x_scale) as f32 * plot.width(),
                plot.bottom() + 5.0,
            ),
            Align2::CENTER_TOP,
            format_number(value),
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

#[cfg(test)]
mod tests {
    use super::x_tick_step;

    #[test]
    fn x_ticks_are_dense_for_channel_counts() {
        assert_eq!(x_tick_step(12.0), 2.0);
        assert_eq!(x_tick_step(5.0), 1.0);
        assert!(x_tick_step(60.0) <= 10.0);
    }

    #[test]
    fn x_ticks_support_fractional_ranges() {
        assert!((x_tick_step(0.6) - 0.1).abs() < 1e-12);
        assert!((x_tick_step(0.5) - 0.1).abs() < 1e-12);
    }
}
