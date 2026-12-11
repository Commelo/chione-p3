//! Registro em arquivo do que o app faz.
//!
//! O app não tem janela nem terminal, então este arquivo é o único lugar
//! onde dá para ver o que aconteceu.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// Quando o arquivo passa deste tamanho, vira `.old` e começa outro.
const MAX_BYTES: u64 = 512 * 1024;

/// O arquivo aberto. `Mutex` porque mais de uma thread pode escrever.
static FILE: Mutex<Option<File>> = Mutex::new(None);

/// Abre o arquivo de log. Se não der, o app segue sem registrar.
pub fn init(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(path, path.with_extension("log.old"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(path) {
        *FILE.lock().unwrap() = Some(file);
    }
}

/// Acrescenta uma linha com data e hora.
pub fn write(message: &str) {
    if let Some(file) = FILE.lock().unwrap().as_mut() {
        let _ = writeln!(file, "{} {message}", timestamp());
    }
}

fn timestamp() -> String {
    // SAFETY: a struct zerada é válida e o Windows preenche todos os campos.
    let now = unsafe {
        let mut now = std::mem::zeroed();
        GetLocalTime(&mut now);
        now
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}
