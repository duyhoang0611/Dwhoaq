// c:\Users\hoang\Desktop\toiuu\Dwhoaq\src\main.rs
// Dwhoaq Commercial Optimizer entry point: --trim-only mode, automatic UAC elevation, fonts, eframe UI.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use dwhoaq_core::tweaks::TweakEngine;
use dwhoaq_core::win_api::{app_root_dir, is_elevated, purge_ram_and_caches, relaunch_elevated};
use eframe::egui;
use std::sync::Arc;
use ui::DwhoaqApp;

fn setup_bilingual_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    if let Ok(segoe_bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe_ui".to_owned(),
            egui::FontData::from_owned(segoe_bytes),
        );
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            list.insert(0, "segoe_ui".to_owned());
        }
    }

    if let Ok(consola_bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            egui::FontData::from_owned(consola_bytes),
        );
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            list.insert(0, "consolas".to_owned());
        }
    }

    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--trim-only") {
        let _ = purge_ram_and_caches();
        return Ok(());
    }

    let already_tried_uac = args.iter().any(|a| a == "--elevated" || a == "--no-uac");
    if !is_elevated() && !already_tried_uac {
        if relaunch_elevated() {
            return Ok(());
        }
    }

    let root = app_root_dir();
    let engine = Arc::new(TweakEngine::new(root));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Dwhoaq — Windows PC & Laptop Optimizer")
            .with_inner_size([1200.0, 770.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Dwhoaq Optimizer",
        options,
        Box::new(move |cc| {
            setup_bilingual_fonts(&cc.egui_ctx);
            Ok(Box::new(DwhoaqApp::new(cc, engine.clone())))
        }),
    )
}
