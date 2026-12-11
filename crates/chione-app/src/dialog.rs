//! A janela de "abrir arquivo" do próprio Windows.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};

/// Maior caminho que o Windows aceita, em caracteres UTF-16.
const MAX_PATH_CHARS: usize = 32768;

/// Pergunta ao usuário qual imagem abrir. Devolve `None` se ele cancelar.
pub fn pick_image() -> Option<PathBuf> {
    // Cada filtro é um par "nome\0padrão\0"; a lista termina com outro zero.
    let filter = wide("Imagens e vídeos\0*.gif;*.png;*.jpg;*.jpeg;*.webp;*.mp4\0Todos os arquivos\0*.*\0");
    let title = wide("Escolher imagem ou GIF");
    let mut file = vec![0u16; MAX_PATH_CHARS];

    // SAFETY: a struct zerada é um estado válido para o Windows, e os
    // ponteiros apontam para buffers que vivem até o fim da função.
    let chosen = unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file.as_mut_ptr();
        ofn.nMaxFile = file.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        GetOpenFileNameW(&mut ofn) != 0
    };
    if !chosen {
        return None;
    }

    // O caminho volta como UTF-16 terminado em zero.
    let len = file.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(OsString::from_wide(&file[..len])))
}

/// Converte para o formato de texto do Windows: UTF-16 terminado em zero.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
