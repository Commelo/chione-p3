//! Prepara imagens para o display: carrega, encaixa em 240x240 e converte.

pub mod icons;
pub mod overlay;
pub mod source;
pub mod video;

use std::path::Path;

use chione_proto as proto;
use image::imageops::{self, FilterType};
use image::{ImageError, Rgb, RgbImage, RgbaImage};

const WIDTH: u32 = proto::WIDTH as u32;
const HEIGHT: u32 = proto::HEIGHT as u32;

/// Carrega um arquivo de imagem já encaixado no tamanho do display.
///
/// De um GIF animado vem só o primeiro quadro.
pub fn load_image(path: impl AsRef<Path>) -> Result<RgbImage, ImageError> {
    let img = image::open(path)?.to_rgba8();
    Ok(fit(&img))
}

/// Encaixa a imagem em 240x240 mantendo a proporção, com faixas pretas.
pub fn fit(img: &RgbaImage) -> RgbImage {
    let flat = flatten(img);
    let (w, h) = flat.dimensions();
    if (w, h) == (WIDTH, HEIGHT) {
        return flat;
    }

    // A menor das duas escalas garante que a imagem inteira caiba.
    let scale = f64::min(WIDTH as f64 / w as f64, HEIGHT as f64 / h as f64);
    let new_w = ((w as f64 * scale) as u32).clamp(1, WIDTH);
    let new_h = ((h as f64 * scale) as u32).clamp(1, HEIGHT);
    let resized = imageops::resize(&flat, new_w, new_h, FilterType::Lanczos3);

    // `RgbImage::new` começa toda preta; a imagem entra centralizada.
    let mut out = RgbImage::new(WIDTH, HEIGHT);
    let x = (WIDTH - new_w) / 2;
    let y = (HEIGHT - new_h) / 2;
    imageops::replace(&mut out, &resized, x as i64, y as i64);
    out
}

/// Compõe a imagem sobre preto usando a transparência.
///
/// Só descartar o canal alfa mostraria a cor que está "escondida" nos pixels
/// transparentes, que muitos programas deixam com lixo.
fn flatten(img: &RgbaImage) -> RgbImage {
    let mut out = RgbImage::new(img.width(), img.height());
    for (dst, src) in out.pixels_mut().zip(img.pixels()) {
        let [r, g, b, a] = src.0;
        let blend = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
        *dst = Rgb([blend(r), blend(g), blend(b)]);
    }
    out
}

/// Converte uma imagem 240x240 para o formato que o display recebe.
pub fn to_frame(img: &RgbImage) -> Result<Vec<u8>, proto::ProtoError> {
    proto::frame_from_rgb(img.as_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const RED: Rgb<u8> = Rgb([255, 0, 0]);
    const BLACK: Rgb<u8> = Rgb([0, 0, 0]);

    #[test]
    fn exact_size_is_kept_as_is() {
        let img = RgbaImage::from_pixel(240, 240, Rgba([10, 20, 30, 255]));
        let out = fit(&img);
        assert!(out.pixels().all(|p| *p == Rgb([10, 20, 30])));
    }

    #[test]
    fn wide_image_gets_bars_above_and_below() {
        let img = RgbaImage::from_pixel(480, 240, Rgba([255, 0, 0, 255]));
        let out = fit(&img);
        assert_eq!(out.dimensions(), (240, 240));
        // 480x240 vira 240x120, então sobram 60 linhas pretas em cima e embaixo.
        assert_eq!(*out.get_pixel(120, 30), BLACK);
        assert_eq!(*out.get_pixel(120, 120), RED);
        assert_eq!(*out.get_pixel(120, 210), BLACK);
        assert_eq!(*out.get_pixel(0, 120), RED);
    }

    #[test]
    fn tall_image_gets_bars_on_the_sides() {
        let img = RgbaImage::from_pixel(100, 400, Rgba([255, 0, 0, 255]));
        let out = fit(&img);
        // 100x400 vira 60x240, centralizado entre as colunas 90 e 150.
        assert_eq!(*out.get_pixel(40, 120), BLACK);
        assert_eq!(*out.get_pixel(120, 120), RED);
        assert_eq!(*out.get_pixel(200, 120), BLACK);
    }

    #[test]
    fn small_image_is_enlarged() {
        let img = RgbaImage::from_pixel(24, 24, Rgba([255, 0, 0, 255]));
        let out = fit(&img);
        assert_eq!(*out.get_pixel(0, 0), RED);
        assert_eq!(*out.get_pixel(239, 239), RED);
    }

    #[test]
    fn transparent_pixels_become_black() {
        // Branco totalmente transparente não pode aparecer como branco.
        let img = RgbaImage::from_pixel(240, 240, Rgba([255, 255, 255, 0]));
        assert!(fit(&img).pixels().all(|p| *p == BLACK));
    }

    #[test]
    fn half_transparent_pixels_are_darkened() {
        let img = RgbaImage::from_pixel(240, 240, Rgba([255, 255, 255, 128]));
        assert_eq!(*fit(&img).get_pixel(0, 0), Rgb([128, 128, 128]));
    }

    #[test]
    fn frame_has_the_display_size() {
        let img = RgbaImage::from_pixel(64, 48, Rgba([1, 2, 3, 255]));
        assert_eq!(to_frame(&fit(&img)).unwrap().len(), proto::FRAME_BYTES);
    }
}
