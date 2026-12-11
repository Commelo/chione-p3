//! Sensores lidos direto do Windows, sem administrador e sem processo extra.
//!
//! Cada sensor tem um identificador em texto (`cpu.load`, `ram.used`), que é
//! o que fica salvo na configuração. Assim a escolha do usuário não depende
//! da ordem em que os sensores aparecem.

pub mod gpu;
pub mod gpu_usage;
pub mod lhm;

use std::path::PathBuf;

use lhm::{LhmClient, LhmEvent, LhmSensor};
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetSystemTimes;

pub const CPU_LOAD: &str = "cpu.load";
pub const RAM_USED: &str = "ram.used";
pub const GPU_LOAD: &str = "gpu.load";
pub const GPU_TEMP: &str = "gpu.temp";
pub const GPU_VRAM: &str = "gpu.vram";

/// Os sensores que este crate sabe ler: identificador e nome para exibir.
pub const CATALOG: [(&str, &str); 5] = [
    (CPU_LOAD, "CPU"),
    (RAM_USED, "RAM"),
    (GPU_LOAD, "GPU"),
    (GPU_TEMP, "TEMP GPU"),
    (GPU_VRAM, "VRAM"),
];

/// O tipo de grandeza, para quem exibe decidir cores e limites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// De 0 a 100.
    Percent,
    /// Em graus Celsius.
    Temperature,
    /// Rotação de ventoinha, em RPM.
    Fan,
    /// Potência, em watts.
    Power,
    /// Qualquer outra grandeza, mostrada só como número.
    Other,
}

/// Uma leitura pronta para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// O identificador do sensor, como está na configuração.
    pub id: String,
    pub label: String,
    pub text: String,
    pub value: f32,
    pub kind: Kind,
}

/// Nome de exibição de um sensor, se ele existir.
pub fn label(id: &str) -> Option<&'static str> {
    CATALOG.iter().find(|(known, _)| *known == id).map(|(_, label)| *label)
}

pub struct NativeSensors {
    /// Contadores de tempo da leitura anterior: (ocioso, total).
    last_cpu: Option<(u64, u64)>,
    cpu_load: Option<f32>,
    gpu_temp: Option<f32>,
    gpu_load: Option<f32>,
    /// Memória de vídeo em uso, em porcento da memória própria da placa.
    gpu_vram: Option<f32>,
    gpu_counters: Option<gpu_usage::GpuCounters>,
}

impl NativeSensors {
    pub fn new() -> Self {
        let mut sensors = NativeSensors {
            last_cpu: None,
            cpu_load: None,
            gpu_temp: None,
            gpu_load: None,
            gpu_vram: None,
            gpu_counters: None,
        };
        // A primeira leitura só guarda os contadores; o uso sai da segunda.
        sensors.sample(&[]);
        sensors
    }

    /// Atualiza as leituras. Chame em intervalos regulares, como 1 segundo:
    /// o uso da CPU é a média desde a chamada anterior.
    ///
    /// ids são os sensores em uso: a placa de vídeo só é consultada se
    /// algum deles for dela, porque essa leitura é a mais cara.
    pub fn sample(&mut self, ids: &[String]) {
        let wants = |id: &str| ids.iter().any(|chosen| chosen == id);
        if wants(GPU_LOAD) || wants(GPU_VRAM) {
            if self.gpu_counters.is_none() {
                self.gpu_counters = gpu_usage::GpuCounters::open();
            }
        } else {
            self.gpu_counters = None;
        }
        if self.gpu_counters.is_some() || wants(GPU_TEMP) {
            self.sample_gpu();
        }
        let Some(now) = cpu_times() else { return };
        if let Some(before) = self.last_cpu {
            self.cpu_load = cpu_load_between(before, now);
        }
        self.last_cpu = Some(now);
    }

    fn sample_gpu(&mut self) {
        let adapter = gpu::main_adapter();
        self.gpu_temp = adapter.as_ref().and_then(|adapter| adapter.temperature);
        let usage = match (&adapter, &mut self.gpu_counters) {
            (Some(adapter), Some(counters)) => counters.sample(adapter.luid),
            _ => gpu_usage::GpuUsage::default(),
        };
        self.gpu_load = usage.load;
        self.gpu_vram = match (&adapter, usage.dedicated_used) {
            (Some(adapter), Some(used)) if adapter.dedicated_memory > 0 => {
                Some((used as f32 / adapter.dedicated_memory as f32 * 100.0).clamp(0.0, 100.0))
            }
            _ => None,
        };
    }

    /// Lê os sensores pedidos, na ordem pedida. Os desconhecidos ou ainda
    /// sem valor ficam de fora.
    pub fn read(&self, ids: &[String]) -> Vec<Reading> {
        ids.iter().filter_map(|id| self.read_one(id)).collect()
    }

    fn read_one(&self, id: &str) -> Option<Reading> {
        let (value, kind) = match id {
            CPU_LOAD => (self.cpu_load?, Kind::Percent),
            RAM_USED => (ram_used_percent()?, Kind::Percent),
            GPU_LOAD => (self.gpu_load?, Kind::Percent),
            GPU_TEMP => (self.gpu_temp?, Kind::Temperature),
            GPU_VRAM => (self.gpu_vram?, Kind::Percent),
            _ => return None,
        };
        let text = lhm::format_value(kind, value);
        Some(Reading { id: id.to_string(), label: label(id)?.to_string(), text, value, kind })
    }
}

/// Todos os sensores do app: os nativos, sempre disponíveis, e os avançados,
/// que dependem do processo auxiliar.
///
/// O processo auxiliar só roda enquanto há um sensor avançado escolhido ou
/// uma busca pedida; fora disso ele não existe.
pub struct Sensors {
    native: NativeSensors,
    worker: PathBuf,
    client: Option<LhmClient>,
    /// Os sensores avançados conhecidos, para dar nome e unidade às leituras.
    catalog: Vec<LhmSensor>,
    /// Uma busca mantém o processo aberto até a lista chegar.
    scanning: bool,
    /// As categorias que a busca em andamento sonda; `None` para todas.
    scan_scope: lhm::Scope,
}

impl Sensors {
    /// `worker` é o caminho do processo auxiliar; `catalog`, a lista guardada
    /// da última vez em que ele rodou.
    pub fn new(worker: PathBuf, catalog: Vec<LhmSensor>) -> Self {
        Sensors {
            native: NativeSensors::new(),
            worker,
            client: None,
            catalog,
            scanning: false,
            scan_scope: None,
        }
    }

    /// Pede a lista de sensores avançados. Ela chega depois, por [`Self::poll`].
    ///
    /// Sem `extras` a busca sonda só as categorias principais; com ele, todo
    /// o hardware, incluindo fonte, bateria e controladoras.
    pub fn scan(&mut self, extras: bool) {
        self.scanning = true;
        self.scan_scope = if extras { None } else { Some(lhm::MAIN_CATEGORIES.into()) };
        // Um processo já aberto é trocado, para a lista vir de novo.
        self.client = None;
    }

    /// Atualiza as leituras; chame uma vez por segundo com os sensores em uso.
    pub fn sample(&mut self, ids: &[String]) {
        self.native.sample(ids);

        let advanced: Vec<String> =
            ids.iter().filter_map(|id| id.strip_prefix(lhm::PREFIX)).map(String::from).collect();
        if advanced.is_empty() && !self.scanning {
            // Encerra o processo auxiliar.
            self.client = None;
            return;
        }
        // A busca abre as categorias que ela sonda; no uso normal o processo
        // abre apenas as dos sensores escolhidos.
        let needed = if self.scanning {
            self.scan_scope.clone()
        } else {
            lhm::scope_for(&advanced, &self.catalog)
        };
        if self.client.as_ref().is_some_and(|client| !client.covers(&needed)) {
            // O processo aberto não alcança um sensor recém-escolhido.
            self.client = None;
        }
        let client =
            self.client.get_or_insert_with(|| LhmClient::spawn(self.worker.clone(), needed));
        client.set_watch(advanced);
    }

    /// Devolve o que o processo auxiliar avisou desde a última chamada.
    pub fn poll(&mut self) -> Vec<LhmEvent> {
        let Some(client) = &self.client else { return Vec::new() };
        let mut events: Vec<LhmEvent> = client.events.try_iter().collect();
        for event in &mut events {
            if let LhmEvent::Started(catalog) = event {
                if self.scanning {
                    // A lista de uma busca vale como a nova lista completa.
                    // O que a busca não sondou continua como estava, para um
                    // sensor já escolhido de fonte ou nobreak não sumir.
                    lhm::keep_unscanned(&mut catalog.sensors, &self.catalog, &self.scan_scope);
                    catalog.partial = false;
                }
                // Uma lista parcial não substitui a completa já conhecida.
                if !catalog.partial {
                    self.catalog = catalog.sensors.clone();
                }
            }
            // Com resposta ou com erro, a busca terminou.
            self.scanning = false;
        }
        events
    }

    pub fn catalog(&self) -> &[LhmSensor] {
        &self.catalog
    }

    /// Lê os sensores pedidos, na ordem pedida. Os desconhecidos ou ainda
    /// sem valor ficam de fora.
    pub fn read(&self, ids: &[String]) -> Vec<Reading> {
        ids.iter()
            .filter_map(|id| match id.strip_prefix(lhm::PREFIX) {
                Some(advanced) => self.read_advanced(advanced),
                None => self.native.read_one(id),
            })
            .collect()
    }

    fn read_advanced(&self, id: &str) -> Option<Reading> {
        let sensor = self.catalog.iter().find(|sensor| sensor.id == id)?;
        let value = self.client.as_ref()?.value(id)?;
        let kind = sensor.reading_kind();
        // Sem administrador o LibreHardwareMonitor devolve zero no lugar da
        // temperatura que não conseguiu ler; melhor não mostrar nada.
        if kind == Kind::Temperature && value <= 0.0 {
            return None;
        }
        Some(Reading {
            id: sensor.full_id(),
            label: sensor.label(),
            text: lhm::format_value(kind, value),
            value,
            kind,
        })
    }
}

impl Default for NativeSensors {
    fn default() -> Self {
        Self::new()
    }
}

/// Uso da CPU, em porcento, entre duas leituras de (ocioso, total).
fn cpu_load_between(before: (u64, u64), now: (u64, u64)) -> Option<f32> {
    let idle = now.0.checked_sub(before.0)?;
    let total = now.1.checked_sub(before.1)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle);
    Some((busy as f32 / total as f32 * 100.0).clamp(0.0, 100.0))
}

/// Tempos acumulados de todos os núcleos: (ocioso, total).
fn cpu_times() -> Option<(u64, u64)> {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut idle, mut kernel, mut user) = (zero, zero, zero);
    // SAFETY: os três ponteiros apontam para structs válidas desta função.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    // O tempo de kernel que o Windows devolve já inclui o ocioso.
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn ticks(time: FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

/// Memória física em uso, em porcento.
fn ram_used_percent() -> Option<f32> {
    // SAFETY: a struct zerada é válida; o Windows exige o tamanho em
    // `dwLength` e preenche o resto.
    let status = unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) == 0 {
            return None;
        }
        status
    };
    if status.ullTotalPhys == 0 {
        return None;
    }
    let used = status.ullTotalPhys - status.ullAvailPhys;
    Some(used as f32 / status.ullTotalPhys as f32 * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_load_is_the_busy_share() {
        // 1000 de tempo total, 250 ocioso: 75% em uso.
        assert_eq!(cpu_load_between((100, 1000), (350, 2000)), Some(75.0));
    }

    #[test]
    fn cpu_load_needs_time_to_pass() {
        assert_eq!(cpu_load_between((100, 1000), (100, 1000)), None);
        // Contador que andou para trás não vira número absurdo.
        assert_eq!(cpu_load_between((100, 1000), (50, 900)), None);
    }

    #[test]
    fn ram_reading_is_a_percentage() {
        let percent = ram_used_percent().unwrap();
        assert!((1.0..=100.0).contains(&percent), "{percent}");
    }

    #[test]
    fn reads_in_the_order_asked_and_skips_unknown() {
        let mut sensors = NativeSensors::new();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let ids = [RAM_USED.to_string(), "nao.existe".to_string(), CPU_LOAD.to_string()];
        sensors.sample(&ids);
        let readings = sensors.read(&ids);
        let labels: Vec<_> = readings.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["RAM", "CPU"]);
        assert!(readings.iter().all(|r| r.text.ends_with('%')));
    }

    #[test]
    fn advanced_sensors_wait_for_the_worker() {
        let mut sensors = Sensors::new(PathBuf::from(r"C:\nao\existe\sensorworker.exe"), Vec::new());
        let ids = [RAM_USED.to_string(), "lhm:/amdcpu/0/temperature/2".to_string()];
        sensors.sample(&ids);
        // Sem o processo auxiliar, só o sensor nativo responde.
        let labels: Vec<_> = sensors.read(&ids).into_iter().map(|r| r.label).collect();
        assert_eq!(labels, ["RAM"]);
        // Sem sensor avançado escolhido, o processo auxiliar é dispensado.
        sensors.sample(&ids[..1]);
        assert!(sensors.client.is_none());
    }
}
