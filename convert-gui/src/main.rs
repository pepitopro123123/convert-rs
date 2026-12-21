#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod catalog;
mod icon;
mod job;
mod theme;
mod widgets;

use app::ConvertApp;
use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(icon::BRAND_NAME)
            .with_inner_size([1280.0, 900.0])
            .with_min_inner_size([780.0, 600.0])
            .with_icon(Arc::new(icon::app_icon())),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        icon::BRAND_NAME,
        options,
        Box::new(|cc| Ok(Box::new(ConvertApp::new(cc)))),
    )
}
