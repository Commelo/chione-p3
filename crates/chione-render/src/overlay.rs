//! Leituras dos sensores desenhadas por cima da imagem, em cartões escuros.

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};
use image::RgbImage;

/// A fonte Outfit vai dentro do executável (licença em `assets/fonts/OFL.txt`).
const FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Bold.ttf");

/// O display mostra no máximo 4 sensores de cada vez.
pub const MAX_LINES: usize = 4;
pub const MIN_FONT_SIZE: u32 = 12;
pub const MAX_FONT_SIZE: u32 = 64;

const SIZE: i32 = 240;
/// Margem até a borda e espaço entre cartões.
const PAD: i32 = 8;
const RADIUS: i32 = 10;
/// Recuo do texto, para não encostar no traço de cor à esquerda.
const LEFT: i32 = 20;
const LABEL_COLOR: [u8; 3] = [215, 215, 215];
/// Altura máxima da coluna de sensores. A tela é redonda: o que passa
/// disso fica cortado em cima e embaixo.
const COLUMN_MAX_HEIGHT: i32 = 204;
/// Margem da grade até a borda, maior que a dos outros layouts porque os
/// cantos da tela redonda não aparecem.
const GRID_MARGIN: i32 = 26;
/// Menor tamanho a que um valor encolhe para caber no cartão.
const MIN_FIT_SIZE: f32 = 9.0;

/// Como os sensores são arrumados na tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// Nome pequeno em cima, valor embaixo, um sensor sob o outro.
    #[default]
    Compact,
    /// Nome e valor na mesma linha.
    List,
    /// Dois por linha, até quatro.
    Grid,
    /// Só o primeiro sensor, bem grande.
    Large,
}

impl Layout {
    pub const ALL: [Layout; 4] = [Layout::Compact, Layout::List, Layout::Grid, Layout::Large];

    /// O nome usado no arquivo de configuração.
    pub fn name(self) -> &'static str {
        match self {
            Layout::Compact => "compact",
            Layout::List => "list",
            Layout::Grid => "grid",
            Layout::Large => "large",
        }
    }

    pub fn from_name(name: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|layout| layout.name() == name)
    }
}

/// O fundo atrás do texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backdrop {
    /// Nenhum: a imagem aparece inteira e o texto ganha um contorno escuro.
    #[default]
    None,
    /// Cartão que escurece pouco a imagem.
    Light,
    /// Cartão bem escuro, o mais legível.
    Dark,
}

impl Backdrop {
    pub const ALL: [Backdrop; 3] = [Backdrop::None, Backdrop::Light, Backdrop::Dark];

    /// O nome usado no arquivo de configuração.
    pub fn name(self) -> &'static str {
        match self {
            Backdrop::None => "none",
            Backdrop::Light => "light",
            Backdrop::Dark => "dark",
        }
    }

    pub fn from_name(name: &str) -> Option<Backdrop> {
        Backdrop::ALL.into_iter().find(|backdrop| backdrop.name() == name)
    }

    /// Quanto da imagem original sobra sob o cartão (de 0 a 255).
    fn keep(self) -> Option<u16> {
        match self {
            Backdrop::None => None,
            Backdrop::Light => Some(175),
            Backdrop::Dark => Some(105),
        }
    }
}

/// Uma leitura: o nome do sensor, o valor já formatado e a cor do valor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayLine {
    pub label: String,
    pub text: String,
    pub color: [u8; 3],
}

/// Tudo o que é desenhado por cima da imagem.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Overlay {
    pub lines: Vec<OverlayLine>,
    pub layout: Layout,
    pub backdrop: Backdrop,
    /// Tamanho do valor, em pixels. O nome sai proporcionalmente menor.
    pub font_size: u32,
}

/// Desenha o overlay. Guarda as letras já desenhadas, porque os mesmos
/// poucos caracteres se repetem em todos os quadros.
pub struct Painter {
    font: Font,
    glyphs: HashMap<(char, u32), (Metrics, Vec<u8>)>,
    /// O fundo do desenho em andamento.
    backdrop: Backdrop,
}

/// O retângulo de um cartão.
#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Painter {
    pub fn new() -> Self {
        let font = Font::from_bytes(FONT_BYTES, FontSettings::default())
            .expect("a fonte embutida no executável é válida");
        Painter { font, glyphs: HashMap::new(), backdrop: Backdrop::default() }
    }

    pub fn draw(&mut self, image: &mut RgbImage, overlay: &Overlay) {
        let lines = &overlay.lines[..overlay.lines.len().min(MAX_LINES)];
        if lines.is_empty() {
            return;
        }
        let size = overlay.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) as f32;
        self.backdrop = overlay.backdrop;

        match overlay.layout {
            Layout::Large => {
                let h = 116;
                let rect = Rect { x: PAD, y: (SIZE - h) / 2, w: SIZE - 2 * PAD, h };
                self.card(image, rect, &lines[0], size, Layout::Large);
            }
            Layout::Grid => {
                let w = (SIZE - 2 * GRID_MARGIN - PAD) / 2;
                let h = w;
                for (index, line) in lines.iter().enumerate() {
                    let (row, col) = ((index / 2) as i32, (index % 2) as i32);
                    let rect =
                        Rect { x: GRID_MARGIN + col * (w + PAD), y: GRID_MARGIN + row * (h + PAD), w, h };
                    self.card(image, rect, line, size.max(14.0), Layout::Grid);
                }
            }
            layout => self.column(image, lines, size, layout),
        }
    }

    /// Compacto e lista: uma coluna centralizada, com a largura do maior texto.
    fn column(&mut self, image: &mut RgbImage, lines: &[OverlayLine], size: f32, layout: Layout) {
        let count = lines.len() as i32;
        // Com 3 ou 4 sensores a letra diminui um pouco para caber tudo.
        let mut size = if count <= 2 { size } else { (size - 4.0).max(12.0) };
        let height_of = |size: f32| match layout {
            Layout::List => size as i32 + 14,
            _ => compact_label_size(size) as i32 + 6 + size as i32 + 10,
        };
        // Se a coluna não couber na tela, a letra diminui até caber.
        while size > 12.0 && height_of(size) * count + PAD * (count - 1) > COLUMN_MAX_HEIGHT {
            size -= 1.0;
        }
        let card_height = height_of(size);
        let label_size = (size * 0.62).floor().max(10.0);

        let mut widest = 0.0f32;
        for line in lines {
            let label = self.text_width(&line.label, label_size);
            let value = self.text_width(&line.text, size);
            widest = widest.max(match layout {
                Layout::List => label + if line.label.is_empty() { 0.0 } else { 8.0 } + value,
                _ => label.max(value),
            });
        }
        let w = ((widest as i32) + LEFT + 16).clamp(96, SIZE - 2 * PAD);
        let x = (SIZE - w) / 2;

        let total = card_height * count + PAD * (count - 1);
        let mut y = (SIZE - total) / 2;
        for line in lines {
            self.card(image, Rect { x, y, w, h: card_height }, line, size, layout);
            y += card_height + PAD;
        }
    }

    /// O texto de um sensor e, se houver fundo, o cartão escuro com um traço
    /// da cor do valor à esquerda.
    fn card(&mut self, image: &mut RgbImage, rect: Rect, line: &OverlayLine, size: f32, layout: Layout) {
        if let Some(keep) = self.backdrop.keep() {
            darken(image, rect, RADIUS, keep);
            let pill = (rect.h - 18).clamp(10, 30);
            let pill_rect = Rect { x: rect.x + 7, y: rect.y + (rect.h - pill) / 2, w: 6, h: pill };
            fill(image, pill_rect, line.color);
        }

        // Centro e largura da área de texto. Com cartão, ela fica à direita
        // do traço de cor; sem cartão, ocupa o retângulo inteiro.
        let left = if self.backdrop == Backdrop::None { 0 } else { LEFT };
        let center = rect.x as f32 + left as f32 + (rect.w - left) as f32 / 2.0;
        let inner = (rect.w - left - 8) as f32;
        let (top, height) = (rect.y as f32, rect.h as f32);

        match layout {
            Layout::Large => {
                // O valor é limitado pela altura do cartão, para não subir
                // em cima do nome.
                let label_size = (size * 0.8).floor().clamp(12.0, 24.0);
                let value_size = self.fit(&line.text, inner, (size * 2.4).floor().min(64.0));
                self.centered(image, &line.label, label_size, center, top + height * 0.20, LABEL_COLOR);
                self.centered(image, &line.text, value_size, center, top + height * 0.64, line.color);
            }
            Layout::Grid => {
                let label_size = (size * 0.55).floor().clamp(10.0, 18.0);
                let value_size = self.fit(&line.text, inner, (size * 1.25).floor().min(height * 0.45));
                self.centered(image, &line.label, label_size, center, top + 20.0, LABEL_COLOR);
                self.centered(image, &line.text, value_size, center, top + height * 0.62, line.color);
            }
            Layout::List => {
                let label_size = (size * 0.62).floor().max(10.0);
                let label_width = self.text_width(&line.label, label_size);
                let gap = if line.label.is_empty() { 0.0 } else { 8.0 };
                let total = label_width + gap + self.text_width(&line.text, size);
                let left = center - total / 2.0;
                let middle = top + height / 2.0;
                self.text(image, &line.label, label_size, left, middle, LABEL_COLOR);
                self.text(image, &line.text, size, left + label_width + gap, middle, line.color);
            }
            Layout::Compact => {
                let label_size = compact_label_size(size);
                let value_size = self.fit(&line.text, inner, size);
                let label_height = label_size + 6.0;
                self.centered(image, &line.label, label_size, center, top + label_height / 2.0 + 1.0, LABEL_COLOR);
                let middle = top + label_height + (height - label_height) / 2.0;
                self.centered(image, &line.text, value_size, center, middle, line.color);
            }
        }
    }

    /// O maior tamanho, até `size`, em que o texto cabe na largura dada.
    fn fit(&mut self, text: &str, max_width: f32, size: f32) -> f32 {
        let mut size = size;
        while size > MIN_FIT_SIZE && self.text_width(text, size) > max_width {
            size -= 1.0;
        }
        size.max(MIN_FIT_SIZE)
    }

    fn text_width(&mut self, text: &str, size: f32) -> f32 {
        text.chars().map(|ch| self.glyph(ch, size).0.advance_width).sum()
    }

    /// Escreve com o meio do texto no ponto (`center`, `middle`).
    fn centered(&mut self, image: &mut RgbImage, text: &str, size: f32, center: f32, middle: f32, color: [u8; 3]) {
        let left = center - self.text_width(text, size) / 2.0;
        self.text(image, text, size, left, middle, color);
    }

    /// Escreve a partir de `left`, com a linha centrada na altura `middle`.
    fn text(&mut self, image: &mut RgbImage, text: &str, size: f32, left: f32, middle: f32, color: [u8; 3]) {
        let (ascent, descent) = match self.font.horizontal_line_metrics(size) {
            Some(metrics) => (metrics.ascent, metrics.descent),
            None => (size, 0.0),
        };
        // `descent` é negativo: a linha vai de -ascent a -descent em volta
        // da linha de base.
        let baseline = (middle + (ascent + descent) / 2.0).round() as i32;
        // Sem cartão, o texto é escrito antes em preto, deslocado um pixel
        // para cada lado: isso forma um contorno que o destaca da imagem.
        let outline = self.backdrop == Backdrop::None;
        let mut pen = left;
        for ch in text.chars() {
            let (metrics, coverage) = self.glyph(ch, size);
            let x = pen.round() as i32 + metrics.xmin;
            let y = baseline - metrics.ymin - metrics.height as i32;
            if outline {
                for (dx, dy) in OUTLINE_OFFSETS {
                    blend_glyph(image, x + dx, y + dy, metrics.width, coverage, [0, 0, 0]);
                }
            }
            blend_glyph(image, x, y, metrics.width, coverage, color);
            pen += metrics.advance_width;
        }
    }

    /// A letra desenhada no tamanho pedido, vinda do cache quando possível.
    fn glyph(&mut self, ch: char, size: f32) -> &(Metrics, Vec<u8>) {
        let font = &self.font;
        self.glyphs.entry((ch, size.to_bits())).or_insert_with(|| font.rasterize(ch, size))
    }
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

/// Para onde o texto é deslocado ao desenhar o contorno. O último ponto,
/// mais abaixo, dá uma sombra leve.
const OUTLINE_OFFSETS: [(i32, i32); 9] =
    [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1), (1, 2)];

/// Tamanho do nome do sensor no layout compacto.
fn compact_label_size(size: f32) -> f32 {
    (size * 0.58).floor().max(12.0)
}

/// Mistura uma letra na imagem. `coverage` diz, para cada pixel da letra,
/// quanto dele é tinta (0 a 255).
fn blend_glyph(image: &mut RgbImage, left: i32, top: i32, width: usize, coverage: &[u8], color: [u8; 3]) {
    if width == 0 {
        return;
    }
    for (row, line) in coverage.chunks(width).enumerate() {
        for (col, &alpha) in line.iter().enumerate() {
            let (x, y) = (left + col as i32, top + row as i32);
            if alpha == 0 || !inside(image, x, y) {
                continue;
            }
            let pixel = image.get_pixel_mut(x as u32, y as u32);
            for (channel, ink) in pixel.0.iter_mut().zip(color) {
                let mixed = ink as u16 * alpha as u16 + *channel as u16 * (255 - alpha as u16);
                *channel = ((mixed + 127) / 255) as u8;
            }
        }
    }
}

/// Escurece um retângulo de cantos arredondados.
fn darken(image: &mut RgbImage, rect: Rect, radius: i32, keep: u16) {
    let radius = radius.min(rect.w / 2).min(rect.h / 2);
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            if !inside(image, x, y) || outside_corner(x - rect.x, y - rect.y, rect.w, rect.h, radius) {
                continue;
            }
            let pixel = image.get_pixel_mut(x as u32, y as u32);
            for channel in pixel.0.iter_mut() {
                *channel = ((*channel as u16 * keep) / 255) as u8;
            }
        }
    }
}

/// Pinta um retângulo de cantos levemente arredondados com uma cor.
fn fill(image: &mut RgbImage, rect: Rect, color: [u8; 3]) {
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            if inside(image, x, y) && !outside_corner(x - rect.x, y - rect.y, rect.w, rect.h, 2) {
                image.get_pixel_mut(x as u32, y as u32).0 = color;
            }
        }
    }
}

/// Diz se o ponto cai fora da curva de um dos quatro cantos.
fn outside_corner(x: i32, y: i32, width: i32, height: i32, radius: i32) -> bool {
    // Distância até o centro do círculo do canto mais próximo.
    let dx = (radius - x).max(x - (width - 1 - radius)).max(0);
    let dy = (radius - y).max(y - (height - 1 - radius)).max(0);
    dx * dx + dy * dy > radius * radius
}

fn inside(image: &RgbImage, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && (x as u32) < image.width() && (y as u32) < image.height()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    const WHITE: [u8; 3] = [255, 255, 255];
    const RED: [u8; 3] = [255, 0, 0];

    fn line(label: &str, text: &str, color: [u8; 3]) -> OverlayLine {
        OverlayLine { label: label.into(), text: text.into(), color }
    }

    fn overlay(layout: Layout, count: usize) -> Overlay {
        let lines = (0..count).map(|_| line("CPU", "88%", WHITE)).collect();
        Overlay { lines, layout, backdrop: Backdrop::Dark, font_size: 36 }
    }

    fn gray() -> RgbImage {
        RgbImage::from_pixel(240, 240, Rgb([100, 100, 100]))
    }

    fn count(image: &RgbImage, test: impl Fn([u8; 3]) -> bool) -> usize {
        image.pixels().filter(|p| test(p.0)).count()
    }

    #[test]
    fn no_lines_leaves_the_image_alone() {
        let mut image = gray();
        Painter::new().draw(&mut image, &overlay(Layout::Compact, 0));
        assert_eq!(image, gray());
    }

    #[test]
    fn every_layout_draws_text_on_dark_cards() {
        for layout in Layout::ALL {
            for lines in 1..=6 {
                let mut image = gray();
                Painter::new().draw(&mut image, &overlay(layout, lines));
                let dark = count(&image, |p| p[0] < 60);
                let white = count(&image, |p| p == WHITE);
                assert!(dark > 2000, "{layout:?} com {lines}: cartão pequeno demais ({dark})");
                assert!(white > 100, "{layout:?} com {lines}: pouco texto ({white})");
            }
        }
    }

    #[test]
    fn large_shows_only_the_first_sensor() {
        let mut image = gray();
        let mut data = overlay(Layout::Large, 1);
        data.lines.push(line("RAM", "41%", RED));
        Painter::new().draw(&mut image, &data);
        assert_eq!(count(&image, |p| p == RED), 0);
    }

    #[test]
    fn value_and_mark_use_the_line_color() {
        let mut image = gray();
        let data = Overlay { lines: vec![line("CPU", "97%", RED)], layout: Layout::Compact, backdrop: Backdrop::Dark, font_size: 36 };
        Painter::new().draw(&mut image, &data);
        assert!(count(&image, |p| p == RED) > 200);
        // O nome do sensor continua cinza-claro, não vermelho.
        assert!(count(&image, |p| p == LABEL_COLOR) > 20);
    }

    #[test]
    fn large_value_is_centered_in_its_text_area() {
        let mut image = RgbImage::new(240, 240);
        let data = Overlay { lines: vec![line("", "88%", WHITE)], layout: Layout::Large, backdrop: Backdrop::Dark, font_size: 36 };
        Painter::new().draw(&mut image, &data);
        // Ignora o traço de cor, que fica à esquerda de x = 28.
        let lit: Vec<u32> = image
            .enumerate_pixels()
            .filter(|(x, _, p)| *x > 28 && p.0[0] > 200)
            .map(|(x, _, _)| x)
            .collect();
        let center = (*lit.iter().min().unwrap() + *lit.iter().max().unwrap()) as f32 / 2.0;
        // A área de texto vai de 28 a 232: o centro é 130.
        assert!((center - 130.0).abs() < 5.0, "centro em {center}");
    }

    #[test]
    fn four_sensors_fit_inside_the_screen() {
        for layout in [Layout::Compact, Layout::List, Layout::Grid] {
            for backdrop in Backdrop::ALL {
                let mut image = gray();
                let mut data = overlay(layout, 4);
                data.backdrop = backdrop;
                data.font_size = 44;
                Painter::new().draw(&mut image, &data);
                // Nada desenhado nas primeiras e últimas linhas da imagem.
                for y in (0..10).chain(230..240) {
                    for x in 0..240 {
                        assert_eq!(image.get_pixel(x, y).0, [100, 100, 100], "{layout:?} {backdrop:?} em ({x}, {y})");
                    }
                }
            }
        }
    }

    #[test]
    fn long_values_shrink_to_fit_the_card() {
        let mut painter = Painter::new();
        let size = painter.fit("123456789 GHz", 80.0, 60.0);
        assert!(size < 60.0);
        assert!(painter.text_width("123456789 GHz", size) <= 80.0 || size == MIN_FIT_SIZE);
        // Texto curto fica no tamanho pedido.
        assert_eq!(painter.fit("5%", 200.0, 30.0), 30.0);
    }

    #[test]
    fn font_size_out_of_range_is_clamped() {
        for font_size in [0, 500] {
            let mut image = gray();
            let data = Overlay { lines: vec![line("CPU", "88%", WHITE)], layout: Layout::Compact, backdrop: Backdrop::Dark, font_size };
            Painter::new().draw(&mut image, &data);
            assert!(count(&image, |p| p == WHITE) > 20);
        }
    }

    #[test]
    fn without_backdrop_the_image_stays_visible() {
        let mut image = gray();
        let mut data = overlay(Layout::Compact, 2);
        data.backdrop = Backdrop::None;
        Painter::new().draw(&mut image, &data);

        // Só o texto e o contorno dele mexem na imagem: nada de cartão.
        let changed = count(&image, |p| p != [100, 100, 100]);
        assert!(changed < 9000, "mudou demais: {changed}");
        assert!(count(&image, |p| p == WHITE) > 100);
        assert!(count(&image, |p| p == [0, 0, 0]) > 100, "sem contorno");
    }

    #[test]
    fn light_backdrop_darkens_less_than_dark() {
        let darkest = |backdrop| {
            let mut image = gray();
            let mut data = overlay(Layout::Large, 1);
            data.lines[0].text.clear();
            data.lines[0].label.clear();
            data.backdrop = backdrop;
            Painter::new().draw(&mut image, &data);
            image.get_pixel(120, 80).0[0]
        };
        assert!(darkest(Backdrop::Light) > darkest(Backdrop::Dark));
        assert_eq!(darkest(Backdrop::None), 100);
    }

    #[test]
    fn layout_names_round_trip() {
        for layout in Layout::ALL {
            assert_eq!(Layout::from_name(layout.name()), Some(layout));
        }
        assert_eq!(Layout::from_name("outro"), None);
    }

    #[test]
    fn card_corners_are_rounded() {
        assert!(outside_corner(0, 0, 100, 60, 10));
        assert!(outside_corner(99, 59, 100, 60, 10));
        assert!(!outside_corner(50, 0, 100, 60, 10));
        assert!(!outside_corner(10, 10, 100, 60, 10));
    }
}
