//! App de bandeja não oficial para o display LCD do Chione P3.

// Sem esta linha o Windows abriria uma janela de terminal junto com o app.
#![windows_subsystem = "windows"]

mod autostart;
mod backgrounds;
mod dialog;
mod elevate;
mod instance;
mod log;
mod menu;

use std::path::PathBuf;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use chione_config::{Config, SourceConfig};
use chione_hid::{Command, Device, Event, SourceSpec};
use chione_proto::{DisplayState, Rotation};
use chione_render::overlay::{Backdrop, Layout, Overlay, OverlayLine};
use chione_sensors::lhm::{self, LhmEvent};
use chione_sensors::{Kind, Reading, Sensors};
use tray_icon::menu::MenuEvent;
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostQuitMessage, SetTimer, TranslateMessage, MSG,
};

use instance::SingleInstance;
use menu::{Action, AppMenu};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const APP_NAME: &str = "Chione P3 (não oficial)";
/// De quanto em quanto tempo o app confere os avisos da thread do display.
const POLL_MS: u32 = 250;
/// De quanto em quanto tempo os sensores são lidos.
const SENSOR_EVERY: Duration = Duration::from_secs(1);
/// Cores do valor quando ele está alto.
const WARN_COLOR: [u8; 3] = [255, 214, 64];
const CRITICAL_COLOR: [u8; 3] = [255, 82, 82];

fn main() {
    if let Err(err) = run() {
        log::write(&format!("erro fatal: {err}"));
        std::process::exit(1);
    }
}

/// Tudo o que o app precisa enquanto roda.
struct App {
    config: Config,
    config_path: PathBuf,
    device: Device,
    menu: AppMenu,
    tray: TrayIcon,
    sensors: Sensors,
    /// A pasta de fundos que o menu lista.
    backgrounds_dir: PathBuf,
    /// Onde fica guardada a lista de sensores avançados.
    catalog_path: PathBuf,
    last_sample: Instant,
    elevated: bool,
    /// Garante que só este app fala com o display. Fica vazio por um
    /// instante ao reabrir o app como administrador.
    instance: Option<SingleInstance>,
}

fn run() -> Result<()> {
    let Some(instance) = SingleInstance::acquire() else {
        // Outro app já está cuidando do display.
        return Ok(());
    };

    let data_dir = chione_config::data_dir().ok_or("a pasta de dados do usuário não foi encontrada")?;
    log::init(&data_dir.join("chione.log"));
    log::write("iniciando");

    let config_path = data_dir.join("config.toml");
    let (mut config, warning) = Config::load_or_default(&config_path);
    if let Some(warning) = warning {
        log::write(&warning);
    }

    // Um arquivo passado na linha de comando substitui a imagem salva.
    if let Some(path) = std::env::args_os().nth(1) {
        config.source = SourceConfig::File { path: PathBuf::from(path) };
    }

    let elevated = elevate::is_elevated();
    if elevated {
        log::write("rodando como administrador");
    }
    match autostart::upgrade(elevated) {
        Ok(true) => log::write("abertura com o Windows passou para a tarefa agendada"),
        Ok(false) => {}
        Err(reason) => log::write(&format!("tarefa agendada não foi criada: {reason}")),
    }

    // O processo auxiliar de sensores fica em uma pasta ao lado do app.
    let worker = std::env::current_exe()?.with_file_name("sensorworker").join("sensorworker.exe");
    let catalog_path = data_dir.join("lhm-sensors.json");
    let catalog = lhm::load_catalog(&catalog_path).unwrap_or_default();

    let device = Device::spawn(source_spec(&config.source));
    let mut menu = AppMenu::new(elevated)?;
    menu.set_advanced(&catalog.sensors)?;
    menu.show_autostart(autostart::is_enabled());
    let backgrounds_dir = data_dir.join("fundos");
    let _ = std::fs::create_dir_all(&backgrounds_dir);
    menu.set_backgrounds(&backgrounds::list(&backgrounds_dir))?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu.menu.clone()))
        .with_tooltip(APP_NAME)
        .with_icon(app_icon()?)
        .build()?;

    let mut app = App {
        config,
        config_path,
        device,
        menu,
        tray,
        sensors: Sensors::new(worker, catalog.sensors),
        backgrounds_dir,
        catalog_path,
        last_sample: Instant::now(),
        elevated,
        instance: Some(instance),
    };
    app.show_config();
    app.device.send(Command::MaxFps(app.config.display.max_fps));
    app.device.send(Command::OnExit(exit_picture(&app.config.display.on_exit)));
    app.save_config();
    app.message_loop();

    log::write("encerrando");
    app.device.shutdown();
    Ok(())
}

impl App {
    /// O laço de mensagens do Windows.
    ///
    /// O ícone da bandeja só responde a cliques enquanto este laço roda. Um
    /// temporizador acorda o laço de tempos em tempos para ler os avisos da
    /// thread do display.
    fn message_loop(&mut self) {
        // SAFETY: chamadas simples à API do Windows, na thread dona da fila
        // de mensagens; `msg` é uma struct de dados que o Windows preenche.
        unsafe {
            SetTimer(null_mut(), 0, POLL_MS, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);

                while let Ok(event) = MenuEvent::receiver().try_recv() {
                    match self.menu.action(event.id.0.as_str()) {
                        Some(Action::Quit) => PostQuitMessage(0),
                        Some(Action::RelaunchElevated) => {
                            if self.relaunch_elevated() {
                                PostQuitMessage(0);
                            }
                        }
                        Some(action) => self.apply(action),
                        None => {}
                    }
                }
                while let Ok(event) = self.device.events.try_recv() {
                    self.report(event);
                }
                if self.last_sample.elapsed() >= SENSOR_EVERY {
                    self.last_sample = Instant::now();
                    self.sample_sensors();
                    self.report_sensors();
                    self.send_overlay();
                }
            }
        }
    }

    /// Lê os sensores que estão em uso; com o texto desligado, nenhum.
    fn sample_sensors(&mut self) {
        let overlay = &self.config.overlay;
        let ids: &[String] = if overlay.enabled { &overlay.sensors } else { &[] };
        self.sensors.sample(ids);
    }

    /// Reage ao que o processo auxiliar de sensores avisou.
    fn report_sensors(&mut self) {
        for event in self.sensors.poll() {
            match event {
                LhmEvent::Started(catalog) => {
                    log::write(&format!(
                        "sensores avançados: {} encontrados{}",
                        catalog.sensors.len(),
                        if catalog.admin { "" } else { " (sem administrador)" }
                    ));
                    if let Err(err) = lhm::save_catalog(&self.catalog_path, &catalog) {
                        log::write(&format!("lista de sensores não foi salva: {err}"));
                    }
                    if let Err(err) = self.menu.set_advanced(&catalog.sensors) {
                        log::write(&format!("menu de sensores não foi atualizado: {err}"));
                    }
                    self.show_config();
                }
                LhmEvent::Failed(reason) => {
                    log::write(&format!("sensores avançados falharam: {reason}"));
                }
            }
        }
    }

    /// Reabre o app como administrador. Devolve `true` se a cópia nova abriu
    /// e esta deve sair.
    fn relaunch_elevated(&mut self) -> bool {
        // Solta o nome de instância única, senão a cópia nova sairia na hora.
        self.instance = None;
        if elevate::relaunch_elevated() {
            log::write("reabrindo como administrador");
            return true;
        }
        self.instance = SingleInstance::acquire();
        self.set_status("O Windows não abriu o app como administrador");
        false
    }

    /// Liga ou desliga a abertura junto com o Windows.
    fn toggle_autostart(&self) {
        let result = if autostart::is_enabled() {
            autostart::disable()
        } else {
            autostart::enable(self.elevated)
        };
        match result {
            Ok(()) => log::write(if autostart::is_enabled() {
                "abertura com o Windows ligada"
            } else {
                "abertura com o Windows desligada"
            }),
            Err(reason) => {
                log::write(&format!("abertura com o Windows não mudou: {reason}"));
                self.set_status(&format!("Falhou: {reason}"));
            }
        }
        self.menu.show_autostart(autostart::is_enabled());
    }

    /// Manda para a thread do display o texto atual dos sensores.
    fn send_overlay(&self) {
        let config = &self.config.overlay;
        let lines = if config.enabled {
            self.sensors
                .read(&config.sensors)
                .into_iter()
                .map(|reading| OverlayLine {
                    color: value_color(&reading, config.color, config.color_by_value),
                    label: reading.label,
                    text: reading.text,
                })
                .collect()
        } else {
            Vec::new()
        };
        self.device.send(Command::Overlay(Overlay {
            lines,
            layout: Layout::from_name(&config.layout).unwrap_or_default(),
            backdrop: Backdrop::from_name(&config.backdrop).unwrap_or_default(),
            font_size: config.font_size,
        }));
    }

    /// Guarda a escolha na configuração e pede a mudança à thread do display.
    fn apply(&mut self, action: Action) {
        match action {
            Action::PickFile => {
                let Some(picked) = dialog::pick_image() else { return };
                // O arquivo escolhido é copiado para a pasta de fundos, para
                // ficar no menu e não sumir se o original for apagado.
                let path = match backgrounds::import(&self.backgrounds_dir, &picked) {
                    Ok(copy) => {
                        self.refresh_backgrounds();
                        copy
                    }
                    Err(err) => {
                        log::write(&format!("arquivo não foi copiado para a pasta de fundos: {err}"));
                        picked
                    }
                };
                self.config.source = SourceConfig::File { path };
                self.device.send(Command::Source(source_spec(&self.config.source)));
            }
            Action::Background(path) => {
                self.config.source = SourceConfig::File { path };
                self.device.send(Command::Source(source_spec(&self.config.source)));
            }
            Action::OpenBackgrounds => {
                if !backgrounds::open(&self.backgrounds_dir) {
                    self.set_status("A pasta de fundos não abriu");
                }
            }
            Action::RefreshBackgrounds => self.refresh_backgrounds(),
            Action::Solid(rgb) => {
                self.config.source = SourceConfig::Solid { rgb };
                self.device.send(Command::Source(source_spec(&self.config.source)));
            }
            Action::Brightness(level) => {
                self.config.display.brightness = level;
                self.device.send(Command::Brightness(level));
            }
            Action::Rotation(rotation) => {
                self.config.display.rotation = rotation.degrees();
                self.device.send(Command::Rotation(rotation));
            }
            Action::MaxFps(fps) => {
                self.config.display.max_fps = fps;
                self.device.send(Command::MaxFps(fps));
            }
            Action::OnExit(choice) => {
                self.config.display.on_exit = choice.to_string();
                self.device.send(Command::OnExit(exit_picture(choice)));
            }
            Action::Layout(layout) => self.config.overlay.layout = layout.name().to_string(),
            Action::Backdrop(backdrop) => self.config.overlay.backdrop = backdrop.name().to_string(),
            Action::FontSize(size) => self.config.overlay.font_size = size,
            Action::TextColor(color) => self.config.overlay.color = color,
            Action::ToggleColorByValue => {
                self.config.overlay.color_by_value = !self.config.overlay.color_by_value;
            }
            Action::ToggleOverlay => {
                self.config.overlay.enabled = !self.config.overlay.enabled;
            }
            Action::ToggleSensor(id) => {
                let chosen = &mut self.config.overlay.sensors;
                match chosen.iter().position(|current| *current == id) {
                    Some(index) => {
                        chosen.remove(index);
                    }
                    None => chosen.push(id),
                }
            }
            Action::ScanAdvanced => self.sensors.scan(),
            Action::ToggleAutostart => self.toggle_autostart(),
            // Tratados no laço de mensagens, porque encerram o app.
            Action::Quit | Action::RelaunchElevated => {}
        }
        self.show_config();
        self.send_overlay();
        self.save_config();
    }

    /// Refaz no menu a lista da pasta de fundos.
    fn refresh_backgrounds(&mut self) {
        let found = backgrounds::list(&self.backgrounds_dir);
        if let Err(err) = self.menu.set_backgrounds(&found) {
            log::write(&format!("menu de fundos não foi atualizado: {err}"));
        }
    }

    /// Reage ao que a thread do display avisou.
    fn report(&mut self, event: Event) {
        match event {
            Event::Connected(state) => {
                log::write(&format!(
                    "display conectado: brilho {} (byte {}), rotação {}°",
                    state.brightness,
                    state.wire_brightness,
                    state.rotation.degrees()
                ));
                self.show_state(state);
                self.enforce_config(state);
            }
            Event::State(state) => self.show_state(state),
            Event::Disconnected(reason) => {
                log::write(&format!("display desconectado: {reason}"));
                self.set_status("Display não encontrado");
            }
            Event::SourceFailed(reason) => {
                log::write(&format!("arquivo não abriu: {reason}"));
                self.set_status(&format!("Não foi possível abrir o arquivo: {reason}"));
            }
            Event::CommandFailed(reason) => {
                log::write(&format!("comando falhou: {reason}"));
                self.set_status(&format!("Falhou: {reason}"));
            }
        }
    }

    /// Faz o display seguir a configuração salva.
    ///
    /// O display guarda o último brilho e rotação recebidos, mas outro
    /// programa pode ter mudado isso desde a última vez.
    fn enforce_config(&self, state: DisplayState) {
        let wanted = &self.config.display;
        if state.brightness != wanted.brightness {
            self.device.send(Command::Brightness(wanted.brightness));
        }
        let rotation = Rotation::from_degrees(wanted.rotation).unwrap_or_default();
        if state.rotation != rotation {
            self.device.send(Command::Rotation(rotation));
        }
    }

    fn show_state(&self, state: DisplayState) {
        self.menu.show_state(state);
        self.set_status(&format!(
            "Conectado: brilho {}, rotação {}°",
            menu::brightness_label(state.brightness),
            state.rotation.degrees()
        ));
    }

    fn set_status(&self, text: &str) {
        self.menu.set_status(text);
        // A dica aparece ao passar o mouse sobre o ícone.
        let _ = self.tray.set_tooltip(Some(format!("{APP_NAME}\n{text}")));
    }

    fn show_config(&self) {
        self.menu.show_config(&self.config.display, &self.config.overlay);
        self.menu.show_source(&self.config.source);
    }

    fn save_config(&self) {
        if let Err(err) = self.config.save(&self.config_path) {
            log::write(&format!("configuração não foi salva: {err}"));
        }
    }
}

/// A cor do valor de uma leitura: a escolhida pelo usuário ou, se ele quiser,
/// amarelo e vermelho quando o valor está alto.
fn value_color(reading: &Reading, base: [u8; 3], by_value: bool) -> [u8; 3] {
    if !by_value {
        return base;
    }
    let (warn, critical) = match reading.kind {
        Kind::Percent => (75.0, 90.0),
        Kind::Temperature => (70.0, 85.0),
        // Rotação e potência não têm um limite que sirva para todo PC.
        Kind::Fan | Kind::Power | Kind::Other => return base,
    };
    if reading.value >= critical {
        CRITICAL_COLOR
    } else if reading.value >= warn {
        WARN_COLOR
    } else {
        base
    }
}

/// Traduz a escolha de "ao fechar o app" no número que o display entende:
/// 1 é o conteúdo gravado pelo usuário, 0 a animação de fábrica, e `None`
/// deixa a última imagem parada.
fn exit_picture(choice: &str) -> Option<u8> {
    match choice {
        "stored" => Some(1),
        "factory" => Some(0),
        _ => None,
    }
}

/// Traduz a fonte salva na configuração para o pedido que a thread entende.
fn source_spec(source: &SourceConfig) -> SourceSpec {
    match source {
        SourceConfig::File { path } => SourceSpec::File(path.clone()),
        SourceConfig::Solid { rgb } => SourceSpec::Solid(*rgb),
    }
}

/// Desenha o ícone do app: um anel claro em fundo transparente.
fn app_icon() -> Result<Icon> {
    const SIZE: u32 = 32;
    let center = (SIZE as f32 - 1.0) / 2.0;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let distance = ((x as f32 - center).powi(2) + (y as f32 - center).powi(2)).sqrt();
            let in_ring = (9.0..=14.0).contains(&distance);
            rgba.extend_from_slice(if in_ring { &[70, 200, 255, 255] } else { &[0, 0, 0, 0] });
        }
    }
    Ok(Icon::from_rgba(rgba, SIZE, SIZE)?)
}
