//! Fontes de imagem: de onde vêm os quadros que vão para o display.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, Frames, ImageError, RgbImage};

use crate::fit;

/// Menor intervalo aceito entre quadros, igual ao do app oficial.
const MIN_DELAY: Duration = Duration::from_millis(10);
/// Intervalo usado quando o GIF não informa nenhum.
const DEFAULT_DELAY: Duration = Duration::from_millis(100);
/// Intervalo de uma imagem parada. O display sai do modo live se ficar
/// muito tempo sem receber nada, então ela é reenviada de tempos em tempos.
const STILL_DELAY: Duration = Duration::from_millis(200);

/// Um quadro pronto para o display e o tempo que ele fica na tela.
pub struct SourceFrame {
    pub image: RgbImage,
    pub delay: Duration,
}

/// Qualquer coisa que entrega quadros um depois do outro, sem fim.
///
/// É um trait para o resto do programa não precisar saber se está tocando
/// um GIF ou mostrando uma imagem parada.
pub trait FrameSource {
    fn next_frame(&mut self) -> Result<SourceFrame, ImageError>;
}

/// Abre o arquivo com a fonte certa para o tipo dele.
pub fn open(path: impl AsRef<Path>) -> Result<Box<dyn FrameSource>, ImageError> {
    let path = path.as_ref();
    let is_gif = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"));
    if is_gif {
        Ok(Box::new(GifSource::open(path)?))
    } else if crate::video::is_video(path) {
        Ok(Box::new(crate::video::VideoSource::open(path)?))
    } else {
        Ok(Box::new(StillSource::open(path)?))
    }
}

/// Todos os quadros de um arquivo, uma vez só: os de um GIF, na ordem, ou
/// o único de uma imagem parada. Serve para gravar na memória do display.
pub fn all_frames(path: impl AsRef<Path>) -> Result<Vec<SourceFrame>, ImageError> {
    let path = path.as_ref();
    let is_gif = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"));
    if !is_gif {
        return Ok(vec![StillSource::open(path)?.next_frame()?]);
    }
    let mut frames = Vec::new();
    for frame in decode(path)? {
        let frame = frame?;
        let delay = Duration::from(frame.delay());
        let delay = if delay.is_zero() { DEFAULT_DELAY } else { delay.max(MIN_DELAY) };
        frames.push(SourceFrame { image: fit(&frame.into_buffer()), delay });
    }
    if frames.is_empty() {
        return Err(empty_gif());
    }
    Ok(frames)
}

/// Uma imagem parada.
pub struct StillSource {
    image: RgbImage,
}

impl StillSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        Ok(StillSource { image: crate::load_image(path)? })
    }
}

impl FrameSource for StillSource {
    fn next_frame(&mut self) -> Result<SourceFrame, ImageError> {
        Ok(SourceFrame { image: self.image.clone(), delay: STILL_DELAY })
    }
}

/// Uma cor só na tela inteira.
pub struct SolidSource {
    image: RgbImage,
}

impl SolidSource {
    pub fn new(rgb: [u8; 3]) -> Self {
        let (w, h) = (chione_proto::WIDTH as u32, chione_proto::HEIGHT as u32);
        SolidSource { image: RgbImage::from_pixel(w, h, image::Rgb(rgb)) }
    }
}

impl FrameSource for SolidSource {
    fn next_frame(&mut self) -> Result<SourceFrame, ImageError> {
        Ok(SourceFrame { image: self.image.clone(), delay: STILL_DELAY })
    }
}

/// Um GIF animado, tocado em laço.
///
/// Os quadros são decodificados um a um, conforme são pedidos, e o arquivo
/// é reaberto no fim. Assim a memória usada não depende do tamanho do GIF.
pub struct GifSource {
    path: PathBuf,
    frames: Frames<'static>,
}

impl GifSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref().to_path_buf();
        let frames = decode(&path)?;
        Ok(GifSource { path, frames })
    }
}

fn decode(path: &Path) -> Result<Frames<'static>, ImageError> {
    let reader = BufReader::new(File::open(path)?);
    Ok(GifDecoder::new(reader)?.into_frames())
}

impl FrameSource for GifSource {
    fn next_frame(&mut self) -> Result<SourceFrame, ImageError> {
        let frame = match self.frames.next() {
            Some(frame) => frame?,
            None => {
                // Acabou a animação: volta ao começo.
                self.frames = decode(&self.path)?;
                match self.frames.next() {
                    Some(frame) => frame?,
                    None => return Err(empty_gif()),
                }
            }
        };

        let delay = Duration::from(frame.delay());
        let delay = if delay.is_zero() { DEFAULT_DELAY } else { delay.max(MIN_DELAY) };
        // O decodificador já entrega o quadro composto sobre os anteriores.
        Ok(SourceFrame { image: fit(&frame.into_buffer()), delay })
    }
}

fn empty_gif() -> ImageError {
    ImageError::IoError(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "o GIF não tem nenhum quadro",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgb, Rgba, RgbaImage};

    /// Grava um GIF de teste com um quadro para cada (cor, intervalo em ms).
    fn write_gif(name: &str, frames: &[([u8; 3], u32)]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("chione-test-{}-{name}", std::process::id()));
        let mut encoder = GifEncoder::new(File::create(&path).unwrap());
        encoder.set_repeat(Repeat::Infinite).unwrap();
        for &([r, g, b], ms) in frames {
            let buffer = RgbaImage::from_pixel(48, 24, Rgba([r, g, b, 255]));
            let delay = Delay::from_numer_denom_ms(ms, 1);
            encoder.encode_frame(Frame::from_parts(buffer, 0, 0, delay)).unwrap();
        }
        path
    }

    #[test]
    fn gif_plays_in_order_and_loops() {
        let path = write_gif("loop.gif", &[([255, 0, 0], 40), ([0, 0, 255], 80)]);
        let mut source = GifSource::open(&path).unwrap();

        // Dois quadros, tocados duas vezes seguidas.
        for _ in 0..2 {
            let first = source.next_frame().unwrap();
            assert_eq!(first.delay, Duration::from_millis(40));
            assert_eq!(first.image.dimensions(), (240, 240));
            assert_eq!(*first.image.get_pixel(120, 120), Rgb([255, 0, 0]));

            let second = source.next_frame().unwrap();
            assert_eq!(second.delay, Duration::from_millis(80));
            assert_eq!(*second.image.get_pixel(120, 120), Rgb([0, 0, 255]));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn gif_without_delay_uses_the_default() {
        let path = write_gif("nodelay.gif", &[([0, 255, 0], 0)]);
        let mut source = GifSource::open(&path).unwrap();
        assert_eq!(source.next_frame().unwrap().delay, DEFAULT_DELAY);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn open_picks_the_source_by_extension() {
        let path = write_gif("pick.GIF", &[([255, 0, 0], 40), ([0, 0, 255], 40)]);
        let mut source = open(&path).unwrap();
        let first = source.next_frame().unwrap();
        let second = source.next_frame().unwrap();
        // Uma imagem parada repetiria o mesmo quadro.
        assert_ne!(first.image, second.image);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(open("Z:/nao/existe.gif").is_err());
        assert!(open("Z:/nao/existe.png").is_err());
    }
}
