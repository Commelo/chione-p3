; Instalador do Chione P3 Display (Inno Setup 6).
;
; Não compile direto: use scripts\instalador.ps1, que monta a pasta do app,
; confere o instalador do PawnIO e passa a versão.

#ifndef Versao
  #define Versao "0.0.0"
#endif
#define Nome "Chione P3 Display"
#define Tarefa "ChioneP3 Display"

[Setup]
AppId={{6C1E0B7E-52C4-4E0B-9E0A-3D5B7C1F4A21}
AppName={#Nome}
AppVerName={#Nome} {#Versao}
AppVersion={#Versao}
AppPublisher=COMMELO LLC
AppPublisherURL=https://github.com/Commelo/chione-p3
AppSupportURL=https://github.com/Commelo/chione-p3/issues
DefaultDirName={autopf}\{#Nome}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=admin
; A única área por usuário tocada é o valor Run, removido na desinstalação.
UsedUserAreasWarning=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; O app da bandeja segura este mutex: o instalador pede para fechá-lo.
AppMutex=ChioneP3
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icone.ico
UninstallDisplayIcon={app}\chione-app.exe
UninstallDisplayName={#Nome} by Commelo (não oficial)
VersionInfoVersion={#Versao}
VersionInfoProductName={#Nome} by Commelo (não oficial)
VersionInfoDescription=Instalador do {#Nome}
OutputDir=..\dist
OutputBaseFilename=ChioneP3Display-{#Versao}-instalador
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktop"; Description: "Criar um atalho na área de trabalho"
Name: "iniciar"; Description: "Iniciar com o Windows"
Name: "gravar"; Description: "Gravar o fundo da Commelo na memória do display (substitui o que está gravado)"
Name: "pawnio"; Description: "Instalar o driver PawnIO (temperatura da CPU e sensores da placa-mãe)"

[Files]
Source: "..\dist\ChioneP3\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "terceiros\PawnIO_setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall; Tasks: pawnio

[Icons]
Name: "{autoprograms}\{#Nome}"; Filename: "{app}\chione-app.exe"; Parameters: "--janela"
Name: "{autodesktop}\{#Nome}"; Filename: "{app}\chione-app.exe"; Parameters: "--janela"; Tasks: desktop

[Registry]
; Abertura com o Windows sem administrador: o app cria este valor; a desinstalação o remove.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "ChioneP3"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{tmp}\PawnIO_setup.exe"; Parameters: "-install -silent"; StatusMsg: "Instalando o driver PawnIO..."; Tasks: pawnio
; Aberto pelo instalador, o app já sobe como administrador e cria a tarefa de logon.
Filename: "{app}\chione-app.exe"; Parameters: "--janela"; Description: "Abrir o {#Nome}"; Flags: nowait postinstall runascurrentuser

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/delete /tn ""{#Tarefa}"" /f"; Flags: runhidden; RunOnceId: "TarefaDeLogon"

[UninstallDelete]
Type: files; Name: "{app}\gravar-fundo-inicial"
Type: files; Name: "{app}\iniciar-com-windows-inicial"

[Code]
// As escolhas da instalação ficam em arquivos vazios ao lado do executável;
// o app as lê na primeira vez de cada usuário (first_setup, em chione-app).
procedure Marcar(Tarefa, Arquivo: String);
begin
  if WizardIsTaskSelected(Tarefa) then
    SaveStringToFile(ExpandConstant('{app}\') + Arquivo, '', False)
  else
    DeleteFile(ExpandConstant('{app}\') + Arquivo);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    Marcar('gravar', 'gravar-fundo-inicial');
    Marcar('iniciar', 'iniciar-com-windows-inicial');
  end;
end;
