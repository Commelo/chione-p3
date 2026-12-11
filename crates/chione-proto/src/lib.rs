//! Protocolo do display LCD da bomba Chione P3.
//!
//! Este crate só monta e interpreta bytes. Ele não abre o dispositivo nem
//! depende de USB, então tudo aqui pode ser testado sem o hardware.

use std::fmt;

/// Identificação USB do dispositivo.
pub const VID: u16 = 0x1B80;
pub const PID: u16 = 0xB522;
/// O dispositivo expõe mais de uma interface HID; a do LCD é esta.
pub const USAGE_PAGE: u16 = 0xFF02;

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 240;
/// Cada pixel ocupa 2 bytes (RGB565), então um frame tem 115.200 bytes.
pub const FRAME_BYTES: usize = WIDTH * HEIGHT * 2;

/// Tamanho de um comando (feature report), contando o report ID.
pub const FEATURE_LEN: usize = 9;
/// Bytes de pixels que cabem em um pacote de imagem.
pub const PACKET_DATA: usize = 1024;
/// Tamanho de um pacote de imagem (output report), contando o report ID.
pub const PACKET_LEN: usize = 1 + PACKET_DATA;
/// Pacotes necessários para um frame: 112 cheios e 1 com metade dos dados.
pub const PACKETS_PER_FRAME: usize = FRAME_BYTES.div_ceil(PACKET_DATA);

/// Valor do byte 5 de uma resposta quando o display aceitou o comando.
const OK_MARK: u8 = 0x08;
/// O nível de brilho mais alto. Os níveis vão de 0 (mais escuro) a 7.
pub const MAX_BRIGHTNESS: u8 = 7;

/// Um comando pronto para enviar.
pub type Feature = [u8; FEATURE_LEN];

/// O que pode dar errado ao montar ou interpretar bytes do protocolo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoError {
    /// O display respondeu, mas não confirmou o comando.
    NotAcknowledged(Feature),
    /// Nível de brilho fora da faixa de 0 a 7.
    BrightnessOutOfRange(u8),
    /// O display devolveu uma rotação que não é 0, 1, 2 ou 3.
    UnknownRotation(u8),
    /// O buffer de imagem não tem o tamanho de um frame.
    WrongFrameSize { expected: usize, got: usize },
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtoError::NotAcknowledged(resp) => {
                write!(f, "o display não confirmou o comando: {resp:02X?}")
            }
            ProtoError::BrightnessOutOfRange(v) => {
                write!(f, "brilho {v} fora da faixa de 0 a {MAX_BRIGHTNESS}")
            }
            ProtoError::UnknownRotation(v) => write!(f, "rotação desconhecida: {v}"),
            ProtoError::WrongFrameSize { expected, got } => {
                write!(f, "imagem com {got} bytes, esperado {expected}")
            }
        }
    }
}

impl std::error::Error for ProtoError {}

/// Checksum dos comandos: 0xFF menos a soma dos 8 primeiros bytes.
pub fn checksum(first8: &[u8]) -> u8 {
    let sum = first8.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    0xFFu8.wrapping_sub(sum)
}

/// Monta um comando: `[0, cmd, sub, p1..p5, checksum]`.
pub fn feature(cmd: u8, sub: u8, params: [u8; 5]) -> Feature {
    let mut pkt = [0u8; FEATURE_LEN];
    pkt[1] = cmd;
    pkt[2] = sub;
    pkt[3..8].copy_from_slice(&params);
    pkt[8] = checksum(&pkt[..8]);
    pkt
}

/// Pergunta a identificação do dispositivo.
pub fn identify() -> Feature {
    feature(0x30, 0x00, [0; 5])
}

/// Entra no modo live. Sem isso o display ignora os frames.
pub fn enter_live() -> Feature {
    feature(0x81, 0x01, [0; 5])
}

/// Sai do modo live e deixa o display tocando sozinho o que está na memória
/// dele: `picture` 0 é a animação de fábrica e 1 o conteúdo gravado pelo
/// usuário. O app oficial manda isto ao fechar, com a rotação e o byte de
/// brilho em uso.
pub fn show_stored(rotation: Rotation, wire_brightness: u8, picture: u8) -> Feature {
    feature(0x81, 0x00, [rotation.dir(), wire_brightness, 0, picture, 0])
}

/// Pede a rotação e o brilho atuais.
pub fn get_state() -> Feature {
    feature(0x81, 0x05, [0; 5])
}

/// Define rotação e brilho. O brilho é um nível de 0 (mais escuro) a 7.
pub fn set_state(rotation: Rotation, brightness: u8) -> Result<Feature, ProtoError> {
    if brightness > MAX_BRIGHTNESS {
        return Err(ProtoError::BrightnessOutOfRange(brightness));
    }
    Ok(set_state_raw(rotation, brightness_to_wire(brightness)))
}

/// Define rotação e brilho com o byte de brilho cru. Só para diagnóstico.
pub fn set_state_raw(rotation: Rotation, wire_brightness: u8) -> Feature {
    feature(0x81, 0x04, [rotation.dir(), wire_brightness, 0, 0, 0])
}

/// Converte um nível de brilho no byte que vai para o display.
///
/// No protocolo a escala é invertida: 0 é o mais claro e 7 o mais escuro.
/// Medido em vídeo: valores acima de 7 são aceitos e devolvidos na leitura,
/// mas dão todos o mesmo brilho do 7.
fn brightness_to_wire(level: u8) -> u8 {
    MAX_BRIGHTNESS - level.min(MAX_BRIGHTNESS)
}

/// Converte o byte lido do display em um nível de brilho.
fn brightness_from_wire(wire: u8) -> u8 {
    MAX_BRIGHTNESS - wire.min(MAX_BRIGHTNESS)
}

/// O comando que o app oficial manda antes de `set_state`, zerando rotação
/// e brilho. Depois dele é preciso esperar cerca de 100 ms.
pub fn reset_state() -> Feature {
    feature(0x81, 0x04, [0; 5])
}

/// Rotação da imagem. O protocolo usa quartos de volta (0 a 3), não graus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub fn from_degrees(degrees: u16) -> Option<Self> {
        match degrees {
            0 => Some(Rotation::Deg0),
            90 => Some(Rotation::Deg90),
            180 => Some(Rotation::Deg180),
            270 => Some(Rotation::Deg270),
            _ => None,
        }
    }

    pub fn degrees(self) -> u16 {
        self.dir() as u16 * 90
    }

    /// Valor que vai no byte de rotação do protocolo.
    pub fn dir(self) -> u8 {
        match self {
            Rotation::Deg0 => 0,
            Rotation::Deg90 => 1,
            Rotation::Deg180 => 2,
            Rotation::Deg270 => 3,
        }
    }

    fn from_dir(dir: u8) -> Option<Self> {
        Self::from_degrees(dir as u16 * 90)
    }
}

/// Rotação e brilho lidos do display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayState {
    pub rotation: Rotation,
    /// Nível de 0 (mais escuro) a 7 (mais claro).
    pub brightness: u8,
    /// O byte de brilho como veio do display, para diagnóstico.
    pub wire_brightness: u8,
}

/// Diz se a resposta confirma o comando.
///
/// Não vale para a leitura de iluminação (`0x50`), em que o byte 5 tem
/// outro significado.
pub fn acknowledged(resp: &Feature) -> bool {
    resp[5] == OK_MARK
}

/// Interpreta a resposta de `enter_live` ou `get_state`.
pub fn parse_state(resp: &Feature) -> Result<DisplayState, ProtoError> {
    if !acknowledged(resp) {
        return Err(ProtoError::NotAcknowledged(*resp));
    }
    let rotation = Rotation::from_dir(resp[3]).ok_or(ProtoError::UnknownRotation(resp[3]))?;
    Ok(DisplayState {
        rotation,
        brightness: brightness_from_wire(resp[4]),
        wire_brightness: resp[4],
    })
}

/// O nível mais alto de brilho e de velocidade da iluminação (de 0 a 7).
pub const MAX_LIGHT_LEVEL: u8 = 7;

/// A iluminação das ventoinhas e da bomba.
///
/// Os campos vêm da leitura do app oficial (CHIONE CAST 1.4.3.0), que mostra
/// brilho e velocidade somando 1 ao valor do protocolo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lighting {
    /// `false` segue o conector ARGB da placa-mãe; `true` usa o efeito do
    /// próprio cooler.
    pub internal: bool,
    /// Código do efeito; ver [`LIGHT_EFFECTS`].
    pub effect: u8,
    /// De 0 a 7.
    pub brightness: u8,
    /// De 0 a 7.
    pub speed: u8,
    /// Sentido do efeito: `false` para a direita, `true` para a esquerda.
    pub reversed: bool,
}

/// Os efeitos que o app oficial oferece: código e nome, na ordem da lista
/// dele. No firmware "1.18" ele esconde os estáticos 3, 4 e 5.
pub const LIGHT_EFFECTS: [(u8, &str); 29] = [
    (0, "Static 1"),
    (1, "Static 2"),
    (2, "Static 3"),
    (3, "Static 4"),
    (4, "Static 5"),
    (5, "Static 6"),
    (6, "Static 7"),
    (8, "Rainbow"),
    (16, "Spectrum 1"),
    (23, "Spectrum 2"),
    (7, "Flow 1"),
    (13, "Flow 2"),
    (14, "Flow 3"),
    (15, "Flow 4"),
    (28, "Flow 5"),
    (12, "Wave 1"),
    (17, "Wave 2"),
    (20, "Wave 3"),
    (21, "Wave 4"),
    (24, "Mixing 1"),
    (25, "Mixing 2"),
    (26, "Mixing 3"),
    (18, "Neon 1"),
    (19, "Neon 2"),
    (22, "Neon 3"),
    (27, "Neon 4"),
    (9, "Stack 1"),
    (10, "Stack 2"),
    (11, "Stack 3"),
];
/// O efeito que apaga a iluminação ("Dark" no app oficial).
pub const LIGHT_OFF: u8 = 29;

impl Lighting {
    /// Efeito de cor parada: não tem velocidade nem sentido.
    pub fn is_static(effect: u8) -> bool {
        effect <= 6
    }
}

/// Define a iluminação: `00 40 Nf Ef Br Sp Di 00 chk`.
pub fn set_lighting(lighting: Lighting) -> Feature {
    feature(
        0x40,
        lighting.internal as u8,
        [
            lighting.effect,
            lighting.brightness.min(MAX_LIGHT_LEVEL),
            lighting.speed.min(MAX_LIGHT_LEVEL),
            lighting.reversed as u8,
            0,
        ],
    )
}

/// Pede a iluminação atual, como o app oficial: `00 50 00 FF ...`.
pub fn get_lighting() -> Feature {
    feature(0x50, 0x00, [0xFF, 0, 0, 0, 0])
}

/// Interpreta a resposta de `get_lighting`. Nela o byte 5 é a velocidade,
/// não a marca de comando aceito.
pub fn parse_lighting(resp: &Feature) -> Lighting {
    Lighting {
        internal: resp[2] != 0,
        effect: resp[3],
        brightness: resp[4],
        speed: resp[5],
        reversed: resp[6] != 0,
    }
}

/// Converte uma cor de 8 bits por canal em RGB565 little-endian.
pub fn rgb565(r: u8, g: u8, b: u8) -> [u8; 2] {
    let v: u16 = ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3);
    v.to_le_bytes()
}

/// Converte uma imagem 240x240 em RGB (3 bytes por pixel) para um frame.
pub fn frame_from_rgb(rgb: &[u8]) -> Result<Vec<u8>, ProtoError> {
    let expected = WIDTH * HEIGHT * 3;
    if rgb.len() != expected {
        return Err(ProtoError::WrongFrameSize { expected, got: rgb.len() });
    }
    let mut frame = Vec::with_capacity(FRAME_BYTES);
    for px in rgb.chunks_exact(3) {
        frame.extend_from_slice(&rgb565(px[0], px[1], px[2]));
    }
    Ok(frame)
}

/// Um frame inteiro de uma cor só.
pub fn solid_frame(r: u8, g: u8, b: u8) -> Vec<u8> {
    rgb565(r, g, b).repeat(WIDTH * HEIGHT)
}

/// Divide um frame nos pacotes que vão para o display.
///
/// São 112 pacotes cheios e um último com 512 bytes de pixels completados
/// com zeros. Cada pacote começa com o report ID 0.
pub fn packets(frame: &[u8]) -> Result<impl Iterator<Item = [u8; PACKET_LEN]> + '_, ProtoError> {
    if frame.len() != FRAME_BYTES {
        return Err(ProtoError::WrongFrameSize { expected: FRAME_BYTES, got: frame.len() });
    }
    Ok(frame.chunks(PACKET_DATA).map(|chunk| {
        let mut pkt = [0u8; PACKET_LEN];
        pkt[1..1 + chunk.len()].copy_from_slice(chunk);
        pkt
    }))
}

/// O maior número de quadros que o app aceita gravar na memória do display.
/// É o tamanho do maior GIF que acompanha o app oficial; a capacidade real
/// da memória não é conhecida.
pub const MAX_STORED_FRAMES: usize = 160;

/// Avisa que vêm `frames` quadros para gravar na memória do display:
/// `00 81 03 00 hi lo 00 00 chk`. A resposta precisa confirmar o comando.
pub fn start_store(frames: u16) -> Feature {
    let [hi, lo] = frames.to_be_bytes();
    feature(0x81, 0x03, [0, hi, lo, 0, 0])
}

/// O intervalo de um quadro gravado, na unidade do display, a partir do
/// intervalo em milissegundos. A conta é a do app oficial: nove vezes o
/// intervalo do GIF em centésimos de segundo, com 20 para um centésimo e 90
/// para zero. A unidade em si não é conhecida.
pub fn stored_delay(millis: u64) -> u16 {
    match millis / 10 {
        0 => 90,
        1 => 20,
        centis => (centis * 9).min(u16::MAX as u64) as u16,
    }
}

/// Os pacotes de um quadro para a memória do display. São os mesmos do modo
/// live, mas o último leva o intervalo do quadro, em little-endian, logo
/// depois dos 512 bytes de pixels.
pub fn stored_packets(frame: &[u8], delay: u16) -> Result<Vec<[u8; PACKET_LEN]>, ProtoError> {
    let mut all: Vec<[u8; PACKET_LEN]> = packets(frame)?.collect();
    let used = FRAME_BYTES % PACKET_DATA;
    if let Some(last) = all.last_mut() {
        last[1 + used..1 + used + 2].copy_from_slice(&delay.to_le_bytes());
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_packets_carry_the_frame_delay() {
        // 300 quadros: 0x012C em big-endian.
        assert_eq!(start_store(300)[..8], [0x00, 0x81, 0x03, 0x00, 0x01, 0x2C, 0, 0]);
        let frame = solid_frame(255, 255, 255);
        let stored = stored_packets(&frame, 0x1234).unwrap();
        assert_eq!(stored.len(), PACKETS_PER_FRAME);
        // Os pacotes cheios são iguais aos do modo live.
        let live: Vec<_> = packets(&frame).unwrap().collect();
        assert_eq!(stored[..112], live[..112]);
        // No último: 512 bytes de pixels, o intervalo e o resto zerado.
        let last = stored[112];
        assert_eq!(last[1..513], live[112][1..513]);
        assert_eq!(last[513..515], [0x34, 0x12]);
        assert!(last[515..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn stored_delay_follows_the_official_app() {
        assert_eq!(stored_delay(40), 36);
        assert_eq!(stored_delay(100), 90);
        assert_eq!(stored_delay(10), 20);
        assert_eq!(stored_delay(0), 90);
    }

    // Os vetores abaixo foram medidos no hardware ou lidos do app oficial.

    #[test]
    fn identify_matches_the_official_packet() {
        assert_eq!(identify(), [0x00, 0x30, 0, 0, 0, 0, 0, 0, 0xCF]);
    }

    #[test]
    fn checksum_of_command_0x90() {
        assert_eq!(feature(0x90, 0, [0; 5])[8], 0x6F);
    }

    #[test]
    fn lighting_packets() {
        let rainbow = Lighting { internal: true, effect: 8, brightness: 7, speed: 4, reversed: true };
        let pkt = set_lighting(rainbow);
        assert_eq!(pkt[..8], [0x00, 0x40, 1, 8, 7, 4, 1, 0]);
        assert_eq!(pkt[8], checksum(&pkt[..8]));
        // Níveis acima de 7 não vão para o fio.
        assert_eq!(set_lighting(Lighting { brightness: 200, speed: 9, ..rainbow })[4..6], [7, 7]);
        assert_eq!(get_lighting()[..8], [0x00, 0x50, 0x00, 0xFF, 0, 0, 0, 0]);
    }

    #[test]
    fn parses_the_lighting_read_on_hardware() {
        // Lido do cooler em 2026-12-10: seguindo a placa-mãe.
        let read = parse_lighting(&[0x00, 0x50, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00]);
        assert_eq!(read, Lighting { internal: false, effect: 0, brightness: 0, speed: 0, reversed: true });
        // O que foi gravado volta igual na leitura.
        let sent = Lighting { internal: true, effect: 21, brightness: 3, speed: 6, reversed: false };
        let mut echo = set_lighting(sent);
        echo[1] = 0x50;
        assert_eq!(parse_lighting(&echo), sent);
    }

    #[test]
    fn enter_live_packet() {
        assert_eq!(enter_live(), [0x00, 0x81, 0x01, 0, 0, 0, 0, 0, 0x7D]);
    }

    #[test]
    fn show_stored_packet() {
        // 00 81 00 Dir Bri 00 Pic 00 chk, como no app oficial.
        let pkt = show_stored(Rotation::Deg90, 2, 1);
        assert_eq!(pkt[..8], [0x00, 0x81, 0x00, 1, 2, 0, 1, 0]);
        assert_eq!(pkt[8], checksum(&pkt[..8]));
    }

    #[test]
    fn set_state_uses_quarter_turns() {
        let pkt = set_state_raw(Rotation::Deg270, 40);
        assert_eq!(pkt, [0x00, 0x81, 0x04, 3, 40, 0, 0, 0, 0x4F]);
    }

    #[test]
    fn brightness_is_inverted_on_the_wire() {
        // Nível 7 é o mais claro e vai como 0; nível 0 vai como 7.
        assert_eq!(set_state(Rotation::Deg0, 7).unwrap()[4], 0);
        assert_eq!(set_state(Rotation::Deg0, 0).unwrap()[4], 7);
        assert_eq!(set_state(Rotation::Deg0, 5).unwrap()[4], 2);
    }

    #[test]
    fn set_state_rejects_brightness_above_7() {
        assert_eq!(set_state(Rotation::Deg0, 8), Err(ProtoError::BrightnessOutOfRange(8)));
    }

    #[test]
    fn parses_the_state_measured_on_hardware() {
        // O byte 0x5A (90) estava gravado no display; acima de 7 é o mais escuro.
        let resp = [0x00, 0x81, 0x00, 0x00, 0x5A, 0x08, 0xEE, 0x00, 0x00];
        let state = parse_state(&resp).unwrap();
        assert_eq!(
            state,
            DisplayState { rotation: Rotation::Deg0, brightness: 0, wire_brightness: 90 }
        );
    }

    #[test]
    fn brightness_survives_a_round_trip() {
        for level in 0..=MAX_BRIGHTNESS {
            let sent = set_state(Rotation::Deg0, level).unwrap();
            let resp = [0x00, 0x81, 0x00, sent[3], sent[4], 0x08, 0xEE, 0x00, 0x00];
            assert_eq!(parse_state(&resp).unwrap().brightness, level);
        }
    }

    #[test]
    fn garbage_response_is_not_a_state() {
        // É o que volta quando um comando cai no meio de um frame.
        let resp = [0u8; FEATURE_LEN];
        assert_eq!(parse_state(&resp), Err(ProtoError::NotAcknowledged(resp)));
    }

    #[test]
    fn rotation_round_trip() {
        for degrees in [0, 90, 180, 270] {
            assert_eq!(Rotation::from_degrees(degrees).unwrap().degrees(), degrees);
        }
        assert_eq!(Rotation::from_degrees(45), None);
    }

    #[test]
    fn rgb565_primary_colors() {
        assert_eq!(rgb565(255, 0, 0), [0x00, 0xF8]);
        assert_eq!(rgb565(0, 255, 0), [0xE0, 0x07]);
        assert_eq!(rgb565(0, 0, 255), [0x1F, 0x00]);
        assert_eq!(rgb565(255, 255, 255), [0xFF, 0xFF]);
    }

    #[test]
    fn frame_from_rgb_checks_the_size() {
        assert_eq!(frame_from_rgb(&vec![0u8; WIDTH * HEIGHT * 3]).unwrap().len(), FRAME_BYTES);
        assert!(frame_from_rgb(&[0u8; 10]).is_err());
    }

    #[test]
    fn a_frame_becomes_113_packets() {
        let frame = solid_frame(255, 255, 255);
        let pkts: Vec<_> = packets(&frame).unwrap().collect();
        assert_eq!(pkts.len(), 113);
        assert_eq!(PACKETS_PER_FRAME, 113);

        // Todo pacote começa com o report ID 0.
        assert!(pkts.iter().all(|p| p[0] == 0));
        // Os 112 primeiros vêm cheios de pixels.
        assert!(pkts[..112].iter().all(|p| p[1..].iter().all(|&b| b == 0xFF)));
        // O último tem 512 bytes de pixels e 512 zeros.
        let last = &pkts[112];
        assert!(last[1..513].iter().all(|&b| b == 0xFF));
        assert!(last[513..].iter().all(|&b| b == 0));
    }

    #[test]
    fn packets_reject_a_wrong_sized_frame() {
        assert!(packets(&[0u8; 100]).is_err());
    }
}
