#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod experiment;
mod model;
mod ui;
mod visuals;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([860.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Пост контроля деталей",
        options,
        Box::new(|context| Ok(Box::new(ui::WarehouseApp::new(context)))),
    )
}
