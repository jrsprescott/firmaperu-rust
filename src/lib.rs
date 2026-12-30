//! Motor de Firma Perú en Rust: configuración, firma, firma en bloque y verificación de PDF.

pub mod batch;
pub mod card;
pub mod cert;
pub mod clock;
pub mod cms;
pub mod config;
pub mod http;
pub mod objects;
pub mod pdfium;
pub mod sign;
pub mod stamp;
pub mod update;
pub mod verify;

/// Texto terminado en NUL para las funciones de Windows.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Escribe un archivo completo o no deja nada: primero en uno temporal de la misma carpeta.
///
/// # Errors
///
/// Si no hay permiso o espacio en el disco.
pub fn write_file(path: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let mut name = path.file_name().ok_or("La ruta no es válida.")?.to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let partial = path.with_file_name(name);
    std::fs::write(&partial, data).and_then(|()| std::fs::rename(&partial, path)).map_err(|e| {
        // Lo que importa es el primer error; el temporal puede no existir.
        let _ = std::fs::remove_file(&partial);
        format!("No se pudo guardar «{}»: {e}", path.display())
    })
}
