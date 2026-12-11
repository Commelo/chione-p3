//! Conversa direta com o display, um comando por vez.

use std::thread::sleep;
use std::time::Duration;

use chione_proto as proto;
use chione_proto::{DisplayState, Feature, Lighting, Rotation};
use hidapi::{HidApi, HidDevice};

use crate::Result;

/// Quantas vezes repetir um comando cuja resposta veio inválida.
const FEATURE_TRIES: u32 = 4;

pub struct Display {
    dev: HidDevice,
}

impl Display {
    /// Abre a interface do LCD entre todas as que o dispositivo expõe.
    pub fn open(api: &HidApi) -> Result<Self> {
        let info = api
            .device_list()
            .find(|d| {
                d.vendor_id() == proto::VID
                    && d.product_id() == proto::PID
                    && d.usage_page() == proto::USAGE_PAGE
            })
            .ok_or(
                "display não encontrado (1B80:B522, usage page FF02). \
                 Confira o cabo USB e feche outros apps que usem o display.",
            )?;
        Ok(Display { dev: info.open_device(api)? })
    }

    /// Envia um comando e devolve a resposta.
    ///
    /// Se o display ainda estiver terminando de receber um frame, a resposta
    /// vem vazia ou com bytes de imagem. Nesse caso espera um pouco e repete.
    pub fn feature(&self, pkt: &Feature) -> Result<Feature> {
        let mut resp = [0u8; proto::FEATURE_LEN];
        for attempt in 1..=FEATURE_TRIES {
            self.dev.send_feature_report(pkt)?;
            // O primeiro byte do buffer diz qual report ID queremos ler (0).
            resp = [0u8; proto::FEATURE_LEN];
            self.dev.get_feature_report(&mut resp)?;
            // Uma resposta válida repete o código do comando no byte 1.
            if resp[1] == pkt[1] {
                return Ok(resp);
            }
            sleep(Duration::from_millis(40 * attempt as u64));
        }
        Err(format!("resposta inválida do display: {resp:02X?}").into())
    }

    /// Entra no modo live. Sem isso o display ignora os frames.
    pub fn enter_live(&self) -> Result<DisplayState> {
        let resp = self.feature(&proto::enter_live())?;
        Ok(proto::parse_state(&resp)?)
    }

    pub fn state(&self) -> Result<DisplayState> {
        let resp = self.feature(&proto::get_state())?;
        Ok(proto::parse_state(&resp)?)
    }

    /// Define rotação e brilho e devolve o estado lido de volta.
    ///
    /// O app oficial zera os dois valores antes de gravar os novos, e o
    /// display só aceita a mudança de forma confiável desse jeito.
    pub fn set_state(&self, rotation: Rotation, brightness: u8) -> Result<DisplayState> {
        let pkt = proto::set_state(rotation, brightness)?;
        let current = self.state()?;
        if current.rotation != Rotation::Deg0 || current.wire_brightness != 0 {
            self.feature(&proto::reset_state())?;
            sleep(Duration::from_millis(150));
        }
        let resp = self.feature(&pkt)?;
        if !proto::acknowledged(&resp) {
            return Err(proto::ProtoError::NotAcknowledged(resp).into());
        }
        sleep(Duration::from_millis(50));
        self.state()
    }

    /// Sai do modo live e deixa o display tocando o que está na memória
    /// dele, com a rotação e o brilho atuais. Ver `proto::show_stored`.
    pub fn show_stored(&self, picture: u8) -> Result<()> {
        let now = self.state()?;
        let resp = self.feature(&proto::show_stored(now.rotation, now.wire_brightness, picture))?;
        if !proto::acknowledged(&resp) {
            return Err(proto::ProtoError::NotAcknowledged(resp).into());
        }
        Ok(())
    }

    /// Lê a iluminação das ventoinhas e da bomba.
    pub fn lighting(&self) -> Result<Lighting> {
        Ok(proto::parse_lighting(&self.feature(&proto::get_lighting())?))
    }

    /// Define a iluminação das ventoinhas e da bomba.
    pub fn set_lighting(&self, lighting: Lighting) -> Result<()> {
        let resp = self.feature(&proto::set_lighting(lighting))?;
        if !proto::acknowledged(&resp) {
            return Err(proto::ProtoError::NotAcknowledged(resp).into());
        }
        Ok(())
    }

    /// Grava quadros na memória do display, no lugar do que estava lá, e
    /// volta ao modo live. Cada quadro vem com o intervalo já na unidade do
    /// display (`proto::stored_delay`). Uma imagem parada vai como dois
    /// quadros iguais, como faz o app oficial.
    ///
    /// Nada pode ser enviado ao display durante a gravação.
    /// Os quadros vêm de [`stored_frames`].
    pub fn store(&self, frames: &[(Vec<u8>, u16)]) -> Result<()> {
        if frames.is_empty() || frames.len() > proto::MAX_STORED_FRAMES {
            return Err(format!(
                "a memória do display aceita de 1 a {} quadros; vieram {}",
                proto::MAX_STORED_FRAMES,
                frames.len()
            )
            .into());
        }
        // Monta tudo antes de avisar o display, para não parar no meio.
        let mut packets = Vec::with_capacity(frames.len());
        for (frame, delay) in frames {
            packets.push(proto::stored_packets(frame, *delay)?);
        }
        // O app oficial para o envio de imagem e espera antes de começar.
        sleep(Duration::from_millis(250));
        let resp = self.feature(&proto::start_store(frames.len() as u16))?;
        if !proto::acknowledged(&resp) {
            return Err(proto::ProtoError::NotAcknowledged(resp).into());
        }
        for frame in &packets {
            for pkt in frame {
                self.dev.write(pkt)?;
            }
        }
        // O display precisa de um tempo por quadro para terminar de gravar.
        sleep(Duration::from_millis(20 * frames.len() as u64));
        self.enter_live()?;
        Ok(())
    }

    /// Grava rotação e o byte de brilho cru, sem zerar antes. Só para diagnóstico.
    pub fn set_state_raw(&self, rotation: Rotation, wire_brightness: u8) -> Result<DisplayState> {
        let resp = self.feature(&proto::set_state_raw(rotation, wire_brightness))?;
        if !proto::acknowledged(&resp) {
            return Err(proto::ProtoError::NotAcknowledged(resp).into());
        }
        self.state()
    }

    /// Envia um frame completo, pacote por pacote.
    pub fn send_frame(&self, frame: &[u8]) -> Result<()> {
        for pkt in proto::packets(frame)? {
            self.dev.write(&pkt)?;
        }
        Ok(())
    }
}

/// Prepara um arquivo para a memória do display: os quadros já no formato
/// do display, cada um com o seu intervalo.
///
/// Serve imagem parada e GIF de até [`proto::MAX_STORED_FRAMES`] quadros.
/// Vídeo é recusado: a memória guarda poucos segundos.
pub fn stored_frames(path: &std::path::Path) -> Result<Vec<(Vec<u8>, u16)>> {
    if chione_render::video::is_video(path) {
        return Err("vídeo não pode ser gravado na memória do display; use uma imagem ou um GIF".into());
    }
    let mut frames = Vec::new();
    for frame in chione_render::source::all_frames(path)? {
        let delay = proto::stored_delay(frame.delay.as_millis() as u64);
        frames.push((chione_render::to_frame(&frame.image)?, delay));
    }
    if frames.len() == 1 {
        // Imagem parada: dois quadros iguais com o intervalo do app oficial.
        frames[0].1 = 90;
        frames.push(frames[0].clone());
    }
    if frames.len() > proto::MAX_STORED_FRAMES {
        return Err(format!(
            "o arquivo tem {} quadros e a memória do display aceita até {}",
            frames.len(),
            proto::MAX_STORED_FRAMES
        )
        .into());
    }
    Ok(frames)
}
