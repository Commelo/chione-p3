//! O menu do ícone da bandeja.

use std::path::PathBuf;

use chione_config::{DisplayConfig, OverlayConfig, SourceConfig};
use chione_proto::{DisplayState, Rotation};
use chione_render::overlay::{Backdrop, Layout};
use chione_sensors::lhm::LhmSensor;
use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};

use crate::backgrounds::Backgrounds;
use crate::Result;

/// O display tem 8 níveis de brilho, de 0 (mais escuro) a 7 (mais claro).
/// O menu mostra do mais claro para o mais escuro.
const BRIGHTNESS_LEVELS: [u8; 8] = [7, 6, 5, 4, 3, 2, 1, 0];
const ROTATIONS: [Rotation; 4] =
    [Rotation::Deg0, Rotation::Deg90, Rotation::Deg180, Rotation::Deg270];
const SOLID_COLORS: [(&str, [u8; 3]); 6] = [
    ("Preto", [0, 0, 0]),
    ("Escuro", [20, 20, 40]),
    ("Azul", [20, 60, 160]),
    ("Vinho", [110, 15, 30]),
    ("Verde", [15, 110, 60]),
    ("Cinza", [90, 90, 90]),
];
const LAYOUTS: [(Layout, &str); 11] = [
    (Layout::Compact, "Texto: compacto"),
    (Layout::List, "Texto: lista"),
    (Layout::Grid, "Texto: grade"),
    (Layout::Large, "Texto: grande (só o primeiro sensor)"),
    (Layout::IconRows, "Ícones: ao lado do valor"),
    (Layout::IconStack, "Ícones: em cima do valor"),
    (Layout::IconLarge, "Ícones: grande (só o primeiro sensor)"),
    (Layout::IconSide, "Ícone e texto: em bloco"),
    (Layout::IconLine, "Ícone e texto: em linha"),
    (Layout::IconGrid, "Ícone e texto: grade"),
    (Layout::BothLarge, "Ícone e texto: grande (só o primeiro sensor)"),
];
const BACKDROPS: [(Backdrop, &str); 3] = [
    (Backdrop::None, "Sem fundo (texto com contorno)"),
    (Backdrop::Light, "Cartão claro"),
    (Backdrop::Dark, "Cartão escuro"),
];
const FONT_SIZES: [(u32, &str); 4] =
    [(24, "Pequena"), (30, "Média"), (36, "Grande"), (44, "Muito grande")];
const TEXT_COLORS: [(&str, [u8; 3]); 7] = [
    ("Branco", [255, 255, 255]),
    ("Ciano", [70, 220, 255]),
    ("Verde", [90, 230, 120]),
    ("Amarelo", [255, 220, 70]),
    ("Laranja", [255, 150, 50]),
    ("Rosa", [255, 110, 190]),
    ("Roxo", [185, 140, 255]),
];
/// O que o display mostra depois que o app fecha; o nome é o da configuração.
const ON_EXIT: [(&str, &str); 3] = [
    ("stored", "Mostrar o que está gravado no display"),
    ("factory", "Mostrar a animação de fábrica"),
    ("freeze", "Manter a última imagem parada"),
];
/// Zero significa sem limite.
const FPS_LIMITS: [u32; 5] = [0, 30, 20, 15, 10];

/// Texto de um nível de brilho, contado de 1 a 8 para quem usa.
pub fn brightness_label(level: u8) -> String {
    match level {
        7 => "8 (máximo)".to_string(),
        0 => "1 (mínimo)".to_string(),
        _ => (level + 1).to_string(),
    }
}

/// O que o usuário pediu ao clicar em um item.
pub enum Action {
    PickFile,
    /// Um arquivo da pasta de fundos.
    Background(PathBuf),
    OpenBackgrounds,
    RefreshBackgrounds,
    Solid([u8; 3]),
    Brightness(u8),
    Rotation(Rotation),
    MaxFps(u32),
    OnExit(&'static str),
    ToggleOverlay,
    ToggleSensor(String),
    /// Abre o processo auxiliar só para listar os sensores avançados.
    ScanAdvanced,
    ToggleScanExtras,
    RelaunchElevated,
    ToggleAutostart,
    /// Abre a janela de configuração, que é outro programa.
    OpenSettings,
    Layout(Layout),
    Backdrop(Backdrop),
    FontSize(u32),
    TextColor([u8; 3]),
    ToggleColorByValue,
    Quit,
}

pub struct AppMenu {
    pub menu: Menu,
    status: MenuItem,
    animated_menu: Submenu,
    videos_menu: Submenu,
    stills_menu: Submenu,
    /// Os arquivos da pasta de fundos; o último campo diz se é animado.
    backgrounds: Vec<(PathBuf, CheckMenuItem, usize)>,
    overlay: CheckMenuItem,
    sensors: Vec<(&'static str, CheckMenuItem)>,
    sensor_menu: Submenu,
    /// Posição, no menu de sensores, em que entram os sensores avançados.
    advanced_at: usize,
    /// Linhas, títulos e itens dos sensores avançados, na ordem em que estão
    /// no menu; recriados quando a lista de sensores chega.
    advanced_rows: Vec<Box<dyn IsMenuItem>>,
    advanced: Vec<(String, CheckMenuItem)>,
    scan_extras: CheckMenuItem,
    autostart: CheckMenuItem,
    layouts: Vec<(Layout, CheckMenuItem)>,
    backdrops: Vec<(Backdrop, CheckMenuItem)>,
    font_sizes: Vec<(u32, CheckMenuItem)>,
    text_colors: Vec<([u8; 3], CheckMenuItem)>,
    color_by_value: CheckMenuItem,
    brightness: Vec<(u8, CheckMenuItem)>,
    rotation: Vec<(Rotation, CheckMenuItem)>,
    fps: Vec<(u32, CheckMenuItem)>,
    on_exit: Vec<(&'static str, CheckMenuItem)>,
}

/// Cria um submenu em que cada opção é um item de marcar.
///
/// Devolve o submenu e os itens, cada um ao lado do valor que representa,
/// para dar para marcar depois o que está em uso.
fn check_submenu<T: Copy>(
    title: &str,
    kind: &str,
    options: impl IntoIterator<Item = (T, String)>,
) -> Result<(Submenu, Vec<(T, CheckMenuItem)>)> {
    let submenu = Submenu::new(title, true);
    let mut items = Vec::new();
    for (index, (value, label)) in options.into_iter().enumerate() {
        let item = CheckMenuItem::with_id(format!("{kind}:{index}"), label, true, false, None);
        submenu.append(&item)?;
        items.push((value, item));
    }
    Ok((submenu, items))
}

/// O valor da opção de número `index` de um submenu.
fn nth<T: Copy>(items: &[(T, CheckMenuItem)], index: &str) -> Option<T> {
    items.get(index.parse::<usize>().ok()?).map(|(value, _)| *value)
}

/// Marca só a opção cujo valor é o que está em uso.
fn mark<T: PartialEq>(items: &[(T, CheckMenuItem)], current: &T) {
    for (value, item) in items {
        item.set_checked(value == current);
    }
}

/// Nome da grandeza de um sensor avançado, para o texto do menu.
fn kind_name(kind: &str) -> &str {
    match kind {
        "temperature" => "temperatura",
        "fan" => "ventoinha",
        "power" => "potência",
        "load" => "uso",
        other => other,
    }
}

/// O que o menu acrescenta ao nome de um sensor escolhido que ficou fora da
/// tela porque o layout não comporta mais.
const HIDDEN_MARK: &str = "  (não cabe no layout)";

/// Marca um sensor conforme a configuração e avisa quando ele está
/// escolhido, mas além do que o layout mostra.
fn mark_sensor(item: &CheckMenuItem, id: &str, overlay: &OverlayConfig) {
    let position = overlay.sensors.iter().position(|chosen| chosen == id);
    item.set_checked(position.is_some());
    let hidden = position.is_some_and(|position| position >= overlay.capacity());
    let text = item.text();
    let wanted = sensor_text(&text, hidden);
    if wanted != text {
        item.set_text(wanted);
    }
}

/// O nome do sensor no menu, com ou sem o aviso de que está fora da tela.
fn sensor_text(text: &str, hidden: bool) -> String {
    let base = text.strip_suffix(HIDDEN_MARK).unwrap_or(text);
    if hidden {
        format!("{base}{HIDDEN_MARK}")
    } else {
        base.to_string()
    }
}

impl AppMenu {
    /// `elevated` diz se o app roda como administrador.
    pub fn new(elevated: bool) -> Result<Self> {
        let menu = Menu::new();

        // Linha de estado, só para leitura.
        let status = MenuItem::new("Procurando o display...", false, None);
        menu.append(&status)?;
        menu.append(&PredefinedMenuItem::separator())?;

        // Fundos: os arquivos da pasta de fundos, preenchidos depois.
        let backgrounds_menu = Submenu::new("Fundos", true);
        let animated_menu = Submenu::new("Animados", false);
        let videos_menu = Submenu::new("Vídeos", false);
        let stills_menu = Submenu::new("Estáticos", false);
        backgrounds_menu.append(&animated_menu)?;
        backgrounds_menu.append(&videos_menu)?;
        backgrounds_menu.append(&stills_menu)?;
        backgrounds_menu.append(&PredefinedMenuItem::separator())?;
        backgrounds_menu.append(&MenuItem::with_id("bgopen", "Abrir a pasta de fundos", true, None))?;
        backgrounds_menu.append(&MenuItem::with_id("bgrefresh", "Atualizar a lista", true, None))?;
        menu.append(&backgrounds_menu)?;
        menu.append(&MenuItem::with_id("pick", "Escolher imagem ou GIF...", true, None))?;

        let solid = Submenu::new("Cor sólida", true);
        for (index, (name, _)) in SOLID_COLORS.iter().enumerate() {
            solid.append(&MenuItem::with_id(format!("solid:{index}"), *name, true, None))?;
        }
        menu.append(&solid)?;

        // Sensores: quais mostrar e como.
        let sensor_menu = Submenu::new("Sensores", true);
        let overlay = CheckMenuItem::with_id("overlay", "Mostrar na tela", true, false, None);
        sensor_menu.append(&overlay)?;
        sensor_menu.append(&PredefinedMenuItem::separator())?;
        let mut sensors = Vec::new();
        for (id, label) in chione_sensors::CATALOG {
            let item = CheckMenuItem::with_id(format!("sensor:{id}"), label, true, false, None);
            sensor_menu.append(&item)?;
            sensors.push((id, item));
        }

        // Os sensores avançados entram aqui, na mesma lista, quando chegam.
        let advanced_at = sensor_menu.items().len();
        sensor_menu.append(&PredefinedMenuItem::separator())?;

        // Ações dos sensores avançados, lidos pelo processo auxiliar.
        let advanced_menu = Submenu::new("Sensores avançados", true);
        let note = if elevated {
            "Rodando como administrador"
        } else {
            "Sem administrador: faltam CPU, discos e placa-mãe"
        };
        advanced_menu.append(&MenuItem::new(note, false, None))?;
        advanced_menu.append(&MenuItem::with_id("scan", "Procurar sensores", true, None))?;
        let scan_extras = CheckMenuItem::with_id(
            "scanextras",
            "Incluir fonte, nobreak e controladoras na busca",
            true,
            false,
            None,
        );
        advanced_menu.append(&scan_extras)?;
        advanced_menu.append(&MenuItem::with_id(
            "elevate",
            "Reiniciar como administrador",
            !elevated,
            None,
        ))?;
        sensor_menu.append(&advanced_menu)?;

        let (layout_menu, layouts) =
            check_submenu("Layout", "layout", LAYOUTS.map(|(value, name)| (value, name.to_string())))?;
        sensor_menu.append(&layout_menu)?;
        let (backdrop_menu, backdrops) = check_submenu(
            "Fundo do texto",
            "backdrop",
            BACKDROPS.map(|(value, name)| (value, name.to_string())),
        )?;
        sensor_menu.append(&backdrop_menu)?;
        let (size_menu, font_sizes) = check_submenu(
            "Tamanho da letra",
            "size",
            FONT_SIZES.map(|(value, name)| (value, name.to_string())),
        )?;
        sensor_menu.append(&size_menu)?;
        let (color_menu, text_colors) = check_submenu(
            "Cor do valor",
            "color",
            TEXT_COLORS.map(|(name, value)| (value, name.to_string())),
        )?;
        sensor_menu.append(&color_menu)?;
        let color_by_value = CheckMenuItem::with_id(
            "colorbyvalue",
            "Amarelo e vermelho quando o valor está alto",
            true,
            false,
            None,
        );
        sensor_menu.append(&color_by_value)?;
        menu.append(&sensor_menu)?;
        menu.append(&PredefinedMenuItem::separator())?;

        let (brightness_menu, brightness) = check_submenu(
            "Brilho",
            "bri",
            BRIGHTNESS_LEVELS.map(|level| (level, brightness_label(level))),
        )?;
        menu.append(&brightness_menu)?;
        let (rotation_menu, rotation) = check_submenu(
            "Rotação",
            "rot",
            ROTATIONS.map(|value| (value, format!("{}°", value.degrees()))),
        )?;
        menu.append(&rotation_menu)?;
        let (fps_menu, fps) = check_submenu(
            "Limite de quadros por segundo",
            "fps",
            FPS_LIMITS.map(|value| {
                (value, if value == 0 { "Original do arquivo (sem limite)".to_string() } else { value.to_string() })
            }),
        )?;
        menu.append(&fps_menu)?;
        let (exit_menu, on_exit) = check_submenu(
            "Ao fechar o app",
            "exit",
            ON_EXIT.map(|(value, name)| (value, name.to_string())),
        )?;
        menu.append(&exit_menu)?;

        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&MenuItem::with_id("settings", "Configurações...", true, None))?;
        let autostart =
            CheckMenuItem::with_id("autostart", "Iniciar com o Windows", true, false, None);
        menu.append(&autostart)?;
        menu.append(&MenuItem::with_id("quit", "Sair", true, None))?;

        Ok(AppMenu {
            menu,
            status,
            animated_menu,
            videos_menu,
            stills_menu,
            backgrounds: Vec::new(),
            overlay,
            sensors,
            sensor_menu,
            advanced_at,
            advanced_rows: Vec::new(),
            advanced: Vec::new(),
            scan_extras,
            autostart,
            layouts,
            backdrops,
            font_sizes,
            text_colors,
            color_by_value,
            brightness,
            rotation,
            fps,
            on_exit,
        })
    }

    /// Traduz o identificador do item clicado em uma ação.
    pub fn action(&self, id: &str) -> Option<Action> {
        match id {
            "pick" => return Some(Action::PickFile),
            "bgopen" => return Some(Action::OpenBackgrounds),
            "bgrefresh" => return Some(Action::RefreshBackgrounds),
            "quit" => return Some(Action::Quit),
            "overlay" => return Some(Action::ToggleOverlay),
            "colorbyvalue" => return Some(Action::ToggleColorByValue),
            "scan" => return Some(Action::ScanAdvanced),
            "scanextras" => return Some(Action::ToggleScanExtras),
            "elevate" => return Some(Action::RelaunchElevated),
            "autostart" => return Some(Action::ToggleAutostart),
            "settings" => return Some(Action::OpenSettings),
            _ => {}
        }
        // Os outros identificadores têm a forma "tipo:valor".
        let (kind, value) = id.split_once(':')?;
        match kind {
            "solid" => {
                let (_, rgb) = SOLID_COLORS.get(value.parse::<usize>().ok()?)?;
                Some(Action::Solid(*rgb))
            }
            "bg" => {
                let (path, _, _) = self.backgrounds.get(value.parse::<usize>().ok()?)?;
                Some(Action::Background(path.clone()))
            }
            "sensor" => {
                let known = self.sensors.iter().any(|(id, _)| *id == value)
                    || self.advanced.iter().any(|(id, _)| id == value);
                known.then(|| Action::ToggleSensor(value.to_string()))
            }
            "layout" => nth(&self.layouts, value).map(Action::Layout),
            "backdrop" => nth(&self.backdrops, value).map(Action::Backdrop),
            "size" => nth(&self.font_sizes, value).map(Action::FontSize),
            "color" => nth(&self.text_colors, value).map(Action::TextColor),
            "bri" => nth(&self.brightness, value).map(Action::Brightness),
            "rot" => nth(&self.rotation, value).map(Action::Rotation),
            "fps" => nth(&self.fps, value).map(Action::MaxFps),
            "exit" => nth(&self.on_exit, value).map(Action::OnExit),
            _ => None,
        }
    }

    /// Refaz as listas de fundos com o que há na pasta.
    pub fn set_backgrounds(&mut self, found: &Backgrounds) -> Result<()> {
        let groups = [
            (&found.animated, &self.animated_menu),
            (&found.videos, &self.videos_menu),
            (&found.stills, &self.stills_menu),
        ];
        for (_, item, group) in self.backgrounds.drain(..) {
            groups[group].1.remove(&item)?;
        }
        for (group, (paths, submenu)) in groups.into_iter().enumerate() {
            for path in paths {
                // O menu mostra o nome do arquivo sem a extensão.
                let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy();
                let id = format!("bg:{}", self.backgrounds.len());
                let item = CheckMenuItem::with_id(id, name, true, false, None);
                submenu.append(&item)?;
                self.backgrounds.push((path.clone(), item, group));
            }
            submenu.set_enabled(!paths.is_empty());
        }
        Ok(())
    }

    /// Marca o fundo em uso, se ele for um arquivo da pasta de fundos.
    pub fn show_source(&self, source: &SourceConfig) {
        for (path, item, _) in &self.backgrounds {
            item.set_checked(matches!(source, SourceConfig::File { path: current } if current == path));
        }
    }

    /// Refaz a lista de sensores avançados.
    ///
    /// Eles ficam na mesma lista dos outros sensores, para escolher tudo em
    /// um lugar só. Cada peça do PC começa com uma linha e o nome dela.
    ///
    /// `chosen` é a lista que o usuário montou na janela de configuração;
    /// sem ela, entram os sensores mais comuns.
    pub fn set_advanced(&mut self, catalog: &[LhmSensor], chosen: Option<&[String]>) -> Result<()> {
        for row in self.advanced_rows.drain(..) {
            self.sensor_menu.remove(row.as_ref())?;
        }
        self.advanced.clear();

        // Agrupa por peça, mantendo a ordem em que cada uma aparece.
        let mut groups: Vec<(&str, Vec<&LhmSensor>)> = Vec::new();
        // Só os que o usuário marcou "No menu" na janela.
        let listed = |sensor: &&LhmSensor| chosen.is_some_and(|ids| ids.contains(&sensor.full_id()));
        for sensor in catalog.iter().filter(listed) {
            match groups.iter_mut().find(|(hardware, _)| *hardware == sensor.hardware) {
                Some((_, sensors)) => sensors.push(sensor),
                None => groups.push((&sensor.hardware, vec![sensor])),
            }
        }

        for (hardware, sensors) in groups {
            self.add_advanced_row(Box::new(PredefinedMenuItem::separator()))?;
            self.add_advanced_row(Box::new(MenuItem::new(hardware, false, None)))?;
            for sensor in sensors {
                let id = sensor.full_id();
                let text = format!("{} ({})", sensor.name, kind_name(&sensor.kind));
                let item = CheckMenuItem::with_id(format!("sensor:{id}"), text, true, false, None);
                self.add_advanced_row(Box::new(item.clone()))?;
                self.advanced.push((id, item));
            }
        }
        Ok(())
    }

    /// Põe mais uma linha no fim do trecho dos sensores avançados.
    fn add_advanced_row(&mut self, row: Box<dyn IsMenuItem>) -> Result<()> {
        let position = self.advanced_at + self.advanced_rows.len();
        self.sensor_menu.insert(row.as_ref(), position)?;
        self.advanced_rows.push(row);
        Ok(())
    }

    pub fn show_autostart(&self, enabled: bool) {
        self.autostart.set_checked(enabled);
    }

    /// Marca no menu o brilho e a rotação que o display está usando.
    pub fn show_state(&self, state: DisplayState) {
        mark(&self.brightness, &state.brightness);
        mark(&self.rotation, &state.rotation);
    }

    /// Marca no menu o que a configuração diz.
    ///
    /// O Windows inverte a marca sozinho ao clicar; aqui ela é regravada
    /// para valer sempre o que está na configuração.
    pub fn show_config(&self, display: &DisplayConfig, overlay: &OverlayConfig) {
        self.overlay.set_checked(overlay.enabled);
        for (id, item) in &self.sensors {
            mark_sensor(item, id, overlay);
        }
        for (id, item) in &self.advanced {
            mark_sensor(item, id, overlay);
        }
        mark(&self.layouts, &Layout::from_name(&overlay.layout).unwrap_or_default());
        mark(&self.backdrops, &Backdrop::from_name(&overlay.backdrop).unwrap_or_default());
        mark(&self.font_sizes, &overlay.font_size);
        mark(&self.text_colors, &overlay.color);
        self.color_by_value.set_checked(overlay.color_by_value);
        self.scan_extras.set_checked(overlay.scan_extras);
        mark(&self.fps, &display.max_fps);
        for (value, item) in &self.on_exit {
            item.set_checked(*value == display.on_exit);
        }
    }

    pub fn set_status(&self, text: &str) {
        self.status.set_text(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_sensor_gets_the_mark_once() {
        let marked = sensor_text("TEMP CPU", true);
        assert_eq!(marked, format!("TEMP CPU{HIDDEN_MARK}"));
        // Marcar de novo não repete o aviso; desmarcar devolve o nome.
        assert_eq!(sensor_text(&marked, true), marked);
        assert_eq!(sensor_text(&marked, false), "TEMP CPU");
        assert_eq!(sensor_text("TEMP CPU", false), "TEMP CPU");
    }
}
