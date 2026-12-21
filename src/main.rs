mod actions;
mod app;
mod backend;
mod device_art;
mod engine;
mod hidpp;
mod iohid;
mod model;
mod permissions;
mod theme;

use app::LogiApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([1000.0, 680.0])
            .with_title("Logi Mouse"),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Logi Mouse",
        options,
        Box::new(|cc| {
            theme::setup(&cc.egui_ctx);
            Ok(Box::new(LogiApp::new(cc)))
        }),
    )
}
