//! Ferramenta de diagnóstico do display LCD do Chione P3.

use std::time::{Duration, Instant};

use chione_hid::{Command, Device, Display, Event, HidApi, Result, SourceSpec};
use chione_proto as proto;
use chione_proto::Rotation;

const HELP: &str = "\
chionectl: diagnóstico do Chione P3 Display by Commelo (não oficial)

Uso: chionectl <comando> [argumentos]

  list                       lista os dispositivos USB do fabricante (VID 1B80)
  info                       mostra identificação, rotação, brilho e respostas brutas
  brightness <0-7>           define o brilho da tela (0 = mais escuro, 7 = mais claro)
  rotation <0|90|180|270>    define a rotação da imagem
  light                      mostra a iluminação atual e a lista de efeitos
  light board                iluminação segue o conector ARGB da placa-mãe
  light <efeito> [brilho velocidade sentido]
                             efeito do cooler (código da lista; brilho e
                             velocidade de 0 a 7; sentido 0 ou 1)
  color <r> <g> <b> [seg]    mostra uma cor (0-255 por canal) por alguns segundos
  image <arquivo> [seg]      mostra uma imagem PNG, JPEG, WebP ou GIF (1º quadro)
  play <arquivo> [seg]       toca um GIF animado (ou imagem) no ritmo do arquivo
  store <arquivo> sim        GRAVA a imagem ou o GIF na memória do display, no
                             lugar do que está gravado lá (sem volta); sem a
                             palavra sim, só mostra o que seria gravado
  bench [seg]                mede quantos frames por segundo o display aceita
  stress <arquivo> [vezes]   troca o brilho várias vezes enquanto o arquivo toca
  probe                      mede quanto tempo o display aguenta sem receber imagem
  idle                       mostra cores com pausas crescentes sem enviar imagem
  gpu                        lista as placas de vídeo e suas leituras
  sensors [seg]              mostra as leituras dos sensores a cada segundo
  lhm                        lista os sensores avançados (LibreHardwareMonitor)
  lhm <seg> <id>...          mostra as leituras dos sensores avançados pedidos
  preview <arquivo> <saída> [layout fundo]
                             grava em PNG a imagem com o texto dos sensores
                             (layout: compact, list, grid, large, icon-rows, icon-stack,
                             icon-large, both-side, both-line, both-grid, both-large; fundo: none, light, dark)
  calib                      sequência de brilhos para filmar e medir a escala real

Feche outros apps que usem o display antes de rodar.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = run(&args) {
        eprintln!("erro: {err}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<()> {
    // Transforma `Vec<String>` em fatias de texto para comparar no `match`.
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["list"] => list(),
        ["info"] => info(),
        ["brightness", value] => brightness(value.parse()?),
        ["rotation", value] => rotation(value.parse()?),
        ["light"] => light_show(),
        ["light", "board"] => light_set(None),
        ["light", effect] => light_set(Some((effect.parse()?, 7, 4, 0))),
        ["light", effect, level, speed, way] => {
            light_set(Some((effect.parse()?, level.parse()?, speed.parse()?, way.parse()?)))
        }
        ["color", r, g, b] => color(r.parse()?, g.parse()?, b.parse()?, 5),
        ["color", r, g, b, secs] => color(r.parse()?, g.parse()?, b.parse()?, secs.parse()?),
        ["image", path] => image(path, 5),
        ["image", path, secs] => image(path, secs.parse()?),
        ["play", path] => play(path, 10),
        ["play", path, secs] => play(path, secs.parse()?),
        ["store", path] => store(path, false),
        ["store", path, "sim"] => store(path, true),
        ["bench"] => bench(10),
        ["bench", secs] => bench(secs.parse()?),
        ["stress", path] => stress(path, 50),
        ["stress", path, times] => stress(path, times.parse()?),
        ["probe"] => probe(),
        ["preview", path, out] => preview(path, out, "compact", "none"),
        ["preview", path, out, layout, backdrop] => preview(path, out, layout, backdrop),
        ["idle"] => idle(),
        ["gpu"] => gpu(),
        ["sensors"] => sensors(5),
        ["sensors", secs] => sensors(secs.parse()?),
        ["lhm"] => lhm(0, &[]),
        ["lhm", secs, ids @ ..] => lhm(secs.parse()?, ids),
        ["calib"] => calib(),
        ["calib2"] => calib2(),
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

/// Lista todas as interfaces HID do fabricante, de qualquer modelo.
fn list() -> Result<()> {
    let api = HidApi::new()?;
    let mut found = 0;
    for d in api.device_list().filter(|d| d.vendor_id() == proto::VID) {
        found += 1;
        let lcd = d.product_id() == proto::PID && d.usage_page() == proto::USAGE_PAGE;
        println!(
            "{:04X}:{:04X}  usage page {:04X}  usage {:04X}  interface {:>2}  {} / {}{}",
            d.vendor_id(),
            d.product_id(),
            d.usage_page(),
            d.usage(),
            d.interface_number(),
            d.manufacturer_string().unwrap_or("?"),
            d.product_string().unwrap_or("?"),
            if lcd { "  <- LCD do Chione P3" } else { "" },
        );
    }
    if found == 0 {
        println!("Nenhum dispositivo com VID {:04X} encontrado.", proto::VID);
    }
    Ok(())
}

fn info() -> Result<()> {
    let api = HidApi::new()?;
    let display = Display::open(&api)?;

    let state = display.state()?;
    println!("Rotação: {}°", state.rotation.degrees());
    println!(
        "Brilho:  nível {} de {} (byte no display: {})",
        state.brightness,
        proto::MAX_BRIGHTNESS,
        state.wire_brightness
    );

    // Respostas brutas, úteis para comparar firmwares e modelos diferentes.
    println!();
    println!("Respostas brutas (só leitura):");
    let queries = [
        ("identificação  30   ", proto::identify()),
        ("estado         81/05", proto::get_state()),
        ("consulta       81/02", proto::feature(0x81, 0x02, [0; 5])),
        ("iluminação     50   ", proto::get_lighting()),
    ];
    for (name, pkt) in queries {
        match display.feature(&pkt) {
            Ok(resp) => println!("  {name}  {}", hex(&resp)),
            Err(err) => println!("  {name}  erro: {err}"),
        }
    }
    Ok(())
}

fn brightness(value: u8) -> Result<()> {
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    let before = display.state()?;
    let after = display.set_state(before.rotation, value)?;
    println!(
        "Brilho: nível {} -> {} (byte no display: {} -> {})",
        before.brightness, after.brightness, before.wire_brightness, after.wire_brightness
    );
    Ok(())
}

fn rotation(degrees: u16) -> Result<()> {
    let rotation = Rotation::from_degrees(degrees).ok_or("a rotação deve ser 0, 90, 180 ou 270")?;
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    let before = display.state()?;
    let after = display.set_state(rotation, before.brightness)?;
    println!("Rotação: {}° -> {}°", before.rotation.degrees(), after.rotation.degrees());
    Ok(())
}

fn describe(light: proto::Lighting) -> String {
    let name = proto::LIGHT_EFFECTS
        .iter()
        .find(|(code, _)| *code == light.effect)
        .map_or(if light.effect == proto::LIGHT_OFF { "Dark (apagado)" } else { "desconhecido" }, |(_, name)| *name);
    format!(
        "{}, efeito {} ({name}), brilho {}, velocidade {}, sentido {}",
        if light.internal { "efeito do cooler" } else { "segue a placa-mãe" },
        light.effect,
        light.brightness,
        light.speed,
        light.reversed as u8,
    )
}

fn light_show() -> Result<()> {
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    println!("Agora: {}", describe(display.lighting()?));
    println!();
    println!("Efeitos:");
    for (code, name) in proto::LIGHT_EFFECTS {
        println!("  {code:>2}  {name}");
    }
    println!("  {:>2}  Dark (apagado)", proto::LIGHT_OFF);
    Ok(())
}

/// `None` devolve a iluminação à placa-mãe, mantendo os outros campos.
fn light_set(effect: Option<(u8, u8, u8, u8)>) -> Result<()> {
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    let before = display.lighting()?;
    println!("Antes:  {}", describe(before));
    let wanted = match effect {
        None => proto::Lighting { internal: false, ..before },
        Some((effect, brightness, speed, way)) => {
            proto::Lighting { internal: true, effect, brightness, speed, reversed: way != 0 }
        }
    };
    display.set_lighting(wanted)?;
    println!("Depois: {}", describe(display.lighting()?));
    Ok(())
}

fn color(r: u8, g: u8, b: u8, secs: u64) -> Result<()> {
    let fps = stream(&proto::solid_frame(r, g, b), secs)?;
    println!("Cor ({r}, {g}, {b}) por {secs} s, a {fps:.1} fps.");
    Ok(())
}

fn image(path: &str, secs: u64) -> Result<()> {
    let img = chione_render::load_image(path)?;
    let fps = stream(&chione_render::to_frame(&img)?, secs)?;
    println!("{path} por {secs} s, a {fps:.1} fps.");
    Ok(())
}

/// Toca um arquivo respeitando o tempo de cada quadro.
fn play(path: &str, secs: u64) -> Result<()> {
    let mut source = chione_render::source::open(path)?;
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    display.enter_live()?;

    let start = Instant::now();
    let limit = Duration::from_secs(secs);
    let mut frames = 0u32;
    let mut busy = Duration::ZERO;
    while start.elapsed() < limit {
        let frame_start = Instant::now();
        let frame = source.next_frame()?;
        display.send_frame(&chione_render::to_frame(&frame.image)?)?;

        // Dorme só o que falta do tempo do quadro, descontando o que já
        // foi gasto decodificando e enviando.
        let spent = frame_start.elapsed();
        busy += spent;
        frames += 1;
        if let Some(rest) = frame.delay.checked_sub(spent) {
            std::thread::sleep(rest);
        }
    }

    let fps = frames as f64 / start.elapsed().as_secs_f64();
    let ms_per_frame = busy.as_secs_f64() * 1000.0 / frames.max(1) as f64;
    println!("{frames} quadros em {secs} s ({fps:.1} fps), {ms_per_frame:.1} ms de trabalho por quadro.");
    Ok(())
}

/// Grava um arquivo na memória do display. Sem `confirmed`, só mostra o
/// que seria gravado.
fn store(path: &str, confirmed: bool) -> Result<()> {
    let frames = chione_hid::stored_frames(std::path::Path::new(path))?;
    println!(
        "{} quadros, intervalos de {} a {} (unidade do display)",
        frames.len(),
        frames.iter().map(|(_, delay)| *delay).min().unwrap_or(0),
        frames.iter().map(|(_, delay)| *delay).max().unwrap_or(0),
    );
    if !confirmed {
        println!("Nada foi gravado. Para gravar: chionectl store <arquivo> sim");
        return Ok(());
    }
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    display.enter_live()?;
    let started = Instant::now();
    display.store(&frames)?;
    println!("Gravado em {:.1} s.", started.elapsed().as_secs_f64());
    // Sai do modo live para o display tocar sozinho o que acabou de receber.
    std::thread::sleep(Duration::from_millis(500));
    display.show_stored(1)?;
    println!("O display agora mostra o conteúdo gravado.");
    Ok(())
}

fn bench(secs: u64) -> Result<()> {
    let fps = stream(&test_pattern(), secs)?;
    println!("{fps:.1} frames por segundo em {secs} s.");
    Ok(())
}

/// Troca o brilho repetidamente enquanto a thread do display toca o arquivo.
///
/// É o teste do problema antigo: um comando enviado no meio de um quadro
/// fazia o display responder lixo.
fn stress(path: &str, times: u32) -> Result<()> {
    let device = Device::spawn(SourceSpec::File(path.into()));
    let wait = Duration::from_secs(5);

    let original = match next_event(&device, wait)? {
        Event::Connected(state) => state.brightness,
        other => return Err(format!("o display não conectou: {other:?}").into()),
    };
    println!("Conectado, brilho {original}. Trocando o brilho {times} vezes...");

    let start = Instant::now();
    let mut failures = 0;
    for i in 0..times {
        let target = if i % 2 == 0 { 3 } else { 7 };
        device.send(Command::Brightness(target));
        match next_event(&device, wait)? {
            Event::State(state) if state.brightness == target => {}
            other => {
                failures += 1;
                println!("  troca {} falhou: {other:?}", i + 1);
            }
        }
    }
    let elapsed = start.elapsed().as_secs_f64();

    device.send(Command::Brightness(original));
    let restored = next_event(&device, wait)?;
    device.shutdown();

    println!("{} de {times} trocas certas em {elapsed:.1} s.", times - failures);
    println!("Brilho restaurado: {restored:?}");
    if failures > 0 {
        return Err(format!("{failures} trocas falharam").into());
    }
    Ok(())
}

fn next_event(device: &Device, wait: Duration) -> Result<Event> {
    Ok(device.events.recv_timeout(wait).map_err(|_| "o display não respondeu a tempo")?)
}

/// Mostra o padrão de teste, fica um tempo sem mandar nada e lê o estado.
///
/// Serve para descobrir de quanto em quanto tempo uma imagem parada precisa
/// ser reenviada. Olhe o display: quando o padrão sumir, o intervalo passou
/// do limite.
fn probe() -> Result<()> {
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    let frame = test_pattern();
    println!("pausa (ms)  resposta do estado");
    for gap_ms in [0u64, 250, 500, 1000, 2000, 3000, 5000, 8000] {
        display.enter_live()?;
        for _ in 0..10 {
            display.send_frame(&frame)?;
        }
        std::thread::sleep(Duration::from_millis(gap_ms));
        let resp = display.feature(&proto::get_state())?;
        println!("{gap_ms:>10}  {}", hex(&resp));
    }
    Ok(())
}

/// Descobre quanto tempo o display aguenta sem receber imagem.
///
/// Mostra uma cor, fica parado por um tempo cada vez maior e então manda a
/// cor seguinte, sem pedir o modo live de novo. Olhe o display: a cor tem
/// que ficar na tela durante a pausa, e a seguinte tem que aparecer inteira.
fn idle() -> Result<()> {
    const STEPS: [(&str, [u8; 3], u64); 7] = [
        ("vermelho", [255, 0, 0], 1),
        ("verde", [0, 255, 0], 2),
        ("azul", [0, 0, 255], 5),
        ("amarelo", [255, 255, 0], 10),
        ("rosa", [255, 0, 255], 20),
        ("ciano", [0, 255, 255], 40),
        ("branco", [255, 255, 255], 3),
    ];
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    display.enter_live()?;
    let start = Instant::now();
    for (name, [r, g, b], pause) in STEPS {
        let sent = display.send_frame(&proto::solid_frame(r, g, b));
        println!(
            "{:6.1} s  {name:<9} enviado ({}), agora {pause} s sem enviar nada",
            start.elapsed().as_secs_f64(),
            if sent.is_ok() { "ok" } else { "ERRO" }
        );
        sent?;
        std::thread::sleep(Duration::from_secs(pause));
    }
    println!("{:6.1} s  fim", start.elapsed().as_secs_f64());
    Ok(())
}

/// Lista as placas de vídeo e o que o Windows informa de cada uma.
fn gpu() -> Result<()> {
    for adapter in chione_sensors::gpu::adapters() {
        println!(
            "{:<40} luid {:08x}:{:08x}  VRAM {:>6.1} GB  temp {:?}  fan {:?}  potência {:?}",
            adapter.name,
            adapter.luid.0,
            adapter.luid.1,
            adapter.dedicated_memory as f64 / (1u64 << 30) as f64,
            adapter.temperature,
            adapter.fan_rpm,
            adapter.power_percent,
        );
    }
    match chione_sensors::gpu::main_adapter() {
        Some(adapter) => println!("Principal: {}", adapter.name),
        None => println!("Nenhuma placa de vídeo encontrada."),
    }
    Ok(())
}

/// Mostra as leituras dos sensores, uma vez por segundo.
fn sensors(secs: u64) -> Result<()> {
    let ids: Vec<String> = chione_sensors::CATALOG.iter().map(|(id, _)| id.to_string()).collect();
    let mut sensors = chione_sensors::NativeSensors::new();
    for _ in 0..secs {
        std::thread::sleep(Duration::from_secs(1));
        sensors.sample(&ids);
        let line: Vec<String> =
            sensors.read(&ids).iter().map(|r| format!("{} {}", r.label, r.text)).collect();
        println!("{}", line.join("   "));
    }
    Ok(())
}

/// Lista os sensores avançados ou, com identificadores, mostra as leituras.
///
/// O processo auxiliar é procurado na pasta `sensorworker`, ao lado deste
/// executável.
fn lhm(secs: u64, ids: &[&str]) -> Result<()> {
    let worker = std::env::current_exe()?.with_file_name("sensorworker").join("sensorworker.exe");
    let ids: Vec<String> = ids.iter().map(|id| format!("{}{id}", chione_sensors::lhm::PREFIX)).collect();
    let mut sensors = chione_sensors::Sensors::new(worker, Vec::new());
    if ids.is_empty() {
        sensors.scan(true);
    }
    // Uma hora de limite só importa na listagem, que sai antes ao receber a lista.
    for _ in 0..if ids.is_empty() { 3600 } else { secs + 1 } {
        sensors.sample(&ids);
        for event in sensors.poll() {
            match event {
                chione_sensors::lhm::LhmEvent::Started(catalog) => {
                    println!("processo auxiliar aberto: admin {}, {} sensores", catalog.admin, catalog.sensors.len());
                    if ids.is_empty() {
                        for sensor in catalog.sensors.iter().filter(|sensor| sensor.in_menu()) {
                            println!(
                                "{:<30} {:<12} {:<34} {:<24} [{}]",
                                sensor.id,
                                sensor.kind,
                                sensor.hardware,
                                sensor.name,
                                sensor.label()
                            );
                        }
                        return Ok(());
                    }
                }
                chione_sensors::lhm::LhmEvent::Failed(reason) => println!("falhou: {reason}"),
            }
        }
        let line: Vec<String> =
            sensors.read(&ids).iter().map(|r| format!("{} {}", r.label, r.text)).collect();
        if !line.is_empty() {
            println!("{}", line.join("   "));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

/// Grava em PNG como a imagem ficaria no display com o texto dos sensores,
/// usando valores de exemplo. Não precisa do display.
fn preview(path: &str, out: &str, layout: &str, backdrop: &str) -> Result<()> {
    use chione_render::overlay::{Backdrop, Layout, Overlay, OverlayLine, Painter};
    let mut image = chione_render::load_image(path)?;
    use chione_render::icons::Icon;
    let lines = [
        ("CPU", "37%", [255, 255, 255], Icon::Cpu),
        ("RAM", "92%", [255, 82, 82], Icon::Ram),
        ("GPU", "64°C", [70, 220, 255], Icon::Gpu),
        ("VRAM", "78%", [255, 214, 64], Icon::Gpu),
        ("FAN", "1200 RPM", [255, 255, 255], Icon::Fan),
        ("SSD", "41°C", [255, 255, 255], Icon::Disk),
    ]
    .map(|(label, text, color, icon)| OverlayLine {
        label: label.into(),
        text: text.into(),
        color,
        icon: Some(icon),
        ..OverlayLine::default()
    });
    let overlay = Overlay {
        lines: lines.to_vec(),
        layout: Layout::from_name(layout).ok_or("layout desconhecido")?,
        backdrop: Backdrop::from_name(backdrop).ok_or("fundo desconhecido")?,
        font_size: 36,
        font: String::new(),
        label_font: String::new(),
        ..Overlay::default()
    };
    Painter::new().draw(&mut image, &overlay);
    image.save(out)?;
    println!("Prévia gravada em {out}");
    Ok(())
}

/// Segundo teste filmável: o comando de modo live desfaz o brilho?
///
/// Alterna "gravar brilho" e "entrar no modo live" sobre o mesmo cinza. Se
/// a luz cair toda vez que o modo live é reenviado, o brilho precisa ser
/// gravado depois dele, e não antes.
fn calib2() -> Result<()> {
    enum Step {
        Brightness(u8),
        EnterLive,
    }
    use Step::*;
    const STEPS: [Step; 12] = [
        Brightness(0),
        EnterLive,
        Brightness(0),
        Brightness(3),
        EnterLive,
        Brightness(3),
        Brightness(7),
        EnterLive,
        Brightness(0),
        EnterLive,
        EnterLive,
        Brightness(0),
    ];
    const HOLD: Duration = Duration::from_millis(2500);
    const GAP: Duration = Duration::from_millis(400);

    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    let original = display.state()?;
    display.enter_live()?;

    let gray = proto::solid_frame(170, 170, 170);
    let white = proto::solid_frame(255, 255, 255);
    let black = proto::solid_frame(0, 0, 0);
    let hold = |frame: &[u8], time: Duration| -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < time {
            display.send_frame(frame)?;
        }
        Ok(())
    };

    let start = Instant::now();
    for _ in 0..3 {
        hold(&white, GAP)?;
        hold(&black, GAP)?;
    }
    for (index, step) in STEPS.iter().enumerate() {
        let (label, state) = match step {
            Brightness(value) => {
                (format!("grava byte {value}"), display.set_state_raw(original.rotation, *value)?)
            }
            EnterLive => ("modo live".to_string(), display.enter_live()?),
        };
        println!(
            "{:6.2} s  etapa {:>2}: {label:<14} byte lido {}",
            start.elapsed().as_secs_f64(),
            index + 1,
            state.wire_brightness
        );
        hold(&gray, HOLD)?;
        hold(&black, GAP)?;
    }
    println!("{:6.2} s  fim", start.elapsed().as_secs_f64());

    let restored = display.set_state_raw(original.rotation, original.wire_brightness)?;
    println!("Byte de brilho restaurado para {}.", restored.wire_brightness);
    Ok(())
}

/// Sequência de brilhos feita para ser filmada e medida depois.
///
/// O display aceita qualquer byte de brilho de 0 a 100 e o devolve na
/// leitura, mas isso não prova que a luz muda: só filmando dá para saber.
/// A imagem é sempre o mesmo cinza, então a única coisa que muda é a luz de
/// fundo. Três piscadas marcam o início, e uma tela preta curta separa cada
/// valor do seguinte.
///
/// Foi este teste que mostrou a escala real: 0 é o mais claro, 7 o mais
/// escuro, e tudo acima de 7 é igual ao 7.
fn calib() -> Result<()> {
    const VALUES: [u8; 17] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 30, 50, 70, 90, 100];
    const STEP: Duration = Duration::from_millis(2000);
    const GAP: Duration = Duration::from_millis(400);

    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    let original = display.state()?;
    display.enter_live()?;

    let gray = proto::solid_frame(170, 170, 170);
    let white = proto::solid_frame(255, 255, 255);
    let black = proto::solid_frame(0, 0, 0);
    let hold = |frame: &[u8], time: Duration| -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < time {
            display.send_frame(frame)?;
        }
        Ok(())
    };

    let start = Instant::now();
    for _ in 0..3 {
        hold(&white, GAP)?;
        hold(&black, GAP)?;
    }
    for value in VALUES {
        let read_back = display.set_state_raw(original.rotation, value)?.wire_brightness;
        println!("{:6.2} s  byte {value:>3}, lido {read_back}", start.elapsed().as_secs_f64());
        hold(&gray, STEP)?;
        hold(&black, GAP)?;
    }
    println!("{:6.2} s  fim", start.elapsed().as_secs_f64());

    // Devolve exatamente o byte que estava gravado antes do teste.
    let restored = display.set_state_raw(original.rotation, original.wire_brightness)?;
    println!("Byte de brilho restaurado para {}.", restored.wire_brightness);
    Ok(())
}

/// Envia o mesmo frame sem parar pelo tempo pedido e devolve o fps obtido.
///
/// O display sai do modo live sozinho se pararmos de mandar frames.
fn stream(frame: &[u8], secs: u64) -> Result<f64> {
    let api = HidApi::new()?;
    let display = Display::open(&api)?;
    display.enter_live()?;

    let start = Instant::now();
    let limit = Duration::from_secs(secs);
    let mut frames = 0u32;
    while start.elapsed() < limit {
        display.send_frame(frame)?;
        frames += 1;
    }
    Ok(frames as f64 / start.elapsed().as_secs_f64())
}

/// Quatro quadrantes coloridos: mostram de relance a rotação e a ordem das
/// cores. Vermelho em cima à esquerda, verde à direita, azul e branco embaixo.
fn test_pattern() -> Vec<u8> {
    let mut frame = Vec::with_capacity(proto::FRAME_BYTES);
    for y in 0..proto::HEIGHT {
        for x in 0..proto::WIDTH {
            let top = y < proto::HEIGHT / 2;
            let left = x < proto::WIDTH / 2;
            let (r, g, b) = match (top, left) {
                (true, true) => (255, 0, 0),
                (true, false) => (0, 255, 0),
                (false, true) => (0, 0, 255),
                (false, false) => (255, 255, 255),
            };
            frame.extend_from_slice(&proto::rgb565(r, g, b));
        }
    }
    frame
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}
