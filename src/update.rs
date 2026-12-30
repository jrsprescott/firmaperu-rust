//! Versiones nuevas del programa, publicadas en GitHub.
//!
//! Cada publicación lleva el instalador y `actualizacion.txt`, que `instalador/crear.sh` escribe con la versión, la
//! huella del instalador y las novedades. No se usa la API de GitHub: limita las consultas por dirección de Internet, y
//! todas las PC de una oficina comparten la misma.

use std::env;
use std::path::PathBuf;
use std::process::Command;

use crate::{cms, http, write_file};

/// Página de la última versión.
pub const PAGE: &str = "https://github.com/jrsprescott/firmaperu-rust/releases/latest";
const RELEASES: &str = "https://github.com/jrsprescott/firmaperu-rust/releases";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Una versión más reciente que esta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// Qué trae, una novedad por línea.
    pub notes: String,
    /// SHA-256 del instalador, en hexadecimal.
    sha256: String,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let out = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(out)
}

/// Servidor de las publicaciones; en las pruebas puede ser otro.
fn releases() -> String {
    let test = if cfg!(debug_assertions) { env::var("FIRMAPERU_PUBLICACIONES").ok() } else { None };
    test.unwrap_or_else(|| RELEASES.into())
}

fn installer(version: &str) -> String {
    format!("FirmaPeru-{version}-x64.msi")
}

impl Update {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        let version = lines.next()?.strip_prefix("version=")?.trim();
        let sha256 = lines.next()?.strip_prefix("sha256=")?.trim();
        // La versión forma parte de una dirección y de un nombre de archivo: solo números.
        let [a, b, c] = numbers(version)?;
        let is_hash = sha256.len() == 64 && sha256.bytes().all(|c| c.is_ascii_hexdigit());
        is_hash.then(|| Self {
            version: format!("{a}.{b}.{c}"),
            sha256: sha256.to_ascii_lowercase(),
            notes: lines.collect::<Vec<_>>().join("\n").trim().to_owned(),
        })
    }

    fn is_newer_than(&self, version: &str) -> bool {
        numbers(&self.version) > numbers(version)
    }

    /// Busca una versión más reciente. `None`: esta es la última.
    ///
    /// # Errors
    ///
    /// Si no hay conexión o lo publicado no se entiende.
    pub fn find() -> Result<Option<Self>, String> {
        let data = http::request(&format!("{}/latest/download/actualizacion.txt", releases()), "", None, 64 << 10)?;
        let update = std::str::from_utf8(&data).ok().and_then(Self::parse);
        let update = update.ok_or("No se entiende la información de la última versión.")?;
        Ok(update.is_newer_than(CURRENT).then_some(update))
    }

    fn check(&self, data: &[u8]) -> Result<(), String> {
        let hash: String = cms::sha256(&[data])?.iter().map(|b| format!("{b:02x}")).collect();
        if hash == self.sha256 { Ok(()) } else { Err("El instalador llegó dañado. Inténtelo de nuevo.".into()) }
    }

    /// Descarga el instalador en la carpeta temporal y comprueba su huella.
    ///
    /// # Errors
    ///
    /// Si no se puede descargar o guardar, o no es el que se publicó.
    pub fn download(&self) -> Result<PathBuf, String> {
        const MAX: usize = 200 << 20;
        let name = installer(&self.version);
        let data = http::request(&format!("{}/download/v{}/{name}", releases(), self.version), "", None, MAX)?;
        self.check(&data)?;
        let path = env::temp_dir().join(name);
        write_file(&path, &data)?;
        Ok(path)
    }
}

/// Si el programa se instaló con el MSI. La carpeta portátil no la puede actualizar el instalador.
pub fn is_installed() -> bool {
    let folder = env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("FirmaPeruRust"));
    let own = env::current_exe().ok().and_then(|p| p.parent().map(|p| p.as_os_str().to_ascii_lowercase()));
    folder.is_some_and(|f| Some(f.as_os_str().to_ascii_lowercase()) == own)
}

/// Abre el instalador, que pide permiso, reemplaza el programa y lo vuelve a abrir. Hay que cerrar el programa enseguida.
///
/// # Errors
///
/// Si Windows no puede abrirlo.
pub fn install(installer: &std::path::Path) -> Result<(), String> {
    let system = env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    Command::new(system.join(r"System32\msiexec.exe"))
        .arg("/i")
        .arg(installer)
        .args(["/passive", "/norestart", "REABRIR=1"])
        .spawn()
        .map(drop)
        .map_err(|e| format!("No se pudo abrir el instalador: {e}"))
}

/// Borra el instalador con el que se llegó a esta versión.
pub fn clean() {
    // Lo normal es que no exista; si sigue en uso, se borra la próxima vez.
    let _ = std::fs::remove_file(env::temp_dir().join(installer(CURRENT)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Huella de «abc».
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn reads_what_is_published() {
        let text = format!("version=1.10.0\r\nsha256={}\r\n\r\nUna cosa.\r\nOtra.\r\n", ABC.to_uppercase());
        let update = Update::parse(&text).expect("se entiende");
        assert_eq!((update.version.as_str(), update.notes.as_str()), ("1.10.0", "Una cosa.\nOtra."));
        assert!(update.check(b"abc").is_ok() && update.check(b"abd").is_err());
    }

    #[test]
    fn compares_versions_as_numbers() {
        let update = Update::parse(&format!("version=1.10.0\nsha256={ABC}")).expect("se entiende");
        assert!(update.is_newer_than("1.9.9") && !update.is_newer_than("1.10.0") && !update.is_newer_than("2.0.0"));
    }

    #[test]
    fn rejects_what_is_not_a_version() {
        for (version, hash) in [("1.0", ABC), ("1.0.0.0", ABC), ("../1.0", ABC), ("1.0.x", ABC), ("1.0.9", "abc")] {
            assert_eq!(Update::parse(&format!("version={version}\nsha256={hash}")), None);
        }
        assert_eq!(Update::parse("<html>Not Found</html>"), None);
    }
}
