//! Leituras dos sensores desenhadas por cima da imagem, em cartões escuros.

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};
use image::RgbImage;

use crate::icons::Icon;

/// A fonte Outfit vai dentro do executável (licença em `assets/fonts/OFL.txt`).
const FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Bold.ttf");

/// O máximo de sensores na tela, no layout que mais comporta. Cada layout
/// tem o seu limite em [`Layout::capacity`].
pub const MAX_LINES: usize = 6;
pub const MIN_FONT_SIZE: u32 = 12;
pub const MAX_FONT_SIZE: u32 = 64;
/// Limites do tamanho do nome do sensor, quando o usuário escolhe um.
pub const MIN_LABEL_SIZE: u32 = 8;
pub const MAX_LABEL_SIZE: u32 = 32;

const SIZE: i32 = 240;
/// Margem até a borda e espaço entre cartões.
const PAD: i32 = 8;
const RADIUS: i32 = 10;
/// Recuo do texto, para não encostar no traço de cor à esquerda.
const LEFT: i32 = 20;
/// A cor do nome do sensor quando o usuário não escolhe outra.
pub const LABEL_COLOR: [u8; 3] = [215, 215, 215];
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
    /// Só ícones: o ícone à esquerda do valor, um sensor por linha.
    IconRows,
    /// Só ícones: o ícone em cima do valor.
    IconStack,
    /// Ícone e texto: ícone grande à esquerda, nome pequeno sobre o valor.
    IconSide,
    /// Ícone e texto: ícone, nome e valor na mesma linha.
    IconLine,
    /// Ícone e texto: dois por linha, ícone e nome em cima do valor.
    IconGrid,
    /// Só ícones: só o primeiro sensor, bem grande, com o ícone em cima.
    IconLarge,
    /// Ícone e texto: só o primeiro sensor, bem grande.
    BothLarge,
}

/// O que cada sensor mostra além do valor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// O nome do sensor.
    Text,
    /// O ícone da peça.
    Icons,
    /// O ícone e um texto.
    Both,
}

impl Layout {
    pub const ALL: [Layout; 11] = [
        Layout::Compact,
        Layout::List,
        Layout::Grid,
        Layout::Large,
        Layout::IconRows,
        Layout::IconStack,
        Layout::IconSide,
        Layout::IconLine,
        Layout::IconGrid,
        Layout::IconLarge,
        Layout::BothLarge,
    ];

    /// A que modo o layout pertence.
    pub fn mode(self) -> Mode {
        match self {
            Layout::Compact | Layout::List | Layout::Grid | Layout::Large => Mode::Text,
            Layout::IconRows | Layout::IconStack | Layout::IconLarge => Mode::Icons,
            Layout::IconSide | Layout::IconLine | Layout::IconGrid | Layout::BothLarge => Mode::Both,
        }
    }

    /// Quantos sensores o layout mostra.
    pub fn capacity(self) -> usize {
        match self {
            Layout::Large | Layout::IconLarge | Layout::BothLarge => 1,
            Layout::IconStack | Layout::IconSide => 3,
            Layout::Compact | Layout::List | Layout::Grid | Layout::IconGrid | Layout::IconLine => 4,
            Layout::IconRows => 6,
        }
    }

    /// O nome usado no arquivo de configuração.
    pub fn name(self) -> &'static str {
        match self {
            Layout::Compact => "compact",
            Layout::List => "list",
            Layout::Grid => "grid",
            Layout::Large => "large",
            Layout::IconRows => "icon-rows",
            Layout::IconStack => "icon-stack",
            Layout::IconSide => "both-side",
            Layout::IconLine => "both-line",
            Layout::IconGrid => "both-grid",
            Layout::IconLarge => "icon-large",
            Layout::BothLarge => "both-large",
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
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OverlayLine {
    pub label: String,
    pub text: String,
    pub color: [u8; 3],
    /// O ícone da peça, desenhado nos layouts com ícone. Sem ele, o espaço
    /// do ícone não é ocupado.
    pub icon: Option<Icon>,
    /// O que esta linha tem de diferente do padrão do overlay.
    pub style: LineStyle,
}

/// Aparência própria de uma linha. Campo vazio segue o padrão do overlay.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineStyle {
    /// Fonte do valor. Texto vazio é a fonte que vem com o app.
    pub font: Option<String>,
    pub font_size: Option<u32>,
    /// Fonte do nome. Texto vazio é a fonte que vem com o app.
    pub label_font: Option<String>,
    /// Zero deixa proporcional ao tamanho do valor.
    pub label_size: Option<u32>,
    pub label_color: Option<[u8; 3]>,
}

/// Tudo o que é desenhado por cima da imagem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlay {
    pub lines: Vec<OverlayLine>,
    pub layout: Layout,
    pub backdrop: Backdrop,
    /// Tamanho do valor, em pixels. O nome sai proporcionalmente menor.
    pub font_size: u32,
    /// Caminho do arquivo de fonte. Vazio usa a fonte que vem com o app.
    pub font: String,
    /// Fonte do nome do sensor. Vazio usa a mesma do valor.
    pub label_font: String,
    /// Tamanho do nome, em pixels. Zero deixa proporcional ao do valor.
    pub label_size: u32,
    pub label_color: [u8; 3],
}

impl Default for Overlay {
    fn default() -> Self {
        Overlay {
            lines: Vec::new(),
            layout: Layout::default(),
            backdrop: Backdrop::default(),
            font_size: 0,
            font: String::new(),
            label_font: String::new(),
            label_size: 0,
            label_color: LABEL_COLOR,
        }
    }
}

/// A aparência de uma linha já resolvida: o padrão do overlay com o que a
/// linha troca. As fontes são posições em `Painter::fonts`.
#[derive(Clone, Copy)]
struct Look {
    font: usize,
    label_font: usize,
    /// Tamanho do valor.
    size: f32,
    /// Tamanho do nome escolhido pelo usuário; sem escolha, cada layout usa
    /// um proporcional ao do valor.
    chosen_label: Option<f32>,
    label_color: [u8; 3],
}

/// As medidas de uma linha com ícone, já no tamanho em que será desenhada.
struct IconRow {
    layout: Layout,
    /// Tamanho do valor.
    value: f32,
    /// Tamanho do texto ao lado do ícone; zero nos layouts só de ícone.
    label: f32,
    /// Lado do ícone.
    icon: f32,
    /// Espaço entre o ícone e o texto.
    gap: f32,
}

impl IconRow {
    /// As medidas para o tamanho do sensor multiplicado por `scale`.
    fn new(layout: Layout, look: &Look, scale: f32) -> Self {
        let value = (look.size * scale).max(MIN_FIT_SIZE);
        // O tamanho de nome escolhido pelo usuário encolhe junto.
        let chosen = look.chosen_label.map(|label| (label * scale).max(MIN_FIT_SIZE));
        let (label, icon, gap) = match layout {
            Layout::IconStack => (0.0, value * 0.8, 0.0),
            Layout::IconSide => {
                let label = chosen.unwrap_or((value * 0.42).floor().max(MIN_FIT_SIZE));
                (label, (label + value).min(value * 1.05), value * 0.22)
            }
            Layout::IconLine => (chosen.unwrap_or(value), value * 0.85, value * 0.22),
            _ => (0.0, value * 0.85, value * 0.25),
        };
        IconRow { layout, value, label, icon, gap }
    }

    fn height(&self) -> i32 {
        match self.layout {
            Layout::IconStack => (self.icon + 2.0 + self.value + 4.0) as i32,
            Layout::IconSide => (self.label + 2.0 + self.value + 4.0) as i32,
            _ => (self.value.max(self.label) + 6.0) as i32,
        }
    }
}

/// Desenha o overlay. Guarda as letras já desenhadas, porque os mesmos
/// poucos caracteres se repetem em todos os quadros.
pub struct Painter {
    /// As fontes do desenho atual. A primeira é a que vem com o app, sem
    /// caminho; as outras, os arquivos pedidos que abriram.
    fonts: Vec<(String, Font)>,
    /// Os arquivos pedidos por último, para só reabrir quando mudarem.
    font_paths: Vec<String>,
    /// Letras prontas, por fonte, caractere e tamanho.
    glyphs: HashMap<(usize, char, u32), (Metrics, Vec<u8>)>,
    /// Ícones prontos, por ícone e lado em pixels.
    icons: HashMap<(Icon, usize), Vec<u8>>,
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
        Painter {
            fonts: vec![(String::new(), font)],
            font_paths: Vec::new(),
            glyphs: HashMap::new(),
            icons: HashMap::new(),
            backdrop: Backdrop::default(),
        }
    }

    /// Deixa abertas só as fontes que o desenho pede. Arquivo ausente ou que
    /// não é uma fonte válida faz o texto sair na fonte que vem com o app.
    fn use_fonts(&mut self, overlay: &Overlay, lines: &[OverlayLine]) {
        let mut paths: Vec<String> = vec![overlay.font.clone(), overlay.label_font.clone()];
        for line in lines {
            paths.extend(line.style.font.clone());
            paths.extend(line.style.label_font.clone());
        }
        paths.retain(|path| !path.is_empty());
        paths.sort();
        paths.dedup();
        if paths == self.font_paths {
            return;
        }
        self.fonts.truncate(1);
        for path in &paths {
            if let Some(font) = load_font(path) {
                self.fonts.push((path.clone(), font));
            }
        }
        self.font_paths = paths;
        // As letras guardadas eram das fontes anteriores.
        self.glyphs.clear();
    }

    /// A posição da fonte pedida; a que vem com o app se ela não abriu.
    fn font_index(&self, path: &str) -> usize {
        self.fonts.iter().position(|(known, _)| known == path).unwrap_or(0)
    }

    fn look(&self, overlay: &Overlay, line: &OverlayLine) -> Look {
        let style = &line.style;
        let font = self.font_index(style.font.as_deref().unwrap_or(&overlay.font));
        let label_font = match &style.label_font {
            Some(path) => self.font_index(path),
            // Sem fonte própria, o nome acompanha a do valor.
            None if overlay.label_font.is_empty() => font,
            None => self.font_index(&overlay.label_font),
        };
        let size = style.font_size.unwrap_or(overlay.font_size).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) as f32;
        let label_size = style.label_size.unwrap_or(overlay.label_size);
        Look {
            font,
            label_font,
            size,
            chosen_label: (label_size > 0).then(|| label_size.clamp(MIN_LABEL_SIZE, MAX_LABEL_SIZE) as f32),
            label_color: style.label_color.unwrap_or(overlay.label_color),
        }
    }

    pub fn draw(&mut self, image: &mut RgbImage, overlay: &Overlay) {
        let lines = &overlay.lines[..overlay.lines.len().min(overlay.layout.capacity())];
        if lines.is_empty() {
            return;
        }
        self.use_fonts(overlay, lines);
        self.backdrop = overlay.backdrop;
        let looks: Vec<Look> = lines.iter().map(|line| self.look(overlay, line)).collect();

        match overlay.layout {
            Layout::Large => {
                let h = 116;
                let rect = Rect { x: PAD, y: (SIZE - h) / 2, w: SIZE - 2 * PAD, h };
                let look = looks[0];
                let label_size = look.chosen_label.unwrap_or((look.size * 0.8).floor().clamp(12.0, 24.0));
                self.card(image, rect, &lines[0], look, label_size, Layout::Large);
            }
            Layout::Grid => {
                let w = (SIZE - 2 * GRID_MARGIN - PAD) / 2;
                let h = w;
                for (index, (line, look)) in lines.iter().zip(looks).enumerate() {
                    let (row, col) = ((index / 2) as i32, (index % 2) as i32);
                    let rect =
                        Rect { x: GRID_MARGIN + col * (w + PAD), y: GRID_MARGIN + row * (h + PAD), w, h };
                    let look = Look { size: look.size.max(14.0), ..look };
                    // O cartão da grade é pequeno: o nome não passa de 22.
                    let label_size = look
                        .chosen_label
                        .map_or((look.size * 0.55).floor().clamp(10.0, 18.0), |chosen| chosen.min(22.0));
                    self.card(image, rect, line, look, label_size, Layout::Grid);
                }
            }
            Layout::IconGrid => {
                let w = (SIZE - 2 * GRID_MARGIN - PAD) / 2;
                for (index, (line, look)) in lines.iter().zip(looks).enumerate() {
                    let (row, col) = ((index / 2) as i32, (index % 2) as i32);
                    let rect =
                        Rect { x: GRID_MARGIN + col * (w + PAD), y: GRID_MARGIN + row * (w + PAD), w, h: w };
                    self.icon_cell(image, rect, line, Look { size: look.size.max(14.0), ..look });
                }
            }
            layout @ (Layout::IconLarge | Layout::BothLarge) => self.icon_large(image, &lines[0], looks[0], layout),
            layout @ (Layout::IconRows | Layout::IconStack | Layout::IconSide | Layout::IconLine) => {
                self.icon_column(image, lines, &looks, layout)
            }
            layout => self.column(image, lines, looks, layout),
        }
    }

    /// Os layouts de coluna com ícone: uma linha (ou bloco) por sensor,
    /// centralizada.
    fn icon_column(&mut self, image: &mut RgbImage, lines: &[OverlayLine], looks: &[Look], layout: Layout) {
        /// Espaço entre uma linha e a próxima.
        const GAP: i32 = 6;
        let count = lines.len() as i32;
        let radius = (SIZE / 2 - PAD) as f32;
        // Todas as linhas usam a mesma escala, para ficarem do mesmo tamanho:
        // ela diminui até a coluna caber na altura e cada linha caber na
        // largura que a tela redonda tem naquele ponto.
        let mut scale = 1.0f32;
        let (rows, top) = loop {
            let rows: Vec<IconRow> = looks.iter().map(|look| IconRow::new(layout, look, scale)).collect();
            let total = rows.iter().map(IconRow::height).sum::<i32>() + GAP * (count - 1);
            let top = (SIZE - total) / 2;
            let mut fits = total <= COLUMN_MAX_HEIGHT;
            let mut y = top;
            for ((row, line), look) in rows.iter().zip(lines).zip(looks) {
                // O ponto da linha mais longe do centro da tela.
                let far = (y - SIZE / 2).abs().max((y + row.height() - SIZE / 2).abs()) as f32;
                let room = 2.0 * (radius * radius - far * far).max(0.0).sqrt() - 8.0;
                fits &= self.icon_row_width(row, line, look) <= room;
                y += row.height() + GAP;
            }
            if fits || scale <= 0.3 {
                break (rows, top);
            }
            scale -= 0.02;
        };

        let mut y = top;
        for ((row, line), look) in rows.iter().zip(lines).zip(looks) {
            let height = row.height();
            self.icon_row(image, row, line, look, y, height);
            y += height + GAP;
        }
    }

    /// A largura do conteúdo de uma linha com ícone.
    fn icon_row_width(&mut self, row: &IconRow, line: &OverlayLine, look: &Look) -> f32 {
        let icon = if line.icon.is_some() { row.icon } else { 0.0 };
        let value = self.text_width(look.font, &line.text, row.value);
        let label = if row.label > 0.0 { self.text_width(look.label_font, &line.label, row.label) } else { 0.0 };
        let gap = |after: f32| if icon > 0.0 && after > 0.0 { row.gap } else { 0.0 };
        match row.layout {
            Layout::IconStack => icon.max(value),
            Layout::IconSide => icon + gap(label.max(value)) + label.max(value),
            Layout::IconLine => {
                let between = if label > 0.0 { row.gap } else { 0.0 };
                icon + gap(label + value) + label + between + value
            }
            _ => icon + gap(value) + value,
        }
    }

    /// Desenha uma linha com ícone, centrada na tela, com o topo em `y`.
    fn icon_row(&mut self, image: &mut RgbImage, row: &IconRow, line: &OverlayLine, look: &Look, y: i32, height: i32) {
        let width = self.icon_row_width(row, line, look);
        let left = (SIZE as f32 - width) / 2.0;
        let (top, middle) = (y as f32, y as f32 + height as f32 / 2.0);
        if let Some(keep) = self.backdrop.keep() {
            let plate = Rect { x: left as i32 - 10, y, w: width as i32 + 20, h: height };
            darken(image, plate, RADIUS, keep);
        }
        let icon = if line.icon.is_some() { row.icon } else { 0.0 };
        let after = |content: f32| if icon > 0.0 && content > 0.0 { icon + row.gap } else { icon };
        let value_width = self.text_width(look.font, &line.text, row.value);
        let label_width =
            if row.label > 0.0 { self.text_width(look.label_font, &line.label, row.label) } else { 0.0 };
        match row.layout {
            Layout::IconStack => {
                let center = SIZE as f32 / 2.0;
                if let Some(kind) = line.icon {
                    self.icon(image, kind, icon, center - icon / 2.0, top + 1.0 + icon / 2.0, look.label_color);
                }
                let value_middle = top + 1.0 + row.icon + 2.0 + row.value / 2.0;
                self.centered(image, look.font, &line.text, row.value, center, value_middle, line.color);
            }
            Layout::IconSide => {
                if let Some(kind) = line.icon {
                    self.icon(image, kind, icon, left, middle, look.label_color);
                }
                let text_left = left + after(label_width.max(value_width));
                self.text(image, look.label_font, &line.label, row.label, text_left, top + 1.0 + row.label / 2.0, look.label_color);
                let value_middle = top + 1.0 + row.label + 2.0 + row.value / 2.0;
                self.text(image, look.font, &line.text, row.value, text_left, value_middle, line.color);
            }
            Layout::IconLine => {
                if let Some(kind) = line.icon {
                    self.icon(image, kind, icon, left, middle, look.label_color);
                }
                let text_left = left + after(label_width + value_width);
                self.text(image, look.label_font, &line.label, row.label, text_left, middle, look.label_color);
                let between = if label_width > 0.0 { row.gap } else { 0.0 };
                self.text(image, look.font, &line.text, row.value, text_left + label_width + between, middle, line.color);
            }
            _ => {
                if let Some(kind) = line.icon {
                    self.icon(image, kind, icon, left, middle, look.label_color);
                }
                self.text(image, look.font, &line.text, row.value, left + after(value_width), middle, line.color);
            }
        }
    }

    /// Um sensor só, bem grande: em cima o ícone (com o texto ao lado, no
    /// layout de ícone e texto) e embaixo o valor.
    fn icon_large(&mut self, image: &mut RgbImage, line: &OverlayLine, look: Look, layout: Layout) {
        let h = 132;
        let rect = Rect { x: PAD, y: (SIZE - h) / 2, w: SIZE - 2 * PAD, h };
        if let Some(keep) = self.backdrop.keep() {
            darken(image, rect, RADIUS, keep);
        }
        let center = SIZE as f32 / 2.0;
        let inner = (rect.w - 24) as f32;
        let with_text = layout == Layout::BothLarge && !line.label.is_empty();
        let value_size = self.fit(look.font, &line.text, inner, (look.size * 2.4).floor().min(64.0));
        // Sem texto ao lado, o ícone cresce para ocupar o lugar dele.
        let wanted = look.chosen_label.unwrap_or((look.size * 0.8).floor().clamp(12.0, 26.0));
        let icon = match (line.icon.is_some(), with_text) {
            (false, _) => 0.0,
            (true, true) => wanted + 6.0,
            (true, false) => (look.size * 1.2).clamp(30.0, 48.0),
        };
        let gap = if icon > 0.0 && with_text { 8.0 } else { 0.0 };
        let label_size =
            if with_text { self.fit(look.label_font, &line.label, (inner - icon - gap).max(0.0), wanted) } else { 0.0 };
        let label_width = if with_text { self.text_width(look.label_font, &line.label, label_size) } else { 0.0 };
        let header = icon.max(label_size);
        // O conjunto fica centrado na altura do cartão.
        let total = header + 8.0 + value_size;
        let top = rect.y as f32 + (h as f32 - total) / 2.0;
        let left = center - (icon + gap + label_width) / 2.0;
        if let Some(kind) = line.icon {
            self.icon(image, kind, icon, left, top + header / 2.0, look.label_color);
        }
        if with_text {
            self.text(image, look.label_font, &line.label, label_size, left + icon + gap, top + header / 2.0, look.label_color);
        }
        self.centered(image, look.font, &line.text, value_size, center, top + header + 8.0 + value_size / 2.0, line.color);
    }

    /// Uma célula da grade com ícone: ícone e nome em cima, valor embaixo.
    fn icon_cell(&mut self, image: &mut RgbImage, rect: Rect, line: &OverlayLine, look: Look) {
        if let Some(keep) = self.backdrop.keep() {
            darken(image, rect, RADIUS, keep);
        }
        let center = rect.x as f32 + rect.w as f32 / 2.0;
        let inner = (rect.w - 10) as f32;
        let (top, height) = (rect.y as f32, rect.h as f32);
        let wanted = look.chosen_label.map_or((look.size * 0.5).floor().clamp(10.0, 18.0), |chosen| chosen.min(22.0));
        let icon = if line.icon.is_some() { wanted + 4.0 } else { 0.0 };
        let gap = if icon > 0.0 && !line.label.is_empty() { 5.0 } else { 0.0 };
        let label_size = self.fit(look.label_font, &line.label, (inner - icon - gap).max(0.0), wanted);
        let label_width = self.text_width(look.label_font, &line.label, label_size);
        let left = center - (icon + gap + label_width) / 2.0;
        if let Some(kind) = line.icon {
            self.icon(image, kind, icon, left, top + 20.0, look.label_color);
        }
        self.text(image, look.label_font, &line.label, label_size, left + icon + gap, top + 20.0, look.label_color);
        let value_size = self.fit(look.font, &line.text, inner, (look.size * 1.1).floor().min(height * 0.42));
        self.centered(image, look.font, &line.text, value_size, center, top + height * 0.64, line.color);
    }

    /// Desenha um ícone quadrado de lado `size`, a partir de `left`, com o
    /// meio na altura `middle`. Sem cartão, ganha o mesmo contorno do texto.
    fn icon(&mut self, image: &mut RgbImage, icon: Icon, size: f32, left: f32, middle: f32, color: [u8; 3]) {
        let side = size.round().max(6.0) as usize;
        let outline = self.backdrop == Backdrop::None;
        let mask = self.icons.entry((icon, side)).or_insert_with(|| icon.mask(side));
        let (x, y) = (left.round() as i32, (middle - side as f32 / 2.0).round() as i32);
        if outline {
            for (dx, dy) in OUTLINE_OFFSETS {
                blend_glyph(image, x + dx, y + dy, side, mask, [0, 0, 0]);
            }
        }
        blend_glyph(image, x, y, side, mask, color);
    }

    /// Compacto e lista: uma coluna centralizada, com a largura do maior texto.
    fn column(&mut self, image: &mut RgbImage, lines: &[OverlayLine], mut looks: Vec<Look>, layout: Layout) {
        let count = lines.len() as i32;
        // Com 3 ou 4 sensores a letra diminui um pouco para caber tudo.
        if count > 2 {
            for look in &mut looks {
                look.size = (look.size - 4.0).max(12.0);
            }
        }
        // O nome tem o tamanho escolhido ou um proporcional ao do valor.
        let label_of = |look: &Look| {
            look.chosen_label.unwrap_or(match layout {
                Layout::List => (look.size * 0.62).floor().max(10.0),
                _ => compact_label_size(look.size),
            })
        };
        let height_of = |look: &Look| {
            let label = label_of(look);
            match layout {
                Layout::List => look.size.max(label) as i32 + 14,
                _ => label as i32 + 6 + look.size as i32 + 10,
            }
        };
        // Se a coluna não couber na tela, as linhas mais altas diminuem até
        // caber. Com tamanho de nome escolhido, diminui primeiro o maior
        // entre o nome e o valor.
        loop {
            let total: i32 = looks.iter().map(height_of).sum::<i32>() + PAD * (count - 1);
            if total <= COLUMN_MAX_HEIGHT {
                break;
            }
            let can_shrink = |look: &Look| {
                look.size > 12.0 || look.chosen_label.is_some_and(|label| label > MIN_LABEL_SIZE as f32)
            };
            let Some(tallest) = looks.iter().filter(|look| can_shrink(look)).map(height_of).max() else {
                break;
            };
            for look in &mut looks {
                if height_of(look) != tallest || !can_shrink(look) {
                    continue;
                }
                let shrinkable = look.chosen_label.filter(|label| *label > MIN_LABEL_SIZE as f32);
                match shrinkable {
                    Some(label) if label > look.size || look.size <= 12.0 => {
                        look.chosen_label = Some(label - 1.0);
                    }
                    _ => look.size -= 1.0,
                }
            }
        }

        let mut widest = 0.0f32;
        for (line, look) in lines.iter().zip(&looks) {
            let label = self.text_width(look.label_font, &line.label, label_of(look));
            let value = self.text_width(look.font, &line.text, look.size);
            widest = widest.max(match layout {
                Layout::List => label + if line.label.is_empty() { 0.0 } else { 8.0 } + value,
                _ => label.max(value),
            });
        }
        let w = ((widest as i32) + LEFT + 16).clamp(96, SIZE - 2 * PAD);
        let x = (SIZE - w) / 2;

        let total: i32 = looks.iter().map(height_of).sum::<i32>() + PAD * (count - 1);
        let mut y = (SIZE - total) / 2;
        for (line, look) in lines.iter().zip(&looks) {
            let h = height_of(look);
            self.card(image, Rect { x, y, w, h }, line, *look, label_of(look), layout);
            y += h + PAD;
        }
    }

    /// O texto de um sensor e, se houver fundo, o cartão escuro com um traço
    /// da cor do valor à esquerda.
    fn card(
        &mut self,
        image: &mut RgbImage,
        rect: Rect,
        line: &OverlayLine,
        look: Look,
        label_size: f32,
        layout: Layout,
    ) {
        let Look { font, label_font, size, label_color, .. } = look;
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
        // O nome também encolhe para caber na largura do cartão. Na lista
        // ele divide a linha com o valor, então a conta é feita lá.
        let label_size = match layout {
            Layout::List => label_size,
            _ => self.fit(label_font, &line.label, inner, label_size),
        };

        match layout {
            Layout::Large => {
                // O valor é limitado pela altura do cartão, para não subir
                // em cima do nome.
                let value_size = self.fit(font, &line.text, inner, (size * 2.4).floor().min(64.0));
                self.centered(image, label_font, &line.label, label_size, center, top + height * 0.20, label_color);
                self.centered(image, font, &line.text, value_size, center, top + height * 0.64, line.color);
            }
            Layout::Grid => {
                let value_size = self.fit(font, &line.text, inner, (size * 1.25).floor().min(height * 0.45));
                self.centered(image, label_font, &line.label, label_size, center, top + 20.0, label_color);
                self.centered(image, font, &line.text, value_size, center, top + height * 0.62, line.color);
            }
            Layout::List => {
                let gap = if line.label.is_empty() { 0.0 } else { 8.0 };
                let value_size = self.fit(font, &line.text, inner, size);
                let value_width = self.text_width(font, &line.text, value_size);
                let label_size =
                    self.fit(label_font, &line.label, (inner - gap - value_width).max(0.0), label_size);
                let label_width = self.text_width(label_font, &line.label, label_size);
                let total = label_width + gap + value_width;
                let left = center - total / 2.0;
                let middle = top + height / 2.0;
                self.text(image, label_font, &line.label, label_size, left, middle, label_color);
                self.text(image, font, &line.text, value_size, left + label_width + gap, middle, line.color);
            }
            // Os layouts com ícone não passam por aqui; o compacto é o padrão.
            _ => {
                let value_size = self.fit(font, &line.text, inner, size);
                let label_height = label_size + 6.0;
                self.centered(image, label_font, &line.label, label_size, center, top + label_height / 2.0 + 1.0, label_color);
                let middle = top + label_height + (height - label_height) / 2.0;
                self.centered(image, font, &line.text, value_size, center, middle, line.color);
            }
        }
    }

    /// O maior tamanho, até `size`, em que o texto cabe na largura dada.
    fn fit(&mut self, font: usize, text: &str, max_width: f32, size: f32) -> f32 {
        let mut size = size;
        while size > MIN_FIT_SIZE && self.text_width(font, text, size) > max_width {
            size -= 1.0;
        }
        size.max(MIN_FIT_SIZE)
    }

    fn text_width(&mut self, font: usize, text: &str, size: f32) -> f32 {
        text.chars().map(|ch| self.glyph(font, ch, size).0.advance_width).sum()
    }

    /// Escreve com o meio do texto no ponto (`center`, `middle`).
    #[allow(clippy::too_many_arguments)]
    fn centered(
        &mut self,
        image: &mut RgbImage,
        font: usize,
        text: &str,
        size: f32,
        center: f32,
        middle: f32,
        color: [u8; 3],
    ) {
        let left = center - self.text_width(font, text, size) / 2.0;
        self.text(image, font, text, size, left, middle, color);
    }

    /// Escreve a partir de `left`, com a linha centrada na altura `middle`.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        image: &mut RgbImage,
        font: usize,
        text: &str,
        size: f32,
        left: f32,
        middle: f32,
        color: [u8; 3],
    ) {
        let (ascent, descent) = match self.fonts[font].1.horizontal_line_metrics(size) {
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
            let (metrics, coverage) = self.glyph(font, ch, size);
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
    fn glyph(&mut self, font: usize, ch: char, size: f32) -> &(Metrics, Vec<u8>) {
        let face = &self.fonts[font].1;
        self.glyphs.entry((font, ch, size.to_bits())).or_insert_with(|| face.rasterize(ch, size))
    }
}

/// Abre um arquivo de fonte. Caminho vazio, arquivo ausente ou inválido dão
/// `None`.
fn load_font(path: &str) -> Option<Font> {
    if path.is_empty() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Font::from_bytes(bytes, FontSettings::default()).ok()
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
        OverlayLine { label: label.into(), text: text.into(), color, ..OverlayLine::default() }
    }

    fn overlay(layout: Layout, count: usize) -> Overlay {
        let lines = (0..count).map(|_| line("CPU", "88%", WHITE)).collect();
        Overlay { lines, layout, backdrop: Backdrop::Dark, font_size: 36, font: String::new(), label_font: String::new(), ..Overlay::default() }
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
        let data = Overlay { lines: vec![line("CPU", "97%", RED)], layout: Layout::Compact, backdrop: Backdrop::Dark, font_size: 36, font: String::new(), label_font: String::new(), ..Overlay::default() };
        Painter::new().draw(&mut image, &data);
        assert!(count(&image, |p| p == RED) > 200);
        // O nome do sensor continua cinza-claro, não vermelho.
        assert!(count(&image, |p| p == LABEL_COLOR) > 20);
    }

    #[test]
    fn label_takes_its_own_color_and_size() {
        let draw = |label_size: u32, label_color: [u8; 3]| {
            let mut image = gray();
            let data = Overlay {
                lines: vec![line("CPU", "97%", WHITE)],
                backdrop: Backdrop::Dark,
                font_size: 36,
                label_size,
                label_color,
                ..Overlay::default()
            };
            Painter::new().draw(&mut image, &data);
            image
        };
        // A cor escolhida troca a cinza-clara padrão.
        let red = draw(0, RED);
        assert!(count(&red, |p| p == RED) > 20);
        assert_eq!(count(&red, |p| p == LABEL_COLOR), 0);
        // Um nome maior ocupa mais pixels que o proporcional e que um menor.
        let ink = |image: &RgbImage| count(image, |p| p == RED);
        assert!(ink(&draw(32, RED)) > ink(&red));
        assert!(ink(&draw(8, RED)) < ink(&red));
    }

    #[test]
    fn big_labels_still_fit_four_sensors() {
        for layout in [Layout::Compact, Layout::List, Layout::Grid] {
            let mut image = gray();
            let mut data = overlay(layout, 4);
            data.font_size = 44;
            data.label_size = 500;
            Painter::new().draw(&mut image, &data);
            for y in (0..10).chain(230..240) {
                for x in 0..240 {
                    assert_eq!(image.get_pixel(x, y).0, [100, 100, 100], "{layout:?} em ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn a_line_can_have_its_own_look() {
        const BLUE: [u8; 3] = [0, 0, 255];
        let draw = |style: LineStyle| {
            let mut image = gray();
            let mut data = overlay(Layout::Compact, 2);
            data.lines[1] = OverlayLine { color: RED, style, ..line("RAM", "41%", RED) };
            Painter::new().draw(&mut image, &data);
            image
        };
        let plain = draw(LineStyle::default());
        // Cor do nome só nessa linha: a outra continua cinza-clara.
        let blue = draw(LineStyle { label_color: Some(BLUE), ..LineStyle::default() });
        assert!(count(&blue, |p| p == BLUE) > 20);
        assert!(count(&blue, |p| p == LABEL_COLOR) > 20);
        // Valor menor só nessa linha: menos vermelho, o mesmo branco.
        let small = draw(LineStyle { font_size: Some(14), ..LineStyle::default() });
        assert!(count(&small, |p| p == RED) < count(&plain, |p| p == RED));
        assert!(count(&small, |p| p == WHITE) > 100);

        let arial = r"C:\Windows\Fonts\arial.ttf";
        if std::path::Path::new(arial).exists() {
            assert_ne!(draw(LineStyle { font: Some(arial.into()), ..LineStyle::default() }), plain);
        }
    }

    #[test]
    fn mixed_sizes_still_fit_inside_the_screen() {
        for layout in [Layout::Compact, Layout::List, Layout::Grid] {
            let mut image = gray();
            let mut data = overlay(layout, 4);
            data.lines[0].style = LineStyle { font_size: Some(64), label_size: Some(32), ..LineStyle::default() };
            data.lines[2].style = LineStyle { font_size: Some(12), label_size: Some(8), ..LineStyle::default() };
            Painter::new().draw(&mut image, &data);
            for y in (0..10).chain(230..240) {
                for x in 0..240 {
                    assert_eq!(image.get_pixel(x, y).0, [100, 100, 100], "{layout:?} em ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn large_value_is_centered_in_its_text_area() {
        let mut image = RgbImage::new(240, 240);
        let data = Overlay { lines: vec![line("", "88%", WHITE)], layout: Layout::Large, backdrop: Backdrop::Dark, font_size: 36, font: String::new(), label_font: String::new(), ..Overlay::default() };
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
        let size = painter.fit(0, "123456789 GHz", 80.0, 60.0);
        assert!(size < 60.0);
        assert!(painter.text_width(0, "123456789 GHz", size) <= 80.0 || size == MIN_FIT_SIZE);
        // Texto curto fica no tamanho pedido.
        assert_eq!(painter.fit(0, "5%", 200.0, 30.0), 30.0);
    }

    #[test]
    fn another_font_changes_the_drawing_and_a_bad_one_falls_back() {
        let draw = |painter: &mut Painter, font: &str| {
            let mut image = RgbImage::new(240, 240);
            let data = Overlay {
                lines: vec![line("CPU", "88%", WHITE)],
                layout: Layout::Compact,
                backdrop: Backdrop::None,
                font_size: 36,
                font: font.to_string(),
                label_font: String::new(),
                ..Overlay::default()
            };
            painter.draw(&mut image, &data);
            image
        };
        let mut painter = Painter::new();
        let embedded = draw(&mut painter, "");
        // Um arquivo que não existe não derruba nada: sai a fonte do app.
        assert_eq!(draw(&mut painter, r"C:\nao-existe\fonte.ttf"), embedded);

        let arial = r"C:\Windows\Fonts\arial.ttf";
        if std::path::Path::new(arial).exists() {
            assert_ne!(draw(&mut painter, arial), embedded);
            // E volta ao normal quando o campo fica vazio de novo.
            assert_eq!(draw(&mut painter, ""), embedded);
        }
    }

    #[test]
    fn label_font_changes_only_the_name() {
        let arial = r"C:\Windows\Fonts\arial.ttf";
        if !std::path::Path::new(arial).exists() {
            return;
        }
        let draw = |label: &str, text: &str, label_font: &str| {
            let mut image = RgbImage::new(240, 240);
            let data = Overlay {
                lines: vec![line(label, text, WHITE)],
                layout: Layout::Compact,
                backdrop: Backdrop::None,
                font_size: 36,
                font: String::new(),
                label_font: label_font.to_string(),
                ..Overlay::default()
            };
            Painter::new().draw(&mut image, &data);
            image
        };
        // Com nome, a fonte do nome muda o desenho.
        assert_ne!(draw("CPU", "88%", arial), draw("CPU", "88%", ""));
        // Sem nome, só há o valor, que não usa essa fonte.
        assert_eq!(draw("", "88%", arial), draw("", "88%", ""));
    }

    #[test]
    fn font_size_out_of_range_is_clamped() {
        for font_size in [0, 500] {
            let mut image = gray();
            let data = Overlay { lines: vec![line("CPU", "88%", WHITE)], layout: Layout::Compact, backdrop: Backdrop::Dark, font_size, font: String::new(), label_font: String::new(), ..Overlay::default() };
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
