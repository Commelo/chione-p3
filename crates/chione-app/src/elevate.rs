//! Privilégio de administrador: saber se o app tem e pedir ao Windows.
//!
//! A temperatura da CPU, os discos e a placa-mãe só aparecem nos sensores
//! avançados quando o app roda como administrador.

use std::os::windows::ffi::OsStrExt;
use std::ptr::null;

use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn is_elevated() -> bool {
    // SAFETY: a função não recebe nada e só consulta o processo atual.
    unsafe { IsUserAnAdmin() != 0 }
}

/// Abre outra cópia do app como administrador; o Windows mostra o aviso de
/// permissão. Devolve `false` se o usuário recusar ou se algo falhar.
pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();

    // SAFETY: os dois textos são válidos durante a chamada e terminam em zero.
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), null(), null(), SW_SHOWNORMAL)
    };
    // A API devolve um número maior que 32 quando dá certo.
    result as usize > 32
}
