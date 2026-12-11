//! Monta o que vai para o desenho a partir da configuração e das leituras.
//!
//! O app da bandeja e a janela de configuração incluem este mesmo arquivo,
//! para a prévia da janela sair igual ao display.

// Cada programa usa só uma parte: o app grava as leituras, a janela as lê.
#![allow(dead_code)]

use chione_config::OverlayConfig;
use chione_render::overlay::{Backdrop, Layout, LineStyle, Overlay, OverlayLine};
use chione_sensors::{Kind, Reading};

/// Uma leitura com o nome, a cor e a aparência que a configuração define
/// para o sensor dela.
pub fn line(config: &OverlayConfig, reading: &Reading) -> OverlayLine {
    let style = config.styles.get(&reading.id);
    OverlayLine {
        // O nome trocado pelo usuário vale mais que o padrão.
        label: config.labels.get(&reading.id).cloned().unwrap_or_else(|| reading.label.clone()),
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
