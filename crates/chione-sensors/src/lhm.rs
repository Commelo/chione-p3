//! Sensores avançados, lidos por um processo auxiliar (`sensorworker`) que
//! usa o LibreHardwareMonitor.
//!
//! O processo auxiliar só roda enquanto há um [`LhmClient`] vivo. Uma thread
//! própria conversa com ele, para o resto do app nunca ficar esperando.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Kind;

/// Começo do identificador de todo sensor que vem do processo auxiliar.
pub const PREFIX: &str = "lhm:";

/// De quanto em quanto tempo os valores são pedidos.
const UPDATE_EVERY: Duration = Duration::from_secs(1);
/// Espera antes de reabrir o processo auxiliar depois de uma falha.
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// Impede o Windows de abrir uma janela de terminal para o processo.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Um sensor que o processo auxiliar sabe ler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LhmSensor {
    /// Identificador do LibreHardwareMonitor, como `/amdcpu/0/temperature/2`.
    pub id: String,
    /// Nome da peça, como "AMD Ryzen 9 7950X3D".
    pub hardware: String,
    /// Categoria da peça: "cpu", "gpuamd", "storage", "motherboard"...
    #[serde(default)]
    pub hardware_type: String,
    /// Grandeza: "temperature", "load", "fan", "power"...
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
}

/// A lista de sensores que o processo auxiliar informa ao abrir.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// Sem administrador, parte dos sensores não aparece.
    pub admin: bool,
    pub sensors: Vec<LhmSensor>,
}

#[derive(Deserialize)]
struct Value {
    id: String,
    value: Option<f32>,
}

impl LhmSensor {
    /// O identificador usado na configuração e no menu.
    pub fn full_id(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }

    pub fn reading_kind(&self) -> Kind {
        match self.kind.as_str() {
            "temperature" => Kind::Temperature,
            "load" | "control" | "level" => Kind::Percent,
            "fan" => Kind::Fan,
            "power" => Kind::Power,
            _ => Kind::Other,
        }
    }

    /// Diz se o sensor entra no menu da bandeja.
    ///
    /// O LibreHardwareMonitor lista centenas de itens. O menu fica com
    /// temperatura, ventoinha, potência e uso, sem os valores por núcleo e
    /// sem os limites de fábrica, que não são leituras.
    pub fn in_menu(&self) -> bool {
        let name = self.name.as_str();
        match self.kind.as_str() {
            "temperature" => {
                !["Limit", "Resolution", "Warning", "Critical"].iter().any(|word| name.contains(word))
            }
            "fan" => true,
            "power" => !name.contains("Core #"),
            "load" => {
                !name.contains("Core #")
                    && !name.contains("Thread")
                    && !name.starts_with("D3D")
                    && self.hardware != "Virtual Memory"
            }
            _ => false,
        }
    }

    /// Nome curto para desenhar no display, que só tem 240 pixels de largura.
    pub fn label(&self) -> String {
        let device = match self.hardware_type.as_str() {
            "cpu" => "CPU",
            "memory" => "RAM",
            "storage" => "SSD",
            "motherboard" | "superio" => "PLACA",
            kind if kind.starts_with("gpu") => "GPU",
            _ => "",
        };
        // Os sensores principais de cada peça ganham um nome direto.
        const MAIN: [&str; 8] = [
            "Core (Tctl/Tdie)",
            "CPU Package",
            "Package",
            "GPU Core",
            "GPU Fan",
            "GPU Package",
            "Composite Temperature",
            "CPU Total",
        ];
        if !device.is_empty() && MAIN.contains(&self.name.as_str()) {
            return match self.kind.as_str() {
                "temperature" => format!("TEMP {device}"),
                "fan" => format!("FAN {device}"),
                _ => device.to_string(),
            };
        }
        self.name.to_uppercase().chars().take(14).collect()
    }
}

/// Texto de um valor, com a unidade da grandeza.
pub fn format_value(kind: Kind, value: f32) -> String {
    match kind {
        Kind::Percent => format!("{value:.0}%"),
        Kind::Temperature => format!("{value:.0}°C"),
        Kind::Fan => format!("{value:.0} RPM"),
        Kind::Power => format!("{value:.0} W"),
        Kind::Other => format!("{value:.1}"),
    }
}

/// Lê a lista guardada na última vez em que o processo auxiliar rodou.
pub fn load_catalog(path: &Path) -> Option<Catalog> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub fn save_catalog(path: &Path, catalog: &Catalog) -> io::Result<()> {
    fs::write(path, serde_json::to_string(catalog).map_err(io::Error::other)?)
}

fn parse_values(line: &str) -> Option<HashMap<String, f32>> {
    let values: Vec<Value> = serde_json::from_str(line).ok()?;
    Some(values.into_iter().filter_map(|item| Some((item.id, item.value?))).collect())
}

/// O que a thread do processo auxiliar avisa ao app.
#[derive(Debug)]
pub enum LhmEvent {
    /// O processo abriu e informou os sensores que tem.
    Started(Catalog),
    /// O processo não abriu ou parou; será tentado de novo.
    Failed(String),
}

/// O que a thread e o resto do app compartilham.
struct Shared {
    stop: AtomicBool,
    /// Identificadores a ler (sem o prefixo) e se a lista mudou.
    watch: Mutex<(Vec<String>, bool)>,
    values: Mutex<HashMap<String, f32>>,
}

/// Mantém o processo auxiliar rodando e guarda as últimas leituras.
///
/// Quando este valor deixa de existir, o processo auxiliar é encerrado.
pub struct LhmClient {
    shared: Arc<Shared>,
    thread: Thread,
    pub events: Receiver<LhmEvent>,
}

impl LhmClient {
    pub fn spawn(worker: PathBuf) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            watch: Mutex::new((Vec::new(), true)),
            values: Mutex::new(HashMap::new()),
        });
        let (sender, events) = mpsc::channel();
        let for_thread = Arc::clone(&shared);
        let handle = thread::spawn(move || run(&worker, &for_thread, &sender));
        LhmClient { shared, thread: handle.thread().clone(), events }
    }

    /// Define quais sensores ler. Os identificadores vêm sem o prefixo.
    pub fn set_watch(&self, ids: Vec<String>) {
        let mut watch = self.shared.watch.lock().unwrap();
        if watch.0 != ids {
            *watch = (ids, true);
            drop(watch);
            self.thread.unpark();
        }
    }

    /// A última leitura de um sensor, se houver.
    pub fn value(&self, id: &str) -> Option<f32> {
        self.shared.values.lock().unwrap().get(id).copied()
    }
}

impl Drop for LhmClient {
    fn drop(&mut self) {
        // A thread acorda, pede ao processo que saia e termina sozinha.
        self.shared.stop.store(true, Ordering::Relaxed);
        self.thread.unpark();
    }
}

/// O corpo da thread: abre o processo e o reabre se ele cair.
fn run(worker: &Path, shared: &Shared, events: &Sender<LhmEvent>) {
    let mut last_error = String::new();
    while !shared.stop.load(Ordering::Relaxed) {
        let error = match session(worker, shared, events) {
            Ok(()) => break,
            Err(err) => err.to_string(),
        };
        shared.values.lock().unwrap().clear();
        // A mesma falha repetida é avisada uma vez só.
        if error != last_error {
            let _ = events.send(LhmEvent::Failed(error.clone()));
            last_error = error;
        }
        // A lista de sensores precisa ser reenviada ao processo novo.
        shared.watch.lock().unwrap().1 = true;
        thread::park_timeout(RETRY_AFTER);
    }
}

/// Uma vida do processo auxiliar. Só devolve `Ok` quando o app pediu para
/// parar; qualquer problema na conversa é um erro.
fn session(worker: &Path, shared: &Shared, events: &Sender<LhmEvent>) -> io::Result<()> {
    let mut child = Command::new(worker)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|err| io::Error::other(format!("{} não abriu: {err}", worker.display())))?;
    let result = talk(&mut child, shared, events);
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

fn talk(child: &mut Child, shared: &Shared, events: &Sender<LhmEvent>) -> io::Result<()> {
    let mut stdin: ChildStdin = child.stdin.take().ok_or_else(|| io::Error::other("sem entrada"))?;
    let stdout: ChildStdout = child.stdout.take().ok_or_else(|| io::Error::other("sem saída"))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut next_line = || -> io::Result<String> {
        lines.next().unwrap_or_else(|| Err(io::Error::other("o processo de sensores parou")))
    };

    let catalog: Catalog = serde_json::from_str(&next_line()?).map_err(io::Error::other)?;
    let _ = events.send(LhmEvent::Started(catalog));

    // Sem sensores escolhidos o processo fica parado, só com a lista aberta.
    let mut watching = false;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            // Fechar a entrada também encerra o processo, se isto falhar.
            let _ = stdin.write_all(b"quit\n");
            return Ok(());
        }
        let changed = {
            let mut watch = shared.watch.lock().unwrap();
            let changed = watch.1.then(|| watch.0.clone());
            watch.1 = false;
            changed
        };
        if let Some(ids) = changed {
            stdin.write_all(format!("watch {}\n", ids.join(" ")).as_bytes())?;
            // Leituras de sensores que saíram da lista não valem mais.
            shared.values.lock().unwrap().retain(|id, _| ids.contains(id));
            watching = !ids.is_empty();
        }
        if watching {
            stdin.write_all(b"update\n")?;
            let values = parse_values(&next_line()?)
                .ok_or_else(|| io::Error::other("resposta inválida do processo de sensores"))?;
            *shared.values.lock().unwrap() = values;
        } else if child.try_wait()?.is_some() {
            return Err(io::Error::other("o processo de sensores parou"));
        }
        thread::park_timeout(UPDATE_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor(hardware_type: &str, hardware: &str, kind: &str, name: &str) -> LhmSensor {
        LhmSensor {
            id: "/x/0".into(),
            hardware: hardware.into(),
            hardware_type: hardware_type.into(),
            kind: kind.into(),
            name: name.into(),
        }
    }

    #[test]
    fn parses_the_catalog_line() {
        let line = r#"{"admin":true,"sensors":[{"id":"/amdcpu/0/temperature/2","hardware":"AMD Ryzen 9 7950X3D","hardware_type":"cpu","type":"temperature","name":"Core (Tctl/Tdie)"}]}"#;
        let catalog: Catalog = serde_json::from_str(line).unwrap();
        assert!(catalog.admin);
        assert_eq!(catalog.sensors[0].full_id(), "lhm:/amdcpu/0/temperature/2");
        assert_eq!(catalog.sensors[0].reading_kind(), Kind::Temperature);
        assert_eq!(catalog.sensors[0].label(), "TEMP CPU");
    }

    #[test]
    fn parses_values_and_skips_the_empty_ones() {
        let values = parse_values(r#"[{"id":"/a","value":48.25},{"id":"/b","value":null}]"#).unwrap();
        assert_eq!(values.get("/a"), Some(&48.25));
        assert!(!values.contains_key("/b"));
        assert!(parse_values("lixo").is_none());
    }

    #[test]
    fn menu_keeps_readings_and_drops_noise() {
        assert!(sensor("cpu", "Ryzen", "temperature", "Core (Tctl/Tdie)").in_menu());
        assert!(sensor("gpuamd", "RX", "fan", "GPU Fan").in_menu());
        assert!(sensor("cpu", "Ryzen", "power", "Package").in_menu());
        assert!(sensor("cpu", "Ryzen", "load", "CPU Total").in_menu());
        // Limites de fábrica não são leituras.
        assert!(!sensor("storage", "SSD", "temperature", "Critical Temperature").in_menu());
        assert!(!sensor("memory", "DIMM", "temperature", "Thermal Sensor High Limit").in_menu());
        // Valores por núcleo e grandezas fora do menu.
        assert!(!sensor("cpu", "Ryzen", "power", "Core #12 (SMU)").in_menu());
        assert!(!sensor("cpu", "Ryzen", "load", "CPU Core #3 Thread #1").in_menu());
        assert!(!sensor("gpuamd", "RX", "load", "D3D Copy").in_menu());
        assert!(!sensor("cpu", "Ryzen", "clock", "Core #1").in_menu());
        assert!(!sensor("motherboard", "Nuvoton", "control", "Fan #1").in_menu());
    }

    #[test]
    fn labels_are_short() {
        assert_eq!(sensor("gpuamd", "RX", "temperature", "GPU Core").label(), "TEMP GPU");
        assert_eq!(sensor("gpuamd", "RX", "fan", "GPU Fan").label(), "FAN GPU");
        assert_eq!(sensor("gpuamd", "RX", "power", "GPU Package").label(), "GPU");
        assert_eq!(sensor("storage", "SSD", "temperature", "Composite Temperature").label(), "TEMP SSD");
        // Os demais usam o próprio nome, cortado para caber.
        assert_eq!(sensor("cpu", "Ryzen", "temperature", "CCDs Average (Tdie)").label(), "CCDS AVERAGE (");
        assert_eq!(sensor("gpuamd", "RX", "temperature", "GPU Hot Spot").label(), "GPU HOT SPOT");
    }

    #[test]
    fn values_carry_their_unit() {
        assert_eq!(format_value(Kind::Temperature, 48.25), "48°C");
        assert_eq!(format_value(Kind::Fan, 1234.6), "1235 RPM");
        assert_eq!(format_value(Kind::Power, 60.94), "61 W");
        assert_eq!(format_value(Kind::Percent, 2.9), "3%");
    }

    #[test]
    fn catalog_survives_saving_and_loading() {
        let path = std::env::temp_dir().join(format!("chione-lhm-{}.json", std::process::id()));
        let catalog = Catalog { admin: true, sensors: vec![sensor("cpu", "Ryzen", "load", "CPU Total")] };
        save_catalog(&path, &catalog).unwrap();
        assert_eq!(load_catalog(&path), Some(catalog));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn missing_worker_is_reported_once() {
        let client = LhmClient::spawn(PathBuf::from(r"C:\nao\existe\sensorworker.exe"));
        match client.events.recv_timeout(Duration::from_secs(5)) {
            Ok(LhmEvent::Failed(reason)) => assert!(reason.contains("não abriu"), "{reason}"),
            other => panic!("esperava uma falha, veio {other:?}"),
        }
        assert_eq!(client.value("/a"), None);
    }
}
