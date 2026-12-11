//! Uso da placa de vídeo e da memória dela, pelas estatísticas que o Windows
//! mantém para cada placa (D3DKMT). Vale para qualquer fabricante e não pede
//! administrador.
//!
//! A primeira versão usava os contadores de desempenho (PDH), que listam o
//! uso de cada processo em cada motor da placa: centenas de itens por
//! leitura, o que triplicava o custo do app. Aqui são poucas chamadas
//! diretas, uma por motor e uma por segmento de memória.

use std::mem::zeroed;
use std::time::Instant;

use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTQueryStatistics, D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER,
    D3DKMT_QUERYSTATISTICS_NODE, D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE,
};
use windows_sys::Win32::Foundation::LUID;

/// Uma leitura, para uma placa.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GpuUsage {
    /// Uso, de 0 a 100. `None` até a segunda leitura.
    pub load: Option<f32>,
    /// Memória de vídeo própria em uso, em bytes.
    pub dedicated_used: Option<u64>,
}

/// Guarda a leitura anterior, porque o uso é calculado entre duas leituras.
#[derive(Default)]
pub struct GpuCounters {
    /// Quando foi a leitura anterior, de qual placa, e o tempo acumulado de
    /// trabalho de cada motor dela (em unidades de 100 ns).
    last: Option<(Instant, (i32, u32), Vec<i64>)>,
}

impl GpuCounters {
    pub fn open() -> Option<Self> {
        Some(GpuCounters::default())
    }

    /// Lê os números da placa com o identificador dado.
    pub fn sample(&mut self, luid: (i32, u32)) -> GpuUsage {
        let Some((nodes, segments)) = adapter_counts(luid) else {
            self.last = None;
            return GpuUsage::default();
        };
        let now = Instant::now();
        let running: Vec<i64> = (0..nodes).map(|node| node_running_time(luid, node)).collect();

        let load = match &self.last {
            Some((before, last_luid, last_running)) if *last_luid == luid => {
                let elapsed = now.duration_since(*before).as_nanos() as i64 / 100;
                load_between(last_running, &running, elapsed)
            }
            _ => None,
        };
        self.last = Some((now, luid, running));

        let dedicated_used = (0..segments).filter_map(|segment| dedicated_resident(luid, segment)).sum();
        GpuUsage { load, dedicated_used: Some(dedicated_used) }
    }
}

/// O uso entre duas leituras: a fatia do tempo em que o motor mais ocupado
/// esteve trabalhando. É a conta do Gerenciador de Tarefas.
fn load_between(before: &[i64], now: &[i64], elapsed: i64) -> Option<f32> {
    if elapsed <= 0 || before.len() != now.len() {
        return None;
    }
    let busiest = before.iter().zip(now).map(|(old, new)| new - old).max()?;
    Some((busiest as f32 / elapsed as f32 * 100.0).clamp(0.0, 100.0))
}

/// Faz uma consulta de estatísticas. `fill` preenche o que a consulta pede.
fn query(
    luid: (i32, u32),
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    fill: impl FnOnce(&mut D3DKMT_QUERYSTATISTICS),
) -> Option<D3DKMT_QUERYSTATISTICS> {
    // SAFETY: a struct zerada é válida, e o Windows escreve o resultado
    // dentro dela mesma.
    unsafe {
        let mut request: D3DKMT_QUERYSTATISTICS = zeroed();
        request.Type = kind;
        request.AdapterLuid = LUID { HighPart: luid.0, LowPart: luid.1 };
        fill(&mut request);
        (D3DKMTQueryStatistics(&mut request as *mut _ as *const _) == 0).then_some(request)
    }
}

/// Quantos motores e quantos segmentos de memória a placa tem.
fn adapter_counts(luid: (i32, u32)) -> Option<(u32, u32)> {
    let result = query(luid, D3DKMT_QUERYSTATISTICS_ADAPTER, |_| {})?;
    // SAFETY: para este tipo de consulta o Windows preenche `AdapterInformation`.
    let info = unsafe { result.QueryResult.AdapterInformation };
    // Limite de segurança contra um driver que devolva lixo.
    Some((info.NodeCount.min(64), info.NbSegments.min(64)))
}

/// Tempo acumulado de trabalho de um motor, em unidades de 100 ns.
fn node_running_time(luid: (i32, u32), node: u32) -> i64 {
    query(luid, D3DKMT_QUERYSTATISTICS_NODE, |request| request.Anonymous.QueryNode.NodeId = node)
        // SAFETY: para este tipo de consulta o Windows preenche `NodeInformation`.
        .map(|result| unsafe { result.QueryResult.NodeInformation.GlobalInformation.RunningTime })
        .unwrap_or(0)
}

/// Bytes em uso em um segmento, se ele for memória da própria placa.
fn dedicated_resident(luid: (i32, u32), segment: u32) -> Option<u64> {
    let result = query(luid, D3DKMT_QUERYSTATISTICS_SEGMENT, |request| {
        request.Anonymous.QuerySegment.SegmentId = segment;
    })?;
    // SAFETY: para este tipo de consulta o Windows preenche `SegmentInformation`.
    let info = unsafe { result.QueryResult.SegmentInformation };
    // "Aperture" é memória do sistema emprestada à placa, não a dela.
    (info.Aperture == 0).then_some(info.BytesResident)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_is_the_busiest_engine() {
        // Em 1000 unidades de tempo, um motor trabalhou 550 e outro 400.
        assert_eq!(load_between(&[100, 50, 0], &[650, 450, 0], 1000), Some(55.0));
    }

    #[test]
    fn load_needs_time_and_matching_engines() {
        assert_eq!(load_between(&[0], &[10], 0), None);
        assert_eq!(load_between(&[0, 0], &[10], 1000), None);
        assert_eq!(load_between(&[], &[], 1000), None);
    }

    #[test]
    fn load_never_leaves_the_0_to_100_range() {
        assert_eq!(load_between(&[0], &[5000], 1000), Some(100.0));
        assert_eq!(load_between(&[500], &[100], 1000), Some(0.0));
    }

    #[test]
    fn unknown_adapter_gives_no_reading() {
        let mut counters = GpuCounters::open().unwrap();
        assert_eq!(counters.sample((0x7fff_ffff, 0xffff_ffff)), GpuUsage::default());
    }

    #[test]
    fn main_adapter_reads_without_crashing() {
        let Some(adapter) = crate::gpu::main_adapter() else { return };
        let mut counters = GpuCounters::open().unwrap();
        counters.sample(adapter.luid);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let usage = counters.sample(adapter.luid);
        if let Some(load) = usage.load {
            assert!((0.0..=100.0).contains(&load));
        }
    }
}
