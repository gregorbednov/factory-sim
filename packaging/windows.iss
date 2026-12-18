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
ChangesAssociations=yes

[Files]
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryPath}"; DestDir: "{app}"; Flags: ignoreversion

Source: "..\equipment\industrial\*"; DestDir: "{app}\industrial"; Excludes: "kuka-kr6r900sixx-1.0.0.equipment.factory"; Flags: recursesubdirs
Source: "..\equipment\experimental\*"; DestDir: "{app}\experimental"; Flags: recursesubdirs
Source: "..\examples\robotics\*"; DestDir: "{app}\robotics"; Flags: recursesubdirs

#ifdef AdapterDir
Source: "{#AdapterDir}\factory_nautilus.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AdapterDir}\factory-nautilus-licenses\*"; DestDir: "{app}\factory-nautilus-licenses"; Flags: recursesubdirs
Source: "..\examples\commissioning\*"; DestDir: "{app}\commissioning"; Flags: recursesubdirs
#endif

[Registry]
Root: HKCU; Subkey: "Software\Classes\.factory\OpenWithProgids"; ValueType: string; ValueName: "FactorySim.Document"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\FactorySim.Document"; ValueType: string; ValueData: "Factory Sim document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\FactorySim.Document\DefaultIcon"; ValueType: string; ValueData: "{app}\factory-sim.exe,0"
Root: HKCU; Subkey: "Software\Classes\FactorySim.Document\shell\open\command"; ValueType: string; ValueData: """{app}\factory-sim.exe"" studio ""%1"""

[Icons]
Name: "{autoprograms}\Factory Sim"; Filename: "{app}\factory-sim.exe"
