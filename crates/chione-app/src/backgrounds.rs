//! A pasta de fundos, do lado do app da bandeja. A lista e a importação
//! ficam em `chione_config::backgrounds`, que a janela de configuração
//! também usa.

use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null;

pub use chione_config::backgrounds::{import, list, Backgrounds};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Abre a pasta no Explorador de Arquivos, criando-a se ainda não existir.
pub fn open(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();

    // SAFETY: os dois textos são válidos durante a chamada e terminam em zero.
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), dir.as_ptr(), null(), null(), SW_SHOWNORMAL)
    };
    // A API devolve um número maior que 32 quando dá certo.
    result as usize > 32
}
