//! Os ícones das peças do PC, desenhados aqui mesmo: cada um é uma lista de
//! traços e formas simples em um quadrado de lado 1.
//!
//! O resultado é uma máscara igual à de uma letra (quanto de cada pixel é
//! tinta), para o overlay desenhar o ícone como desenha o texto.

/// O ícone de uma linha de sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Cpu,
    Gpu,
    Ram,
    Disk,
    Fan,
    Pump,
    Board,
    Temperature,
    Power,
    /// Um mostrador, para o que não tem peça definida.
    Gauge,
}

impl Icon {
    pub const ALL: [Icon; 10] = [
        Icon::Cpu,
        Icon::Gpu,
        Icon::Ram,
        Icon::Disk,
        Icon::Fan,
        Icon::Pump,
        Icon::Board,
        Icon::Temperature,
        Icon::Power,
        Icon::Gauge,
    ];

    /// O nome usado no arquivo de configuração.
    pub fn name(self) -> &'static str {
        match self {
            Icon::Cpu => "cpu",
            Icon::Gpu => "gpu",
            Icon::Ram => "ram",
            Icon::Disk => "disk",
            Icon::Fan => "fan",
            Icon::Pump => "pump",
            Icon::Board => "board",
            Icon::Temperature => "temperature",
            Icon::Power => "power",
            Icon::Gauge => "gauge",
        }
    }

    pub fn from_name(name: &str) -> Option<Icon> {
        Icon::ALL.into_iter().find(|icon| icon.name() == name)
    }

    /// A máscara do ícone em um quadrado de `size` pixels: um byte por
    /// pixel, linha por linha, de 0 (vazio) a 255 (tinta).
    pub fn mask(self, size: usize) -> Vec<u8> {
        let shapes = self.shapes();
        let mut mask = Vec::with_capacity(size * size);
        for y in 0..size {
            for x in 0..size {
                // Cada pixel é medido em uma grade de pontos, para a borda
                // sair suave.
                let mut hits = 0u32;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let px = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size as f32;
                        let py = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size as f32;
                        if shapes.iter().any(|shape| shape.covers(px, py)) {
                            hits += 1;
                        }
                    }
                }
                mask.push((hits * 255 / (SAMPLES * SAMPLES)) as u8);
            }
        }
        mask
    }

    fn shapes(self) -> Vec<Shape> {
        use Shape::{Bar, Disc, Frame, Line, Ring};
        match self {
            Icon::Cpu => {
                let mut shapes = vec![Frame(0.2, 0.2, 0.8, 0.8, 0.08), Bar(0.37, 0.37, 0.63, 0.63)];
                for pin in [0.36, 0.5, 0.64] {
                    shapes.push(Line(pin, 0.05, pin, 0.2));
                    shapes.push(Line(pin, 0.8, pin, 0.95));
                    shapes.push(Line(0.05, pin, 0.2, pin));
                    shapes.push(Line(0.8, pin, 0.95, pin));
                }
                shapes
            }
            Icon::Gpu => vec![
                Frame(0.05, 0.24, 0.95, 0.7, 0.08),
                Ring(0.32, 0.47, 0.11),
                Ring(0.68, 0.47, 0.11),
                Line(0.2, 0.7, 0.2, 0.9),
                Line(0.2, 0.87, 0.6, 0.87),
            ],
            Icon::Ram => {
                let mut shapes = vec![Frame(0.05, 0.28, 0.95, 0.68, 0.06)];
                for chip in [0.22, 0.41, 0.6, 0.79] {
                    shapes.push(Bar(chip - 0.05, 0.4, chip + 0.05, 0.56));
                }
                for pin in [0.18, 0.34, 0.5, 0.66, 0.82] {
                    shapes.push(Line(pin, 0.68, pin, 0.85));
                }
                shapes
            }
            Icon::Disk => {
                vec![Frame(0.1, 0.18, 0.9, 0.82, 0.1), Line(0.1, 0.58, 0.9, 0.58), Disc(0.73, 0.7, 0.06)]
            }
            Icon::Fan => {
                let mut shapes = vec![Ring(0.5, 0.5, 0.42), Disc(0.5, 0.5, 0.09)];
                for turn in 0..4 {
                    // Quatro pás, cada uma um traço curto saindo do centro.
                    let angle = (turn as f32 * 90.0 + 30.0).to_radians();
                    let (x, y) = (angle.cos(), angle.sin());
                    shapes.push(Shape::Blade(0.5 + 0.12 * x, 0.5 + 0.12 * y, 0.5 + 0.27 * x, 0.5 + 0.27 * y));
                }
                shapes
            }
            Icon::Pump => vec![
                Ring(0.46, 0.58, 0.3),
                Disc(0.46, 0.58, 0.1),
                Line(0.46, 0.06, 0.46, 0.28),
                Line(0.3, 0.06, 0.62, 0.06),
                Line(0.76, 0.58, 0.95, 0.58),
                Line(0.95, 0.44, 0.95, 0.72),
            ],
            Icon::Board => vec![
                Frame(0.1, 0.1, 0.9, 0.9, 0.06),
                Bar(0.25, 0.25, 0.5, 0.5),
                Line(0.64, 0.28, 0.76, 0.28),
                Line(0.64, 0.46, 0.76, 0.46),
                Line(0.26, 0.7, 0.74, 0.7),
            ],
            Icon::Temperature => vec![
                Ring(0.5, 0.74, 0.17),
                Disc(0.5, 0.74, 0.08),
                Line(0.4, 0.14, 0.4, 0.58),
                Line(0.6, 0.14, 0.6, 0.58),
                Line(0.4, 0.12, 0.6, 0.12),
                Line(0.5, 0.42, 0.5, 0.7),
            ],
            Icon::Power => vec![
                Line(0.6, 0.06, 0.28, 0.54),
                Line(0.28, 0.54, 0.7, 0.46),
                Line(0.7, 0.46, 0.4, 0.94),
            ],
            Icon::Gauge => vec![Ring(0.5, 0.5, 0.42), Disc(0.5, 0.5, 0.08), Line(0.5, 0.5, 0.72, 0.28)],
        }
    }
}

/// Pontos medidos por pixel em cada direção.
const SAMPLES: u32 = 4;
/// Meia espessura do traço, na escala do quadrado de lado 1.
const HALF_STROKE: f32 = 0.055;

/// Uma forma do ícone, no quadrado de lado 1.
enum Shape {
    /// Traço de (x1, y1) a (x2, y2), com pontas redondas.
    Line(f32, f32, f32, f32),
    /// Traço grosso, para as pás da ventoinha.
    Blade(f32, f32, f32, f32),
    /// Círculo vazado: centro e raio.
    Ring(f32, f32, f32),
    /// Círculo cheio: centro e raio.
    Disc(f32, f32, f32),
    /// Retângulo vazado de cantos redondos: dois cantos e o raio.
    Frame(f32, f32, f32, f32, f32),
    /// Retângulo cheio: dois cantos.
    Bar(f32, f32, f32, f32),
}

impl Shape {
    fn covers(&self, x: f32, y: f32) -> bool {
        match *self {
            Shape::Line(x1, y1, x2, y2) => segment_distance(x, y, x1, y1, x2, y2) <= HALF_STROKE,
            Shape::Blade(x1, y1, x2, y2) => segment_distance(x, y, x1, y1, x2, y2) <= HALF_STROKE * 1.7,
            Shape::Ring(cx, cy, radius) => ((x - cx).hypot(y - cy) - radius).abs() <= HALF_STROKE,
            Shape::Disc(cx, cy, radius) => (x - cx).hypot(y - cy) <= radius,
            Shape::Frame(x1, y1, x2, y2, radius) => {
                // Distância até a borda de um retângulo de cantos redondos.
                let (half_w, half_h) = ((x2 - x1) / 2.0, (y2 - y1) / 2.0);
                let dx = (x - (x1 + half_w)).abs() - (half_w - radius);
                let dy = (y - (y1 + half_h)).abs() - (half_h - radius);
                let outside = dx.max(0.0).hypot(dy.max(0.0));
                let distance = outside + dx.max(dy).min(0.0) - radius;
                distance.abs() <= HALF_STROKE
            }
            Shape::Bar(x1, y1, x2, y2) => x >= x1 && x <= x2 && y >= y1 && y <= y2,
        }
    }
}

/// Distância do ponto ao traço entre dois pontos.
fn segment_distance(x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 { 0.0 } else { (((x - x1) * dx + (y - y1) * dy) / length).clamp(0.0, 1.0) };
    (x - (x1 + along * dx)).hypot(y - (y1 + along * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for icon in Icon::ALL {
            assert_eq!(Icon::from_name(icon.name()), Some(icon));
        }
        assert_eq!(Icon::from_name("x"), None);
    }

    #[test]
    fn every_icon_has_ink_and_empty_space() {
        for icon in Icon::ALL {
            let mask = icon.mask(32);
            assert_eq!(mask.len(), 32 * 32);
            let ink = mask.iter().filter(|alpha| **alpha > 200).count();
            assert!(ink > 60, "{icon:?}: pouca tinta ({ink})");
            assert!(ink < 32 * 32 * 3 / 4, "{icon:?}: quadrado quase cheio ({ink})");
        }
    }
}
