//! Abrir o app junto com o Windows.
//!
//! Há dois caminhos. Sem administrador, o app entra na chave `Run` do
//! usuário; o Windows abre esses programas em fila e pode levar minutos.
//! Como administrador, o app cria uma tarefa agendada, que abre 10 segundos
//! depois do logon e já com o privilégio que os sensores avançados pedem.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const TASK_NAME: &str = "ChioneP3 Display";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "ChioneP3";
/// Impede o Windows de abrir uma janela de terminal para o `schtasks`.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Diz se o app está configurado para abrir com o Windows.
pub fn is_enabled() -> bool {
    run_key_exists() || task_exists()
}

/// Liga a abertura automática, pelo melhor caminho que o privilégio permite.
pub fn enable(elevated: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    if elevated {
        create_task(&exe)?;
        // A tarefa substitui a chave; com as duas, o app abriria duas vezes.
        remove_run_key();
        Ok(())
    } else {
        set_run_key(&exe)
    }
}

/// Troca a chave `Run` pela tarefa agendada quando o app passa a rodar como
/// administrador. Devolve `Ok(true)` se trocou.
///
/// Sem isto, quem ligou a abertura automática antes de usar o app como
/// administrador continuaria na chave `Run`, que abre o app sem privilégio.
pub fn upgrade(elevated: bool) -> Result<bool, String> {
    if !elevated || !run_key_exists() || task_exists() {
        return Ok(false);
    }
    enable(true)?;
    Ok(true)
}

/// Abre o app pela tarefa agendada, que já roda como administrador e sem o
/// aviso de permissão. Devolve `false` se a tarefa não existe ou não abriu.
pub fn run_task() -> bool {
    task_exists() && schtasks(&["/run", "/tn", TASK_NAME]).is_ok()
}

pub fn disable() -> Result<(), String> {
    remove_run_key();
    if task_exists() {
        schtasks(&["/delete", "/tn", TASK_NAME, "/f"])
            .map_err(|err| format!("a tarefa agendada só sai como administrador ({err})"))?;
    }
    Ok(())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn run_key_exists() -> bool {
    // SAFETY: os textos terminam em zero; sem buffer, a função só confere
    // se o valor existe e é texto.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(RUN_VALUE).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    status == ERROR_SUCCESS
}

fn set_run_key(exe: &Path) -> Result<(), String> {
    // Aspas em volta, porque o caminho pode ter espaços.
    let mut command: Vec<u16> = vec!['"' as u16];
    command.extend(exe.as_os_str().encode_wide());
    command.extend(['"' as u16, 0]);

    // SAFETY: os textos terminam em zero e o tamanho passado é o do buffer,
    // em bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(RUN_VALUE).as_ptr(),
            REG_SZ,
            command.as_ptr().cast(),
            (command.len() * 2) as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("o registro do Windows recusou a gravação (erro {status})"))
    }
}

fn remove_run_key() {
    // SAFETY: os textos terminam em zero. Se o valor não existir, nada muda.
    unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr());
    }
}

fn task_exists() -> bool {
    schtasks(&["/query", "/tn", TASK_NAME]).is_ok()
}

fn create_task(exe: &Path) -> Result<(), String> {
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) => format!("{domain}\\{name}"),
        _ => return Err("o nome do usuário não foi encontrado".to_string()),
    };
    let xml = task_xml(&user, &exe.to_string_lossy());

    // O `schtasks` lê a definição de um arquivo em UTF-16.
    let file = std::env::temp_dir().join("chionep3-tarefa.xml");
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&file, bytes).map_err(|err| err.to_string())?;

    let result = schtasks(&["/create", "/tn", TASK_NAME, "/xml", &file.to_string_lossy(), "/f"]);
    let _ = std::fs::remove_file(&file);
    result
}

/// Roda o `schtasks` do Windows e devolve a mensagem dele em caso de erro.
fn schtasks(args: &[&str]) -> Result<(), String> {
    let output = Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A definição da tarefa: abre o app 10 segundos depois do logon do usuário,
/// com o maior privilégio que ele tem, sem limite de tempo e uma vez só.
fn task_xml(user: &str, exe: &str) -> String {
    let user = escape_xml(user);
    let exe = escape_xml(exe);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Abre o app do display do Chione P3 no logon.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>PT10S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
    </Exec>
  </Actions>
</Task>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_runs_at_logon_with_highest_privilege() {
        let xml = task_xml(r"PC\ana", r"C:\Apps\chione-app.exe");
        assert!(xml.contains("<UserId>PC\\ana</UserId>"));
        assert!(xml.contains("<Delay>PT10S</Delay>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Command>C:\\Apps\\chione-app.exe</Command>"));
    }

    #[test]
    fn special_characters_do_not_break_the_xml() {
        let xml = task_xml("PC\\a&b", r"C:\Jogos <1>\chione-app.exe");
        assert!(xml.contains("<UserId>PC\\a&amp;b</UserId>"));
        assert!(xml.contains("<Command>C:\\Jogos &lt;1&gt;\\chione-app.exe</Command>"));
    }
}
