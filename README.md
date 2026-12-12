# Chione P3 Display by Commelo (não oficial)

App leve e não oficial para o display LCD do water cooler GAMDIAS Chione P3 (P3-240U e P3-360U). Fica na bandeja do Windows, mostra uma imagem ou um GIF no display e desenha leituras de sensores por cima.

Este projeto não é da GAMDIAS nem tem ligação com ela. É uma alternativa ao CHIONE CAST, feita por um usuário do cooler.

## O que faz

- Mostra no display uma imagem (PNG, JPEG, WebP), um GIF animado, um vídeo ou uma cor sólida.
- Desenha até seis sensores por cima da imagem, com o nome do sensor, um ícone da peça ou os dois, em onze layouts. Cada sensor pode ter texto, ícone, cores e alertas próprios.
- Lê sem administrador: uso da CPU, memória em uso, uso, temperatura e memória da placa de vídeo.
- Com o processo auxiliar (LibreHardwareMonitor), lê os demais sensores do PC: temperatura da CPU, placa-mãe, discos, ventoinhas, potência.
- Cada sensor pode ter nome, fonte, tamanho, cores e faixas de cor próprios.
- Controla brilho e rotação do display, limite de quadros por segundo e o que o display mostra depois que o app fecha.
- Controla a iluminação das ventoinhas e da bomba: segue a placa-mãe ou usa um dos efeitos do cooler.
- Abre junto com o Windows, se você quiser.

## Requisitos

- Windows 10 ou 11, 64 bits.
- Cooler GAMDIAS Chione P3 ligado por USB (`1B80:B522`).
- O CHIONE CAST fechado: os dois programas disputam o display.
- Para vídeo como fundo: placa de vídeo que decodifique H.264 (o vídeo é decodificado por ela, não pela CPU).
- Para temperatura da CPU e sensores da placa-mãe: o driver [PawnIO](https://github.com/namazso/PawnIO), que o instalador oferece instalar, e o app rodando como administrador. Quem compila o código também precisa do .NET 8; o instalador já leva o que o app usa.

Só foi testado no Chione P3-240U. As séries Chione M4, P5, M5 e E4 usam outros programas da GAMDIAS e não foram testadas.

## Instalação

Baixe o instalador (`ChioneP3Display-<versão>-instalador.exe`) na página de [releases](https://github.com/Commelo/chione-p3/releases). Ele pede administrador e oferece quatro opções, todas marcadas:

- criar um atalho na área de trabalho;
- iniciar com o Windows;
- gravar o fundo da Commelo na memória do display, no lugar do que estiver gravado (é o que o display mostra com o app fechado);
- instalar o driver PawnIO, com o instalador oficial dele.

O app vem com alguns fundos. Na primeira vez que abre, ele os copia para a pasta de fundos do usuário. A desinstalação remove o app e a abertura com o Windows; a pasta `%APPDATA%\ChioneP3` e o PawnIO ficam.

O executável não tem assinatura digital, então o Windows pode mostrar o aviso do SmartScreen ao abrir o instalador.

Para montar o instalador a partir do código: Inno Setup 6, o `PawnIO_setup.exe` em `instalador\terceiros` e `powershell -ExecutionPolicy Bypass -File scripts\instalador.ps1`.

## Como usar

O ícone fica na bandeja. O botão direito abre o menu, com o fundo, os sensores, o layout, o brilho e a rotação. Dois cliques no ícone, ou o item "Configurações..." do menu, abrem uma janela com prévia do display e todas as opções:

- **Início:** o mais usado em uma página só: fundo, display, sensores na tela e atalho para a iluminação.
- **Fundos:** imagens, GIFs e vídeos da pasta de fundos, importar arquivo, cor sólida, gravar na memória do display.
- **Sensores:** quais aparecem e em que ordem, texto, ícone, cores e alertas de cada um, quais entram no menu da bandeja, busca de sensores.
- **Texto:** estilo (só texto, só ícones ou ícones com texto), layout, fontes, tamanhos, cores e alertas gerais.
- **Iluminação:** deixar como está, seguir a placa-mãe, cor ou efeito do cooler, luzes apagadas.

### Primeira vez

- O menu "Sensores" da bandeja começa só com os cinco sensores básicos. Os avançados (temperatura da CPU, discos, ventoinhas, potência) entram um a um: na aba "Sensores" da janela, marque "No menu" nos que quiser. Um PC comum tem centenas deles, por isso nenhum vem marcado.
- Para pôr um sensor no display não é preciso marcá-lo no menu: basta "Adicionar" na aba "Sensores".
- Nenhum fundo aparece como gravado na memória do display. O display não informa o que tem guardado; o selo na miniatura aparece depois da primeira gravação feita por este app, e não acompanha gravações feitas pelo programa da GAMDIAS.

### Vídeo como fundo

O app aceita vídeo em MP4 com H.264, de até 1920x1080 e 60 quadros por segundo. Arquivo fora disso é recusado com um aviso. O som é ignorado. O display aceita cerca de 30 quadros por segundo; de um vídeo mais rápido, os quadros que não cabem são pulados, sem deixar o vídeo lento. Enquanto um vídeo toca, o app usa de 70 a 160 MB de memória; com imagem ou GIF, as bibliotecas de vídeo nem são carregadas.

Os layouts "Grande" mostram só o primeiro sensor da lista; os outros mostram de três a seis, conforme o layout. Sensor escolhido que não cabe no layout fica guardado e não é lido.

### Onde ficam os arquivos

Tudo em `%APPDATA%\ChioneP3`:

| Arquivo | O que é |
|---|---|
| `config.toml` | A configuração. Pode ser editada à mão com o app fechado. |
| `fundos\` | As imagens, os GIFs e os vídeos que aparecem no menu e na janela. |
| `lhm-sensors.json` | A lista de sensores avançados da última busca. |
| `gravado-na-memoria` | O último fundo que o app gravou na memória do display. |
| `chione.log` | O registro do que o app fez. |

### Sensores avançados

O processo auxiliar (`sensorworker`) só roda enquanto um sensor avançado está na tela ou durante uma busca. Ele abre apenas as categorias de hardware dos sensores em uso. "Procurar sensores" sonda CPU, placa de vídeo, placa-mãe, memória e discos; a opção "Incluir fonte, nobreak e controladoras na busca" sonda todo o resto.

## Como compilar

Precisa do [Rust](https://rustup.rs) (com as Build Tools do Visual Studio) e do SDK do .NET 8.

```
cargo build --release
dotnet publish sensorworker -c Release -o target\release\sensorworker
```

Os executáveis saem em `target\release`:

- `chione-app.exe`: o app da bandeja.
- `chione-settings.exe`: a janela de configurações, aberta pelo app.
- `chionectl.exe`: ferramenta de linha de comando para diagnóstico (`chionectl` sem argumentos mostra a ajuda).
- `sensorworker\sensorworker.exe`: o processo auxiliar de sensores.

Para rodar os testes: `cargo test --workspace`.

## Organização do código

| Pasta | Conteúdo |
|---|---|
| `crates/chione-proto` | O protocolo USB do display, sem acesso a hardware. |
| `crates/chione-hid` | A conversa com o display e a thread que mantém a imagem na tela. |
| `crates/chione-render` | Imagens, GIFs e o desenho dos sensores. |
| `crates/chione-sensors` | Sensores nativos do Windows e o cliente do processo auxiliar. |
| `crates/chione-config` | A configuração em TOML e a pasta de fundos. |
| `crates/chione-app` | O app da bandeja. |
| `crates/chione-settings` | A janela de configurações. |
| `crates/chionectl` | A ferramenta de diagnóstico. |
| `sensorworker` | O processo auxiliar, em C#, com LibreHardwareMonitorLib. |

## Licenças

- O código deste projeto está sob a licença MIT; veja `LICENSE`.
- A fonte Outfit vem com o app sob a SIL Open Font License; veja `assets/fonts/OFL.txt`.
- O processo auxiliar usa a [LibreHardwareMonitorLib](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), sob a MPL 2.0.
- GAMDIAS, Chione e CHIONE CAST são marcas da GAMDIAS. Este projeto não é afiliado a ela.
