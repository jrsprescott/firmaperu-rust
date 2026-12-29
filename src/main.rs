//! Firma Perú en Rust: firma digital de PDF, de uno en uno o en bloque.
#![windows_subsystem = "windows"]

mod dialogs;
mod manager;
mod print;
mod theme;
mod ui;
mod viewer;
mod window;

use eframe::{NativeOptions, Renderer, egui};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Pide dibujar con OpenGL, cuando DirectX no se pudo iniciar.
const OPENGL: &str = "--opengl";

fn main() {
    let (flags, files): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let is_opengl = flags.iter().any(|a| a == OPENGL);
    let icon = image::load_from_memory(include_bytes!("../recursos/iconos/icon.png")).map(|i| i.into_rgba8());
    let mut viewport = egui::ViewportBuilder::default().with_title(ui::TITLE).with_min_inner_size([480.0, 320.0]);
    if let Ok(icon) = icon {
        let (width, height) = icon.dimensions();
        viewport = viewport.with_icon(egui::IconData { rgba: icon.into_raw(), width, height });
    }
    let at = test_position();
    if at.is_some() {
        viewport = viewport.with_active(false);
    }
    let options = NativeOptions {
        viewport,
        renderer: if is_opengl { Renderer::Glow } else { Renderer::Wgpu },
        ..Default::default()
    };
    let result = eframe::run_native(
        "FirmaPeru",
        options,
        Box::new(move |cc| {
            let window = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            };
            window::open(window, at);
            Ok(Box::new(ui::App::new(&cc.egui_ctx, window, files.into_iter().map(Into::into).collect())))
        }),
    );
    if let Err(e) = result {
        // La ventana no se puede volver a crear en el mismo proceso.
        let retried = !is_opengl
            && std::env::current_exe()
                .and_then(|exe| std::process::Command::new(exe).args(std::env::args().skip(1)).arg(OPENGL).spawn())
                .is_ok();
        if !retried {
            dialogs::alert(&format!("No se pudo abrir la ventana en este equipo: {e}"));
        }
    }
}

/// Monitor para las pruebas visuales, como `x,y`. No existe en la versión entregada.
fn test_position() -> Option<(i32, i32)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let text = std::env::var("FIRMAPERU_MONITOR").ok()?;
    let (x, y) = text.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}
