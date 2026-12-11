//! Garante que só um app fale com o display por vez.

use std::ptr::null;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// Nome do mutex. É o mesmo do app antigo em Python, de propósito: os dois
/// disputariam o display se rodassem juntos.
const NAME: &str = "Local\\ChioneP3";

/// Enquanto este valor existir, nenhuma outra instância consegue iniciar.
pub struct SingleInstance {
    _handle: HANDLE,
}

impl SingleInstance {
    /// Devolve `None` se já houver outra instância rodando.
    pub fn acquire() -> Option<Self> {
        // O Windows espera texto em UTF-16 terminado em zero.
        let name: Vec<u16> = NAME.encode_utf16().chain(Some(0)).collect();

        // SAFETY: `name` é válido durante a chamada e termina em zero.
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        // SAFETY: lê o erro da chamada que acabou de ser feita nesta thread.
        let error = unsafe { GetLastError() };

        // Handle nulo acontece quando o mutex é de um processo elevado e este
        // não é: também significa que já existe outra instância.
        if handle.is_null() || error == ERROR_ALREADY_EXISTS {
            return None;
        }
        Some(SingleInstance { _handle: handle })
    }
}

impl Drop for SingleInstance {
    /// Libera o nome para outra instância. O Windows também faz isso sozinho
    /// quando o processo termina; soltar antes serve para reabrir o app como
    /// administrador sem a cópia nova esbarrar nesta.
    fn drop(&mut self) {
        // SAFETY: o handle veio de `CreateMutexW` e só é fechado aqui.
        unsafe {
            CloseHandle(self._handle);
        }
    }
}
