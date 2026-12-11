//! A pasta de fundos: imagens e GIFs que o menu oferece para troca rápida.
//!
//! O app não traz fundos embutidos. O usuário põe os arquivos em
//! `%APPDATA%\ChioneP3\fundos` e o menu lista o que encontrar lá.

use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::null;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Extensões de imagem parada que o app sabe abrir.
const STILL_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Os arquivos da pasta de fundos, cada grupo em ordem alfabética.
#[derive(Debug, Default, PartialEq)]
pub struct Backgrounds {
    pub animated: Vec<PathBuf>,
    pub stills: Vec<PathBuf>,
}

/// Lista a pasta. GIF conta como animado; as outras imagens, como estáticas.
/// Pasta ausente ou ilegível dá uma lista vazia.
pub fn list(dir: &Path) -> Backgrounds {
    let mut found = Backgrounds::default();
    let Ok(entries) = fs::read_dir(dir) else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else { continue };
        let extension = extension.to_ascii_lowercase();
        if extension == "gif" {
            found.animated.push(path);
        } else if STILL_EXTENSIONS.contains(&extension.as_str()) {
            found.stills.push(path);
        }
    }
    found.animated.sort();
    found.stills.sort();
    found
}

/// Copia um arquivo escolhido pelo usuário para a pasta de fundos e devolve
/// o caminho da cópia. Arquivo que já está na pasta fica onde está.
///
/// Se já houver outro arquivo com o mesmo nome, a cópia ganha um número no
/// fim ("foto-2.png"); nada é sobrescrito.
pub fn import(dir: &Path, file: &Path) -> io::Result<PathBuf> {
    if file.parent() == Some(dir) {
        return Ok(file.to_path_buf());
    }
    let size = fs::metadata(file)?.len();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    fs::create_dir_all(dir)?;
    for number in 1.. {
        let name = if number == 1 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem}-{number}.{extension}")
        };
        let target = dir.join(name);
        match fs::metadata(&target) {
            // Mesmo nome e mesmo tamanho: é o mesmo arquivo, já importado.
            Ok(existing) if existing.len() == size => return Ok(target),
            Ok(_) => continue,
            Err(_) => {
                fs::copy(file, &target)?;
                return Ok(target);
            }
        }
    }
    unreachable!("o laço só termina devolvendo um caminho")
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_gifs_from_stills_and_skips_the_rest() {
        let dir = std::env::temp_dir().join(format!("chione-fundos-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("subpasta.gif")).unwrap();
        for name in ["b.GIF", "a.gif", "foto.png", "capa.JPG", "notas.txt", "semextensao"] {
            fs::write(dir.join(name), b"x").unwrap();
        }

        let found = list(&dir);
        assert_eq!(found.animated, [dir.join("a.gif"), dir.join("b.GIF")]);
        assert_eq!(found.stills, [dir.join("capa.JPG"), dir.join("foto.png")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_copies_once_and_never_overwrites() {
        let base = std::env::temp_dir().join(format!("chione-importa-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("fundos");
        fs::create_dir_all(base.join("outra")).unwrap();
        let first = base.join("foto.png");
        let other = base.join("outra").join("foto.png");
        fs::write(&first, b"abc").unwrap();
        fs::write(&other, b"abcdef").unwrap();

        let copy = import(&dir, &first).unwrap();
        assert_eq!(copy, dir.join("foto.png"));
        // De novo o mesmo arquivo: reaproveita a cópia.
        assert_eq!(import(&dir, &first).unwrap(), copy);
        // Outro arquivo com o mesmo nome: ganha um número.
        assert_eq!(import(&dir, &other).unwrap(), dir.join("foto-2.png"));
        assert_eq!(fs::read(&copy).unwrap(), b"abc");
        // O que já está na pasta não é copiado.
        assert_eq!(import(&dir, &copy).unwrap(), copy);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_folder_gives_an_empty_list() {
        let dir = std::env::temp_dir().join("chione-fundos-que-nao-existe");
        assert_eq!(list(&dir), Backgrounds::default());
    }
}
