//! Configuração do app, guardada em um arquivo TOML.
//!
//! O arquivo é regravado a cada mudança, e não só ao sair: assim a escolha
//! sobrevive a um desligamento brusco ou a fechar pelo Gerenciador de Tarefas.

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
}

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
    /// Cor do valor.
    pub color: [u8; 3],
    /// Troca a cor para amarelo e vermelho quando o valor está alto.
    pub color_by_value: bool,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        OverlayConfig {
            enabled: true,
            sensors: vec!["cpu.load".into(), "ram.used".into()],
            layout: "compact".into(),
            backdrop: "none".into(),
            font_size: 36,
            color: [255, 255, 255],
            color_by_value: true,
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
        if !["compact", "list", "grid", "large"].contains(&self.overlay.layout.as_str()) {
            self.overlay.layout = OverlayConfig::default().layout;
        }
        if !["none", "light", "dark"].contains(&self.overlay.backdrop.as_str()) {
            self.overlay.backdrop = OverlayConfig::default().backdrop;
        }
        self.overlay.font_size = self.overlay.font_size.clamp(12, 64);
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
                color: [0, 200, 255],
                color_by_value: false,
            },
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        cleanup(&path);
    }

    #[test]
    fn saves_and_loads_a_solid_source() {
        let path = temp_path("solid");
        let config = Config { source: SourceConfig::Solid { rgb: [1, 2, 3] }, ..Config::default() };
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
        fs::write(&path, "[display]\nbrightness = 90\nrotation = 45\n[overlay]\nlayout = \"x\"\nfont_size = 900\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.display.brightness, MAX_BRIGHTNESS);
        assert_eq!(config.display.rotation, 0);
        assert_eq!(config.overlay.layout, "compact");
        assert_eq!(config.overlay.font_size, 64);
        cleanup(&path);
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
