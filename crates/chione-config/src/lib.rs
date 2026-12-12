//! Configuração do app, guardada em um arquivo TOML.
//!
//! O arquivo é regravado a cada mudança, e não só ao sair: assim a escolha
//! sobrevive a um desligamento brusco ou a fechar pelo Gerenciador de Tarefas.

pub mod backgrounds;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Nível de brilho mais alto que o display aceita.
const MAX_BRIGHTNESS: u8 = 7;

/// `#[serde(default)]` faz qualquer campo ausente no arquivo assumir o valor
/// padrão, então arquivos de versões antigas continuam abrindo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub display: DisplayConfig,
    pub source: SourceConfig,
    pub overlay: OverlayConfig,
    pub lighting: LightingConfig,
}

/// A iluminação das ventoinhas e da bomba.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingConfig {
    /// "keep" (o app não mexe na iluminação), "board" (segue o conector ARGB
    /// da placa-mãe) ou "effect" (o efeito do cooler escolhido abaixo).
    pub mode: String,
    /// Código do efeito; ver [`LIGHT_EFFECTS`].
    pub effect: u8,
    /// De 0 a 7.
    pub brightness: u8,
    /// De 0 a 7.
    pub speed: u8,
    /// Inverte o sentido do efeito.
    pub reversed: bool,
}

impl Default for LightingConfig {
    fn default() -> Self {
        LightingConfig { mode: "keep".into(), effect: 8, brightness: 7, speed: 4, reversed: false }
    }
}

/// O efeito que apaga a iluminação.
pub const LIGHT_OFF: u8 = 29;

/// Os efeitos do cooler, com o código do protocolo e o nome mostrado.
pub const LIGHT_EFFECTS: [(u8, &str); 30] = [
    (0, "Cor fixa: vermelho"),
    (1, "Cor fixa: verde"),
    (2, "Cor fixa: azul"),
    (3, "Cor fixa: ciano"),
    (4, "Cor fixa: magenta"),
    (5, "Cor fixa: amarelo"),
    (6, "Cor fixa: branco"),
    (8, "Arco-íris"),
    (16, "Espectro 1"),
    (23, "Espectro 2"),
    (7, "Fluxo 1"),
    (13, "Fluxo 2"),
    (14, "Fluxo 3"),
    (15, "Fluxo 4"),
    (28, "Fluxo 5"),
    (12, "Onda 1"),
    (17, "Onda 2"),
    (20, "Onda 3"),
    (21, "Onda 4"),
    (24, "Mistura 1"),
    (25, "Mistura 2"),
    (26, "Mistura 3"),
    (18, "Neon 1"),
    (19, "Neon 2"),
    (22, "Neon 3"),
    (27, "Neon 4"),
    (9, "Pilha 1"),
    (10, "Pilha 2"),
    (11, "Pilha 3"),
    (LIGHT_OFF, "Apagada"),
];

/// As leituras de sensores desenhadas por cima da imagem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayConfig {
    pub enabled: bool,
    /// Identificadores dos sensores, na ordem em que aparecem na tela.
    pub sensors: Vec<String>,
    /// "compact", "list", "grid" ou "large".
    pub layout: String,
    /// Fundo atrás do texto: "none", "light" ou "dark".
    pub backdrop: String,
    /// Tamanho do valor, em pixels.
    pub font_size: u32,
    /// Caminho de um arquivo de fonte (.ttf, .otf ou .ttc). Vazio usa a
    /// fonte que vem com o app.
    pub font: String,
    /// Fonte do nome do sensor. Vazio usa a mesma do valor.
    pub label_font: String,
    /// Tamanho do nome do sensor, em pixels. Zero deixa proporcional ao
    /// tamanho do valor.
    pub label_size: u32,
    /// Cor do nome do sensor.
    pub label_color: [u8; 3],
    /// Os cinco campos a seguir são os valores de partida de um sensor: o
    /// que vale enquanto ele não tem cor ou alerta próprios em `styles`. A
    /// janela e o menu não os mostram; cor e alerta se escolhem por sensor.
    /// Cor do valor.
    pub color: [u8; 3],
    /// Liga o alerta de partida para uso e temperatura. Ventoinha, potência
    /// e os outros tipos começam sem alerta.
    pub color_by_value: bool,
    /// Cores de atenção e de valor crítico.
    pub warn_color: [u8; 3],
    pub critical_color: [u8; 3],
    /// Limites de atenção e de crítico para sensores de uso, em porcento.
    pub percent_limits: [f32; 2],
    /// Limites de atenção e de crítico para temperaturas, em graus Celsius.
    pub temperature_limits: [f32; 2],
    /// "Procurar sensores" também sonda fonte, bateria (onde aparece nobreak),
    /// medidor de potência e controladoras.
    pub scan_extras: bool,
    /// Quais sensores avançados aparecem no menu da bandeja: só os que o
    /// usuário marcou na janela. Sem este campo, nenhum.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu_sensors: Option<Vec<String>>,
    /// Nomes trocados pelo usuário, por identificador de sensor. Fica no fim
    /// porque, no arquivo, vira uma seção própria.
    pub labels: BTreeMap<String, String>,
    /// Aparência própria de um sensor, por identificador. O que não estiver
    /// aqui segue os campos gerais acima.
    pub styles: BTreeMap<String, SensorStyle>,
}

/// O que um sensor tem de diferente do padrão geral. Campo ausente segue o
/// padrão.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SensorStyle {
    /// Fonte do valor. Texto vazio é a fonte que vem com o app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// Fonte do nome. Texto vazio é a fonte que vem com o app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_font: Option<String>,
    /// Zero deixa proporcional ao tamanho do valor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_color: Option<[u8; 3]>,
    /// Faixas de cor só deste sensor, no lugar de `color_by_value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ranges: Option<Ranges>,
    /// O ícone escolhido para o sensor, pelo nome; "none" tira o ícone.
    /// Sem escolha, o app decide pela peça.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// A partir de que valor a cor muda. Abaixo de `warn` vale a cor do valor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ranges {
    /// Desligado, o sensor fica sempre na cor do valor.
    pub enabled: bool,
    pub warn: f32,
    pub critical: f32,
    pub warn_color: [u8; 3],
    pub critical_color: [u8; 3],
    /// O problema é o valor baixo, como em ventoinha e bomba: as cores
    /// entram quando o valor fica igual ou abaixo dos limites.
    pub inverted: bool,
}

/// Cor de atenção quando o usuário não escolhe outra.
pub const WARN_COLOR: [u8; 3] = [255, 214, 64];
/// Cor de valor alto quando o usuário não escolhe outra.
pub const CRITICAL_COLOR: [u8; 3] = [255, 82, 82];

impl Default for Ranges {
    fn default() -> Self {
        Ranges {
            enabled: true,
            warn: 75.0,
            critical: 90.0,
            warn_color: WARN_COLOR,
            critical_color: CRITICAL_COLOR,
            inverted: false,
        }
    }
}

impl Ranges {
    /// A cor para o valor dado; `base` é a cor fora das faixas.
    pub fn color(&self, value: f32, base: [u8; 3]) -> [u8; 3] {
        if !self.enabled {
            return base;
        }
        let reached = |limit: f32| if self.inverted { value <= limit } else { value >= limit };
        if reached(self.critical) {
            self.critical_color
        } else if reached(self.warn) {
            self.warn_color
        } else {
            base
        }
    }
}

/// Os layouts do texto dos sensores: o nome no arquivo e quantos sensores
/// cada um mostra. Os "icon-" trocam o nome do sensor por um ícone; os
/// "both-" mostram ícone e texto.
pub const LAYOUTS: [(&str, usize); 11] = [
    ("compact", 4),
    ("list", 4),
    ("grid", 4),
    ("large", 1),
    ("icon-rows", 6),
    ("icon-stack", 3),
    ("both-side", 3),
    ("both-line", 4),
    ("both-grid", 4),
    ("icon-large", 1),
    ("both-large", 1),
];

impl OverlayConfig {
    /// Quantos sensores o layout escolhido mostra.
    pub fn capacity(&self) -> usize {
        LAYOUTS.iter().find(|(name, _)| *name == self.layout).map_or(4, |(_, capacity)| *capacity)
    }

    /// Os sensores que aparecem na tela: os primeiros da lista, até onde o
    /// layout comporta. Só estes são lidos.
    pub fn shown_sensors(&self) -> &[String] {
        &self.sensors[..self.sensors.len().min(self.capacity())]
    }

    /// A cor do valor de um sensor. `limits` são os limites de atenção e de
    /// valor alto padrão do tipo dele, quando existem; valem se o sensor não
    /// tiver faixas próprias e a cor por valor estiver ligada.
    pub fn value_color(&self, id: &str, value: f32, limits: Option<(f32, f32)>) -> [u8; 3] {
        let style = self.styles.get(id);
        let base = style.and_then(|style| style.color).unwrap_or(self.color);
        match (style.and_then(|style| style.ranges), limits) {
            (Some(ranges), _) => ranges.color(value, base),
            (None, Some((warn, critical))) if self.color_by_value => Ranges {
                warn,
                critical,
                warn_color: self.warn_color,
                critical_color: self.critical_color,
                ..Ranges::default()
            }
            .color(value, base),
            _ => base,
        }
    }
}

impl Default for OverlayConfig {
    fn default() -> Self {
        OverlayConfig {
            enabled: true,
            sensors: vec!["cpu.load".into(), "ram.used".into()],
            layout: "compact".into(),
            backdrop: "none".into(),
            font_size: 36,
            font: String::new(),
            label_font: String::new(),
            label_size: 0,
            label_color: [215, 215, 215],
            color: [255, 255, 255],
            color_by_value: true,
            warn_color: WARN_COLOR,
            critical_color: CRITICAL_COLOR,
            percent_limits: [75.0, 90.0],
            temperature_limits: [70.0, 85.0],
            scan_extras: false,
            menu_sensors: None,
            labels: BTreeMap::new(),
            styles: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    /// Nível de 0 (mais escuro) a 7 (mais claro).
    pub brightness: u8,
    /// Em graus: 0, 90, 180 ou 270.
    pub rotation: u16,
    /// Máximo de quadros por segundo enviados ao display. Zero = sem limite.
    pub max_fps: u32,
    /// O que o display mostra depois que o app fecha: "stored" (o conteúdo
    /// que o usuário gravou na memória do display), "factory" (a animação de
    /// fábrica) ou "freeze" (o último quadro, parado).
    pub on_exit: String,
}

/// O que mostrar na tela. No arquivo, o campo `kind` diz qual das opções é.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SourceConfig {
    File { path: PathBuf },
    Solid { rgb: [u8; 3] },
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: 1,
            display: DisplayConfig::default(),
            source: SourceConfig::default(),
            overlay: OverlayConfig::default(),
            lighting: LightingConfig::default(),
        }
    }
}

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig { brightness: MAX_BRIGHTNESS, rotation: 0, max_fps: 0, on_exit: "stored".into() }
    }
}

impl Default for SourceConfig {
    fn default() -> Self {
        SourceConfig::Solid { rgb: [20, 20, 40] }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    Parse(toml::de::Error),
    Write(toml::ser::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Io(err) => write!(f, "erro de arquivo: {err}"),
            ConfigError::Parse(err) => write!(f, "arquivo de configuração inválido: {err}"),
            ConfigError::Write(err) => write!(f, "não foi possível gerar a configuração: {err}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Pasta de dados do app: `%APPDATA%\ChioneP3`.
pub fn data_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("ChioneP3"))
}

/// Arquivo em que o app da bandeja deixa as leituras atuais dos sensores
/// enquanto a janela de configuração está aberta, para a prévia dela.
/// Uma linha por sensor: `r,g,b<TAB>nome<TAB>valor`.
pub const READINGS_FILE: &str = "leituras.txt";

/// Arquivo que a janela de configuração regrava a cada segundo enquanto
/// está aberta. É por ele que o app da bandeja sabe que há uma prévia para
/// alimentar, seja quem for que abriu a janela.
pub const WINDOW_FILE: &str = "janela-aberta";

/// Arquivo que a janela de configuração cria para pedir ao app da bandeja
/// uma busca de sensores. O app apaga o arquivo ao atender.
pub const SCAN_FILE: &str = "buscar-sensores";

/// Arquivo que a janela de configuração cria para pedir ao app da bandeja
/// a gravação de um fundo na memória do display. Leva o caminho do arquivo
/// a gravar. O app apaga o pedido ao atender.
pub const STORE_FILE: &str = "gravar-memoria";

/// Arquivo em que o app da bandeja deixa o resultado da gravação: "ok" ou
/// o motivo da falha.
pub const STORE_RESULT_FILE: &str = "gravar-memoria-resultado";

/// Arquivo em que o app da bandeja anota o caminho do último fundo que
/// gravou na memória do display, para a janela marcar qual é. O display
/// não informa o que tem gravado; uma gravação feita por outro programa
/// não aparece aqui.
pub const STORED_FILE: &str = "gravado-na-memoria";

/// Arquivo que a janela de configuração cria para pedir ao app da bandeja
/// que ligue ("1") ou desligue ("0") a abertura junto com o Windows. Quem
/// faz é o app, que tem o privilégio para criar a tarefa agendada.
pub const AUTOSTART_FILE: &str = "iniciar-com-windows";

/// Arquivo em que o app da bandeja diz se a abertura junto com o Windows
/// está ligada ("1") ou desligada ("0").
pub const AUTOSTART_STATE_FILE: &str = "iniciar-com-windows-estado";

/// Arquivo que o instalador deixa com o caminho de um fundo, para o app
/// gravar na memória do display na primeira vez que o display conectar.
pub const STORE_ON_CONNECT_FILE: &str = "gravar-ao-conectar";

/// Arquivo vazio que o instalador deixa ao lado do executável quando a
/// pessoa aceita gravar o fundo da Commelo na memória do display. Na primeira
/// vez, o app o transforma em um pedido [`STORE_ON_CONNECT_FILE`].
pub const INSTALLED_STORE_FILE: &str = "gravar-fundo-inicial";

/// Arquivo vazio que o instalador deixa ao lado do executável quando a
/// pessoa aceita abrir o app junto com o Windows. Na primeira vez, o app o
/// transforma em um pedido [`AUTOSTART_FILE`].
pub const INSTALLED_AUTOSTART_FILE: &str = "iniciar-com-windows-inicial";

/// Arquivo com que uma segunda cópia do app, aberta pelo atalho, pede à que
/// já está rodando que mostre a janela de configuração.
pub const OPEN_FILE: &str = "abrir-janela";

/// O que o app escreve em [`STORE_RESULT_FILE`] quando a gravação dá certo.
pub const STORE_OK: &str = "ok";

impl Config {
    /// Lê o arquivo. Se ele não existir, devolve a configuração padrão.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(err) => return Err(ConfigError::Io(err)),
        };
        let mut config: Config = toml::from_str(&text).map_err(ConfigError::Parse)?;
        config.sanitize();
        Ok(config)
    }

    /// Lê o arquivo e, se ele estiver corrompido, guarda uma cópia e segue
    /// com a configuração padrão. O texto devolvido explica o que houve.
    pub fn load_or_default(path: &Path) -> (Config, Option<String>) {
        match Config::load(path) {
            Ok(config) => (config, None),
            Err(err) => {
                let backup = path.with_extension("toml.invalido");
                let _ = fs::rename(path, &backup);
                let warning = format!("{err}; o arquivo foi guardado como {}", backup.display());
                (Config::default(), Some(warning))
            }
        }
    }

    /// Grava o arquivo de forma atômica: escreve em um temporário e só então
    /// troca pelo definitivo. Se a energia cair no meio, o antigo continua lá.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(self).map_err(ConfigError::Write)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(ConfigError::Io)?;
        }
        let temp = path.with_extension("toml.tmp");
        fs::write(&temp, text).map_err(ConfigError::Io)?;
        fs::rename(&temp, path).map_err(ConfigError::Io)
    }

    /// Corrige valores fora da faixa, que podem vir de uma edição à mão.
    fn sanitize(&mut self) {
        self.display.brightness = self.display.brightness.min(MAX_BRIGHTNESS);
        if ![0, 90, 180, 270].contains(&self.display.rotation) {
            self.display.rotation = 0;
        }
        self.display.max_fps = self.display.max_fps.min(60);
        if !["stored", "factory", "freeze"].contains(&self.display.on_exit.as_str()) {
            self.display.on_exit = DisplayConfig::default().on_exit;
        }
        if !LAYOUTS.iter().any(|(name, _)| *name == self.overlay.layout) {
            self.overlay.layout = OverlayConfig::default().layout;
        }
        if !["none", "light", "dark"].contains(&self.overlay.backdrop.as_str()) {
            self.overlay.backdrop = OverlayConfig::default().backdrop;
        }
        self.overlay.font_size = self.overlay.font_size.clamp(12, 64);
        let default = LightingConfig::default();
        if !["keep", "board", "effect"].contains(&self.lighting.mode.as_str()) {
            self.lighting.mode = default.mode;
        }
        if !LIGHT_EFFECTS.iter().any(|(code, _)| *code == self.lighting.effect) {
            self.lighting.effect = default.effect;
        }
        self.lighting.brightness = self.lighting.brightness.min(7);
        self.lighting.speed = self.lighting.speed.min(7);
        // Aparência igual ao padrão não precisa ficar guardada.
        self.overlay.styles.retain(|_, style| *style != SensorStyle::default());
        for style in self.overlay.styles.values_mut() {
            style.font_size = style.font_size.map(|size| size.clamp(12, 64));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um caminho de arquivo só deste teste, na pasta temporária.
    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("chione-config-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("config.toml")
    }

    fn cleanup(path: &Path) {
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_file_gives_the_default() {
        let path = temp_path("missing");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
    }

    #[test]
    fn saves_and_loads_a_file_source() {
        let path = temp_path("file");
        let config = Config {
            version: 1,
            display: DisplayConfig { brightness: 4, rotation: 180, max_fps: 20, on_exit: "factory".into() },
            source: SourceConfig::File { path: PathBuf::from(r"C:\imagens\anel.gif") },
            overlay: OverlayConfig {
                enabled: false,
                sensors: vec!["ram.used".into()],
                layout: "grid".into(),
                backdrop: "dark".into(),
                font_size: 24,
                font: r"C:\Windows\Fonts\arialbd.ttf".into(),
                label_font: String::new(),
                label_size: 18,
                label_color: [255, 180, 0],
                color: [0, 200, 255],
                color_by_value: false,
                warn_color: [10, 20, 30],
                critical_color: [40, 50, 60],
                percent_limits: [60.0, 80.0],
                temperature_limits: [65.5, 95.0],
                scan_extras: true,
                menu_sensors: Some(vec!["lhm:/amdcpu/0/temperature/2".into()]),
                labels: BTreeMap::from([("lhm:/amdcpu/0/temperature/2".to_string(), "CPU".to_string())]),
                styles: BTreeMap::from([(
                    "ram.used".to_string(),
                    SensorStyle {
                        font_size: Some(20),
                        label_color: Some([1, 2, 3]),
                        ranges: Some(Ranges { warn: 600.5, critical: 300.0, inverted: true, ..Ranges::default() }),
                        ..SensorStyle::default()
                    },
                )]),
            },
            lighting: LightingConfig::default(),
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        cleanup(&path);
    }

    #[test]
    fn saves_and_loads_a_solid_source() {
        let path = temp_path("solid");
        let config = Config {
            source: SourceConfig::Solid { rgb: [1, 2, 3] },
            lighting: LightingConfig { mode: "effect".into(), effect: 21, brightness: 3, speed: 6, reversed: true },
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        cleanup(&path);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let path = temp_path("partial");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[display]\nrotation = 90\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.display.rotation, 90);
        assert_eq!(config.display.brightness, MAX_BRIGHTNESS);
        assert_eq!(config.source, SourceConfig::default());
        cleanup(&path);
    }

    #[test]
    fn out_of_range_values_are_fixed() {
        let path = temp_path("range");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "[display]\nbrightness = 90\nrotation = 45\n[overlay]\nlayout = \"x\"\nfont_size = 900\n\
             [lighting]\nmode = \"x\"\neffect = 200\nbrightness = 9\nspeed = 99\n",
        )
        .unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.lighting, LightingConfig { speed: 7, ..LightingConfig::default() });
        assert_eq!(config.display.brightness, MAX_BRIGHTNESS);
        assert_eq!(config.display.rotation, 0);
        assert_eq!(config.overlay.layout, "compact");
        assert_eq!(config.overlay.font_size, 64);
        cleanup(&path);
    }

    #[test]
    fn layout_limits_the_sensors_shown() {
        let ids: Vec<String> = (0..6).map(|n| format!("s{n}")).collect();
        let mut overlay = OverlayConfig { sensors: ids, ..OverlayConfig::default() };
        assert_eq!(overlay.shown_sensors().len(), 4);
        overlay.layout = "large".into();
        assert_eq!(overlay.shown_sensors(), ["s0".to_string()]);
        overlay.sensors.clear();
        assert!(overlay.shown_sensors().is_empty());
    }

    #[test]
    fn value_color_follows_the_sensor_ranges() {
        let white = [255, 255, 255];
        let mut overlay = OverlayConfig::default();
        // Sem faixas próprias: os limites padrão do tipo, se a opção geral
        // estiver ligada.
        assert_eq!(overlay.value_color("a", 80.0, Some((75.0, 90.0))), WARN_COLOR);
        assert_eq!(overlay.value_color("a", 95.0, Some((75.0, 90.0))), CRITICAL_COLOR);
        assert_eq!(overlay.value_color("a", 95.0, None), white);
        overlay.color_by_value = false;
        assert_eq!(overlay.value_color("a", 95.0, Some((75.0, 90.0))), white);

        // Faixas próprias valem mesmo com a opção geral desligada.
        let fan = Ranges {
            warn: 600.0,
            critical: 300.0,
            warn_color: [1, 1, 1],
            critical_color: [2, 2, 2],
            inverted: true,
            ..Ranges::default()
        };
        let style = SensorStyle { color: Some([9, 9, 9]), ranges: Some(fan), ..SensorStyle::default() };
        overlay.styles.insert("fan".into(), style);
        assert_eq!(overlay.value_color("fan", 1200.0, None), [9, 9, 9]);
        assert_eq!(overlay.value_color("fan", 600.0, None), [1, 1, 1]);
        assert_eq!(overlay.value_color("fan", 0.0, None), [2, 2, 2]);
        overlay.styles.get_mut("fan").unwrap().ranges.as_mut().unwrap().enabled = false;
        assert_eq!(overlay.value_color("fan", 0.0, None), [9, 9, 9]);
    }

    #[test]
    fn broken_file_is_kept_aside() {
        let path = temp_path("broken");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "isto não é TOML [[[").unwrap();

        let (config, warning) = Config::load_or_default(&path);
        assert_eq!(config, Config::default());
        assert!(warning.is_some());
        assert!(path.with_extension("toml.invalido").exists());
        assert!(!path.exists());
        cleanup(&path);
    }

    #[test]
    fn saving_leaves_no_temporary_file() {
        let path = temp_path("temp");
        Config::default().save(&path).unwrap();
        assert!(path.exists());
        assert!(!path.with_extension("toml.tmp").exists());
        cleanup(&path);
    }
}
