//! A thread que é dona do display.
//!
//! Só ela escreve no dispositivo. O resto do programa manda pedidos por um
//! canal, e eles são atendidos no intervalo entre um quadro e o próximo.
//! Assim um comando nunca cai no meio de uma imagem, que é o que fazia o
//! display responder lixo.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chione_proto::{DisplayState, Lighting, Rotation};
use chione_render::overlay::{Overlay, Painter};
use chione_render::source::{self, FrameSource, SolidSource};
use hidapi::HidApi;

use crate::{Display, Result};

/// Intervalo entre tentativas de reabrir o display.
const RECONNECT_EVERY: Duration = Duration::from_secs(2);
/// Pausa entre o último quadro e o comando de saída do modo live.
const EXIT_PAUSE: Duration = Duration::from_millis(500);

/// O que mostrar na tela.
///
/// A thread recebe a descrição e abre o arquivo ela mesma: o decodificador
/// de GIF não pode ser passado de uma thread para outra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceSpec {
    File(PathBuf),
    Solid([u8; 3]),
}

/// Pedidos para a thread do display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Source(SourceSpec),
    /// O que desenhar por cima da imagem. Sem linhas, não desenha nada.
    Overlay(Overlay),
    /// Máximo de quadros por segundo enviados ao display. Zero tira o limite.
    MaxFps(u32),
    Brightness(u8),
    Rotation(Rotation),
    /// A iluminação das ventoinhas e da bomba.
    Lighting(Lighting),
    /// Grava o arquivo na memória do display, sem o texto dos sensores.
    Store(PathBuf),
    /// O que o display mostra depois que o app fecha: `None` deixa o último
    /// quadro parado; `Some(0)` é a animação de fábrica e `Some(1)` o
    /// conteúdo que o usuário gravou na memória do display.
    OnExit(Option<u8>),
    Quit,
}

/// Avisos que a thread do display manda de volta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// O display foi aberto e está recebendo imagem.
    Connected(DisplayState),
    /// O display sumiu ou não pôde ser aberto. A thread continua tentando.
    Disconnected(String),
    /// Rotação ou brilho mudaram.
    State(DisplayState),
    /// O arquivo pedido não pôde ser aberto ou lido.
    SourceFailed(String),
    /// Um pedido de brilho, rotação ou iluminação falhou.
    CommandFailed(String),
    /// O arquivo foi gravado na memória do display, com este número de quadros.
    Stored(usize),
    /// A gravação na memória do display falhou.
    StoreFailed(String),
}

/// Controle da thread do display.
pub struct Device {
    commands: Sender<Command>,
    pub events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
    /// Fica verdadeiro quando a thread termina, já com o comando de saída enviado.
    finished: Arc<AtomicBool>,
}

/// Encerra a thread do display sem precisar do [`Device`].
///
/// Serve para o aviso de desligamento do Windows, que chega em um ponto do
/// programa onde o `Device` não está à mão.
pub struct Closer {
    commands: Sender<Command>,
    finished: Arc<AtomicBool>,
}

impl Closer {
    /// Pede para a thread parar e espera, até o limite, ela mandar o comando
    /// de saída. Devolve `false` se o limite passou antes.
    pub fn close(&self, limit: Duration) -> bool {
        let _ = self.commands.send(Command::Quit);
        let deadline = Instant::now() + limit;
        while !self.finished.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
        true
    }
}

impl Device {
    /// Inicia a thread, que já começa a tentar abrir o display.
    pub fn spawn(source: SourceSpec) -> Self {
        let (commands, command_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let finished = Arc::new(AtomicBool::new(false));
        let done = finished.clone();
        let thread = thread::Builder::new()
            .name("chione-display".into())
            .spawn(move || {
                Worker::new(command_rx, event_tx, source).run();
                done.store(true, Ordering::Release);
            })
            .expect("não foi possível criar a thread do display");
        Device { commands, events, thread: Some(thread), finished }
    }

    pub fn closer(&self) -> Closer {
        Closer { commands: self.commands.clone(), finished: self.finished.clone() }
    }

    pub fn send(&self, command: Command) {
        // Só falha se a thread já terminou, e aí não há o que fazer.
        let _ = self.commands.send(command);
    }

    /// Pede para a thread parar e espera ela terminar.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = self.commands.send(Command::Quit);
            let _ = thread.join();
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Diz ao laço principal se deve continuar ou encerrar.
/// Quanto o quadro que acabou de sair passou do intervalo mínimo, somado ao
/// que já vinha sobrando.
///
/// Um GIF de 40 ms por quadro com limite de 20 fps (50 ms) não consegue
/// mostrar um quadro a cada 50 ms: ou mostra a cada 40 ou a cada 80. Sem
/// esta conta ele ficaria sempre em 80 ms, que são 12 fps. Com ela os
/// intervalos se alternam e a média fica no limite pedido.
fn next_carry(carry: Duration, delay: Duration, min_interval: Duration) -> Duration {
    // A sobra nunca passa de um intervalo, para não virar uma rajada.
    (carry + delay).saturating_sub(min_interval).min(min_interval)
}

enum Flow {
    Continue,
    Quit,
}

struct Worker {
    commands: Receiver<Command>,
    events: Sender<Event>,
    source: Box<dyn FrameSource>,
    overlay: Overlay,
    /// Menor intervalo entre dois quadros enviados (zero = sem limite).
    min_interval: Duration,
    /// Tempo que os quadros já enviados passaram do intervalo mínimo; é
    /// descontado dos seguintes para a média bater com o limite pedido.
    carry: Duration,
    on_exit: Option<u8>,
    painter: Painter,
    display: Option<Display>,
    /// Evita repetir o mesmo aviso de desconexão a cada tentativa.
    reported_down: bool,
}

impl Worker {
    fn new(commands: Receiver<Command>, events: Sender<Event>, spec: SourceSpec) -> Self {
        let mut worker = Worker {
            commands,
            events,
            source: Box::new(SolidSource::new([0, 0, 0])),
            overlay: Overlay::default(),
            min_interval: Duration::ZERO,
            carry: Duration::ZERO,
            on_exit: None,
            painter: Painter::new(),
            display: None,
            reported_down: false,
        };
        worker.set_source(spec);
        worker
    }

    fn run(mut self) {
        let mut api = match HidApi::new() {
            Ok(api) => api,
            Err(err) => {
                self.emit(Event::Disconnected(err.to_string()));
                return;
            }
        };

        loop {
            if self.display.is_none() && !self.connect(&mut api) {
                // Sem display: espera um pouco, atendendo pedidos, e tenta de novo.
                match self.serve_until(Instant::now() + RECONNECT_EVERY) {
                    Flow::Continue => continue,
                    Flow::Quit => return self.leave(),
                }
            }

            let started = Instant::now();
            let delay = match self.show_next_frame() {
                Ok(delay) => delay,
                Err(err) => {
                    self.disconnected(err.to_string());
                    continue;
                }
            };
            if let Flow::Quit = self.serve_until(started + delay) {
                return self.leave();
            }
        }
    }

    /// Ao encerrar, devolve o display ao que está gravado na memória dele.
    fn leave(&mut self) {
        let (Some(display), Some(picture)) = (&self.display, self.on_exit) else { return };
        // O app oficial espera meio segundo depois do último quadro.
        thread::sleep(EXIT_PAUSE);
        if let Err(err) = display.show_stored(picture) {
            self.emit(Event::CommandFailed(err.to_string()));
        }
    }

    /// Tenta abrir o display e entrar no modo live.
    fn connect(&mut self, api: &mut HidApi) -> bool {
        let opened = api
            .refresh_devices()
            .map_err(Into::into)
            .and_then(|()| Display::open(api))
            .and_then(|display| {
                let state = display.enter_live()?;
                Ok((display, state))
            });
        match opened {
            Ok((display, state)) => {
                self.display = Some(display);
                self.reported_down = false;
                self.emit(Event::Connected(state));
                true
            }
            Err(err) => {
                self.disconnected(err.to_string());
                false
            }
        }
    }

    /// Envia o próximo quadro e devolve quanto tempo ele fica na tela.
    ///
    /// Um erro aqui significa que o display parou de responder.
    fn show_next_frame(&mut self) -> Result<Duration> {
        let mut frame = match self.source.next_frame() {
            Ok(frame) => frame,
            Err(err) => {
                // Arquivo com problema: avisa e segue com tela preta.
                self.emit(Event::SourceFailed(err.to_string()));
                self.source = Box::new(SolidSource::new([0, 0, 0]));
                self.source.next_frame()?
            }
        };
        // Com limite de fps, os quadros que não cabem no intervalo são
        // pulados, e o tempo deles é somado ao do quadro que vai para a tela.
        // Assim a animação mantém a velocidade original.
        let needed = self.min_interval.saturating_sub(self.carry);
        let mut delay = frame.delay;
        while delay < needed {
            let Ok(next) = self.source.next_frame() else { break };
            delay += next.delay;
            frame = next;
        }
        self.carry = next_carry(self.carry, delay, self.min_interval);

        self.painter.draw(&mut frame.image, &self.overlay);
        let bytes = chione_render::to_frame(&frame.image)?;
        if let Some(display) = &self.display {
            display.send_frame(&bytes)?;
        }
        Ok(delay)
    }

    /// Atende pedidos até o horário dado.
    fn serve_until(&mut self, deadline: Instant) -> Flow {
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.commands.recv_timeout(wait) {
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return Flow::Quit,
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => return Flow::Continue,
            }
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Source(spec) => self.set_source(spec),
            Command::Overlay(overlay) => self.overlay = overlay,
            Command::MaxFps(fps) => {
                self.min_interval =
                    if fps == 0 { Duration::ZERO } else { Duration::from_secs(1) / fps };
            }
            Command::Brightness(value) => {
                self.change_state(|display, now| display.set_state(now.rotation, value))
            }
            Command::Rotation(rotation) => {
                self.change_state(|display, now| display.set_state(rotation, now.brightness))
            }
            Command::Lighting(lighting) => self.set_lighting(lighting),
            Command::Store(path) => self.store(&path),
            Command::OnExit(picture) => self.on_exit = picture,
            Command::Quit => {}
        }
    }

    /// Troca a fonte. Se a nova não abrir, a atual continua na tela.
    fn set_source(&mut self, spec: SourceSpec) {
        let opened: std::result::Result<Box<dyn FrameSource>, _> = match spec {
            SourceSpec::File(path) => source::open(path),
            SourceSpec::Solid(rgb) => Ok(Box::new(SolidSource::new(rgb))),
        };
        match opened {
            Ok(source) => self.source = source,
            Err(err) => self.emit(Event::SourceFailed(err.to_string())),
        }
    }

    /// Muda rotação ou brilho e volta ao modo live.
    fn change_state(&mut self, change: impl FnOnce(&Display, DisplayState) -> Result<DisplayState>) {
        let Some(display) = &self.display else {
            self.emit(Event::CommandFailed("o display não está conectado".into()));
            return;
        };
        let result = display
            .state()
            .and_then(|now| change(display, now))
            .and_then(|state| {
                display.enter_live()?;
                Ok(state)
            });
        match result {
            Ok(state) => self.emit(Event::State(state)),
            Err(err) => self.emit(Event::CommandFailed(err.to_string())),
        }
    }

    /// Muda a iluminação e volta ao modo live, como nas outras mudanças.
    fn set_lighting(&mut self, lighting: Lighting) {
        let Some(display) = &self.display else {
            self.emit(Event::CommandFailed("o display não está conectado".into()));
            return;
        };
        let result = display.set_lighting(lighting).and_then(|()| display.enter_live());
        if let Err(err) = result {
            self.emit(Event::CommandFailed(err.to_string()));
        }
    }

    /// Grava o arquivo na memória do display. O envio de imagem fica parado
    /// enquanto isso, porque é esta mesma thread que grava.
    fn store(&mut self, path: &std::path::Path) {
        let Some(display) = &self.display else {
            self.emit(Event::StoreFailed("o display não está conectado".into()));
            return;
        };
        let result = crate::stored_frames(path).and_then(|frames| {
            display.store(&frames)?;
            Ok(frames.len())
        });
        match result {
            Ok(count) => self.emit(Event::Stored(count)),
            Err(err) => self.emit(Event::StoreFailed(err.to_string())),
        }
    }

    fn disconnected(&mut self, reason: String) {
        self.display = None;
        if !self.reported_down {
            self.reported_down = true;
            self.emit(Event::Disconnected(reason));
        }
    }

    fn emit(&self, event: Event) {
        // Se ninguém estiver ouvindo, o aviso é simplesmente descartado.
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simula o envio de quadros de duração fixa e devolve quantos saíram
    /// em `total` de animação.
    fn shown(frame: Duration, min_interval: Duration, total: Duration) -> u32 {
        let (mut carry, mut elapsed, mut count) = (Duration::ZERO, Duration::ZERO, 0);
        while elapsed < total {
            let needed = min_interval.saturating_sub(carry);
            let mut delay = frame;
            while delay < needed {
                delay += frame;
            }
            carry = next_carry(carry, delay, min_interval);
            elapsed += delay;
            count += 1;
        }
        count
    }

    #[test]
    fn limit_is_met_on_average() {
        let ms = Duration::from_millis;
        // GIF de 25 fps limitado a 20: saem 20 quadros por segundo, não 12.
        assert_eq!(shown(ms(40), ms(50), ms(10_000)), 200);
        // Limitado a 10: um quadro a cada 100 ms, na média.
        assert_eq!(shown(ms(40), ms(100), ms(10_000)), 100);
    }

    #[test]
    fn no_limit_sends_every_frame() {
        let ms = Duration::from_millis;
        assert_eq!(shown(ms(40), Duration::ZERO, ms(1_000)), 25);
    }

    #[test]
    fn slow_source_is_not_sped_up() {
        let ms = Duration::from_millis;
        // GIF de 5 fps com limite de 20: continua em 5.
        assert_eq!(shown(ms(200), ms(50), ms(2_000)), 10);
    }
}
