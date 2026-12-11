//! Placas de vídeo, lidas pela interface que o próprio Windows usa com os
//! drivers (D3DKMT). Funciona com qualquer fabricante e não pede administrador.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo, D3DKMT_ADAPTERINFO,
    D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2,
    D3DKMT_QUERYADAPTERINFO, D3DKMT_SEGMENTSIZEINFO, KMTQAITYPE_ADAPTERPERFDATA,
    KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_GETSEGMENTSIZE, KMTQUERYADAPTERINFOTYPE,
};

/// O que o Windows informa sobre uma placa de vídeo neste instante.
#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    pub name: String,
    /// Identificador da placa no Windows, o mesmo usado nos contadores de uso.
    pub luid: (i32, u32),
    /// Memória de vídeo própria da placa, em bytes.
    pub dedicated_memory: u64,
    /// Em graus Celsius. `None` se o driver não informa.
    pub temperature: Option<f32>,
    /// Rotação da ventoinha, em RPM. `None` se o driver não informa.
    pub fan_rpm: Option<u32>,
    /// Consumo, em porcento do máximo da placa. `None` se o driver não informa.
    pub power_percent: Option<f32>,
}

/// Lista as placas de vídeo que o Windows conhece, incluindo as virtuais.
pub fn adapters() -> Vec<Adapter> {
    // SAFETY: as structs zeradas são válidas, e o Windows escreve no máximo
    // `NumAdapters` itens no vetor que passamos.
    unsafe {
        let mut list: [D3DKMT_ADAPTERINFO; 16] = zeroed();
        let mut query: D3DKMT_ENUMADAPTERS2 = zeroed();
        query.NumAdapters = list.len() as u32;
        query.pAdapters = list.as_mut_ptr();
        if D3DKMTEnumAdapters2(&mut query) != 0 {
            return Vec::new();
        }

        let found = &list[..(query.NumAdapters as usize).min(list.len())];
        let adapters = found.iter().map(|info| read_adapter(info)).collect();
        for info in found {
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: info.hAdapter });
        }
        adapters
    }
}

/// A placa de vídeo principal: a que tem mais memória própria.
pub fn main_adapter() -> Option<Adapter> {
    adapters().into_iter().max_by_key(|adapter| adapter.dedicated_memory)
}

unsafe fn read_adapter(info: &D3DKMT_ADAPTERINFO) -> Adapter {
    let handle = info.hAdapter;
    let name = query::<D3DKMT_ADAPTERREGISTRYINFO>(handle, KMTQAITYPE_ADAPTERREGISTRYINFO)
        .map(|registry| wide_to_string(&registry.AdapterString))
        .unwrap_or_default();
    let dedicated_memory = query::<D3DKMT_SEGMENTSIZEINFO>(handle, KMTQAITYPE_GETSEGMENTSIZE)
        .map(|segments| segments.DedicatedVideoMemorySize)
        .unwrap_or(0);
    let perf = query::<D3DKMT_ADAPTER_PERFDATA>(handle, KMTQAITYPE_ADAPTERPERFDATA);

    Adapter {
        name,
        luid: (info.AdapterLuid.HighPart, info.AdapterLuid.LowPart),
        dedicated_memory,
        // O Windows entrega décimos de grau e décimos de porcento; zero
        // significa que o driver não preencheu o campo.
        temperature: perf.filter(|p| p.Temperature > 0).map(|p| p.Temperature as f32 / 10.0),
        fan_rpm: perf.filter(|p| p.FanRPM > 0).map(|p| p.FanRPM),
        power_percent: perf.filter(|p| p.Power > 0).map(|p| p.Power as f32 / 10.0),
    }
}

/// Faz uma consulta à placa e devolve a struct preenchida, se der certo.
unsafe fn query<T: Copy>(handle: u32, kind: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
    let mut data: T = zeroed();
    let mut request: D3DKMT_QUERYADAPTERINFO = zeroed();
    request.hAdapter = handle;
    request.Type = kind;
    request.pPrivateDriverData = &mut data as *mut T as *mut c_void;
    request.PrivateDriverDataSize = size_of::<T>() as u32;
    (D3DKMTQueryAdapterInfo(&mut request) == 0).then_some(data)
}

/// Converte texto do Windows (UTF-16 terminado em zero) para `String`.
fn wide_to_string(wide: &[u16]) -> String {
    let end = wide.iter().position(|&unit| unit == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_text_stops_at_the_terminator() {
        let wide: Vec<u16> = "Radeon\0lixo".encode_utf16().collect();
        assert_eq!(wide_to_string(&wide), "Radeon");
        assert_eq!(wide_to_string(&[]), "");
    }

    #[test]
    fn listing_adapters_does_not_crash() {
        // Em uma máquina sem placa de vídeo a lista vem vazia, e tudo bem.
        for adapter in adapters() {
            if let Some(temperature) = adapter.temperature {
                assert!((0.0..150.0).contains(&temperature), "{temperature}");
            }
        }
    }
}
