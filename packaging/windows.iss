[Setup]
AppId=io.github.gregorbednov.factory-sim
AppName=Factory Sim
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Factory Sim
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\factory-sim.exe
OutputDir={#DistDir}
OutputBaseFilename=Factory-Sim-{#AppVersion}-Windows-x64
Compression=lzma2
DisableProgramGroupPage=yes

[Files]
Source: "{#BinaryPath}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Factory Sim"; Filename: "{app}\factory-sim.exe"
