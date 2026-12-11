//! Encerramento junto com o Windows.
//!
//! Ao desligar, reiniciar ou sair da conta, o Windows avisa as janelas e
//! logo mata os processos. O app da bandeja não tem janela própria, então
//! não recebia o aviso e o display ficava parado no último quadro. A janela
//! oculta daqui recebe o aviso e encerra a thread do display, que manda o
//! comando de saída escolhido em "ao fechar o app".

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::time::Duration;

use chione_hid::Closer;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, PostQuitMessage, RegisterClassW, WM_ENDSESSION,
    WM_QUERYENDSESSION, WNDCLASSW, WS_POPUP,
};

/// Quanto esperar a thread do display mandar o comando de saída. O Windows
/// dá poucos segundos a cada programa antes de matá-lo.
const LIMIT: Duration = Duration::from_secs(3);

thread_local! {
    /// O procedimento da janela não recebe dados do app; pega daqui.
    static CLOSER: RefCell<Option<Closer>> = const { RefCell::new(None) };
}

/// A janela oculta. Enquanto existir, o aviso de desligamento é atendido.
pub struct Watch {
    window: HWND,
}

impl Watch {
    /// Cria a janela na thread que roda o laço de mensagens. Devolve `None`
    /// se o Windows recusar.
    pub fn new(closer: Closer) -> Option<Self> {
        let class: Vec<u16> = "ChioneP3Sessao".encode_utf16().chain(Some(0)).collect();
        // SAFETY: os textos terminam em zero e valem durante as chamadas; a
        // struct zerada é válida e os campos que importam são preenchidos.
        let window = unsafe {
            let instance = GetModuleHandleW(null());
            let mut info: WNDCLASSW = std::mem::zeroed();
            info.lpfnWndProc = Some(procedure);
            info.hInstance = instance;
            info.lpszClassName = class.as_ptr();
            RegisterClassW(&info);
            // De nível superior e nunca mostrada: só janela assim recebe o
            // aviso de fim de sessão.
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if window.is_null() {
            return None;
        }
        CLOSER.with(|slot| *slot.borrow_mut() = Some(closer));
        Some(Watch { window })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        CLOSER.with(|slot| slot.borrow_mut().take());
        // SAFETY: a janela foi criada em `new` e só é destruída aqui.
        unsafe {
            DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        // O app nunca impede o desligamento.
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION if wparam != 0 => {
            // Tem de terminar aqui dentro: quando esta função retorna, o
            // Windows pode matar o processo a qualquer momento.
            if let Some(closer) = CLOSER.with(|slot| slot.borrow_mut().take()) {
                crate::log::write("encerrando com o Windows");
                if !closer.close(LIMIT) {
                    crate::log::write("o display não respondeu a tempo ao encerrar");
                }
            }
            // SAFETY: chamada simples, na thread dona da fila de mensagens.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: repassa ao Windows a mensagem que ele mesmo entregou.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
