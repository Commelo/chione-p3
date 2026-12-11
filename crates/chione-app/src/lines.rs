//! Monta o que vai para o desenho a partir da configuração e das leituras.
//!
//! O app da bandeja e a janela de configuração incluem este mesmo arquivo,
//! para a prévia da janela sair igual ao display.

// Cada programa usa só uma parte: o app grava as leituras, a janela as lê.
#![allow(dead_code)]

use chione_config::OverlayConfig;
use chione_render::icons::Icon;
use chione_render::overlay::{Backdrop, Layout, LineStyle, Mode, Overlay, OverlayLine};
use chione_sensors::{Kind, Reading};

/// Uma leitura com o nome, a cor e a aparência que a configuração define
/// para o sensor dela.
pub fn line(config: &OverlayConfig, reading: &Reading) -> OverlayLine {
    let style = config.styles.get(&reading.id);
    let both = Layout::from_name(&config.layout).unwrap_or_default().mode() == Mode::Both;
    let label = match config.labels.get(&reading.id) {
        // O nome trocado pelo usuário vale mais que o padrão.
        Some(custom) => custom.clone(),
        // Ao lado do ícone, que já mostra a peça, o texto diz a medida.
        None if both => measure_label(&reading.id, reading.kind, &reading.label).to_string(),
        None => reading.label.clone(),
    };
    let icon = match style.and_then(|style| style.icon.as_deref()) {
        Some(NO_ICON) => None,
        chosen => Some(
            chosen.and_then(Icon::from_name).unwrap_or_else(|| auto_icon(&reading.id, reading.kind, &reading.label)),
        ),
    };
    OverlayLine {
        label,
        icon,
        text: reading.text.clone(),
        color: config.value_color(&reading.id, reading.value, limits(config, reading.kind)),
        style: style.map_or_else(LineStyle::default, |style| LineStyle {
            font: style.font.clone(),
            font_size: style.font_size,
            label_font: style.label_font.clone(),
            label_size: style.label_size,
            label_color: style.label_color,
        }),
    }
}

/// O valor de `SensorStyle::icon` que tira o ícone do sensor.
pub const NO_ICON: &str = "none";

/// O ícone que o app escolhe para um sensor: a peça a que ele pertence,
/// tirada do identificador; sem peça clara, o tipo da medida.
pub fn auto_icon(id: &str, kind: Kind, label: &str) -> Icon {
    let id = id.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| id.contains(word));
    if kind == Kind::Fan && label.to_lowercase().contains("pump") {
        Icon::Pump
    } else if has(&["gpu", "vram"]) {
        Icon::Gpu
    } else if has(&["cpu"]) {
        Icon::Cpu
    } else if has(&["ram", "memory"]) {
        Icon::Ram
    } else if has(&["nvme", "hdd", "ssd", "storage"]) {
        Icon::Disk
    } else {
        match kind {
            Kind::Fan => Icon::Fan,
            Kind::Temperature => Icon::Temperature,
            Kind::Power => Icon::Power,
            _ if has(&["lpc", "motherboard", "superio"]) => Icon::Board,
            _ => Icon::Gauge,
        }
    }
}

/// O texto padrão ao lado do ícone: a medida, já que a peça está no ícone.
pub fn measure_label<'a>(id: &str, kind: Kind, label: &'a str) -> &'a str {
    match kind {
        _ if id.contains("vram") => "VRAM",
        Kind::Percent => "USO",
        Kind::Temperature => "TEMP",
        Kind::Fan => "GIRO",
        Kind::Power => "CONSUMO",
        Kind::Other => label,
    }
}

/// O overlay inteiro, com o padrão geral da configuração.
pub fn overlay(config: &OverlayConfig, lines: Vec<OverlayLine>) -> Overlay {
    Overlay {
        lines,
        layout: Layout::from_name(&config.layout).unwrap_or_default(),
        backdrop: Backdrop::from_name(&config.backdrop).unwrap_or_default(),
        font_size: config.font_size,
        font: config.font.clone(),
        label_font: config.label_font.clone(),
        label_size: config.label_size,
        label_color: config.label_color,
    }
}

/// Limites gerais de atenção e de valor crítico para um tipo de sensor.
pub fn limits(config: &OverlayConfig, kind: Kind) -> Option<(f32, f32)> {
    match kind {
        Kind::Percent => Some(config.percent_limits.into()),
        Kind::Temperature => Some(config.temperature_limits.into()),
        // Rotação e potência não têm um limite que sirva para todo PC.
        Kind::Fan | Kind::Power | Kind::Other => None,
    }
}

const KINDS: [(Kind, &str); 5] = [
    (Kind::Percent, "percent"),
    (Kind::Temperature, "temperature"),
    (Kind::Fan, "fan"),
    (Kind::Power, "power"),
    (Kind::Other, "other"),
];

/// Uma leitura como linha do arquivo de leituras:
/// `id<TAB>tipo<TAB>valor<TAB>nome<TAB>texto`.
pub fn encode(reading: &Reading) -> String {
    let kind = KINDS.iter().find(|(kind, _)| *kind == reading.kind).map_or("other", |(_, name)| *name);
    format!("{}\t{kind}\t{}\t{}\t{}\n", reading.id, reading.value, reading.label, reading.text)
}

pub fn decode(line: &str) -> Option<Reading> {
    let mut parts = line.splitn(5, '\t');
    let id = parts.next()?.to_string();
    let name = parts.next()?;
    let kind = KINDS.iter().find(|(_, known)| *known == name)?.0;
    let value = parts.next()?.parse().ok()?;
    Some(Reading { id, kind, value, label: parts.next()?.to_string(), text: parts.next()?.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chione_config::SensorStyle;

    fn reading() -> Reading {
        Reading { id: "cpu.load".into(), label: "CPU".into(), text: "93%".into(), value: 93.4, kind: Kind::Percent }
    }

    #[test]
    fn readings_survive_the_file() {
        let line = encode(&reading());
        assert_eq!(decode(line.trim_end_matches('\n')), Some(reading()));
        assert_eq!(decode("cpu.load\tpercent"), None);
    }

    #[test]
    fn config_and_drawing_agree_on_the_layouts() {
        assert_eq!(chione_config::LAYOUTS.len(), Layout::ALL.len());
        for (name, capacity) in chione_config::LAYOUTS {
            let layout = Layout::from_name(name).unwrap_or_else(|| panic!("layout {name} sem desenho"));
            assert_eq!(layout.capacity(), capacity, "{name}");
        }
    }

    #[test]
    fn icon_and_text_follow_the_mode_and_the_sensor() {
        let mut config = OverlayConfig::default();
        // No modo de texto o nome é o do sensor; o ícone vai junto, sem uso.
        let plain = line(&config, &reading());
        assert_eq!((plain.label.as_str(), plain.icon), ("CPU", Some(Icon::Cpu)));

        // Com ícone e texto, o texto padrão é a medida.
        config.layout = "both-line".into();
        assert_eq!(line(&config, &reading()).label, "USO");
        // O nome escolhido pelo usuário continua valendo.
        config.labels.insert("cpu.load".into(), "PROC".into());
        assert_eq!(line(&config, &reading()).label, "PROC");

        // Cada sensor pode trocar ou tirar o ícone.
        let style = SensorStyle { icon: Some("fan".into()), ..SensorStyle::default() };
        config.styles.insert("cpu.load".into(), style);
        assert_eq!(line(&config, &reading()).icon, Some(Icon::Fan));
        config.styles.get_mut("cpu.load").unwrap().icon = Some(NO_ICON.into());
        assert_eq!(line(&config, &reading()).icon, None);
    }

    #[test]
    fn the_app_picks_the_icon_by_the_part() {
        assert_eq!(auto_icon("lhm:/amdcpu/0/temperature/2", Kind::Temperature, "TEMP CPU"), Icon::Cpu);
        assert_eq!(auto_icon("gpu.vram", Kind::Percent, "VRAM"), Icon::Gpu);
        assert_eq!(auto_icon("ram.used", Kind::Percent, "RAM"), Icon::Ram);
        assert_eq!(auto_icon("lhm:/nvme/0/temperature/0", Kind::Temperature, "TEMP SSD"), Icon::Disk);
        assert_eq!(auto_icon("lhm:/lpc/nct6799d/0/fan/1", Kind::Fan, "FAN #2"), Icon::Fan);
        assert_eq!(auto_icon("lhm:/lpc/nct6799d/0/fan/6", Kind::Fan, "AIO PUMP"), Icon::Pump);
        assert_eq!(auto_icon("lhm:/lpc/nct6799d/0/voltage/0", Kind::Other, "VCORE"), Icon::Board);
    }

    #[test]
    fn line_takes_the_sensor_look_from_the_config() {
        let mut config = OverlayConfig::default();
        let plain = line(&config, &reading());
        assert_eq!(plain.label, "CPU");
        assert_eq!(plain.color, chione_config::CRITICAL_COLOR);
        assert_eq!(plain.style, LineStyle::default());

        config.labels.insert("cpu.load".into(), "PROC".into());
        let style = SensorStyle { font_size: Some(20), color: Some([1, 2, 3]), ..SensorStyle::default() };
        config.styles.insert("cpu.load".into(), style);
        config.color_by_value = false;
        let own = line(&config, &reading());
        assert_eq!(own.label, "PROC");
        assert_eq!(own.color, [1, 2, 3]);
        assert_eq!(own.style.font_size, Some(20));
    }
}
