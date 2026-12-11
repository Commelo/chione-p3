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
use chione_render::overlay::{Overlay, Painter, MAX_LABEL_SIZE, MIN_LABEL_SIZE};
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
/// Maior nome de sensor que cabe bem nos 240 pixels do display.
const MAX_LABEL: usize = 14;
/// Tamanho do nome ao desmarcar "Proporcional ao valor".
const DEFAULT_LABEL_SIZE: u32 = 18;
/// Quanto a janela espera a lista nova depois de pedir uma busca de sensores.
const SCAN_WAIT: Duration = Duration::from_secs(90);
/// Quanto esperar pelo resultado de uma gravação na memória do display.
const STORE_WAIT: Duration = Duration::from_secs(60);

const LAYOUTS: [(&str, &str); 4] = [
    ("compact", "Compacto"),
    ("list", "Lista"),
    ("grid", "Grade"),
    ("large", "Grande (só o primeiro sensor)"),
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
const LIGHT_MODES: [(&str, &str); 3] = [
    ("keep", "Deixar como está no cooler (o app não altera)"),
    ("board", "Seguir a placa-mãe (conector ARGB)"),
    ("effect", "Efeito do cooler"),
];

fn main() -> eframe::Result {
    let Some(data_dir) = chione_config::data_dir() else {
        return Ok(());
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 640.0])
            .with_min_inner_size([820.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Chione P3 (não oficial) - Configurações",
        options,
        Box::new(move |creation| {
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
    Display,
    Backgrounds,
    Sensors,
    Appearance,
    Lighting,
}

/// As abas, na ordem em que aparecem, com o nome usado em `--aba`.
const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Display, "Display", "display"),
    (Tab::Backgrounds, "Fundos", "fundos"),
    (Tab::Sensors, "Sensores", "sensores"),
    (Tab::Appearance, "Aparência do texto", "aparencia"),
    (Tab::Lighting, "Iluminação", "iluminacao"),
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
const ACCENT: egui::Color32 = egui::Color32::from_rgb(200, 30, 30);
const TEXT: egui::Color32 = egui::Color32::from_rgb(232, 232, 236);
const MUTED: egui::Color32 = egui::Color32::from_rgb(150, 150, 158);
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
    egui::Frame::new().fill(CARD).corner_radius(10).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(title_text(title, 15.0));
        ui.add_space(2.0);
        content(ui);
    });
    ui.add_space(4.0);
}

/// Texto na fonte da marca, usada nos títulos.
fn title_text(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(egui::FontId::new(size, egui::FontFamily::Name("titulo".into())))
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
    /// Se entra no menu da bandeja quando o usuário ainda não escolheu.
    common: bool,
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
            store_confirm: false,
            store_asked: None,
            store_note: None,
            rows: sensor_rows(&catalog),
            fonts: system_fonts(),
            backgrounds_dir: data_dir.join(backgrounds::DIR),
            backgrounds_time: None,
            thumbs: None,
            tab: Tab::Display,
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

    fn display_tab(&mut self, ui: &mut egui::Ui) {
        let display = &mut self.config.display;
        card(ui, "Tela", |ui| {
            fields(ui, "display", |ui| {
                ui.label("Brilho");
                // O arquivo guarda de 0 a 7; para quem usa, vai de 1 a 8.
                let mut level = display.brightness + 1;
                ui.add(egui::Slider::new(&mut level, 1..=8));
                display.brightness = level - 1;
                ui.end_row();

                ui.label("Rotação");
                ui.horizontal(|ui| {
                    for degrees in [0u16, 90, 180, 270] {
                        ui.selectable_value(&mut display.rotation, degrees, format!("{degrees}°"));
                    }
                });
                ui.end_row();
            });
        });
        card(ui, "Animação", |ui| {
            fields(ui, "fps", |ui| {
                ui.label("Quadros por segundo");
                egui::ComboBox::from_id_salt("fps")
                    .width(280.0)
                    .selected_text(fps_label(display.max_fps))
                    .show_ui(ui, |ui| {
                        for fps in FPS_LIMITS {
                            ui.selectable_value(&mut display.max_fps, fps, fps_label(fps));
                        }
                    });
                ui.end_row();
            });
            hint(ui, "Menos quadros por segundo gastam menos processador. O display aceita uns 30.");
        });
        card(ui, "Ao fechar o app", |ui| {
            fields(ui, "exit", |ui| {
                ui.label("O display passa a");
                choice(ui, "exit", &mut display.on_exit, &ON_EXIT);
                ui.end_row();
            });
            hint(ui, "O que fica gravado no display é escolhido na aba \"Fundos\", em \"Memória do display\".");
        });
    }

    fn appearance_tab(&mut self, ui: &mut egui::Ui) {
        let overlay = &mut self.config.overlay;
        let fonts = &self.fonts;
        card(ui, "Texto dos sensores", |ui| {
            fields(ui, "overlay", |ui| {
                ui.label("Mostrar na tela");
                ui.checkbox(&mut overlay.enabled, "");
                ui.end_row();

                ui.label("Layout");
                choice(ui, "layout", &mut overlay.layout, &LAYOUTS);
                ui.end_row();

                ui.label("Fundo do texto");
                choice(ui, "backdrop", &mut overlay.backdrop, &BACKDROPS);
                ui.end_row();
            });
        });
        card(ui, "Valor", |ui| {
            fields(ui, "value", |ui| {
                ui.label("Fonte");
                font_choice(ui, "font", &mut overlay.font, fonts, "Outfit (a que vem com o app)");
                ui.end_row();

                ui.label("Tamanho");
                ui.add(egui::Slider::new(&mut overlay.font_size, 12..=64));
                ui.end_row();

                ui.label("Cor");
                ui.color_edit_button_srgb(&mut overlay.color);
                ui.end_row();
            });
        });
        card(ui, "Nome do sensor", |ui| {
            fields(ui, "label", |ui| {
                ui.label("Fonte");
                font_choice(ui, "label_font", &mut overlay.label_font, fonts, "A mesma do valor");
                ui.end_row();

                ui.label("Tamanho");
                ui.horizontal(|ui| {
                    // Zero no arquivo quer dizer proporcional ao valor.
                    let mut auto = overlay.label_size == 0;
                    if ui.checkbox(&mut auto, "Proporcional ao valor").changed() {
                        overlay.label_size = if auto { 0 } else { DEFAULT_LABEL_SIZE };
                    }
                    if !auto {
                        ui.add(egui::Slider::new(&mut overlay.label_size, MIN_LABEL_SIZE..=MAX_LABEL_SIZE));
                    }
                });
                ui.end_row();

                ui.label("Cor");
                ui.color_edit_button_srgb(&mut overlay.label_color);
                ui.end_row();
            });
        });
        card(ui, "Faixas de cor", |ui| {
            ui.checkbox(&mut overlay.color_by_value, "Trocar a cor do valor quando ele está alto");
            if overlay.color_by_value {
                fields(ui, "ranges", |ui| {
                    ui.label("Cor de atenção");
                    ui.color_edit_button_srgb(&mut overlay.warn_color);
                    ui.end_row();

                    ui.label("Cor de crítico");
                    ui.color_edit_button_srgb(&mut overlay.critical_color);
                    ui.end_row();

                    ui.label("Uso (%)");
                    limits_edit(ui, &mut overlay.percent_limits);
                    ui.end_row();

                    ui.label("Temperatura (°C)");
                    limits_edit(ui, &mut overlay.temperature_limits);
                    ui.end_row();
                });
            }
            hint(ui, "Ventoinha, potência e outros tipos não têm faixa geral: defina em cada sensor, na aba \"Sensores\".");
        });
        hint(ui, "Isto vale para todos os sensores. Na aba \"Sensores\", cada um pode ter aparência e faixas próprias.");
    }

    fn sensors_tab(&mut self, ui: &mut egui::Ui) {
        let overlay = &mut self.config.overlay;

        // Mover ou tirar muda a lista, então a ação é aplicada depois do laço.
        let mut action = None;
        card(ui, "Na tela, nesta ordem", |ui| {
            if overlay.sensors.is_empty() {
                ui.weak("Nenhum sensor escolhido. Marque \"Tela\" na lista abaixo.");
            }
            let capacity = overlay.capacity();
            if overlay.sensors.len() > capacity {
                ui.weak(match capacity {
                    1 => "O layout atual mostra só o primeiro. Os outros ficam guardados e não são lidos.".to_string(),
                    _ => format!("O layout atual mostra os {capacity} primeiros. Os outros ficam guardados e não são lidos."),
                });
            }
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
            };
            let count = overlay.sensors.len();
            for (index, id) in overlay.sensors.iter().enumerate() {
                let row = self.rows.iter().find(|row| row.id == *id);
                ui.horizontal(|ui| {
                    if ui.add_enabled(index > 0, egui::Button::new("Subir")).clicked() {
                        action = Some((index, -1));
                    }
                    if ui.add_enabled(index + 1 < count, egui::Button::new("Descer")).clicked() {
                        action = Some((index, 1));
                    }
                    if ui.button("Tirar").clicked() {
                        action = Some((index, 0));
                    }
                    match row {
                        Some(row) => ui.label(row_title(row)),
                        None => ui.weak(format!("{id} (não encontrado neste PC)")),
                    };
                    if index >= capacity {
                        ui.weak("(não aparece neste layout)");
                    }
                });
                let before = overlay.styles.get(id).cloned().unwrap_or_default();
                let title = if before == SensorStyle::default() {
                    "Aparência deste sensor (igual à geral)"
                } else {
                    "Aparência deste sensor (própria)"
                };
                let mut style = before.clone();
                ui.indent(("style-indent", id), |ui| {
                    egui::CollapsingHeader::new(title).id_salt(("style", id)).show(ui, |ui| {
                        style_editor(ui, id, &mut style, &general, &self.fonts, row.map(|row| row.kind));
                    });
                });
                if style != before {
                    // Aparência igual à geral não precisa ficar guardada.
                    if style == SensorStyle::default() {
                        overlay.styles.remove(id);
                    } else {
                        overlay.styles.insert(id.clone(), style);
                    }
                }
            }
        });
        match action {
            Some((index, 0)) => {
                overlay.sensors.remove(index);
            }
            Some((index, step)) => overlay.sensors.swap(index, (index as i32 + step) as usize),
            None => {}
        }

        card(ui, "Todos os sensores", |ui| {
            ui.horizontal(|ui| {
                ui.label("Buscar");
                ui.text_edit_singleline(&mut self.search);
                if ui.button("Limpar").clicked() {
                    self.search.clear();
                }
            });
            ui.weak("\"Tela\" mostra o sensor no display. \"Menu\" faz ele aparecer no menu da bandeja. O nome é o texto desenhado no display.");
            ui.horizontal(|ui| {
                // Quem faz a busca é o app da bandeja; sem ele, não há a quem pedir.
                let ready = self.live.is_some() && self.scan_asked.is_none();
                let button = ui
                    .add_enabled(ready, egui::Button::new("Procurar sensores"))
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
                ui.checkbox(&mut overlay.scan_extras, "Incluir fonte, nobreak e controladoras na busca");
            });
            if self.scan_asked.is_some() {
                ui.weak("Procurando sensores...");
            } else if let Some(note) = &self.scan_note {
                ui.weak(note.as_str());
            } else if !self.rows.iter().any(|row| row.advanced) {
                ui.weak("Os sensores avançados aparecem depois de uma busca. Temperaturas pedem o app como administrador.");
            }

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
                        egui::Grid::new(("rows", group)).num_columns(4).spacing([12.0, 4.0]).show(ui, |ui| {
                            for row in rows {
                                sensor_row(ui, row, &self.rows, overlay);
                                ui.end_row();
                            }
                        });
                    });
            }
        });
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
                                        ui.add(egui::Button::image(image).selected(selected)).clicked()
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
            let name = file
                .as_deref()
                .and_then(Path::file_stem)
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();

            if self.store_asked.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Gravando... a imagem do display fica parada por alguns segundos.");
                });
            } else if self.store_confirm && blocked.is_none() {
                ui.label(format!("Substituir o que está gravado no display por \"{name}\"?"));
                ui.horizontal(|ui| {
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
            }
            if let Some(note) = &self.store_note {
                ui.label(note.as_str());
            }
        });
    }
}

impl Settings {
    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        let lighting = &mut self.config.lighting;
        card(ui, "Ventoinhas e bomba", |ui| {
            for (mode, label) in LIGHT_MODES {
                ui.radio_value(&mut lighting.mode, mode.to_string(), label);
            }
        });
        if lighting.mode != "effect" {
            return;
        }

        card(ui, "Cor fixa", |ui| {
            ui.horizontal(|ui| {
                for (code, name, color) in FIXED_COLORS {
                    if swatch(ui, color, lighting.effect == code).on_hover_text(name).clicked() {
                        lighting.effect = code;
                    }
                }
            });
        });
        card(ui, "Efeito", |ui| {
            fields(ui, "effects", |ui| {
                for (family, codes) in effect_families() {
                    ui.label(family);
                    ui.horizontal(|ui| {
                        for (number, code) in codes.iter().enumerate() {
                            let text = if codes.len() == 1 { "Usar".to_string() } else { (number + 1).to_string() };
                            ui.selectable_value(&mut lighting.effect, *code, text);
                        }
                    });
                    ui.end_row();
                }
                ui.label("Luzes apagadas");
                ui.selectable_value(&mut lighting.effect, chione_config::LIGHT_OFF, "Apagar");
                ui.end_row();
            });
        });

        // Apagada não tem brilho; cor fixa não tem velocidade nem sentido.
        let off = lighting.effect == chione_config::LIGHT_OFF;
        let fixed = FIXED_COLORS.iter().any(|(code, _, _)| *code == lighting.effect);
        if off {
            return;
        }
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
}

/// Os dois limites de uma faixa geral, lado a lado.
fn limits_edit(ui: &mut egui::Ui, limits: &mut [f32; 2]) {
    ui.horizontal(|ui| {
        ui.label("atenção a partir de");
        ui.add(egui::DragValue::new(&mut limits[0]).speed(1.0));
        ui.label("crítico a partir de");
        ui.add(egui::DragValue::new(&mut limits[1]).speed(1.0));
    });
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
    kind: Option<Kind>,
) {
    const BUILT_IN: &str = "Outfit (a que vem com o app)";
    egui::Grid::new(("style-grid", id)).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
        ui.label("Fonte do valor");
        own(ui, &mut style.font, &general.font, |ui, font| {
            font_choice(ui, &format!("font-{id}"), font, fonts, BUILT_IN);
        });
        ui.end_row();

        ui.label("Tamanho do valor");
        own(ui, &mut style.font_size, &general.font_size, |ui, size| {
            ui.add(egui::Slider::new(size, 12..=64));
        });
        ui.end_row();

        ui.label("Cor do valor");
        own(ui, &mut style.color, &general.color, |ui, color| {
            ui.color_edit_button_srgb(color);
        });
        ui.end_row();

        ui.label("Fonte do nome");
        own(ui, &mut style.label_font, &general.label_font, |ui, font| {
            font_choice(ui, &format!("label-font-{id}"), font, fonts, BUILT_IN);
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

        ui.label("Faixas de cor");
        own(ui, &mut style.ranges, &starting_ranges(kind, general), |ui, ranges| {
            ui.checkbox(&mut ranges.enabled, "Trocar a cor conforme o valor");
        });
        ui.end_row();

        if let Some(ranges) = style.ranges.as_mut().filter(|ranges| ranges.enabled) {
            ui.label("Sentido");
            ui.checkbox(&mut ranges.inverted, "O problema é o valor baixo (ventoinha, bomba)");
            ui.end_row();

            let (warn, critical) = if ranges.inverted {
                ("Atenção: igual ou abaixo de", "Crítico: igual ou abaixo de")
            } else {
                ("Atenção: a partir de", "Crítico: a partir de")
            };
            ui.label(warn);
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut ranges.warn).speed(1.0));
                ui.color_edit_button_srgb(&mut ranges.warn_color);
            });
            ui.end_row();

            ui.label(critical);
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut ranges.critical).speed(1.0));
                ui.color_edit_button_srgb(&mut ranges.critical_color);
            });
            ui.end_row();
        }
    });
    ui.weak("Fora das faixas vale a cor do valor. Os limites estão na unidade do sensor (%, °C, RPM, W).");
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
fn font_choice(ui: &mut egui::Ui, id: &str, value: &mut String, fonts: &[SystemFont], default: &str) {
    let current = if value.is_empty() {
        default.to_string()
    } else {
        match fonts.iter().find(|font| font.path.eq_ignore_ascii_case(value)) {
            Some(font) => font.name.clone(),
            None => value.clone(),
        }
    };
    egui::ComboBox::from_id_salt(id).width(260.0).height(320.0).selected_text(current).show_ui(ui, |ui| {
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
fn sensor_row(ui: &mut egui::Ui, row: &SensorRow, all: &[SensorRow], overlay: &mut OverlayConfig) {
    let mut shown = overlay.sensors.contains(&row.id);
    if ui.checkbox(&mut shown, "Tela").changed() {
        if shown {
            overlay.sensors.push(row.id.clone());
        } else {
            overlay.sensors.retain(|id| *id != row.id);
        }
    }

    if row.advanced {
        let mut listed = match &overlay.menu_sensors {
            Some(ids) => ids.contains(&row.id),
            None => row.common,
        };
        if ui.checkbox(&mut listed, "Menu").changed() {
            // Na primeira mudança a lista nasce com os sensores comuns.
            let ids = overlay.menu_sensors.get_or_insert_with(|| {
                all.iter().filter(|row| row.advanced && row.common).map(|row| row.id.clone()).collect()
            });
            if listed {
                ids.push(row.id.clone());
            } else {
                ids.retain(|id| *id != row.id);
            }
        }
    } else {
        // Os básicos estão sempre no menu.
        ui.weak("Menu");
    }

    ui.label(format!("{} ({})", row.name, kind_name(row.kind)));

    let mut label = overlay.labels.get(&row.id).cloned().unwrap_or_default();
    let edit = egui::TextEdit::singleline(&mut label)
        .hint_text(row.label.as_str())
        .char_limit(MAX_LABEL)
        .desired_width(130.0);
    if ui.add(edit).changed() {
        if label.trim().is_empty() {
            overlay.labels.remove(&row.id);
        } else {
            overlay.labels.insert(row.id.clone(), label);
        }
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
        egui::Panel::left("preview").exact_size(side + 32.0).resizable(false).show(ui, |ui| {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(title_text("Prévia do display", 15.0));
                ui.add_space(8.0);
                if let Some(texture) = &self.preview.texture {
                    ui.add(
                        egui::Image::from_texture(texture)
                            .fit_to_exact_size(egui::vec2(side, side))
                            // O display é redondo.
                            .corner_radius(side / 2.0),
                    );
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
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
                for (tab, title, _) in TABS {
                    ui.selectable_value(&mut self.tab, tab, title_text(title, 14.0));
                }
            });
            ui.add_space(6.0);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                match self.tab {
                    Tab::Display => self.display_tab(ui),
                    Tab::Backgrounds => self.backgrounds_tab(ui),
                    Tab::Sensors => self.sensors_tab(ui),
                    Tab::Appearance => self.appearance_tab(ui),
                    Tab::Lighting => self.lighting_tab(ui),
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
        common: true,
        advanced: false,
    });
    let advanced = catalog.iter().map(|sensor| SensorRow {
        id: sensor.full_id(),
        hardware: sensor.hardware.clone(),
        name: sensor.name.clone(),
        label: sensor.label(),
        kind: sensor.reading_kind(),
        common: sensor.in_menu(),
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
