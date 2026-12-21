mod actions;
mod app;
mod backend;
mod device_art;
mod engine;
mod hidpp;
mod iohid;
mod keytap;
mod model;
mod permissions;
mod theme;
mod tray;

use app::LogiApp;

fn main() -> eframe::Result {
    use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};

    let background = std::env::args_os().skip(1).any(|arg| arg == "--background");
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([1000.0, 680.0])
            .with_title("ButtonWeave"),
        centered: true,
        event_loop_builder: Some(Box::new(move |builder| {
            if background {
                builder
                    .with_activation_policy(ActivationPolicy::Accessory)
                    .with_activate_ignoring_other_apps(false);
            }
        })),
        ..Default::default()
    };
    eframe::run_native(
        "ButtonWeave",
        options,
        Box::new(move |cc| {
            theme::setup(&cc.egui_ctx);
            Ok(Box::new(LogiApp::new(cc, background)))
        }),
    )
}
