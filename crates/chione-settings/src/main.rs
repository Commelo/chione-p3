//! Janela de configuração do app não oficial do Chione P3.
//!
//! É um programa separado do app da bandeja: só ocupa memória enquanto está
//! aberto. Os dois conversam por arquivos na pasta de dados: a janela grava
//! a configuração a cada mudança, e o app da bandeja recarrega quando o
//! arquivo muda e deixa as leituras dos sensores para a prévia.

// Sem esta linha o Windows abriria uma janela de terminal junto.
#![windows_subsystem = "windows"]

// A mesma janela de "abrir arquivo" do app da bandeja, sem copiar o código.
#[path = "../../chione-app/src/dialog.rs"]
mod dialog;
// A mesma montagem das linhas dos sensores, para a prévia sair igual.
#[path = "../../chione-app/src/lines.rs"]
mod lines;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chione_config::backgrounds;
use chione_config::{Config, OverlayConfig, Ranges, SensorStyle, SourceConfig};
use chione_render::icons::Icon;
use chione_render::overlay::{Layout, Mode, Overlay, Painter, MAX_LABEL_SIZE, MIN_LABEL_SIZE};
use chione_render::source::{self, FrameSource, SolidSource};
use chione_sensors::lhm::{self, LhmSensor};
use chione_sensors::{Kind, Reading};
use eframe::egui;

/// Lado da tela do display, em pixels.
const SCREEN: usize = 240;
/// Quanto a prévia é ampliada na janela.
const PREVIEW_SCALE: f32 = 1.5;
/// De quanto em quanto tempo a janela troca arquivos com o app da bandeja.
const SYNC_EVERY: Duration = Duration::from_secs(1);
/// Ao abrir, quanto a janela espera as primeiras leituras do app da bandeja
/// antes de concluir que ele não está rodando.
const STARTUP_WAIT: Duration = Duration::from_secs(4);
/// Enquanto espera, confere mais vezes, para a prévia aparecer logo.
const STARTUP_SYNC: Duration = Duration::from_millis(200);
/// Lado da miniatura de um fundo, na aba de fundos.
const THUMB: f32 = 104.0;
/// Lado da miniatura na página inicial.
const SMALL_THUMB: f32 = 56.0;
/// Maior nome de sensor que cabe bem nos 240 pixels do display.
const MAX_LABEL: usize = 14;
/// Tamanho do nome ao desmarcar "Proporcional ao valor".
const DEFAULT_LABEL_SIZE: u32 = 18;
/// Quanto a janela espera a lista nova depois de pedir uma busca de sensores.
const SCAN_WAIT: Duration = Duration::from_secs(90);
/// Quanto esperar pelo resultado de uma gravação na memória do display.
const STORE_WAIT: Duration = Duration::from_secs(60);

/// Os layouts de cada modo: o nome no arquivo e o texto da lista.
const LAYOUTS: [(&str, &str, Mode); 11] = [
    ("compact", "Compacto: nome em cima do valor", Mode::Text),
    ("list", "Lista: nome e valor na mesma linha", Mode::Text),
    ("grid", "Grade de quatro", Mode::Text),
    ("large", "Grande (só o primeiro sensor)", Mode::Text),
    ("icon-rows", "Ícone ao lado do valor (até 6)", Mode::Icons),
    ("icon-stack", "Ícone em cima do valor (até 3)", Mode::Icons),
    ("icon-large", "Grande (só o primeiro sensor)", Mode::Icons),
    ("both-side", "Bloco: ícone grande, texto sobre o valor", Mode::Both),
    ("both-line", "Linha: ícone, texto e valor", Mode::Both),
    ("both-grid", "Grade de quatro", Mode::Both),
    ("both-large", "Grande (só o primeiro sensor)", Mode::Both),
];
/// As cores prontas do fundo de cor sólida, na página inicial.
const SOLID_COLORS: [[u8; 3]; 8] = [
    [0, 0, 0],
    [255, 255, 255],
    [185, 28, 28],
    [234, 88, 12],
    [22, 163, 74],
    [8, 145, 178],
    [37, 99, 235],
    [124, 58, 237],
];
const MODES: [(Mode, &str); 3] =
    [(Mode::Text, "Só texto"), (Mode::Icons, "Só ícones"), (Mode::Both, "Ícones + texto")];
/// Os ícones, com o nome mostrado na lista de cada sensor.
const ICONS: [(Icon, &str); 10] = [
    (Icon::Cpu, "Processador"),
    (Icon::Gpu, "Placa de vídeo"),
    (Icon::Ram, "Memória"),
    (Icon::Disk, "Disco"),
    (Icon::Fan, "Ventoinha"),
    (Icon::Pump, "Bomba"),
    (Icon::Board, "Placa-mãe"),
    (Icon::Temperature, "Termômetro"),
    (Icon::Power, "Energia"),
    (Icon::Gauge, "Mostrador"),
];
const BACKDROPS: [(&str, &str); 3] = [
    ("none", "Sem fundo (texto com contorno)"),
    ("light", "Cartão claro"),
    ("dark", "Cartão escuro"),
];
const ON_EXIT: [(&str, &str); 3] = [
    ("stored", "Mostrar o que está gravado no display"),
    ("factory", "Mostrar a animação de fábrica"),
    ("freeze", "Manter a última imagem parada"),
];
const FPS_LIMITS: [u32; 5] = [0, 30, 20, 15, 10];

const TITLE: &str = "Chione P3 Display by Commelo (não oficial) - Configurações";

/// Pinta a barra de título com as cores da janela.
///
/// Só o tema escuro do egui não basta: com o Windows em modo claro para
/// aplicativos, a barra clareia quando a janela perde o foco. Cor pedida
/// direto ao Windows vale nos dois casos (Windows 11; no 10 nada muda).
fn darken_title_bar() {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;

    /// A cor no formato do Windows: 0x00BBGGRR.
    fn colorref(color: egui::Color32) -> u32 {
        u32::from(color.r()) | u32::from(color.g()) << 8 | u32::from(color.b()) << 16
    }

    let title: Vec<u16> = TITLE.encode_utf16().chain(Some(0)).collect();
    let values = [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, 1u32),
        (DWMWA_CAPTION_COLOR, colorref(BACKGROUND)),
        (DWMWA_TEXT_COLOR, colorref(TEXT)),
    ];
    // SAFETY: o título termina em zero; cada valor tem 4 bytes e vale
    // durante a chamada. Janela não encontrada: nada é feito.
    unsafe {
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        if window.is_null() {
            return;
        }
        for (attribute, value) in values {
            DwmSetWindowAttribute(window, attribute as u32, std::ptr::from_ref(&value).cast(), 4);
        }
    }
}

fn main() -> eframe::Result {
    let Some(data_dir) = chione_config::data_dir() else {
        return Ok(());
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 820.0])
            .with_min_inner_size([940.0, 600.0])
            // O ícone da janela e da barra de tarefas, de `scripts/icone.py`.
            .with_icon(egui::IconData {
                rgba: include_bytes!("../../../assets/icone-64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |creation| {
            // A janela é sempre escura; sem isto, com o Windows em modo claro
            // para aplicativos, a barra de título ficaria branca.
            creation.egui_ctx.set_theme(egui::ThemePreference::Dark);
            darken_title_bar();
            apply_theme(&creation.egui_ctx);
            let mut settings = Settings::new(&data_dir);
            if let Some(tab) = start_tab() {
                settings.tab = tab;
            }
            Ok(Box::new(settings))
        }),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Home,
    Backgrounds,
    Sensors,
    Text,
    Lighting,
    About,
}

/// As abas, na ordem em que aparecem, com o nome usado em `--aba`.
const TABS: [(Tab, &str, &str); 6] = [
    (Tab::Home, "Início", "inicio"),
    (Tab::Backgrounds, "Fundos", "fundos"),
    (Tab::Sensors, "Sensores", "sensores"),
    (Tab::Text, "Texto", "texto"),
    (Tab::Lighting, "Iluminação", "iluminacao"),
    (Tab::About, "Sobre", "sobre"),
];

/// A aba pedida na linha de comando (`--aba sensores`), se houver.
fn start_tab() -> Option<Tab> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--aba" {
            let name = args.next()?;
            return TABS.iter().find(|(_, _, key)| *key == name).map(|(tab, _, _)| *tab);
        }
    }
    None
}

/// Cores da janela: escura, com o vermelho da marca nos destaques.
const BACKGROUND: egui::Color32 = egui::Color32::from_rgb(13, 13, 13);
const CARD: egui::Color32 = egui::Color32::from_rgb(24, 24, 26);
const FIELD: egui::Color32 = egui::Color32::from_rgb(38, 38, 42);
const FIELD_HOVER: egui::Color32 = egui::Color32::from_rgb(52, 52, 58);
/// Os campos que ficam dentro de um bloco, que já tem a cor de `FIELD`:
/// mais claros, para a caixa de marcar vazia e as listas não sumirem.
const BLOCK_FIELD: egui::Color32 = egui::Color32::from_rgb(58, 58, 65);
const BLOCK_FIELD_HOVER: egui::Color32 = egui::Color32::from_rgb(74, 74, 82);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(200, 30, 30);
const TEXT: egui::Color32 = egui::Color32::from_rgb(232, 232, 236);
const MUTED: egui::Color32 = egui::Color32::from_rgb(150, 150, 158);
/// O vermelho da marca clareado, para texto sobre fundo escuro.
const ACCENT_TEXT: egui::Color32 = egui::Color32::from_rgb(255, 90, 90);
/// Largura da coluna de nomes nos cartões, para os campos ficarem alinhados.
const LABEL_COLUMN: f32 = 170.0;

/// Aplica a fonte e as cores da janela.
fn apply_theme(ctx: &egui::Context) {
    // A mesma fonte desenhada no display; as do egui ficam de reserva para
    // os sinais que ela não tem.
    let mut fonts = egui::FontDefinitions::default();
    let outfit = include_bytes!("../../../assets/fonts/Outfit-Bold.ttf");
    fonts.font_data.insert("outfit".into(), std::sync::Arc::new(egui::FontData::from_static(outfit)));
    fonts.families.insert(egui::FontFamily::Name("titulo".into()), vec!["outfit".into()]);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.slider_width = 180.0;
        for (text_style, font) in style.text_styles.iter_mut() {
            font.size = match text_style {
                egui::TextStyle::Heading => 15.0,
                egui::TextStyle::Small => 11.5,
                _ => 14.0,
            };
            if *text_style == egui::TextStyle::Heading {
                font.family = egui::FontFamily::Name("titulo".into());
            }
        }

        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::dark();
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = CARD;
        visuals.extreme_bg_color = egui::Color32::from_rgb(8, 8, 8);
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = ACCENT;
        visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        visuals.hyperlink_color = ACCENT;
        let radius = egui::CornerRadius::same(6);
        let widgets = &mut visuals.widgets;
        for widget in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            widget.corner_radius = radius;
        }
        widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, FIELD);
        widgets.inactive.bg_fill = FIELD;
        widgets.inactive.weak_bg_fill = FIELD;
        widgets.inactive.bg_stroke = egui::Stroke::NONE;
        widgets.hovered.bg_fill = FIELD_HOVER;
        widgets.hovered.weak_bg_fill = FIELD_HOVER;
        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, MUTED);
        widgets.active.bg_fill = ACCENT;
        widgets.active.weak_bg_fill = ACCENT;
    });
}

/// Um bloco da janela: título e conteúdo sobre um cartão.
fn card(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(CARD).corner_radius(10).inner_margin(egui::Margin::same(18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(title_text(title, 15.0));
        ui.add_space(6.0);
        content(ui);
    });
    ui.add_space(10.0);
}

/// Texto na fonte da marca, usada nos títulos.
fn title_text(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(egui::FontId::new(size, egui::FontFamily::Name("titulo".into())))
}

/// Dentro de um bloco, clareia os campos para aparecerem sobre o fundo dele.
fn block_fields(ui: &mut egui::Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_fill = BLOCK_FIELD;
    widgets.inactive.weak_bg_fill = BLOCK_FIELD;
    widgets.hovered.bg_fill = BLOCK_FIELD_HOVER;
    widgets.hovered.weak_bg_fill = BLOCK_FIELD_HOVER;
}

/// A grade de "nome à esquerda, campo à direita" usada dentro dos cartões.
fn fields(ui: &mut egui::Ui, id: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).min_col_width(LABEL_COLUMN).spacing([16.0, 10.0]).show(ui, content);
}

/// Explicação curta, em texto apagado.
fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(MUTED).size(12.5));
}

/// Os grupos da aba de fundos, na ordem em que aparecem.
const GROUPS: [&str; 3] = ["Animados", "Vídeos", "Estáticos"];

/// Um arquivo da pasta de fundos, com a miniatura já carregada.
struct Thumb {
    path: PathBuf,
    name: String,
    /// Posição do grupo em `GROUPS`.
    group: usize,
    /// Fica vazio quando o arquivo não abre como imagem.
    texture: Option<egui::TextureHandle>,
}

/// Uma fonte instalada no Windows.
struct SystemFont {
    name: String,
    path: String,
}

/// Um sensor que pode ser escolhido, nativo ou avançado.
struct SensorRow {
    /// Identificador como vai na configuração.
    id: String,
    /// Nome da peça do PC; vazio nos sensores básicos.
    hardware: String,
    /// Nome completo, para a lista.
    name: String,
    /// Nome curto padrão, desenhado no display.
    label: String,
    kind: Kind,
    advanced: bool,
}

struct Settings {
    path: PathBuf,
    config: Config,
    /// O que está gravado no arquivo, para saber quando gravar de novo.
    saved: Config,
    file_time: Option<SystemTime>,
    last_sync: Instant,
    opened_at: Instant,
    /// Arquivo regravado a cada segundo, para o app da bandeja saber que a
    /// janela está aberta.
    window_path: PathBuf,
    /// Leituras reais deixadas pelo app da bandeja, quando ele está rodando.
    readings_path: PathBuf,
    live: Option<Vec<Reading>>,
    /// A lista de sensores guardada pelo app da bandeja e a data dela.
    catalog_path: PathBuf,
    catalog_time: Option<SystemTime>,
    /// Arquivo que pede uma busca de sensores ao app da bandeja.
    scan_path: PathBuf,
    /// Quando a busca em andamento foi pedida.
    scan_asked: Option<Instant>,
    scan_note: Option<String>,
    /// Pedido de gravação na memória do display e o resultado dele.
    store_path: PathBuf,
    store_result_path: PathBuf,
    /// O pedido para abrir com o Windows, o arquivo em que o app diz como
    /// está, e o que ele disse.
    autostart_path: PathBuf,
    autostart_state_path: PathBuf,
    autostart: bool,
    /// A anotação do app sobre o que está gravado no display, e o que ela diz.
    stored_path: PathBuf,
    stored: Option<PathBuf>,
    /// Verdadeiro enquanto a janela pergunta se é para gravar mesmo.
    store_confirm: bool,
    /// Quando a gravação em andamento foi pedida.
    store_asked: Option<Instant>,
    store_note: Option<String>,
    rows: Vec<SensorRow>,
    fonts: Vec<SystemFont>,
    backgrounds_dir: PathBuf,
    /// A data da pasta de fundos na última vez em que foi lida.
    backgrounds_time: Option<SystemTime>,
    /// Vazio até a aba de fundos ser aberta ou a pasta mudar.
    thumbs: Option<Vec<Thumb>>,
    tab: Tab,
    search: String,
    preview: Preview,
    error: Option<String>,
}

impl Settings {
    fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("config.toml");
        let (config, warning) = Config::load_or_default(&path);
        let catalog_path = data_dir.join("lhm-sensors.json");
        let catalog = lhm::load_catalog(&catalog_path).map(|catalog| catalog.sensors).unwrap_or_default();
        let window_path = data_dir.join(chione_config::WINDOW_FILE);
        let _ = std::fs::write(&window_path, b"aberta");
        Settings {
            file_time: modified(&path),
            preview: Preview::new(&config.source),
            saved: config.clone(),
            config,
            path,
            last_sync: Instant::now(),
            opened_at: Instant::now(),
            window_path,
            readings_path: data_dir.join(chione_config::READINGS_FILE),
            live: None,
            catalog_time: modified(&catalog_path),
            catalog_path,
            scan_path: data_dir.join(chione_config::SCAN_FILE),
            scan_asked: None,
            scan_note: None,
            store_path: data_dir.join(chione_config::STORE_FILE),
            store_result_path: data_dir.join(chione_config::STORE_RESULT_FILE),
            autostart_path: data_dir.join(chione_config::AUTOSTART_FILE),
            autostart: read_autostart(&data_dir.join(chione_config::AUTOSTART_STATE_FILE)),
            autostart_state_path: data_dir.join(chione_config::AUTOSTART_STATE_FILE),
            stored: read_stored(&data_dir.join(chione_config::STORED_FILE)),
            stored_path: data_dir.join(chione_config::STORED_FILE),
            store_confirm: false,
            store_asked: None,
            store_note: None,
            rows: sensor_rows(&catalog),
            fonts: system_fonts(),
            backgrounds_dir: data_dir.join(backgrounds::DIR),
            backgrounds_time: None,
            thumbs: None,
            tab: Tab::Home,
            search: String::new(),
            error: warning,
        }
    }

    /// Uma vez por segundo: avisa que a janela está aberta, pega as leituras
    /// e as mudanças feitas por fora, por exemplo pelo menu da bandeja.
    fn sync(&mut self) {
        let every = if self.waiting() { STARTUP_SYNC } else { SYNC_EVERY };
        if self.last_sync.elapsed() < every {
            return;
        }
        self.last_sync = Instant::now();
        // Precisa ter conteúdo: regravar um arquivo vazio não muda a data dele.
        let _ = std::fs::write(&self.window_path, b"aberta");
        self.live = read_live(&self.readings_path);
        // Enquanto um pedido espera o app, vale o que a janela pediu.
        if !self.autostart_path.exists() {
            self.autostart = read_autostart(&self.autostart_state_path);
        }

        // Arquivo novo ou apagado na pasta de fundos: refaz as miniaturas.
        let backgrounds_time = modified(&self.backgrounds_dir);
        if backgrounds_time != self.backgrounds_time {
            self.backgrounds_time = backgrounds_time;
            self.thumbs = None;
        }

        // Lista de sensores regravada: uma busca terminou.
        let catalog_time = modified(&self.catalog_path);
        if catalog_time != self.catalog_time {
            self.catalog_time = catalog_time;
            if let Some(catalog) = lhm::load_catalog(&self.catalog_path) {
                self.rows = sensor_rows(&catalog.sensors);
                if self.scan_asked.take().is_some() {
                    let found = self.rows.iter().filter(|row| row.advanced).count();
                    self.scan_note = Some(format!("Busca concluída: {found} sensores avançados."));
                }
            }
        }
        if self.scan_asked.is_some_and(|asked| asked.elapsed() > SCAN_WAIT) {
            self.scan_asked = None;
            let _ = std::fs::remove_file(&self.scan_path);
            self.scan_note = Some("A busca não respondeu. Veja se o app está rodando na bandeja.".to_string());
        }

        // Resultado da gravação na memória do display.
        if let Some(asked) = self.store_asked {
            if let Ok(result) = std::fs::read_to_string(&self.store_result_path) {
                let _ = std::fs::remove_file(&self.store_result_path);
                self.store_asked = None;
                self.stored = read_stored(&self.stored_path);
                self.store_note = Some(if result.trim() == chione_config::STORE_OK {
                    "Gravado. É o que o display mostra com o app fechado.".to_string()
                } else {
                    format!("Não foi gravado: {}", result.trim())
                });
            } else if asked.elapsed() > STORE_WAIT {
                self.store_asked = None;
                let _ = std::fs::remove_file(&self.store_path);
                self.store_note =
                    Some("A gravação não respondeu. Veja se o app está rodando na bandeja.".to_string());
            }
        }

        let time = modified(&self.path);
        if time == self.file_time {
            return;
        }
        self.file_time = time;
        if let Ok(config) = Config::load(&self.path) {
            self.config = config.clone();
            self.saved = config;
        }
    }

    /// Logo depois de abrir, enquanto as primeiras leituras não chegam.
    fn waiting(&self) -> bool {
        self.live.is_none() && self.opened_at.elapsed() < STARTUP_WAIT
    }

    /// Grava o arquivo se algo mudou na janela.
    fn save_if_changed(&mut self) {
        if self.config == self.saved {
            return;
        }
        match self.config.save(&self.path) {
            Ok(()) => {
                self.saved = self.config.clone();
                self.file_time = modified(&self.path);
                self.error = None;
            }
            Err(err) => self.error = Some(format!("A configuração não foi salva: {err}")),
        }
    }

    /// As linhas de sensores da prévia: as leituras reais ou, sem o app da
    /// bandeja, valores de exemplo. Só entram os sensores que cabem no layout.
    fn preview_overlay(&self) -> Overlay {
        let overlay = &self.config.overlay;
        let shown = overlay.shown_sensors().iter();
        let readings: Vec<Reading> = match (overlay.enabled, &self.live) {
            (false, _) => Vec::new(),
            (true, Some(live)) => {
                shown.filter_map(|id| live.iter().find(|reading| reading.id == *id).cloned()).collect()
            }
            // Melhor nada do que um valor de exemplo que some em seguida.
            (true, None) if self.waiting() => Vec::new(),
            (true, None) => shown.filter_map(|id| self.sample_reading(id)).collect(),
        };
        let lines = readings.iter().map(|reading| lines::line(overlay, reading)).collect();
        lines::overlay(overlay, lines)
    }

    fn sample_reading(&self, id: &str) -> Option<Reading> {
        let row = self.rows.iter().find(|row| row.id == id)?;
        let value = match row.kind {
            Kind::Percent => 37.0,
            Kind::Temperature => 52.0,
            Kind::Fan => 1200.0,
            Kind::Power => 85.0,
            Kind::Other => 1.0,
        };
        Some(Reading {
            id: id.to_string(),
            label: row.label.clone(),
            text: lhm::format_value(row.kind, value),
            value,
            kind: row.kind,
        })
    }

    /// A página inicial: o que mais se mexe e aparece na prévia, em um lugar
    /// só. Os ajustes finos ficam nas outras abas.
    fn home_tab(&mut self, ui: &mut egui::Ui) {
        // Para onde um botão de atalho manda.
        let mut go = None;

        card(ui, "Fundo", |ui| {
            self.home_backgrounds(ui);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                self.store_controls(ui, true);
            });
            if ui.button("Importar e mais...").clicked() {
                go = Some(Tab::Backgrounds);
            }
        });

        let display = &mut self.config.display;
        card(ui, "Display", |ui| display_fields(ui, display));

        card(ui, "Sensores na tela", |ui| {
            let overlay = &mut self.config.overlay;
            fields(ui, "home-overlay", |ui| {
                layout_rows(ui, "home-layout", overlay);
            });
            letters(ui, "home-letters", overlay, None);
            ui.add_space(4.0);
            chosen_sensors(ui, overlay, &self.rows, self.live.as_deref(), None);
            ui.horizontal(|ui| {
                if ui.button("Escolher sensores...").clicked() {
                    go = Some(Tab::Sensors);
                }
                if ui.button("Fontes e mais opções de texto...").clicked() {
                    go = Some(Tab::Text);
                }
            });
        });

        let lighting = &self.config.lighting;
        card(ui, "Iluminação", |ui| {
            ui.horizontal(|ui| {
                ui.label(light_summary(lighting));
                if ui.button("Abrir a iluminação...").clicked() {
                    go = Some(Tab::Lighting);
                }
            });
        });

        if let Some(tab) = go {
            self.tab = tab;
        }
    }

    /// As miniaturas da página inicial, separadas nos mesmos grupos da aba
    /// de fundos.
    fn home_backgrounds(&mut self, ui: &mut egui::Ui) {
        if self.thumbs.is_none() {
            self.thumbs = Some(load_thumbs(ui.ctx(), &self.backgrounds_dir));
        }
        let thumbs = self.thumbs.as_deref().unwrap_or_default();
        let source = &mut self.config.source;
        let stored = self.stored.as_deref();
        // Um tipo de cada vez. Abre no tipo do fundo em uso; quem clicar em
        // outro tipo fica nele até trocar de fundo. Depois dos tipos de
        // arquivo vem a cor sólida.
        const SOLID: usize = GROUPS.len();
        let filled =
            |group: usize| group == SOLID || thumbs.iter().any(|thumb| thumb.group == group && thumb.texture.is_some());
        let (current, solid) = match &*source {
            SourceConfig::File { path } => (Some(path.clone()), None),
            SourceConfig::Solid { rgb } => (None, Some(*rgb)),
        };
        let in_use = match solid {
            Some(_) => Some(SOLID),
            None => thumbs.iter().find(|thumb| Some(&thumb.path) == current.as_ref()).map(|thumb| thumb.group),
        };
        let memory = egui::Id::unique("home-background-group");
        let picked: Option<(Option<PathBuf>, usize)> = ui.data(|data| data.get_temp(memory));
        let picked = picked.filter(|(at, group)| *at == current && filled(*group)).map(|(_, group)| group);
        let mut shown = picked.or(in_use).or_else(|| (0..=SOLID).find(|group| filled(*group))).unwrap_or(SOLID);
        ui.horizontal(|ui| {
            for (group, title) in GROUPS.into_iter().chain(["Cor sólida"]).enumerate() {
                if filled(group) && ui.selectable_label(shown == group, title).clicked() {
                    shown = group;
                    ui.data_mut(|data| data.insert_temp(memory, (current.clone(), group)));
                }
            }
        });
        if shown == SOLID {
            ui.horizontal(|ui| {
                for rgb in SOLID_COLORS {
                    let color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    if swatch(ui, color, solid == Some(rgb)).clicked() {
                        *source = SourceConfig::Solid { rgb };
                    }
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Outra").color(MUTED));
                let mut rgb = solid.unwrap_or([0, 0, 0]);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    *source = SourceConfig::Solid { rgb };
                }
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for thumb in thumbs.iter().filter(|thumb| thumb.group == shown) {
                let Some(texture) = &thumb.texture else { continue };
                let selected = current.as_ref() == Some(&thumb.path);
                let image = egui::Image::from_texture(texture)
                    .fit_to_exact_size(egui::vec2(SMALL_THUMB, SMALL_THUMB))
                    .corner_radius(SMALL_THUMB / 2.0);
                let button = ui.add(egui::Button::image(image).selected(selected));
                let in_memory = stored == Some(thumb.path.as_path());
                if in_memory {
                    stored_badge(ui, button.rect);
                }
                let hover =
                    if in_memory { format!("{} ({STORED_HINT})", thumb.name) } else { thumb.name.to_string() };
                if button.on_hover_text(hover).clicked() {
                    *source = SourceConfig::File { path: thumb.path.clone() };
                }
            }
        });
    }

    fn text_tab(&mut self, ui: &mut egui::Ui) {
        let overlay = &mut self.config.overlay;
        let fonts = &self.fonts;
        hint(ui, "Vale para todos os sensores. A cor do valor e os alertas são de cada sensor, na aba \"Sensores\".");
        card(ui, "Na tela", |ui| {
            fields(ui, "overlay", |ui| {
                layout_rows(ui, "layout", overlay);

                ui.label("Atrás do texto");
                choice(ui, "backdrop", &mut overlay.backdrop, &BACKDROPS);
                ui.end_row();
            });
        });
        card(ui, "Letras", |ui| letters(ui, "letters", overlay, Some(fonts)));
    }

    fn sensors_tab(&mut self, ui: &mut egui::Ui) {
        card(ui, "Na tela, nesta ordem", |ui| {
            let overlay = &mut self.config.overlay;
            chosen_sensors(ui, overlay, &self.rows, self.live.as_deref(), Some(&self.fonts));
        });

        let overlay = &mut self.config.overlay;
        card(ui, "Adicionar sensores", |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Buscar pelo nome").desired_width(240.0));
                if ui.button("Limpar").clicked() {
                    self.search.clear();
                }
            });

            let search = self.search.to_lowercase();
            let mut hardware: Vec<&str> = Vec::new();
            for row in &self.rows {
                if !hardware.contains(&row.hardware.as_str()) {
                    hardware.push(&row.hardware);
                }
            }
            for group in hardware {
                let rows: Vec<&SensorRow> = self
                    .rows
                    .iter()
                    .filter(|row| row.hardware == group)
                    .filter(|row| search.is_empty() || row_title(row).to_lowercase().contains(&search))
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                let title = if group.is_empty() { "Básicos (sem administrador)" } else { group };
                egui::CollapsingHeader::new(format!("{title} ({})", rows.len()))
                    .id_salt(group)
                    // Com busca, tudo aberto; sem busca, só os básicos.
                    .open(if search.is_empty() { None } else { Some(true) })
                    .default_open(group.is_empty())
                    .show(ui, |ui| {
                        egui::Grid::new(("rows", group)).num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                            for row in rows {
                                sensor_row(ui, row, overlay);
                                ui.end_row();
                            }
                        });
                    });
            }
            ui.horizontal(|ui| {
                let marked = overlay.menu_sensors.as_ref().map_or(0, Vec::len);
                hint(ui, &format!("\"Adicionar\" põe o sensor no display. \"No menu\" só o lista no menu da bandeja. No menu: {marked}."));
                if marked > 0 && ui.small_button("Tirar todos do menu").clicked() {
                    overlay.menu_sensors = None;
                }
            });
        });

        card(ui, "Procurar sensores no PC", |ui| {
            ui.horizontal(|ui| {
                // Quem faz a busca é o app da bandeja; sem ele, não há a quem pedir.
                let ready = self.live.is_some() && self.scan_asked.is_none();
                let button = ui
                    .add_enabled(ready, egui::Button::new("Procurar agora"))
                    .on_disabled_hover_text("O app precisa estar rodando na bandeja.");
                if button.clicked() {
                    match std::fs::write(&self.scan_path, b"buscar") {
                        Ok(()) => {
                            self.scan_asked = Some(Instant::now());
                            self.scan_note = None;
                        }
                        Err(err) => self.scan_note = Some(format!("O pedido de busca falhou: {err}")),
                    }
                }
                ui.checkbox(&mut overlay.scan_extras, "Incluir fonte, nobreak e controladoras");
            });
            if self.scan_asked.is_some() {
                hint(ui, "Procurando sensores...");
            } else if let Some(note) = &self.scan_note {
                hint(ui, note.as_str());
            } else if !self.rows.iter().any(|row| row.advanced) {
                hint(ui, "Os sensores avançados aparecem depois de uma busca. Temperaturas pedem o app como administrador.");
            } else {
                hint(ui, "Use depois de trocar uma peça do PC ou se um sensor não aparecer na lista.");
            }
        });
    }
}

/// As duas linhas de escolha do layout: primeiro o estilo (texto, ícone ou
/// os dois), depois o layout, entre os daquele estilo.
fn layout_rows(ui: &mut egui::Ui, id: &str, overlay: &mut OverlayConfig) {
    let current = Layout::from_name(&overlay.layout).unwrap_or_default().mode();
    ui.label("Estilo");
    ui.horizontal(|ui| {
        for (mode, label) in MODES {
            if ui.selectable_label(current == mode, label).clicked() && current != mode {
                // Cada modo começa no primeiro layout dele.
                if let Some((name, _, _)) = LAYOUTS.iter().find(|(_, _, of)| *of == mode) {
                    overlay.layout = name.to_string();
                }
            }
        }
    });
    ui.end_row();

    ui.label("Layout");
    let options: Vec<(&str, &str)> =
        LAYOUTS.iter().filter(|(_, _, of)| *of == current).map(|(name, label, _)| (*name, *label)).collect();
    choice(ui, id, &mut overlay.layout, &options);
    ui.end_row();
}

/// Muda a aparência própria de um sensor; igual ao padrão, nada fica guardado.
fn edit_style(overlay: &mut OverlayConfig, id: &str, change: impl FnOnce(&mut SensorStyle)) {
    let mut style = overlay.styles.get(id).cloned().unwrap_or_default();
    change(&mut style);
    if style == SensorStyle::default() {
        overlay.styles.remove(id);
    } else {
        overlay.styles.insert(id.to_string(), style);
    }
}

/// As letras do overlay, em dois blocos: o valor e o que vai ao lado dele
/// (texto, ícone ou os dois, conforme o estilo). Cada bloco leva um exemplo
/// com a parte de que trata acesa. Com `fonts`, também a escolha da fonte.
fn letters(ui: &mut egui::Ui, id: &str, overlay: &mut OverlayConfig, fonts: Option<&[SystemFont]>) {
    let mode = Layout::from_name(&overlay.layout).unwrap_or_default().mode();
    // No exemplo, o valor usa a cor do primeiro sensor da lista.
    let first = overlay.sensors.first().and_then(|id| overlay.styles.get(id)).and_then(|style| style.color);
    let value_color = first.unwrap_or(overlay.color);
    let label_color = overlay.label_color;
    // Sem a escolha de fonte é a página inicial, que mostra a versão enxuta:
    // uma linha para o valor e outra para o que vai ao lado, cada uma com
    // um exemplo pequeno.
    if fonts.is_none() {
        let side = match mode {
            Mode::Text => "Texto",
            Mode::Icons => "Ícone",
            Mode::Both => "Ícone e texto",
        };
        egui::Grid::new(id).num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label(title_text("Valor", 14.0));
            ui.horizontal(|ui| {
                ui.label("Tamanho");
                ui.add(egui::DragValue::new(&mut overlay.font_size).range(12..=64).suffix(" px"));
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Cor: em cada sensor").color(MUTED));
            });
            ui.end_row();

            ui.label(title_text(side, 14.0));
            ui.horizontal(|ui| {
                if mode != Mode::Icons {
                    ui.label("Tamanho");
                    // Zero no arquivo quer dizer proporcional ao valor.
                    let mut auto = overlay.label_size == 0;
                    if ui.checkbox(&mut auto, "Automático").changed() {
                        overlay.label_size = if auto { 0 } else { DEFAULT_LABEL_SIZE };
                    }
                    if !auto {
                        let range = MIN_LABEL_SIZE..=MAX_LABEL_SIZE;
                        ui.add(egui::DragValue::new(&mut overlay.label_size).range(range).suffix(" px"));
                    }
                    ui.add_space(8.0);
                }
                ui.label("Cor");
                ui.color_edit_button_srgb(&mut overlay.label_color);
            });
            ui.end_row();
        });
        return;
    }
    let block = |ui: &mut egui::Ui, title: &str, about: &str, lit_value: bool, rows: &mut dyn FnMut(&mut egui::Ui)| {
        egui::Frame::new().fill(FIELD).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            block_fields(ui);
            // Desconta a margem do bloco, para os dois caberem lado a lado.
            ui.set_width(ui.available_width() - 26.0);
            ui.label(title_text(title, 14.0));
            hint(ui, about);
            letters_sample(ui, mode, lit_value, value_color, label_color);
            ui.add_space(2.0);
            egui::Grid::new((id, title.len(), lit_value)).num_columns(2).spacing([12.0, 8.0]).show(ui, rows);
        });
    };
    let (side_title, side_about) = match mode {
        Mode::Text => ("Texto do sensor", "O nome ao lado do valor."),
        Mode::Icons => ("Ícone do sensor", "O desenho da peça ao lado do valor."),
        Mode::Both => ("Ícone e texto do sensor", "O desenho da peça e a medida."),
    };
    ui.columns(2, |columns| {
        block(&mut columns[0], "Valor", "O número lido do sensor.", true, &mut |ui| {
            if let Some(fonts) = fonts {
                ui.label("Fonte");
                font_choice(ui, "font", &mut overlay.font, fonts, "Outfit (a do app)", 140.0);
                ui.end_row();
            }
            ui.label("Tamanho");
            ui.add(egui::DragValue::new(&mut overlay.font_size).range(12..=64).suffix(" px"));
            ui.end_row();

            // A cor do valor e os alertas são de cada sensor.
            ui.label("Cor");
            ui.label(egui::RichText::new("De cada sensor, na lista").color(MUTED));
            ui.end_row();
        });
        block(&mut columns[1], side_title, side_about, false, &mut |ui| {
            if mode != Mode::Icons {
                if let Some(fonts) = fonts {
                    ui.label("Fonte");
                    font_choice(ui, "label_font", &mut overlay.label_font, fonts, "A mesma do valor", 140.0);
                    ui.end_row();
                }
                ui.label("Tamanho");
                ui.horizontal(|ui| {
                    // Zero no arquivo quer dizer proporcional ao valor.
                    let mut auto = overlay.label_size == 0;
                    if ui.checkbox(&mut auto, "Automático").changed() {
                        overlay.label_size = if auto { 0 } else { DEFAULT_LABEL_SIZE };
                    }
                    if !auto {
                        let range = MIN_LABEL_SIZE..=MAX_LABEL_SIZE;
                        ui.add(egui::DragValue::new(&mut overlay.label_size).range(range).suffix(" px"));
                    }
                });
                ui.end_row();
            }
            ui.label("Cor");
            ui.color_edit_button_srgb(&mut overlay.label_color);
            ui.end_row();
        });
    });
    hint(
        ui,
        match mode {
            Mode::Text => "A cor do texto é a mesma para todos os sensores.",
            Mode::Icons => "A cor do ícone é a mesma para todos os sensores; o tamanho dele acompanha o do valor.",
            Mode::Both => "A cor vale para o ícone e para o texto, em todos os sensores.",
        },
    );
}

/// O exemplo de um bloco de letras: um sensor de mentira no estilo em uso,
/// nas cores escolhidas, com um traço vermelho embaixo da parte de que o
/// bloco trata.
fn letters_sample(ui: &mut egui::Ui, mode: Mode, lit_value: bool, value_color: [u8; 3], label_color: [u8; 3]) {
    let rgb = |color: [u8; 3]| egui::Color32::from_rgb(color[0], color[1], color[2]);
    let (value, side) = (rgb(value_color), rgb(label_color));
    let font = egui::FontId::new(19.0, egui::FontFamily::Name("titulo".into()));
    // Só o espaço do que vai ser escrito: sem ícone ou sem texto, fica menor.
    let width = 96.0 + if mode != Mode::Text { 28.0 } else { 0.0 } + if mode != Mode::Icons { 64.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 38.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 19.0, egui::Color32::BLACK);
    let middle = rect.center().y;
    let start = rect.left() + 16.0;
    let mut x = start;
    // Onde termina o que vai ao lado do valor (ícone, texto ou os dois).
    let mut side_end = start;
    if mode != Mode::Text {
        // Um chip desenhado com traços: corpo, miolo e os pinos dos quatro lados.
        let size = 20.0;
        let chip = egui::Rect::from_center_size(egui::pos2(x + size / 2.0, middle), egui::vec2(size, size));
        let stroke = egui::Stroke::new(1.8, side);
        let pin = 3.0;
        painter.rect_stroke(chip.shrink(pin), 2.0, stroke, egui::StrokeKind::Middle);
        painter.rect_filled(chip.shrink(7.5), 0.0, side);
        for step in [-4.0, 0.0, 4.0] {
            let (cx, cy) = (chip.center().x + step, chip.center().y + step);
            painter.line_segment([egui::pos2(cx, chip.top()), egui::pos2(cx, chip.top() + pin)], stroke);
            painter.line_segment([egui::pos2(cx, chip.bottom() - pin), egui::pos2(cx, chip.bottom())], stroke);
            painter.line_segment([egui::pos2(chip.left(), cy), egui::pos2(chip.left() + pin, cy)], stroke);
            painter.line_segment([egui::pos2(chip.right() - pin, cy), egui::pos2(chip.right(), cy)], stroke);
        }
        side_end = chip.right();
        x += 28.0;
    }
    if mode != Mode::Icons {
        let word = if mode == Mode::Both { "TEMP" } else { "CPU" };
        let drawn = painter.text(egui::pos2(x, middle), egui::Align2::LEFT_CENTER, word, font.clone(), side);
        side_end = drawn.right();
        x = drawn.right() + 8.0;
    }
    let drawn = painter.text(egui::pos2(x, middle), egui::Align2::LEFT_CENTER, "52°C", font, value);
    let (from, to) = if lit_value { (drawn.left(), drawn.right()) } else { (start, side_end) };
    let mark = egui::Rect::from_min_max(egui::pos2(from, rect.bottom() - 7.0), egui::pos2(to, rect.bottom() - 5.0));
    painter.rect_filled(mark, 1.0, ACCENT);
}

/// O sensor em miniatura, como sai no display: ícone, texto e valor nas
/// cores de agora (a de alerta inclusive) e na proporção de tamanho
/// escolhida. Fica na linha do sensor, onde a cor dele é mudada.
fn sensor_sample(ui: &mut egui::Ui, overlay: &OverlayConfig, reading: &Reading) {
    const HEIGHT: f32 = 26.0;
    const ICON: f32 = 16.0;
    const GAP: f32 = 6.0;
    const PAD: f32 = 11.0;
    let line = lines::line(overlay, reading);
    let mode = Layout::from_name(&overlay.layout).unwrap_or_default().mode();
    let rgb = |color: [u8; 3]| egui::Color32::from_rgb(color[0], color[1], color[2]);
    let side = rgb(line.style.label_color.unwrap_or(overlay.label_color));
    // Os tamanhos são os do display, reduzidos para caber na linha.
    let value_size = (line.style.font_size.unwrap_or(overlay.font_size) as f32 * 0.4).clamp(11.0, 19.0);
    let chosen = line.style.label_size.unwrap_or(overlay.label_size);
    let label_size = if chosen == 0 { value_size * 0.7 } else { (chosen as f32 * 0.4).clamp(8.0, 19.0) };
    let family = egui::FontFamily::Name("titulo".into());
    let painter = ui.painter();
    let value = painter.layout_no_wrap(line.text.clone(), egui::FontId::new(value_size, family.clone()), rgb(line.color));
    let label = (mode != Mode::Icons && !line.label.is_empty())
        .then(|| painter.layout_no_wrap(line.label.clone(), egui::FontId::new(label_size, family), side));
    let icon = line.icon.filter(|_| mode != Mode::Text);
    let width = PAD * 2.0
        + value.size().x
        + label.as_ref().map_or(0.0, |label| label.size().x + GAP)
        + icon.map_or(0.0, |_| ICON + GAP);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, HEIGHT / 2.0, egui::Color32::BLACK);
    let middle = rect.center().y;
    let mut x = rect.left() + PAD;
    if let Some(icon) = icon {
        let place = egui::Rect::from_center_size(egui::pos2(x + ICON / 2.0, middle), egui::vec2(ICON, ICON));
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(icon_texture(ui.ctx(), icon).id(), place, whole, side);
        x += ICON + GAP;
    }
    if let Some(label) = label {
        let size = label.size();
        painter.galley(egui::pos2(x, middle - size.y / 2.0), label, side);
        x += size.x + GAP;
    }
    let size = value.size();
    painter.galley(egui::pos2(x, middle - size.y / 2.0), value, rgb(line.color));
}

/// O desenho de um ícone de sensor, em branco, para ser pintado na cor que
/// for. É feito uma vez e guardado.
fn icon_texture(ctx: &egui::Context, icon: Icon) -> egui::TextureHandle {
    const SIZE: usize = 48;
    let id = egui::Id::unique(("icone-sensor", icon.name()));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let rgba: Vec<u8> = icon.mask(SIZE).into_iter().flat_map(|ink| [255, 255, 255, ink]).collect();
    let image = egui::ColorImage::from_rgba_unmultiplied([SIZE, SIZE], &rgba);
    let texture = ctx.load_texture(format!("icone-{}", icon.name()), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

/// Os sinais dos botões pequenos, desenhados à mão: as fontes da janela não
/// têm setas.
#[derive(Clone, Copy)]
enum Glyph {
    Up,
    Down,
    Remove,
    Save,
}

/// Se o app disse que abre junto com o Windows.
fn read_autostart(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.trim() == "1")
}

/// O fundo que o app anotou como gravado na memória do display.
fn read_stored(path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(PathBuf::from(text.trim())).filter(|path| !path.as_os_str().is_empty())
}

/// Marca uma miniatura como o fundo gravado na memória do display: um
/// disco branco no canto, com a seta de gravar.
fn stored_badge(ui: &egui::Ui, thumb: egui::Rect) {
    let center = thumb.right_bottom() - egui::vec2(11.0, 11.0);
    let painter = ui.painter();
    painter.circle_filled(center, 9.0, egui::Color32::WHITE);
    painter.circle_stroke(center, 9.0, egui::Stroke::new(1.5, BACKGROUND));
    let stroke = egui::Stroke::new(1.8, BACKGROUND);
    painter.line_segment([center - egui::vec2(0.0, 4.5), center + egui::vec2(0.0, 2.0)], stroke);
    painter.line_segment([center + egui::vec2(-3.0, -1.0), center + egui::vec2(0.0, 2.0)], stroke);
    painter.line_segment([center + egui::vec2(3.0, -1.0), center + egui::vec2(0.0, 2.0)], stroke);
    painter.line_segment([center + egui::vec2(-3.5, 5.0), center + egui::vec2(3.5, 5.0)], stroke);
}

/// O texto de quem está gravado, para as dicas e para a linha de gravação.
const STORED_HINT: &str = "gravado na memória do display";

/// Um botão pequeno só com um sinal; o texto aparece ao parar o mouse.
fn icon_button(ui: &mut egui::Ui, glyph: Glyph, enabled: bool, hover: &str) -> bool {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), sense);
    let lit = enabled && response.hovered();
    if lit {
        ui.painter().rect_filled(rect, 6, FIELD_HOVER);
    }
    let color = if !enabled {
        FIELD_HOVER
    } else if lit {
        TEXT
    } else {
        MUTED
    };
    let stroke = egui::Stroke::new(1.8, color);
    let at = |x: f32, y: f32| rect.center() + egui::vec2(x, y);
    let painter = ui.painter();
    match glyph {
        Glyph::Up => {
            painter.line(vec![at(-5.0, 3.0), at(0.0, -3.0), at(5.0, 3.0)], stroke);
        }
        Glyph::Down => {
            painter.line(vec![at(-5.0, -3.0), at(0.0, 3.0), at(5.0, -3.0)], stroke);
        }
        Glyph::Remove => {
            painter.line_segment([at(-4.0, -4.0), at(4.0, 4.0)], stroke);
            painter.line_segment([at(-4.0, 4.0), at(4.0, -4.0)], stroke);
        }
        Glyph::Save => {
            // Uma seta descendo para dentro de uma bandeja.
            painter.line_segment([at(0.0, -7.0), at(0.0, 2.0)], stroke);
            painter.line(vec![at(-4.0, -2.0), at(0.0, 2.0), at(4.0, -2.0)], stroke);
            painter.line(vec![at(-7.0, 3.0), at(-7.0, 7.0), at(7.0, 7.0), at(7.0, 3.0)], stroke);
        }
    }
    response.on_hover_text(hover).clicked() && enabled
}

/// A linha de cor de um sensor escolhido: a cor normal e, com o alerta
/// ligado, o valor e a cor de atenção e de crítico. Enquanto está igual
/// aos valores de partida do tipo dele, nada fica guardado.
fn alert_line(ui: &mut egui::Ui, id: &str, kind: Option<Kind>, overlay: &mut OverlayConfig, general: &General) {
    let has_general = match kind {
        Some(Kind::Percent) => general.percent.is_some(),
        Some(Kind::Temperature) => general.temperature.is_some(),
        _ => false,
    };
    let inherited = Ranges { enabled: general.alerts && has_general, ..starting_ranges(kind, general) };
    let before = overlay.styles.get(id).cloned().unwrap_or_default();
    let mut color = before.color.unwrap_or(general.color);
    let mut ranges = before.ranges.unwrap_or(inherited);
    let unit = match kind {
        Some(Kind::Percent) => " %",
        Some(Kind::Temperature) => " °C",
        Some(Kind::Fan) => " RPM",
        Some(Kind::Power) => " W",
        _ => "",
    };
    let muted = |text: &str| egui::RichText::new(text).color(MUTED);
    {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(muted("Cor"));
            ui.color_edit_button_srgb(&mut color);
            ui.add_space(8.0);
            ui.checkbox(&mut ranges.enabled, "Alerta");
            if ranges.enabled {
                // Na ventoinha o problema é o valor baixo.
                let word = if ranges.inverted { "até" } else { "de" };
                ui.label(muted(&format!("atenção {word}")));
                ui.add(egui::DragValue::new(&mut ranges.warn).speed(1.0).suffix(unit));
                ui.color_edit_button_srgb(&mut ranges.warn_color);
                ui.add_space(4.0);
                ui.label(muted(&format!("crítico {word}")));
                ui.add(egui::DragValue::new(&mut ranges.critical).speed(1.0).suffix(unit));
                ui.color_edit_button_srgb(&mut ranges.critical_color);
            }
        });
    }
    let mut style = before.clone();
    style.color = (color != general.color).then_some(color);
    style.ranges = (ranges != inherited).then_some(ranges);
    if style != before {
        if style == SensorStyle::default() {
            overlay.styles.remove(id);
        } else {
            overlay.styles.insert(id.to_string(), style);
        }
    }
}

impl Settings {
    /// O que vale para o aparelho inteiro, sempre à mão embaixo da prévia:
    /// brilho, rotação, mostrar os sensores e abrir com o Windows.
    fn device_controls(&mut self, ui: &mut egui::Ui) {
        let display = &mut self.config.display;
        egui::Grid::new("device").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
            ui.label("Brilho");
            // O arquivo guarda de 0 a 7; para quem usa, vai de 1 a 8.
            let mut level = display.brightness + 1;
            ui.add(egui::Slider::new(&mut level, 1..=8));
            display.brightness = level - 1;
            ui.end_row();

            ui.label("Rotação").on_hover_text("A prévia mostra a imagem em pé, sem a rotação.");
            ui.horizontal(|ui| {
                for degrees in [0u16, 90, 180, 270] {
                    ui.selectable_value(&mut display.rotation, degrees, format!("{degrees}°"));
                }
            });
            ui.end_row();
        });
        ui.add_space(2.0);
        ui.checkbox(&mut self.config.overlay.enabled, "Mostrar os sensores");
        // Quem liga e desliga é o app da bandeja; a janela só pede.
        let mut autostart = self.autostart;
        if ui.add_enabled(self.live.is_some(), egui::Checkbox::new(&mut autostart, "Iniciar com o Windows")).changed() {
            let asked = if autostart { "1" } else { "0" };
            if std::fs::write(&self.autostart_path, asked).is_ok() {
                self.autostart = autostart;
            }
        }
    }
}

/// Quadros por segundo e o que fazer ao fechar; brilho e rotação ficam
/// embaixo da prévia.
fn display_fields(ui: &mut egui::Ui, display: &mut chione_config::DisplayConfig) {
    fields(ui, "display", |ui| {
        ui.label("Quadros por segundo");
        egui::ComboBox::from_id_salt("fps").width(280.0).selected_text(fps_label(display.max_fps)).show_ui(ui, |ui| {
            for fps in FPS_LIMITS {
                ui.selectable_value(&mut display.max_fps, fps, fps_label(fps));
            }
        });
        ui.end_row();

        ui.label("Ao fechar o app");
        choice(ui, "exit", &mut display.on_exit, &ON_EXIT);
        ui.end_row();
    });
}

/// Os sensores escolhidos, na ordem em que vão para a tela, com os botões
/// de ordem e a linha de cor e alerta. Com `fonts`, cada um ganha também o
/// nome na tela e a aparência própria; sem, a lista sai resumida (página
/// inicial).
fn chosen_sensors(
    ui: &mut egui::Ui,
    overlay: &mut OverlayConfig,
    rows: &[SensorRow],
    live: Option<&[Reading]>,
    fonts: Option<&[SystemFont]>,
) {
    if overlay.sensors.is_empty() {
        hint(ui, "Nenhum sensor escolhido ainda.");
        return;
    }
    let capacity = overlay.capacity();
    let general = General {
        font: overlay.font.clone(),
        font_size: overlay.font_size,
        color: overlay.color,
        label_font: overlay.label_font.clone(),
        label_size: overlay.label_size,
        label_color: overlay.label_color,
        warn_color: overlay.warn_color,
        critical_color: overlay.critical_color,
        percent: lines::limits(overlay, Kind::Percent),
        temperature: lines::limits(overlay, Kind::Temperature),
        alerts: overlay.color_by_value,
    };
    // Mover ou tirar muda a lista, então a ação é aplicada depois do laço.
    let mut action = None;
    let count = overlay.sensors.len();
    if count > 1 && ui.small_button("Usar a cor do 1º em todos").on_hover_text("Copia só a cor do valor; os alertas de cada sensor ficam como estão").clicked() {
        let first = overlay.styles.get(&overlay.sensors[0]).and_then(|style| style.color).unwrap_or(general.color);
        for id in overlay.sensors.clone() {
            edit_style(overlay, &id, |style| style.color = (first != general.color).then_some(first));
        }
    }
    for (index, id) in overlay.sensors.clone().iter().enumerate() {
        let row = rows.iter().find(|row| row.id == *id);
        let hidden = index >= capacity;
        egui::Frame::new().fill(FIELD).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            block_fields(ui);
            ui.set_width(ui.available_width());
            // Os botões são postos primeiro, à direita; o nome fica com o
            // espaço que sobrar e é cortado se não couber.
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icon_button(ui, Glyph::Remove, true, "Tirar da tela") {
                        action = Some((index, 0));
                    }
                    if icon_button(ui, Glyph::Down, index + 1 < count, "Descer") {
                        action = Some((index, 1));
                    }
                    if icon_button(ui, Glyph::Up, index > 0, "Subir") {
                        action = Some((index, -1));
                    }
                    ui.add_space(6.0);
                    if let Some(reading) = live.and_then(|live| live.iter().find(|reading| reading.id == *id)) {
                        sensor_sample(ui, overlay, reading);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let position = if hidden { "–".to_string() } else { (index + 1).to_string() };
                        ui.label(title_text(&position, 15.0).color(if hidden { MUTED } else { ACCENT_TEXT }));
                        ui.add_space(6.0);
                        let name = match row {
                            Some(row) => row_title(row),
                            None => format!("{id} (não encontrado neste PC)"),
                        };
                        let color = if hidden || row.is_none() { MUTED } else { TEXT };
                        ui.add(egui::Label::new(egui::RichText::new(name).color(color)).truncate());
                    });
                });
            });
            alert_line(ui, id, row.map(|row| row.kind), overlay, &general);
            let mode = Layout::from_name(&overlay.layout).unwrap_or_default().mode();
            let style = overlay.styles.get(id).cloned().unwrap_or_default();
            ui.horizontal(|ui| {
                if mode != Mode::Icons {
                ui.label(egui::RichText::new("Texto").color(MUTED));
                // Ao lado do ícone o texto padrão é a medida; sem ícone, o nome.
                let default = match row {
                    Some(row) if mode == Mode::Both => lines::measure_label(id, row.kind, &row.label),
                    Some(row) => row.label.as_str(),
                    None => "",
                };
                let mut label = overlay.labels.get(id).cloned().unwrap_or_default();
                let edit = egui::TextEdit::singleline(&mut label)
                    .hint_text(default)
                    .char_limit(MAX_LABEL)
                    .desired_width(120.0);
                if ui.add(edit).changed() {
                    if label.trim().is_empty() {
                        overlay.labels.remove(id);
                    } else {
                        overlay.labels.insert(id.clone(), label);
                    }
                }
                }
                if mode == Mode::Both {
                    ui.add_space(8.0);
                }
                if mode == Mode::Text {
                    return;
                }
                ui.label(egui::RichText::new("Ícone").color(MUTED));
                let auto = row.map_or(Icon::Gauge, |row| lines::auto_icon(id, row.kind, &row.label));
                let name_of = |icon: Icon| ICONS.iter().find(|(known, _)| *known == icon).map_or("?", |(_, name)| *name);
                let automatic = format!("Automático ({})", name_of(auto));
                let current = match style.icon.as_deref() {
                    None => automatic.clone(),
                    Some(lines::NO_ICON) => "Sem ícone".to_string(),
                    Some(name) => Icon::from_name(name).map_or(automatic.clone(), |icon| name_of(icon).to_string()),
                };
                let mut picked = style.icon.clone();
                egui::ComboBox::from_id_salt(("icon", id)).width(170.0).selected_text(current).show_ui(ui, |ui| {
                    ui.selectable_value(&mut picked, None, automatic.as_str());
                    for (icon, name) in ICONS {
                        ui.selectable_value(&mut picked, Some(icon.name().to_string()), name);
                    }
                    ui.selectable_value(&mut picked, Some(lines::NO_ICON.to_string()), "Sem ícone");
                });
                if picked != style.icon {
                    edit_style(overlay, id, |style| style.icon = picked);
                }
            });
            let Some(fonts) = fonts else { return };

            let before = overlay.styles.get(id).cloned().unwrap_or_default();
            let title = if before == SensorStyle::default() {
                "Personalizar (hoje igual aos outros)"
            } else {
                "Personalizar (com aparência própria)"
            };
            let mut style = before.clone();
            egui::CollapsingHeader::new(title).id_salt(("style", id)).show(ui, |ui| {
                style_editor(ui, id, &mut style, &general, fonts);
            });
            if style != before {
                // Aparência igual à geral não precisa ficar guardada.
                if style == SensorStyle::default() {
                    overlay.styles.remove(id);
                } else {
                    overlay.styles.insert(id.clone(), style);
                }
            }
        });
    }
    if count > capacity {
        hint(
            ui,
            &match capacity {
                1 => "O layout atual mostra só o primeiro. Os sem número ficam guardados e não são lidos.".to_string(),
                _ => format!("O layout atual mostra {capacity}. Os sem número ficam guardados e não são lidos."),
            },
        );
    }
    match action {
        Some((index, 0)) => {
            overlay.sensors.remove(index);
        }
        Some((index, step)) => overlay.sensors.swap(index, (index as i32 + step) as usize),
        None => {}
    }
}

impl Settings {
    fn backgrounds_tab(&mut self, ui: &mut egui::Ui) {
        if self.thumbs.is_none() {
            self.thumbs = Some(load_thumbs(ui.ctx(), &self.backgrounds_dir));
        }
        let thumbs = self.thumbs.as_deref().unwrap_or_default();
        let source = &mut self.config.source;
        let mut refresh = false;

        ui.horizontal(|ui| {
            if ui.button("Abrir a pasta de fundos").clicked() {
                let _ = std::fs::create_dir_all(&self.backgrounds_dir);
                let _ = std::process::Command::new("explorer").arg(&self.backgrounds_dir).spawn();
            }
            if ui.button("Importar arquivo...").clicked() {
                if let Some(picked) = dialog::pick_image() {
                    match backgrounds::import(&self.backgrounds_dir, &picked) {
                        // O arquivo importado já vira o fundo.
                        Ok(path) => *source = SourceConfig::File { path },
                        Err(err) => self.error = Some(format!("O arquivo não foi copiado: {err}")),
                    }
                }
            }
            // Para o que foi copiado para a pasta com a janela aberta.
            refresh = ui.button("Atualizar a lista").clicked();
        });
        ui.add_space(8.0);

        let stored = self.stored.as_deref();
        for (group, title) in GROUPS.into_iter().enumerate() {
            card(ui, title, |ui| {
                if !thumbs.iter().any(|thumb| thumb.group == group) {
                    ui.weak("Nenhum arquivo deste tipo na pasta.");
                }
                ui.horizontal_wrapped(|ui| {
                    for thumb in thumbs.iter().filter(|thumb| thumb.group == group) {
                        let selected = matches!(&*source, SourceConfig::File { path } if *path == thumb.path);
                        ui.allocate_ui(egui::vec2(THUMB + 16.0, THUMB + 40.0), |ui| {
                            ui.vertical_centered(|ui| {
                                let clicked = match &thumb.texture {
                                    Some(texture) => {
                                        let image = egui::Image::from_texture(texture)
                                            .fit_to_exact_size(egui::vec2(THUMB, THUMB))
                                            .corner_radius(THUMB / 2.0);
                                        let button = ui.add(egui::Button::image(image).selected(selected));
                                        if stored == Some(thumb.path.as_path()) {
                                            stored_badge(ui, button.rect);
                                        }
                                        button.clicked()
                                    }
                                    None => ui.add_enabled(false, egui::Button::new("Não abriu")).clicked(),
                                };
                                ui.add(egui::Label::new(thumb.name.as_str()).truncate());
                                if clicked {
                                    *source = SourceConfig::File { path: thumb.path.clone() };
                                }
                            });
                        });
                    }
                });
            });
        }

        card(ui, "Cor sólida", |ui| {
            ui.horizontal(|ui| {
                let solid = match &*source {
                    SourceConfig::Solid { rgb } => Some(*rgb),
                    SourceConfig::File { .. } => None,
                };
                let mut rgb = solid.unwrap_or([0, 0, 0]);
                let picked = ui.color_edit_button_srgb(&mut rgb).changed();
                let chosen = ui.selectable_label(solid.is_some(), "Usar esta cor como fundo").clicked();
                if chosen || picked {
                    *source = SourceConfig::Solid { rgb };
                }
            });
        });
        if refresh {
            self.thumbs = None;
        }
        self.store_section(ui);
    }

    /// Gravação do fundo escolhido na memória do display.
    fn store_section(&mut self, ui: &mut egui::Ui) {
        card(ui, "Memória do display", |ui| {
            hint(
                ui,
                "O display guarda uma imagem ou um GIF para mostrar sozinho, com o app fechado. \
                 Gravar substitui o que está guardado hoje. O texto dos sensores não é gravado.",
            );
            self.store_controls(ui, false);
        });
    }

    /// O botão de gravar o fundo atual na memória do display, a confirmação
    /// e o resultado. `compact` troca o botão por um sinal pequeno, para a
    /// página inicial.
    fn store_controls(&mut self, ui: &mut egui::Ui, compact: bool) {
        let file = match &self.config.source {
            SourceConfig::File { path } => Some(path.clone()),
            SourceConfig::Solid { .. } => None,
        };
        let blocked = match &file {
            None => Some("Escolha uma imagem ou um GIF como fundo para poder gravar."),
            Some(path) if chione_render::video::is_video(path) => {
                Some("Vídeo não cabe na memória do display. Escolha uma imagem ou um GIF.")
            }
            Some(_) if self.live.is_none() => Some("Abra o app na bandeja para poder gravar."),
            Some(_) => None,
        };
        let name =
            file.as_deref().and_then(Path::file_stem).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();

        let stored_name = self
            .stored
            .as_deref()
            .and_then(Path::file_stem)
            .map(|stem| stem.to_string_lossy().into_owned());

        if self.store_asked.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Gravando... a imagem do display fica parada por alguns segundos.");
            });
        } else if self.store_confirm && blocked.is_none() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Substituir o que está gravado no display por \"{name}\"?"));
                if ui.button("Gravar").clicked() {
                    self.store_confirm = false;
                    let _ = std::fs::remove_file(&self.store_result_path);
                    let path = file.as_deref().unwrap_or(Path::new(""));
                    match std::fs::write(&self.store_path, path.to_string_lossy().as_bytes()) {
                        Ok(()) => {
                            self.store_asked = Some(Instant::now());
                            self.store_note = None;
                        }
                        Err(err) => self.store_note = Some(format!("O pedido de gravação falhou: {err}")),
                    }
                }
                if ui.button("Cancelar").clicked() {
                    self.store_confirm = false;
                }
            });
        } else if compact {
            self.store_confirm = false;
            let hover = blocked.unwrap_or("Gravar o fundo atual na memória do display");
            if icon_button(ui, Glyph::Save, blocked.is_none(), hover) {
                self.store_confirm = true;
                self.store_note = None;
            }
            let note = match (&self.store_note, &stored_name) {
                (Some(note), _) => note.clone(),
                (None, Some(stored)) => format!("Na memória do display: {stored}"),
                (None, None) => "Gravar na memória do display".to_string(),
            };
            ui.label(egui::RichText::new(note).color(MUTED));
        } else {
            self.store_confirm = false;
            let button = egui::Button::new("Gravar o fundo atual na memória do display...");
            if ui.add_enabled(blocked.is_none(), button).clicked() {
                self.store_confirm = true;
                self.store_note = None;
            }
            if let Some(reason) = blocked {
                ui.weak(reason);
            }
            if let Some(stored) = &stored_name {
                ui.weak(format!("Na memória do display hoje: {stored} (a miniatura com a seta)."));
            }
        }
        if !compact {
            if let Some(note) = &self.store_note {
                ui.label(note.as_str());
            }
        }
    }
}

impl Settings {
    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        let lighting = &mut self.config.lighting;
        card(ui, "Ventoinhas e bomba", |ui| light_mode(ui, lighting));
        // Sem efeito escolhido, ou com as luzes apagadas, não há o que ajustar.
        if lighting.mode != "effect" || lighting.effect == chione_config::LIGHT_OFF {
            return;
        }

        card(ui, "Cor fixa", |ui| light_colors(ui, lighting));
        card(ui, "Efeito", |ui| {
            hint(ui, "Cada número é uma variação do mesmo efeito.");
            egui::Grid::new("effects").num_columns(2).min_col_width(90.0).spacing([16.0, 8.0]).show(ui, |ui| {
                for (family, codes) in effect_families() {
                    ui.label(family);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (number, code) in codes.iter().enumerate() {
                            let selected = lighting.effect == *code;
                            let button = egui::Button::new((number + 1).to_string())
                                .selected(selected)
                                .min_size(egui::vec2(38.0, 28.0));
                            if ui.add(button).clicked() {
                                lighting.effect = *code;
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });

        // Cor fixa não tem velocidade nem sentido.
        let fixed = FIXED_COLORS.iter().any(|(code, _, _)| *code == lighting.effect);
        card(ui, "Ajustes", |ui| {
            fields(ui, "light-levels", |ui| {
                ui.label("Brilho");
                // O arquivo guarda de 0 a 7; para quem usa, vai de 1 a 8.
                let mut level = lighting.brightness + 1;
                ui.add(egui::Slider::new(&mut level, 1..=8));
                lighting.brightness = level - 1;
                ui.end_row();

                if !fixed {
                    ui.label("Velocidade");
                    let mut level = lighting.speed + 1;
                    ui.add(egui::Slider::new(&mut level, 1..=8));
                    lighting.speed = level - 1;
                    ui.end_row();

                    ui.label("Sentido");
                    ui.checkbox(&mut lighting.reversed, "Invertido");
                    ui.end_row();
                }
            });
        });
    }
}

/// A escolha entre não mexer, seguir a placa-mãe, usar um efeito do cooler
/// e apagar as luzes. No arquivo, "apagadas" é o modo de efeito com o
/// efeito de apagar.
fn light_mode(ui: &mut egui::Ui, lighting: &mut chione_config::LightingConfig) {
    let effect = lighting.mode == "effect";
    let off = effect && lighting.effect == chione_config::LIGHT_OFF;
    if ui.radio(lighting.mode == "keep", "Deixar como está no cooler (o app não altera)").clicked() {
        lighting.mode = "keep".to_string();
    }
    if ui.radio(lighting.mode == "board", "Seguir a placa-mãe (conector ARGB)").clicked() {
        lighting.mode = "board".to_string();
    }
    if ui.radio(effect && !off, "Cor ou efeito do cooler").clicked() {
        lighting.mode = "effect".to_string();
        if lighting.effect == chione_config::LIGHT_OFF {
            lighting.effect = chione_config::LightingConfig::default().effect;
        }
    }
    if ui.radio(off, "Luzes apagadas").clicked() {
        lighting.mode = "effect".to_string();
        lighting.effect = chione_config::LIGHT_OFF;
    }
}

/// O estado da iluminação em uma frase, para a página inicial.
fn light_summary(lighting: &chione_config::LightingConfig) -> String {
    match lighting.mode.as_str() {
        "board" => "Seguindo a placa-mãe.".to_string(),
        "effect" if lighting.effect == chione_config::LIGHT_OFF => "Luzes apagadas.".to_string(),
        "effect" => {
            let name = chione_config::LIGHT_EFFECTS
                .iter()
                .find(|(code, _)| *code == lighting.effect)
                .map_or("efeito do cooler", |(_, name)| *name);
            format!("{name}.")
        }
        _ => "O app não mexe na iluminação.".to_string(),
    }
}

/// As cores fixas, como bolinhas clicáveis.
fn light_colors(ui: &mut egui::Ui, lighting: &mut chione_config::LightingConfig) {
    ui.horizontal(|ui| {
        for (code, name, color) in FIXED_COLORS {
            if swatch(ui, color, lighting.effect == code).on_hover_text(name).clicked() {
                lighting.effect = code;
            }
        }
    });
}

/// A aba "Sobre": o que é o app, quem fez e o que ele usa de terceiros.
fn about_tab(ui: &mut egui::Ui) {
    card(ui, "Chione P3 Display by Commelo", |ui| {
        ui.label(format!("Versão {}", env!("CARGO_PKG_VERSION")));
        ui.label("App leve e não oficial para o display LCD do water cooler GAMDIAS Chione P3.");
        hint(ui, "Projeto independente. Não é feito nem apoiado pela GAMDIAS; as marcas são dos seus donos.");
    });
    card(ui, "Feito por", |ui| {
        ui.label(title_text("COMMELO", 26.0));
        ui.label("Automação com IA e engenharia de software.");
        ui.hyperlink_to("www.commelo.com", "https://www.commelo.com");
        ui.add_space(4.0);
        fields(ui, "author", |ui| {
            ui.label(egui::RichText::new("Desenvolvedor").color(MUTED));
            ui.label("Rodrigo Pereyra Fossey");
            ui.end_row();
        });
    });
    card(ui, "Código aberto", |ui| {
        ui.label("O código é aberto, sob a licença MIT.");
        ui.hyperlink_to("github.com/Commelo/chione-p3", "https://github.com/Commelo/chione-p3");
    });
    card(ui, "Usa de terceiros", |ui| {
        fields(ui, "credits", |ui| {
            ui.label("Sensores avançados");
            ui.label("LibreHardwareMonitor (MPL 2.0)");
            ui.end_row();
            ui.label("Driver de leitura");
            ui.label("PawnIO, instalado à parte (GPL 2.0)");
            ui.end_row();
            ui.label("Fonte");
            ui.label("Outfit (SIL Open Font License)");
            ui.end_row();
            ui.label("Janela");
            ui.label("egui (MIT ou Apache 2.0)");
            ui.end_row();
        });
    });
}

/// As cores fixas do cooler: código do efeito, nome e a cor na janela.
const FIXED_COLORS: [(u8, &str, egui::Color32); 7] = [
    (0, "Vermelho", egui::Color32::from_rgb(255, 40, 40)),
    (1, "Verde", egui::Color32::from_rgb(40, 220, 70)),
    (2, "Azul", egui::Color32::from_rgb(50, 90, 255)),
    (3, "Ciano", egui::Color32::from_rgb(40, 220, 230)),
    (4, "Magenta", egui::Color32::from_rgb(240, 60, 220)),
    (5, "Amarelo", egui::Color32::from_rgb(250, 220, 50)),
    (6, "Branco", egui::Color32::from_rgb(245, 245, 245)),
];

/// Uma bolinha de cor clicável; a escolhida ganha um anel em volta.
fn swatch(ui: &mut egui::Ui, color: egui::Color32, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::click());
    let painter = ui.painter();
    let radius = if response.hovered() { 15.0 } else { 14.0 };
    painter.circle_filled(rect.center(), radius, color);
    if selected {
        painter.circle_stroke(rect.center(), 18.0, egui::Stroke::new(2.0, egui::Color32::WHITE));
    }
    response
}

/// Os efeitos animados, agrupados pela família ("Fluxo 1" a "Fluxo 5"
/// viram a família "Fluxo"), na ordem da lista do protocolo.
fn effect_families() -> Vec<(&'static str, Vec<u8>)> {
    let mut families: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for (code, name) in chione_config::LIGHT_EFFECTS {
        if code == chione_config::LIGHT_OFF || FIXED_COLORS.iter().any(|(fixed, _, _)| *fixed == code) {
            continue;
        }
        // "Fluxo 3" pertence a "Fluxo"; "Arco-íris" é uma família de um só.
        let family = match name.rsplit_once(' ') {
            Some((family, number)) if number.parse::<u8>().is_ok() => family,
            _ => name,
        };
        match families.last_mut() {
            Some((last, codes)) if *last == family => codes.push(code),
            _ => families.push((family, vec![code])),
        }
    }
    families
}

/// Os campos gerais do texto, de onde parte a aparência própria de um sensor.
struct General {
    font: String,
    font_size: u32,
    color: [u8; 3],
    label_font: String,
    label_size: u32,
    label_color: [u8; 3],
    warn_color: [u8; 3],
    critical_color: [u8; 3],
    /// Limites gerais de uso e de temperatura.
    percent: Option<(f32, f32)>,
    temperature: Option<(f32, f32)>,
    /// Se o alerta geral ("trocar a cor quando o valor está alto") está ligado.
    alerts: bool,
}

/// Um campo que o sensor pode ter diferente do geral: desmarcado, segue o
/// geral; marcado, começa com o valor geral e mostra o controle.
fn own<T: Clone>(ui: &mut egui::Ui, value: &mut Option<T>, general: &T, show: impl FnOnce(&mut egui::Ui, &mut T)) {
    ui.horizontal(|ui| {
        let mut different = value.is_some();
        if ui.checkbox(&mut different, "Diferente do geral").changed() {
            *value = different.then(|| general.clone());
        }
        if let Some(value) = value {
            show(ui, value);
        }
    });
}

/// Os controles da aparência própria de um sensor.
fn style_editor(
    ui: &mut egui::Ui,
    id: &str,
    style: &mut SensorStyle,
    general: &General,
    fonts: &[SystemFont],
) {
    const BUILT_IN: &str = "Outfit (a que vem com o app)";
    egui::Grid::new(("style-grid", id)).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
        ui.label("Fonte do valor");
        own(ui, &mut style.font, &general.font, |ui, font| {
            font_choice(ui, &format!("font-{id}"), font, fonts, BUILT_IN, 260.0);
        });
        ui.end_row();

        ui.label("Tamanho do valor");
        own(ui, &mut style.font_size, &general.font_size, |ui, size| {
            ui.add(egui::Slider::new(size, 12..=64));
        });
        ui.end_row();

        ui.label("Fonte do nome");
        own(ui, &mut style.label_font, &general.label_font, |ui, font| {
            font_choice(ui, &format!("label-font-{id}"), font, fonts, BUILT_IN, 260.0);
        });
        ui.end_row();

        ui.label("Tamanho do nome");
        own(ui, &mut style.label_size, &general.label_size, |ui, size| {
            // Zero no arquivo quer dizer proporcional ao valor.
            let mut auto = *size == 0;
            if ui.checkbox(&mut auto, "Proporcional ao valor").changed() {
                *size = if auto { 0 } else { DEFAULT_LABEL_SIZE };
            }
            if !auto {
                ui.add(egui::Slider::new(size, MIN_LABEL_SIZE..=MAX_LABEL_SIZE));
            }
        });
        ui.end_row();

        ui.label("Cor do nome");
        own(ui, &mut style.label_color, &general.label_color, |ui, color| {
            ui.color_edit_button_srgb(color);
        });
        ui.end_row();

        // A cor e os limites ficam na linha "Cores e alerta"; aqui, só o
        // sentido do alerta, quando o sensor tem alerta próprio.
        if let Some(ranges) = style.ranges.as_mut().filter(|ranges| ranges.enabled) {
            ui.label("Sentido do alerta");
            ui.checkbox(&mut ranges.inverted, "O problema é o valor baixo (ventoinha, bomba)");
            ui.end_row();
        }
    });
}

/// As faixas com que um sensor começa ao ganhar as próprias: as cores e os
/// limites gerais do tipo dele e, na ventoinha, o sentido contrário.
fn starting_ranges(kind: Option<Kind>, general: &General) -> Ranges {
    let base = Ranges {
        warn_color: general.warn_color,
        critical_color: general.critical_color,
        ..Ranges::default()
    };
    let limits = match kind {
        Some(Kind::Fan) => return Ranges { warn: 500.0, critical: 200.0, inverted: true, ..base },
        Some(Kind::Percent) => general.percent,
        Some(Kind::Temperature) => general.temperature,
        _ => None,
    };
    match limits {
        Some((warn, critical)) => Ranges { warn, critical, ..base },
        None => base,
    }
}

/// Caixa de escolha de fonte. O campo vazio é a opção padrão, com o nome
/// dado em `default`.
fn font_choice(ui: &mut egui::Ui, id: &str, value: &mut String, fonts: &[SystemFont], default: &str, width: f32) {
    let current = if value.is_empty() {
        default.to_string()
    } else {
        match fonts.iter().find(|font| font.path.eq_ignore_ascii_case(value)) {
            Some(font) => font.name.clone(),
            None => value.clone(),
        }
    };
    egui::ComboBox::from_id_salt(id).width(width).height(320.0).selected_text(current).show_ui(ui, |ui| {
        ui.selectable_value(value, String::new(), default);
        ui.separator();
        for font in fonts {
            ui.selectable_value(value, font.path.clone(), font.name.as_str());
        }
    });
}

/// Lê a pasta de fundos e carrega o primeiro quadro de cada arquivo.
fn load_thumbs(ctx: &egui::Context, dir: &Path) -> Vec<Thumb> {
    let found = backgrounds::list(dir);
    let animated = found.animated.into_iter().map(|path| (path, 0));
    let videos = found.videos.into_iter().map(|path| (path, 1));
    let stills = found.stills.into_iter().map(|path| (path, 2));
    animated
        .chain(videos)
        .chain(stills)
        .map(|(path, group)| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let texture = source::open(&path).ok().and_then(|mut source| source.next_frame().ok()).map(|frame| {
                let image = egui::ColorImage::from_rgb([SCREEN, SCREEN], frame.image.as_raw());
                ctx.load_texture(format!("fundo-{name}"), image, egui::TextureOptions::LINEAR)
            });
            Thumb { path, name, group, texture }
        })
        .collect()
}

/// As fontes instaladas, pelo registro do Windows (as de todos os usuários
/// e as só deste), em ordem alfabética.
fn system_fonts() -> Vec<SystemFont> {
    use std::os::windows::process::CommandExt;
    /// Sem isto o `reg` abriria um terminal por um instante.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let folder = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut fonts = Vec::new();
    for root in ["HKLM", "HKCU"] {
        let key = format!("{root}\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts");
        let Ok(output) =
            std::process::Command::new("reg").args(["query", &key]).creation_flags(CREATE_NO_WINDOW).output()
        else {
            continue;
        };
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Some(font) = parse_font_line(line, &folder) {
                fonts.push(font);
            }
        }
    }
    fonts.sort_by_key(|font| font.name.to_lowercase());
    fonts.dedup_by(|a, b| a.path.eq_ignore_ascii_case(&b.path));
    fonts
}

/// Uma linha da saída do `reg query`: nome, tipo e arquivo. O arquivo vem
/// só com o nome quando está na pasta de fontes do Windows.
fn parse_font_line(line: &str, folder: &Path) -> Option<SystemFont> {
    let (name, file) = line.split_once("REG_SZ")?;
    let (name, file) = (name.trim(), file.trim());
    let extension = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    if !["ttf", "otf", "ttc"].contains(&extension.as_str()) {
        return None;
    }
    // "Arial Bold (TrueType)" vira "Arial Bold".
    let name = name.rsplit_once(" (").map_or(name, |(name, _)| name);
    let path = if Path::new(file).is_absolute() { PathBuf::from(file) } else { folder.join(file) };
    Some(SystemFont { name: name.to_string(), path: path.to_string_lossy().into_owned() })
}

/// Uma linha da lista: na tela, no menu, nome completo e nome no display.
fn sensor_row(ui: &mut egui::Ui, row: &SensorRow, overlay: &mut OverlayConfig) {
    let shown = overlay.sensors.contains(&row.id);
    if ui.add(egui::Button::new(if shown { "Na tela" } else { "Adicionar" }).selected(shown)).clicked() {
        if shown {
            overlay.sensors.retain(|id| *id != row.id);
        } else {
            overlay.sensors.push(row.id.clone());
        }
    }

    ui.label(format!("{} ({})", row.name, kind_name(row.kind)));

    if row.advanced {
        let mut listed = overlay.menu_sensors.as_ref().is_some_and(|ids| ids.contains(&row.id));
        if ui.checkbox(&mut listed, "No menu").changed() {
            let ids = overlay.menu_sensors.get_or_insert_with(Vec::new);
            if listed {
                ids.push(row.id.clone());
            } else {
                ids.retain(|id| *id != row.id);
            }
        }
    } else {
        // Os básicos estão sempre no menu.
        ui.label("");
    }
}

impl eframe::App for Settings {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.sync();

        let overlay = self.preview_overlay();
        let wait = self.preview.advance(ui.ctx(), &self.config.source, &overlay);
        // A janela se redesenha sozinha no ritmo da animação.
        let sync = if self.waiting() { STARTUP_SYNC } else { SYNC_EVERY };
        ui.ctx().request_repaint_after(wait.min(sync));

        let side = SCREEN as f32 * PREVIEW_SCALE;
        let padded = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(20, 14));
        egui::Panel::left("preview").frame(padded).exact_size(side + 40.0).resizable(false).show(ui, |ui| {
            ui.add_space(4.0);
            ui.vertical_centered(|ui| {
                ui.label(title_text("Prévia do display", 15.0));
                ui.add_space(8.0);
                if let Some(texture) = &self.preview.texture {
                    let shown = ui.add(
                        egui::Image::from_texture(texture)
                            .fit_to_exact_size(egui::vec2(side, side))
                            // O display é redondo.
                            .corner_radius(side / 2.0),
                    );
                    // Um aro fino, como a moldura do display: sem ele, fundo
                    // preto some no fundo escuro da janela.
                    let rim = egui::Stroke::new(2.0, egui::Color32::from_rgb(70, 70, 78));
                    ui.painter().circle_stroke(shown.rect.center(), side / 2.0 + 2.0, rim);
                }
                ui.add_space(10.0);
                let (color, status, detail) = if self.live.is_some() {
                    (egui::Color32::from_rgb(70, 200, 110), "App rodando", "Sensores com os valores de agora.")
                } else if self.waiting() {
                    (MUTED, "Procurando o app...", "Lendo os sensores.")
                } else {
                    (egui::Color32::from_rgb(230, 170, 50), "App fechado", "Valores de exemplo: abra o app na bandeja.")
                };
                // A bolinha é desenhada: as fontes da janela não têm esse sinal.
                let text = egui::WidgetText::from(egui::RichText::new(status).color(color));
                let galley = text.into_galley(ui, None, f32::INFINITY, egui::TextStyle::Body);
                let size = egui::vec2(galley.size().x + 16.0, galley.size().y);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter().circle_filled(rect.left_center() + egui::vec2(4.0, 0.0), 4.0, color);
                ui.painter().galley(rect.left_top() + egui::vec2(16.0, 0.0), galley, color);
                hint(ui, detail);
                if let Some(error) = self.error.as_ref().or(self.preview.error.as_ref()) {
                    ui.add_space(6.0);
                    ui.colored_label(egui::Color32::from_rgb(255, 120, 100), error);
                }
            });
            ui.add_space(2.0);
            ui.separator();
            self.device_controls(ui);
        });
        let roomy = egui::Frame::new().fill(BACKGROUND).inner_margin(egui::Margin::symmetric(20, 14));
        egui::CentralPanel::default().frame(roomy).show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
                for (tab, title, _) in TABS {
                    ui.selectable_value(&mut self.tab, tab, title_text(title, 14.0));
                }
            });
            ui.add_space(12.0);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                // Deixa livre a faixa da barra de rolagem.
                ui.set_max_width(ui.available_width() - 12.0);
                match self.tab {
                    Tab::Home => self.home_tab(ui),
                    Tab::Backgrounds => self.backgrounds_tab(ui),
                    Tab::Sensors => self.sensors_tab(ui),
                    Tab::Text => self.text_tab(ui),
                    Tab::Lighting => self.lighting_tab(ui),
                    Tab::About => about_tab(ui),
                }
                ui.add_space(8.0);
            });
        });

        self.save_if_changed();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Sem o arquivo, o app da bandeja para de escrever as leituras.
        let _ = std::fs::remove_file(&self.window_path);
    }
}

/// A prévia: toca a mesma fonte que o app da bandeja e desenha os sensores
/// com o mesmo código, para mostrar o que vai para o display.
struct Preview {
    source: Box<dyn FrameSource>,
    /// A fonte que está aberta, para reabrir quando a configuração mudar.
    opened: SourceConfig,
    painter: Painter,
    texture: Option<egui::TextureHandle>,
    next_frame: Instant,
    error: Option<String>,
}

impl Preview {
    fn new(config: &SourceConfig) -> Self {
        let (source, error) = open_source(config);
        Preview {
            source,
            opened: config.clone(),
            painter: Painter::new(),
            texture: None,
            next_frame: Instant::now(),
            error,
        }
    }

    /// Mostra o próximo quadro, se já for a hora, e devolve quanto falta
    /// para o seguinte.
    fn advance(&mut self, ctx: &egui::Context, config: &SourceConfig, overlay: &Overlay) -> Duration {
        let now = Instant::now();
        if *config != self.opened {
            (self.source, self.error) = open_source(config);
            self.opened = config.clone();
            self.next_frame = now;
        }
        if now >= self.next_frame || self.texture.is_none() {
            match self.source.next_frame() {
                Ok(mut frame) => {
                    self.painter.draw(&mut frame.image, overlay);
                    let image = egui::ColorImage::from_rgb([SCREEN, SCREEN], frame.image.as_raw());
                    match &mut self.texture {
                        Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                        None => {
                            self.texture = Some(ctx.load_texture("preview", image, egui::TextureOptions::LINEAR));
                        }
                    }
                    self.next_frame = now + frame.delay;
                }
                Err(err) => {
                    self.error = Some(format!("O fundo não abriu: {err}"));
                    self.source = Box::new(SolidSource::new([0, 0, 0]));
                }
            }
        }
        self.next_frame.saturating_duration_since(now)
    }
}

/// Junta os sensores básicos e os avançados em uma lista só.
fn sensor_rows(catalog: &[LhmSensor]) -> Vec<SensorRow> {
    let native = chione_sensors::CATALOG.iter().map(|(id, label)| SensorRow {
        id: id.to_string(),
        hardware: String::new(),
        name: label.to_string(),
        label: label.to_string(),
        kind: if id.ends_with(".temp") { Kind::Temperature } else { Kind::Percent },
        advanced: false,
    });
    let advanced = catalog.iter().map(|sensor| SensorRow {
        id: sensor.full_id(),
        hardware: sensor.hardware.clone(),
        name: sensor.name.clone(),
        label: sensor.label(),
        kind: sensor.reading_kind(),
        advanced: true,
    });
    native.chain(advanced).collect()
}

/// Nome de um sensor com a peça a que ele pertence.
fn row_title(row: &SensorRow) -> String {
    if row.hardware.is_empty() {
        row.name.clone()
    } else {
        format!("{}: {} ({})", row.hardware, row.name, kind_name(row.kind))
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Percent => "uso",
        Kind::Temperature => "temperatura",
        Kind::Fan => "ventoinha",
        Kind::Power => "potência",
        Kind::Other => "outro",
    }
}

/// Abre a fonte da configuração; se falhar, usa tela preta e devolve o erro.
fn open_source(config: &SourceConfig) -> (Box<dyn FrameSource>, Option<String>) {
    match config {
        SourceConfig::Solid { rgb } => (Box::new(SolidSource::new(*rgb)), None),
        SourceConfig::File { path } => match source::open(path) {
            Ok(source) => (source, None),
            Err(err) => (
                Box::new(SolidSource::new([0, 0, 0])),
                Some(format!("O fundo não abriu: {err}")),
            ),
        },
    }
}

/// Uma caixa de escolha para um campo de texto com valores fixos.
fn choice(ui: &mut egui::Ui, id: &str, value: &mut String, options: &[(&str, &str)]) {
    let current = options
        .iter()
        .find(|(name, _)| *name == value.as_str())
        .map_or(value.as_str(), |(_, label)| *label)
        .to_string();
    egui::ComboBox::from_id_salt(id).width(260.0).selected_text(current).show_ui(ui, |ui| {
        for (name, label) in options {
            ui.selectable_value(value, name.to_string(), *label);
        }
    });
}

fn fps_label(fps: u32) -> String {
    if fps == 0 {
        "Original do arquivo (sem limite)".to_string()
    } else {
        fps.to_string()
    }
}

/// Lê as leituras que o app da bandeja deixou. Arquivo ausente ou parado há
/// mais de alguns segundos quer dizer que o app não está rodando.
fn read_live(path: &Path) -> Option<Vec<Reading>> {
    let age = modified(path)?.elapsed().ok()?;
    if age > Duration::from_secs(5) {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.lines().filter_map(lines::decode).collect())
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_are_grouped_by_family() {
        let families = effect_families();
        let names: Vec<&str> = families.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["Arco-íris", "Espectro", "Fluxo", "Onda", "Mistura", "Neon", "Pilha"]);
        assert_eq!(families[2].1, [7, 13, 14, 15, 28]);
        // Cores fixas, famílias e "apagada" cobrem a lista inteira.
        let grouped: usize = families.iter().map(|(_, codes)| codes.len()).sum();
        assert_eq!(grouped + FIXED_COLORS.len() + 1, chione_config::LIGHT_EFFECTS.len());
    }

    #[test]
    fn font_lines_from_the_registry() {
        let folder = Path::new(r"C:\Windows\Fonts");
        let font = parse_font_line("    Arial Bold (TrueType)    REG_SZ    arialbd.ttf", folder).unwrap();
        assert_eq!(font.name, "Arial Bold");
        assert_eq!(font.path, r"C:\Windows\Fonts\arialbd.ttf");

        // Fonte instalada só para o usuário: o caminho vem completo.
        let font = parse_font_line(r"    Minha (OpenType)    REG_SZ    D:\fontes\minha.otf", folder).unwrap();
        assert_eq!(font.path, r"D:\fontes\minha.otf");

        // Fontes de bitmap e linhas que não são de fonte ficam de fora.
        assert!(parse_font_line("    Courier 10,12,15    REG_SZ    COURE.FON", folder).is_none());
        assert!(parse_font_line("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft", folder).is_none());
    }
}
