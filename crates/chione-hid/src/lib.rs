//! Acesso por USB HID ao display LCD do Chione P3.
//!
//! [`Display`] fala com o dispositivo diretamente, um comando por vez.
//! [`Device`] roda uma thread que mantém a imagem na tela e recebe pedidos.

mod device;
mod display;

pub use device::{Closer, Command, Device, Event, SourceSpec};
pub use display::{stored_frames, Display};
pub use hidapi::HidApi;

/// Erro que pode atravessar de uma thread para outra.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
