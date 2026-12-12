//! App de bandeja não oficial para o display LCD do Chione P3.

// Sem esta linha o Windows abriria uma janela de terminal junto com o app.
#![windows_subsystem = "windows"]

mod autostart;
mod backgrounds;
mod dialog;
mod elevate;
mod instance;
mod lines;
mod log;
mod menu;
mod session;

use std::path::PathBuf;
use std::ptr::null_mut;
use std::time::{Duration, Instant, SystemTime};

use chione_config::{Config, LightingConfig, SourceConfig};
use chione_hid::{Command, Device, Event, SourceSpec};
use chione_proto::{DisplayState, Lighting, Rotation};
use chione_sensors::lhm::{self, LhmEvent};
use chione_sensors::{Reading, Sensors};
use tray_icon::menu::MenuEvent;
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostQuitMessage, SetTimer, TranslateMessage, MSG,
};

use instance::SingleInstance;
use menu::{Action, AppMenu};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const APP_NAME: &str = "Chione P3 Display by Commelo (não oficial)";
/// De quanto em quanto tempo o app confere os avisos da thread do display.
const POLL_MS: u32 = 250;
/// De quanto em quanto tempo os sensores são lidos.
const SENSOR_EVERY: Duration = Duration::from_secs(1);
/// Argumento do atalho: abre o app já mostrando a janela de configuração.
const OPEN_FLAG: &str = "--janela";
/// Por quanto tempo vale um pedido de abrir a janela deixado em arquivo.
const OPEN_VALID: Duration = Duration::from_secs(60);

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
    /// Data do arquivo de configuração na última vez que o app o leu ou
    /// gravou. Se mudar, foi a janela de configuração que gravou.
    config_time: Option<SystemTime>,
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
    /// A janela de configuração, enquanto estiver aberta.
    settings: Option<std::process::Child>,
    /// Onde ficam as leituras para a prévia da janela.
    readings_path: PathBuf,
    /// O arquivo que a janela regrava enquanto está aberta.
    window_path: PathBuf,
    /// Arquivo com que a janela de configuração pede uma busca de sensores.
    scan_path: PathBuf,
    /// Pedido de gravação na memória do display e o resultado dele.
    store_path: PathBuf,
    store_result_path: PathBuf,
    /// Onde fica anotado o que está gravado no display, e o arquivo cuja
    /// gravação está em andamento.
    stored_path: PathBuf,
    storing: Option<PathBuf>,
    /// Pedido do instalador para gravar um fundo quando o display conectar.
    first_store_path: PathBuf,
    /// O pedido da janela para abrir com o Windows e o estado que o app informa.
    autostart_path: PathBuf,
    autostart_state_path: PathBuf,
    /// Pedido, vindo do atalho, para mostrar a janela de configuração.
    open_path: PathBuf,
    /// Se o arquivo de leituras está sendo escrito.
    sharing: bool,
    /// Recebe o aviso de desligamento do Windows.
    _session: Option<session::Watch>,
    /// Garante que só este app fala com o display. Fica vazio por um
    /// instante ao reabrir o app como administrador.
    instance: Option<SingleInstance>,
}

fn run() -> Result<()> {
    let data_dir = chione_config::data_dir().ok_or("a pasta de dados do usuário não foi encontrada")?;
    // Aberto pelo atalho: o pedido fica em arquivo, para valer também
    // quando quem mostra a janela é outra cópia do app.
    let wants_window = std::env::args().skip(1).any(|arg| arg == OPEN_FLAG);
    if wants_window {
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = std::fs::write(data_dir.join(chione_config::OPEN_FILE), "1");
    }

    let Some(mut instance) = SingleInstance::acquire() else {
        // Outro app já está cuidando do display.
        return Ok(());
    };
    // Sem administrador, o atalho prefere a tarefa agendada, que abre o app
    // com o privilégio dos sensores avançados e sem o aviso de permissão.
    if wants_window && !elevate::is_elevated() {
        drop(instance);
        if autostart::run_task() {
            return Ok(());
        }
        let Some(again) = SingleInstance::acquire() else { return Ok(()) };
        instance = again;
    }

    log::init(&data_dir.join("chione.log"));
    log::write("iniciando");

    let config_path = data_dir.join("config.toml");
    let first_run = !config_path.exists();
    let (mut config, warning) = Config::load_or_default(&config_path);
    if let Some(warning) = warning {
        log::write(&warning);
    }
    if first_run {
        if let Some(installed) = std::env::current_exe()?.parent() {
            first_setup(installed, &data_dir);
        }
    }
    // Na primeira vez, o app já abre com o fundo que o instalador trouxe.
    let first = data_dir.join(chione_config::backgrounds::DIR).join(chione_config::backgrounds::FIRST);
    if first_run && first.is_file() {
        config.source = SourceConfig::File { path: first };
    }

    // Um arquivo passado na linha de comando substitui a imagem salva.
    let file = std::env::args_os().skip(1).find(|arg| !arg.to_string_lossy().starts_with("--"));
    if let Some(path) = file {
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
    let session = session::Watch::new(device.closer());
    if session.is_none() {
        log::write("o aviso de desligamento do Windows não será recebido");
    }
    let mut menu = AppMenu::new(elevated)?;
    menu.set_advanced(&catalog.sensors, config.overlay.menu_sensors.as_deref())?;
    menu.show_autostart(autostart::is_enabled());
    let backgrounds_dir = data_dir.join(chione_config::backgrounds::DIR);
    let _ = std::fs::create_dir_all(&backgrounds_dir);
    menu.set_backgrounds(&backgrounds::list(&backgrounds_dir))?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu.menu.clone()))
        // O menu fica no botão direito; dois cliques abrem a janela.
        .with_menu_on_left_click(false)
        .with_tooltip(APP_NAME)
        .with_icon(app_icon()?)
        .build()?;

    let mut app = App {
        config,
        config_time: None,
        config_path,
        device,
        menu,
        tray,
        sensors: Sensors::new(worker, catalog.sensors),
        backgrounds_dir,
        catalog_path,
        last_sample: Instant::now(),
        elevated,
        settings: None,
        readings_path: data_dir.join(chione_config::READINGS_FILE),
        window_path: data_dir.join(chione_config::WINDOW_FILE),
        scan_path: data_dir.join(chione_config::SCAN_FILE),
        store_path: data_dir.join(chione_config::STORE_FILE),
        store_result_path: data_dir.join(chione_config::STORE_RESULT_FILE),
        stored_path: data_dir.join(chione_config::STORED_FILE),
        storing: None,
        first_store_path: data_dir.join(chione_config::STORE_ON_CONNECT_FILE),
        autostart_path: data_dir.join(chione_config::AUTOSTART_FILE),
        autostart_state_path: data_dir.join(chione_config::AUTOSTART_STATE_FILE),
        open_path: data_dir.join(chione_config::OPEN_FILE),
        sharing: false,
        _session: session,
        instance: Some(instance),
    };
    app.show_config();
    app.device.send(Command::MaxFps(app.config.display.max_fps));
    app.device.send(Command::OnExit(exit_picture(&app.config.display.on_exit)));
    app.save_config();
    // Um pedido antigo da janela não vale; o da instalação, na primeira
    // vez, sim.
    if first_run {
        app.answer_autostart_request();
    }
    let _ = std::fs::remove_file(&app.autostart_path);
    app.share_autostart();
    app.answer_window_request();
    app.message_loop();

    log::write("encerrando");
    // A janela de configuração fecha junto com o app.
    if let Some(mut window) = app.settings.take() {
        let _ = window.kill();
    }
    let _ = std::fs::remove_file(&app.readings_path);
    // Um pedido de busca que ficou sem resposta não vale para a próxima vez.
    let _ = std::fs::remove_file(&app.scan_path);
    let _ = std::fs::remove_file(&app.store_path);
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

                while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                    if matches!(event, TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }) {
                        self.open_settings();
                    }
                }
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
                    self.reload_config();
                    self.answer_scan_request();
                    self.answer_store_request();
                    self.answer_autostart_request();
                    self.answer_window_request();
                    self.sample_sensors();
                    self.report_sensors();
                    self.send_overlay();
                    self.share_readings();
                }
            }
        }
    }

    /// Faz a busca de sensores pedida pela janela de configuração.
    fn answer_scan_request(&mut self) {
        if std::fs::remove_file(&self.scan_path).is_ok() {
            log::write("busca de sensores pedida pela janela de configuração");
            self.sensors.scan(self.config.overlay.scan_extras);
        }
    }

    /// Mostra a janela de configuração quando o atalho do app pede. Um
    /// pedido velho, que sobrou de outra vez, é só apagado.
    fn answer_window_request(&mut self) {
        let Some(time) = modified(&self.open_path) else { return };
        let _ = std::fs::remove_file(&self.open_path);
        if time.elapsed().map_or(true, |age| age < OPEN_VALID) {
            self.open_settings();
        }
    }

    /// Manda gravar na memória do display o arquivo pedido pela janela de
    /// configuração. O resultado chega depois, como aviso da thread do display.
    fn answer_store_request(&mut self) {
        let Ok(asked) = std::fs::read_to_string(&self.store_path) else { return };
        let _ = std::fs::remove_file(&self.store_path);
        let path = PathBuf::from(asked.trim());
        log::write(&format!("gravação na memória do display pedida: {}", path.display()));
        self.storing = Some(path.clone());
        self.device.send(Command::Store(path));
    }

    /// Grava na memória do display o fundo que o instalador pediu, agora que
    /// o display conectou. Vale uma vez: o pedido é apagado ao ser lido.
    fn answer_first_store(&mut self) {
        let Ok(asked) = std::fs::read_to_string(&self.first_store_path) else { return };
        let _ = std::fs::remove_file(&self.first_store_path);
        let path = PathBuf::from(asked.trim());
        log::write(&format!("gravação na memória do display pedida pelo instalador: {}", path.display()));
        self.storing = Some(path.clone());
        self.device.send(Command::Store(path));
    }

    /// Deixa o resultado da gravação para a janela de configuração ler.
    fn answer_store(&self, result: &str) {
        if let Err(err) = std::fs::write(&self.store_result_path, result) {
            log::write(&format!("resultado da gravação não foi salvo: {err}"));
        }
    }

    /// Lê os sensores que aparecem na tela; com o texto desligado, nenhum.
    fn sample_sensors(&mut self) {
        let overlay = &self.config.overlay;
        // Sensor escolhido que não cabe no layout não é lido.
        let ids: &[String] = if overlay.enabled { overlay.shown_sensors() } else { &[] };
        self.sensors.sample(ids);
    }

    /// Reage ao que o processo auxiliar de sensores avisou.
    fn report_sensors(&mut self) {
        for event in self.sensors.poll() {
            match event {
                // Aberto só para os sensores em uso: a lista guardada e o
                // menu continuam com a última busca completa.
                LhmEvent::Started(catalog) if catalog.partial => {
                    log::write(&format!(
                        "sensores avançados: abertos só os em uso ({} lidos){}",
                        catalog.sensors.len(),
                        if catalog.admin { "" } else { " (sem administrador)" }
                    ));
                }
                LhmEvent::Started(catalog) => {
                    log::write(&format!(
                        "sensores avançados: {} encontrados{}",
                        catalog.sensors.len(),
                        if catalog.admin { "" } else { " (sem administrador)" }
                    ));
                    if let Err(err) = lhm::save_catalog(&self.catalog_path, &catalog) {
                        log::write(&format!("lista de sensores não foi salva: {err}"));
                    }
                    let chosen = self.config.overlay.menu_sensors.as_deref();
                    if let Err(err) = self.menu.set_advanced(&catalog.sensors, chosen) {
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

    /// Atende o pedido da janela de configuração para abrir, ou não, junto
    /// com o Windows.
    fn answer_autostart_request(&mut self) {
        let Ok(asked) = std::fs::read_to_string(&self.autostart_path) else { return };
        let _ = std::fs::remove_file(&self.autostart_path);
        if (asked.trim() == "1") != autostart::is_enabled() {
            self.toggle_autostart();
        }
    }

    /// Deixa para a janela de configuração ler se o app abre com o Windows.
    fn share_autostart(&self) {
        let state = if autostart::is_enabled() { "1" } else { "0" };
        let _ = std::fs::write(&self.autostart_state_path, state);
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
        self.share_autostart();
    }

    /// As leituras dos sensores que aparecem na tela.
    fn readings(&self) -> Vec<Reading> {
        self.sensors.read(self.config.overlay.shown_sensors())
    }

    /// Enquanto a janela de configuração está aberta, deixa as leituras em
    /// um arquivo para a prévia dela mostrar os valores reais.
    fn share_readings(&mut self) {
        // A janela avisa que está aberta regravando um arquivo a cada segundo.
        let open = modified(&self.window_path)
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(3));
        if !open {
            if self.sharing {
                self.sharing = false;
                let _ = std::fs::remove_file(&self.readings_path);
            }
            return;
        }
        self.sharing = true;
        let text: String = self.readings().iter().map(lines::encode).collect();
        let _ = std::fs::write(&self.readings_path, text);
    }

    /// Manda para a thread do display o texto atual dos sensores.
    fn send_overlay(&self) {
        let config = &self.config.overlay;
        let lines = if config.enabled {
            self.readings().iter().map(|reading| lines::line(config, reading)).collect()
        } else {
            Vec::new()
        };
        self.device.send(Command::Overlay(lines::overlay(config, lines)));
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
            Action::ScanAdvanced => self.sensors.scan(self.config.overlay.scan_extras),
            Action::ToggleScanExtras => {
                self.config.overlay.scan_extras = !self.config.overlay.scan_extras;
            }
            Action::OpenSettings => {
                self.open_settings();
                return;
            }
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
                self.send_lighting();
                self.answer_first_store();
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
            Event::Stored(frames) => {
                log::write(&format!("gravado na memória do display: {frames} quadros"));
                if let Some(path) = self.storing.take() {
                    let _ = std::fs::write(&self.stored_path, path.to_string_lossy().as_bytes());
                }
                self.answer_store(chione_config::STORE_OK);
            }
            Event::StoreFailed(reason) => {
                log::write(&format!("gravação na memória do display falhou: {reason}"));
                self.storing = None;
                self.answer_store(&reason);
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

    /// Aplica a iluminação da configuração, se o usuário pediu que o app
    /// cuide dela.
    fn send_lighting(&self) {
        if let Some(lighting) = lighting(&self.config.lighting) {
            log::write(&format!(
                "iluminação: {}, efeito {}, brilho {}, velocidade {}",
                if lighting.internal { "efeito do cooler" } else { "segue a placa-mãe" },
                lighting.effect,
                lighting.brightness,
                lighting.speed,
            ));
            self.device.send(Command::Lighting(lighting));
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

    fn save_config(&mut self) {
        if let Err(err) = self.config.save(&self.config_path) {
            log::write(&format!("configuração não foi salva: {err}"));
        }
        self.config_time = modified(&self.config_path);
    }

    /// Abre a janela de configuração, que fica ao lado do app.
    fn open_settings(&mut self) {
        // Já aberta: não abre outra.
        if let Some(window) = &mut self.settings {
            if matches!(window.try_wait(), Ok(None)) {
                return;
            }
        }
        let opened = std::env::current_exe()
            .map(|exe| exe.with_file_name("chione-settings.exe"))
            .and_then(|exe| std::process::Command::new(exe).spawn());
        match opened {
            Ok(window) => self.settings = Some(window),
            Err(err) => {
                log::write(&format!("a janela de configuração não abriu: {err}"));
                self.set_status("A janela de configuração não abriu");
            }
        }
    }

    /// Aplica o que a janela de configuração gravou no arquivo.
    fn reload_config(&mut self) {
        let time = modified(&self.config_path);
        if time == self.config_time {
            return;
        }
        self.config_time = time;
        // Arquivo pela metade ou inválido: fica com o que já está valendo.
        let Ok(new) = Config::load(&self.config_path) else { return };
        if new == self.config {
            return;
        }
        let old = std::mem::replace(&mut self.config, new);
        let (was, now) = (&old.display, &self.config.display);
        if old.source != self.config.source {
            self.device.send(Command::Source(source_spec(&self.config.source)));
        }
        if was.max_fps != now.max_fps {
            self.device.send(Command::MaxFps(now.max_fps));
        }
        if was.brightness != now.brightness {
            self.device.send(Command::Brightness(now.brightness));
        }
        if was.rotation != now.rotation {
            if let Some(rotation) = Rotation::from_degrees(now.rotation) {
                self.device.send(Command::Rotation(rotation));
            }
        }
        if was.on_exit != now.on_exit {
            self.device.send(Command::OnExit(exit_picture(&now.on_exit)));
        }
        if old.lighting != self.config.lighting {
            self.send_lighting();
        }
        if old.overlay.menu_sensors != self.config.overlay.menu_sensors {
            let chosen = self.config.overlay.menu_sensors.as_deref();
            if let Err(err) = self.menu.set_advanced(self.sensors.catalog(), chosen) {
                log::write(&format!("menu de sensores não foi atualizado: {err}"));
            }
        }
        self.show_config();
        self.send_overlay();
    }
}

/// Na primeira vez de cada usuário, traz para a pasta de dados o que o
/// instalador deixou ao lado do executável: os fundos e as escolhas feitas
/// na instalação. `installed` é a pasta do executável.
fn first_setup(installed: &std::path::Path, data_dir: &std::path::Path) {
    let backgrounds_dir = data_dir.join(chione_config::backgrounds::DIR);
    if let Ok(entries) = std::fs::read_dir(installed.join(chione_config::backgrounds::DIR)) {
        let _ = std::fs::create_dir_all(&backgrounds_dir);
        let mut copied = 0;
        for entry in entries.flatten() {
            let target = backgrounds_dir.join(entry.file_name());
            if entry.path().is_file() && !target.exists() && std::fs::copy(entry.path(), &target).is_ok() {
                copied += 1;
            }
        }
        log::write(&format!("primeira vez: {copied} fundos copiados da instalação"));
    }
    let stored = backgrounds_dir.join(chione_config::backgrounds::FIRST_STORED);
    if installed.join(chione_config::INSTALLED_STORE_FILE).exists() && stored.is_file() {
        let _ = std::fs::write(data_dir.join(chione_config::STORE_ON_CONNECT_FILE), stored.to_string_lossy().as_bytes());
    }
    if installed.join(chione_config::INSTALLED_AUTOSTART_FILE).exists() {
        let _ = std::fs::write(data_dir.join(chione_config::AUTOSTART_FILE), "1");
    }
}

/// Traduz a iluminação da configuração para o comando do cooler. `None`
/// quando o app não deve mexer nela.
fn lighting(config: &LightingConfig) -> Option<Lighting> {
    let internal = match config.mode.as_str() {
        "board" => false,
        "effect" => true,
        _ => return None,
    };
    Some(Lighting {
        internal,
        effect: config.effect,
        brightness: config.brightness,
        speed: config.speed,
        reversed: config.reversed,
    })
}

/// Data da última gravação de um arquivo, se ele existir.
fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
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

/// O ícone do app na bandeja, gerado por `scripts/icone.py`.
fn app_icon() -> Result<Icon> {
    const SIZE: u32 = 32;
    let rgba = include_bytes!("../../../assets/icone-32.rgba").to_vec();
    Ok(Icon::from_rgba(rgba, SIZE, SIZE)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_setup_brings_backgrounds_and_choices() {
        let base = std::env::temp_dir().join(format!("chione-primeira-vez-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (installed, data) = (base.join("app"), base.join("dados"));
        let backgrounds = installed.join(chione_config::backgrounds::DIR);
        std::fs::create_dir_all(&backgrounds).unwrap();
        std::fs::create_dir_all(data.join(chione_config::backgrounds::DIR)).unwrap();
        std::fs::write(backgrounds.join(chione_config::backgrounds::FIRST), "arco").unwrap();
        std::fs::write(backgrounds.join(chione_config::backgrounds::FIRST_STORED), "nome").unwrap();
        // O que a pessoa já tinha na pasta de fundos não é sobrescrito.
        let kept = data.join(chione_config::backgrounds::DIR).join(chione_config::backgrounds::FIRST);
        std::fs::write(&kept, "meu").unwrap();

        first_setup(&installed, &data);
        let stored = data.join(chione_config::backgrounds::DIR).join(chione_config::backgrounds::FIRST_STORED);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "meu");
        assert_eq!(std::fs::read_to_string(&stored).unwrap(), "nome");
        // Sem as marcas do instalador, nada é pedido.
        assert!(!data.join(chione_config::STORE_ON_CONNECT_FILE).exists());
        assert!(!data.join(chione_config::AUTOSTART_FILE).exists());

        std::fs::write(installed.join(chione_config::INSTALLED_STORE_FILE), "").unwrap();
        std::fs::write(installed.join(chione_config::INSTALLED_AUTOSTART_FILE), "").unwrap();
        first_setup(&installed, &data);
        let asked = std::fs::read_to_string(data.join(chione_config::STORE_ON_CONNECT_FILE)).unwrap();
        assert_eq!(PathBuf::from(asked), stored);
        assert_eq!(std::fs::read_to_string(data.join(chione_config::AUTOSTART_FILE)).unwrap(), "1");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lighting_follows_the_chosen_mode() {
        let mut config = LightingConfig::default();
        // Por padrão o app não mexe na iluminação.
        assert_eq!(lighting(&config), None);
        config.mode = "effect".into();
        let sent = lighting(&config).unwrap();
        assert!(sent.internal);
        assert_eq!((sent.effect, sent.brightness, sent.speed), (8, 7, 4));
        config.mode = "board".into();
        assert!(!lighting(&config).unwrap().internal);
    }

    #[test]
    fn effect_list_matches_the_protocol() {
        let mut shown: Vec<u8> = chione_config::LIGHT_EFFECTS.iter().map(|(code, _)| *code).collect();
        let mut known: Vec<u8> = chione_proto::LIGHT_EFFECTS.iter().map(|(code, _)| *code).collect();
        known.push(chione_proto::LIGHT_OFF);
        shown.sort();
        known.sort();
        assert_eq!(shown, known);
    }
}
