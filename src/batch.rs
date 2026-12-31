//! Firma en bloque: un documento con error no detiene a los demás, y solo se da por firmado lo que se comprobó.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cert::{Certificate, Revocation, Validity};
use crate::sign::{self, Job, SignError};
use crate::write_file;

/// Resultado de un documento.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub input: PathBuf,
    /// Archivo firmado, o por qué no se firmó.
    pub result: Result<PathBuf, String>,
}

#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub outcomes: Vec<Outcome>,
    pub elapsed: Duration,
    /// Por qué se detuvo antes de terminar.
    pub stopped: Option<String>,
    /// La clave o el PIN fallaron: no conviene seguir usando la clave que quedó abierta.
    pub is_key_lost: bool,
}

impl Summary {
    pub fn signed(&self) -> usize {
        self.outcomes.iter().filter(|o| o.result.is_ok()).count()
    }
}

/// Comprueba que un certificado sirva para firmar. Consulta la revocación por Internet, una vez para todo el lote.
///
/// # Errors
///
/// Si está vencido o revocado, o no se puede comprobar.
pub fn check_certificate(cert: &Certificate) -> Result<(), String> {
    match cert.validity() {
        Validity::Expired => return Err(format!("El certificado venció el {}.", cert.period().1)),
        Validity::NotYet => return Err(format!("El certificado es válido desde el {}.", cert.period().0)),
        Validity::Current => {}
    }
    match cert.revocation() {
        Revocation::Good => Ok(()),
        Revocation::Revoked => Err("El certificado está revocado.".into()),
        Revocation::Unavailable => Err("No se pudo comprobar si el certificado está revocado. Revisa la conexión a \
                                        Internet e inténtalo de nuevo."
            .into()),
    }
}

/// Dónde se guarda cada documento firmado: uno solo queda junto al original; varios, en la carpeta `carpeta[F]`.
fn output_folder(input: &Path, suffix: &str, count: usize) -> PathBuf {
    let folder = input.parent().unwrap_or(Path::new(""));
    if count < 2 {
        return folder.to_owned();
    }
    match folder.file_name() {
        Some(name) => folder.with_file_name(format!("{}{suffix}", name.to_string_lossy())),
        // La raíz de una unidad no tiene carpeta hermana.
        None => folder.join(format!("Firmados{suffix}")),
    }
}

/// Un nombre que no exista todavía: nunca se reemplaza un documento.
fn free_path(folder: &Path, input: &Path, suffix: &str) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let first = folder.join(format!("{stem}{suffix}.pdf"));
    if !first.exists() {
        return first;
    }
    let numbered = (2..).map(|n| folder.join(format!("{stem}{suffix} ({n}).pdf")));
    numbered.into_iter().find(|p| !p.exists()).unwrap_or(first)
}

/// Firma todos los documentos. `report` recibe cada resultado; `cancel` detiene el lote entre un documento y otro.
pub fn run(files: &[PathBuf], job: &Job, cancel: &AtomicBool, report: &dyn Fn(&Outcome)) -> Summary {
    let start = Instant::now();
    let mut summary = Summary::default();
    for input in files {
        if cancel.load(Ordering::Relaxed) {
            summary.stopped = Some("Se canceló la firma.".into());
            break;
        }
        let folder = output_folder(input, &job.style.suffix, files.len());
        let result = sign::read(input).map_err(SignError::from).and_then(|data| {
            let signed = sign::sign(&data, job)?;
            std::fs::create_dir_all(&folder).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
            let output = free_path(&folder, input, &job.style.suffix);
            write_file(&output, &signed)?;
            Ok(output)
        });
        if let Err(SignError::Key(e)) = &result {
            // Seguir pediría el PIN una y otra vez, y la tarjeta se bloquea.
            (summary.stopped, summary.is_key_lost) = (Some(e.clone()), true);
        }
        let outcome = Outcome { input: input.clone(), result: result.map_err(|e| e.to_string()) };
        report(&outcome);
        summary.outcomes.push(outcome);
        if summary.stopped.is_some() {
            break;
        }
    }
    summary.elapsed = start.elapsed();
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::cell::Cell;
    use std::fs;

    #[test]
    fn one_bad_document_does_not_stop_the_rest() {
        let config = Config::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe")).expect("se lee");
        let job = Job::new(&config, &config.styles[2], crate::cert::test_certificate()).expect("se prepara");
        let base = std::env::temp_dir().join(format!("firma-lote-{}", std::process::id()));
        let folder = base.join("Año 2026");
        fs::create_dir_all(&folder).expect("se crea");
        let files = ["uno.pdf", "dañado.pdf", "tres.pdf"].map(|n| folder.join(n));
        for f in &files {
            fs::write(f, include_bytes!("../tests/fixtures/basico.pdf")).expect("se escribe");
        }
        fs::write(&files[1], b"%PDF-1.7 no es un documento").expect("se escribe");
        let cancel = AtomicBool::new(false);
        let count = Cell::new(0);
        let summary = run(&files, &job, &cancel, &|_| count.set(count.get() + 1));
        assert_eq!((summary.signed(), summary.outcomes.len(), count.get()), (2, 3, 3));
        assert!(summary.outcomes[1].result.is_err() && summary.stopped.is_none());
        let output = base.join("Año 2026[F]");
        assert_eq!(fs::read_dir(&output).expect("existe").count(), 2, "sin restos ni archivos vacíos");
        assert!(output.join("tres[F].pdf").exists());
        run(&files[..1], &job, &cancel, &|_| {});
        run(&files[..1], &job, &cancel, &|_| {});
        assert!(folder.join("uno[F].pdf").exists() && folder.join("uno[F] (2).pdf").exists(), "no reemplaza");
        cancel.store(true, Ordering::Relaxed);
        let summary = run(&files, &job, &cancel, &|_| {});
        assert!(summary.outcomes.is_empty() && summary.stopped.is_some());
        fs::remove_dir_all(&base).expect("se limpia");
    }
}
