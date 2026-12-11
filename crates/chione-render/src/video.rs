//! Vídeo como fundo, lido pelo Media Foundation do próprio Windows.
//!
//! A decodificação é feita pela placa de vídeo, que também reduz a imagem
//! para o tamanho do display; pela CPU um vídeo de 1080p custaria mais de
//! meio núcleo. Nada daqui é usado enquanto a fonte não é um vídeo.

use std::path::Path;
use std::time::{Duration, Instant};

use image::{ImageError, RgbImage};
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateDXGIDeviceManager,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFShutdown, MFStartup,
    MFVideoFormat_H264, MFVideoFormat_RGB32, MFSTARTUP_LITE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_VERSION,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VT_I8;

use crate::source::{FrameSource, SourceFrame};
use crate::{HEIGHT, WIDTH};

/// As extensões de arquivo tratadas como vídeo.
pub const EXTENSIONS: [&str; 1] = ["mp4"];
/// Os maiores lados que o app aceita: até 1920x1080, deitado ou em pé.
pub const MAX_LONG_SIDE: u32 = 1920;
pub const MAX_SHORT_SIDE: u32 = 1080;
/// O máximo de quadros por segundo que o app aceita.
pub const MAX_FPS: f64 = 60.0;

/// O número do fluxo de vídeo para o leitor.
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Intervalo usado quando o arquivo não informa a duração de um quadro.
const DEFAULT_DELAY: Duration = Duration::from_millis(40);
/// Menor espera devolvida, para um vídeo atrasado não virar laço sem pausa.
const MIN_DELAY: Duration = Duration::from_millis(1);

/// Diz se o arquivo é tratado como vídeo, pela extensão.
pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| EXTENSIONS.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

/// Um vídeo tocado em laço, no ritmo do arquivo.
pub struct VideoSource {
    /// `None` só durante o encerramento, para o leitor ser solto antes de
    /// o Media Foundation ser desligado.
    reader: Option<IMFSourceReader>,
    /// Tamanho em que a placa de vídeo entrega os quadros, já reduzido.
    size: (u32, u32),
    /// Duração de um quadro pela taxa do arquivo.
    frame_time: Duration,
    /// Quando a volta atual do vídeo começou a tocar.
    started: Instant,
    /// O momento, dentro do arquivo, do primeiro quadro da volta atual. Nem
    /// todo arquivo começa do zero. `None` antes desse primeiro quadro.
    origin: Option<Duration>,
    /// Até que ponto do vídeo os quadros já entregues cobrem.
    covered: Duration,
}

impl VideoSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref();
        if !path.is_file() {
            return Err(ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("arquivo não encontrado: {}", path.display()),
            )));
        }
        // SAFETY: as chamadas seguem a ordem que o Media Foundation pede, e
        // todos os ponteiros entregues a ele vivem até o fim de cada chamada.
        unsafe { open(path) }
    }
}

fn refused(reason: String) -> ImageError {
    ImageError::IoError(std::io::Error::new(std::io::ErrorKind::InvalidData, reason))
}

fn failed(what: &str, err: windows::core::Error) -> ImageError {
    ImageError::IoError(std::io::Error::other(format!("{what}: {}", err.message())))
}

/// As duas metades de um atributo de 64 bits (largura e altura, ou
/// numerador e denominador).
fn halves(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

/// O tamanho em que o vídeo cabe no display mantendo a proporção. Lados
/// pares, porque é o que o redutor da placa de vídeo aceita sempre.
fn fitted(width: u32, height: u32) -> (u32, u32) {
    let scale = f64::min(WIDTH as f64 / width as f64, HEIGHT as f64 / height as f64);
    let side = |full: u32, limit: u32| (((full as f64 * scale) as u32) & !1).clamp(2, limit);
    (side(width, WIDTH), side(height, HEIGHT))
}

/// Confere formato, tamanho e taxa de quadros contra o que o app aceita.
fn check(subtype: GUID, width: u32, height: u32, fps: f64) -> Result<(), ImageError> {
    if subtype != MFVideoFormat_H264 {
        return Err(refused("vídeo recusado: só MP4 com H.264 é aceito".into()));
    }
    let (long, short) = (width.max(height), width.min(height));
    if long > MAX_LONG_SIDE || short > MAX_SHORT_SIDE || long == 0 || short == 0 {
        return Err(refused(format!(
            "vídeo recusado: {width}x{height} passa do máximo de {MAX_LONG_SIDE}x{MAX_SHORT_SIDE}"
        )));
    }
    // Folga para taxas como 59,94 escritas com arredondamento.
    if fps > MAX_FPS + 0.5 {
        return Err(refused(format!(
            "vídeo recusado: {fps:.0} quadros por segundo passa do máximo de {MAX_FPS:.0}"
        )));
    }
    Ok(())
}

unsafe fn open(path: &Path) -> Result<VideoSource, ImageError> {
    // Já iniciado de outro jeito nesta thread não é problema.
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    MFStartup(MF_VERSION, MFSTARTUP_LITE).map_err(|err| failed("o leitor de vídeo do Windows não iniciou", err))?;
    // Daqui em diante, um erro precisa desligar o Media Foundation de novo.
    match open_reader(path) {
        Ok(source) => Ok(source),
        Err(err) => {
            let _ = MFShutdown();
            Err(err)
        }
    }
}

unsafe fn open_reader(path: &Path) -> Result<VideoSource, ImageError> {
    let gpu = |err| failed("a placa de vídeo não abriu para decodificar vídeo", err);
    let mut device: Option<ID3D11Device> = None;
    D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )
    .map_err(gpu)?;
    let device = device.ok_or_else(|| refused("a placa de vídeo não abriu para decodificar vídeo".into()))?;
    // O decodificador usa a placa de outra thread.
    let _ = device.cast::<ID3D11Multithread>().map_err(gpu)?.SetMultithreadProtected(true);

    let (mut token, mut manager) = (0u32, None);
    MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(gpu)?;
    let manager = manager.ok_or_else(|| refused("a placa de vídeo não abriu para decodificar vídeo".into()))?;
    manager.ResetDevice(&device, token).map_err(gpu)?;

    let setup = |err| failed("o leitor de vídeo não foi configurado", err);
    let mut attributes = None;
    MFCreateAttributes(&mut attributes, 3).map_err(setup)?;
    let attributes = attributes.ok_or_else(|| refused("o leitor de vídeo não foi configurado".into()))?;
    attributes.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager).map_err(setup)?;
    attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1).map_err(setup)?;
    // Deixa o leitor converter para RGB e reduzir o quadro.
    attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).map_err(setup)?;

    let url = HSTRING::from(path.as_os_str());
    let reader = MFCreateSourceReaderFromURL(&url, &attributes)
        .map_err(|err| failed("o vídeo não abriu", err))?;
    // Só a imagem interessa; o som não é decodificado.
    reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(setup)?;
    reader
        .SetStreamSelection(VIDEO, true)
        .map_err(|err| failed("o arquivo não tem imagem de vídeo", err))?;

    let native = reader.GetNativeMediaType(VIDEO, 0).map_err(|err| failed("o vídeo não abriu", err))?;
    let subtype = native.GetGUID(&MF_MT_SUBTYPE).map_err(setup)?;
    let (width, height) = halves(native.GetUINT64(&MF_MT_FRAME_SIZE).map_err(setup)?);
    let (numerator, denominator) = halves(native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
    let fps = if denominator == 0 { 0.0 } else { numerator as f64 / denominator as f64 };
    check(subtype, width, height, fps)?;

    // Vídeo gravado em pé pelo celular vem deitado, com a rotação anotada.
    // O leitor já gira a imagem; aqui só o tamanho pedido acompanha.
    let turned = matches!(native.GetUINT32(&MF_MT_VIDEO_ROTATION), Ok(90 | 270));
    let size = if turned { fitted(height, width) } else { fitted(width, height) };
    let output = MFCreateMediaType().map_err(setup)?;
    output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(setup)?;
    output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(setup)?;
    output.SetUINT64(&MF_MT_FRAME_SIZE, ((size.0 as u64) << 32) | size.1 as u64).map_err(setup)?;
    reader
        .SetCurrentMediaType(VIDEO, None, &output)
        .map_err(|err| failed("a placa de vídeo não decodifica este vídeo", err))?;

    let frame_time = if fps > 0.0 { Duration::from_secs_f64(1.0 / fps) } else { DEFAULT_DELAY };
    Ok(VideoSource {
        reader: Some(reader),
        size,
        frame_time,
        started: Instant::now(),
        origin: None,
        covered: Duration::ZERO,
    })
}

impl VideoSource {
    /// Lê o próximo quadro decodificado: o momento dele no vídeo e a
    /// imagem. `None` quando o vídeo chegou ao fim.
    unsafe fn read(&mut self) -> Result<Option<(Duration, IMFSample)>, ImageError> {
        let reader = self.reader.as_ref().expect("o leitor só some ao encerrar");
        let play = |err| failed("o vídeo parou de tocar", err);
        // O leitor pode devolver uma chamada sem quadro (mudança de formato,
        // por exemplo); nesse caso é só pedir de novo.
        for _ in 0..64 {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader
                .ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))
                .map_err(play)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            if let Some(sample) = sample {
                // O tempo vem em unidades de 100 nanossegundos.
                return Ok(Some((Duration::from_nanos(time.max(0) as u64 * 100), sample)));
            }
        }
        Err(refused("o vídeo não entregou nenhum quadro".into()))
    }

    /// Volta ao começo do vídeo.
    unsafe fn rewind(&mut self) -> Result<(), ImageError> {
        let reader = self.reader.as_ref().expect("o leitor só some ao encerrar");
        // A posição zero, como inteiro de 64 bits em unidades de 100 ns.
        let mut start = PROPVARIANT::default();
        (*start.Anonymous.Anonymous).vt = VT_I8;
        (*start.Anonymous.Anonymous).Anonymous.hVal = 0;
        reader
            .SetCurrentPosition(&GUID::zeroed(), &start)
            .map_err(|err| failed("o vídeo não voltou ao começo", err))?;
        self.origin = None;
        self.covered = Duration::ZERO;
        Ok(())
    }

    /// Copia o quadro para uma imagem do tamanho do display, centralizada
    /// sobre preto.
    unsafe fn picture(&self, sample: &IMFSample) -> Result<RgbImage, ImageError> {
        let copy = |err| failed("o quadro do vídeo não pôde ser lido", err);
        let buffer = sample.ConvertToContiguousBuffer().map_err(copy)?;
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let (left, top) = ((WIDTH as usize - width) / 2, (HEIGHT as usize - height) / 2);
        let mut image = RgbImage::new(WIDTH, HEIGHT);
        // Cada pixel vem como azul, verde, vermelho e um byte sem uso.
        let mut put = |row: usize, pixels: &[u8]| {
            for (column, pixel) in pixels.as_chunks::<4>().0.iter().take(width).enumerate() {
                image.put_pixel((left + column) as u32, (top + row) as u32, image::Rgb([pixel[2], pixel[1], pixel[0]]));
            }
        };

        if let Ok(surface) = buffer.cast::<IMF2DBuffer>() {
            // O caminho que respeita o passo real entre as linhas, que pode
            // ser maior que a largura ou negativo (imagem de baixo para cima).
            let (mut first, mut pitch) = (std::ptr::null_mut::<u8>(), 0i32);
            surface.Lock2D(&mut first, &mut pitch).map_err(copy)?;
            for row in 0..height {
                let line = first.offset(row as isize * pitch as isize);
                put(row, std::slice::from_raw_parts(line, width * 4));
            }
            let _ = surface.Unlock2D();
        } else {
            let (mut data, mut length) = (std::ptr::null_mut::<u8>(), 0u32);
            buffer.Lock(&mut data, None, Some(&mut length)).map_err(copy)?;
            let bytes = std::slice::from_raw_parts(data, length as usize);
            for (row, line) in bytes.chunks_exact(width * 4).take(height).enumerate() {
                put(row, line);
            }
            let _ = buffer.Unlock();
        }
        Ok(image)
    }
}

impl FrameSource for VideoSource {
    fn next_frame(&mut self) -> Result<SourceFrame, ImageError> {
        // SAFETY: o leitor foi criado nesta thread e só é usado por ela.
        unsafe {
            let mut rewound = false;
            loop {
                let Some((time, sample)) = self.read()? else {
                    // Fim do vídeo: recomeça. Duas vezes seguidas quer dizer
                    // que o arquivo não tem quadro nenhum.
                    if rewound {
                        return Err(refused("o vídeo não tem nenhum quadro".into()));
                    }
                    self.rewind()?;
                    rewound = true;
                    continue;
                };
                let length = match sample.GetSampleDuration() {
                    Ok(length) if length > 0 => Duration::from_nanos(length as u64 * 100),
                    _ => self.frame_time,
                };
                // O relógio da volta começa no primeiro quadro dela, para o
                // tempo de abrir o arquivo não contar como atraso.
                let origin = *self.origin.get_or_insert_with(|| {
                    self.started = Instant::now();
                    time
                });
                let end = time.saturating_sub(origin) + length;
                // Quem pede os quadros pode demorar mais que o intervalo
                // deles (o display aceita uns 30 por segundo). O quadro que
                // já passou da hora é pulado, para o vídeo não ficar lento.
                let now = self.started.elapsed().max(self.covered);
                if end <= now {
                    continue;
                }
                self.covered = end;
                let image = self.picture(&sample)?;
                return Ok(SourceFrame { image, delay: (end - now).max(MIN_DELAY) });
            }
        }
    }
}

impl Drop for VideoSource {
    fn drop(&mut self) {
        // O leitor precisa ser solto antes do desligamento.
        self.reader = None;
        // SAFETY: fecha o `MFStartup` feito ao abrir.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_is_fitted_keeping_the_shape() {
        assert_eq!(fitted(1920, 1080), (240, 134));
        assert_eq!(fitted(1080, 1920), (134, 240));
        assert_eq!(fitted(480, 480), (240, 240));
        assert_eq!(fitted(100, 50), (240, 120));
        // Vídeo muito comprido não vira uma linha de altura zero.
        assert_eq!(fitted(1920, 2), (240, 2));
    }

    #[test]
    fn only_h264_within_the_limits_is_accepted() {
        assert!(check(MFVideoFormat_H264, 1920, 1080, 60.0).is_ok());
        assert!(check(MFVideoFormat_H264, 1080, 1920, 59.94).is_ok());
        assert!(check(MFVideoFormat_H264, 2560, 1440, 30.0).is_err());
        assert!(check(MFVideoFormat_H264, 1920, 1200, 30.0).is_err());
        assert!(check(MFVideoFormat_H264, 1280, 720, 120.0).is_err());
        assert!(check(MFVideoFormat_RGB32, 1280, 720, 30.0).is_err());
    }

    /// Gera um vídeo de teste com o ffmpeg. `None` se ele não estiver
    /// instalado nesta máquina; aí os testes que precisam dele não rodam.
    fn sample(name: &str, args: &[&str]) -> Option<std::path::PathBuf> {
        let dir = std::env::temp_dir().join(format!("chione-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join(name);
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .args(args)
            .arg(&path)
            .status()
            .ok()?;
        status.success().then_some(path)
    }

    #[test]
    fn plays_h264_fitted_and_loops() {
        // Meio segundo de vermelho, 320x180 a 20 quadros por segundo.
        let args = ["color=c=red:s=320x180:r=20:d=0.5", "-c:v", "libx264", "-pix_fmt", "yuv420p"];
        let Some(path) = sample("vermelho.mp4", &args) else { return };
        let mut video = VideoSource::open(&path).unwrap();
        assert_eq!(video.size, (240, 134));
        // Mais quadros do que o arquivo tem: precisa recomeçar sozinho.
        for _ in 0..25 {
            let frame = video.next_frame().unwrap();
            assert_eq!(frame.image.dimensions(), (240, 240));
            assert!(frame.delay <= Duration::from_millis(60), "{:?}", frame.delay);
            // Vermelho no meio, faixa preta em cima.
            let [r, g, b] = frame.image.get_pixel(120, 120).0;
            assert!(r > 200 && g < 60 && b < 60, "meio: {r},{g},{b}");
            assert_eq!(frame.image.get_pixel(120, 10).0, [0, 0, 0]);
            std::thread::sleep(frame.delay);
        }
    }

    #[test]
    fn late_reader_skips_frames_instead_of_slowing_down() {
        let args = ["testsrc2=s=320x240:r=60:d=1", "-c:v", "libx264", "-pix_fmt", "yuv420p"];
        let Some(path) = sample("rapido.mp4", &args) else { return };
        let mut video = VideoSource::open(&path).unwrap();
        // Quem lê demora 50 ms por quadro: um segundo de vídeo a 60 quadros
        // tem de passar em cerca de um segundo, com uns 20 quadros lidos.
        let started = Instant::now();
        let mut shown = 0;
        while video.covered < Duration::from_millis(950) {
            video.next_frame().unwrap();
            shown += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!((12..=26).contains(&shown), "{shown} quadros");
        assert!(started.elapsed() < Duration::from_millis(1500), "{:?}", started.elapsed());
    }

    #[test]
    fn oversized_video_is_refused_with_the_reason() {
        let args = ["color=c=blue:s=2560x1440:r=30:d=0.2", "-c:v", "libx264", "-pix_fmt", "yuv420p"];
        let Some(path) = sample("grande.mp4", &args) else { return };
        let Err(err) = VideoSource::open(&path) else { panic!("devia recusar") };
        assert!(err.to_string().contains("2560x1440"), "{err}");
    }

    #[test]
    fn upright_phone_video_fills_the_height() {
        // Vermelho à esquerda e azul à direita, deitado, com a anotação de
        // que deve ser girado 90 graus, como grava um celular em pé.
        let halves = "color=red:s=160x180:r=20:d=0.5[l];color=blue:s=160x180:r=20:d=0.5[r];[l][r]hstack";
        let Some(flat) = sample("deitado.mp4", &[halves, "-c:v", "libx264", "-pix_fmt", "yuv420p"]) else {
            return;
        };
        let upright = flat.with_file_name("em-pe.mp4");
        let turned = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-display_rotation", "90", "-i"])
            .arg(&flat)
            .args(["-c", "copy"])
            .arg(&upright)
            .status();
        if !turned.is_ok_and(|status| status.success()) {
            return;
        }
        let mut video = VideoSource::open(&upright).unwrap();
        assert_eq!(video.size, (134, 240));
        let frame = video.next_frame().unwrap();
        // Azul em cima e vermelho embaixo, como o ffmpeg mostra o arquivo;
        // faixas pretas nos lados.
        let [r, _, b] = frame.image.get_pixel(120, 30).0;
        assert!(b > 200 && r < 60, "em cima: {r},{b}");
        let [r, _, b] = frame.image.get_pixel(120, 210).0;
        assert!(r > 200 && b < 60, "embaixo: {r},{b}");
        assert_eq!(frame.image.get_pixel(10, 120).0, [0, 0, 0]);
    }

    #[test]
    fn mp4_is_the_video_extension() {
        assert!(is_video(Path::new(r"C:\fundos\Clipe.MP4")));
        assert!(!is_video(Path::new(r"C:\fundos\anel.gif")));
        assert!(!is_video(Path::new(r"C:\fundos\sem-extensao")));
    }
}
