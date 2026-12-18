"""Second pass over the pinned, headless DWSIM tree. Only the tank protocol is supported."""
import json
import os
from pathlib import Path
import re
import shutil
import tempfile
import xml.etree.ElementTree as ET

from build_coolprop import extract, fetch

REMOVE_PACKAGES = {
    "FileHelpers", "HtmlAgilityPack", "IronPython", "LiteDB", "Mages", "pythonnet",
    "NLog", "SharpZipLib", "XMLUnit.Core", "OxyPlot.Core", "SkiaSharp.NativeAssets.Linux",
    "SkiaSharp.NativeAssets.macOS", "SkiaSharp.NativeAssets.Win32",
}
REMOVE_PROJECTS = {"DWSIM.FileStorage", "DWSIM.Reports", "DWSIM.DrawingTools.SkiaSharp.Extended"}
UNSUPPORTED = 'Throw New System.NotSupportedException("Outside the Factory Sim water and coolant profile")'

# g/mol. CHO formula masses use C=12.0107, H=1.00794 and O=15.9994.
# The salts use the worker's rounded molar masses. No fitted property curves.
COMPOUNDS = (
    ("Water", "7732-18-5", 18.01528), ("1,2-propylene glycol", "57-55-6", 76.09442),
    ("Ethylene glycol", "107-21-1", 62.06784), ("Glycerol", "56-81-5", 92.09382),
    ("Sodium Chloride", "", 58.44), ("Calcium Chloride", "", 110.98),
)
# Maximum mass fractions from the worker's Coolant.FromRecipe protocol.
LIMITS = {"MPG": 0.60, "MEG": 0.60, "MGL": 0.60, "MNA": 0.23, "MCA": 0.30}
CATALOG = "\n".join(
    f'AvailableCompounds.Add("{name}", New ConstantProperties With {{.Name = "{name}", '
    f'.CAS_Number = "{cas}", .Molar_Weight = {weight}R}})' for name, cas, weight in COMPOUNDS)
MIXTURES = "\n".join(
    f'SolutionDataList.Add("{code}", New SolutionData With {{.Name = "{code}", .xmin = 0, .xmax = {limit}R}})'
    for code, limit in LIMITS.items())

# One-based lines after worker_profile.transform. Keep method signatures required
# by upstream interfaces and report unsupported requests explicitly.
CUTS = {
    "UnitOperations/UnitOperations/Pipe": [(399, 422, UNSUPPORTED)],
    "UnitOperations/SupportClasses/PipeHydraulicProfile": [(20, 20), (68, 140)],
    "XMLSerializer/XMLSerializer": [(151, 156), (391, 392)],
    "SharedClasses/SimulationCharts/Charts": [(42, 42), (47, 74, UNSUPPORTED), (78, 106, UNSUPPORTED), (109, 148)],
    "Thermodynamics/Interfaces/ShortcutUtilities": [(42, 42), (52, 52), (105, 1160, UNSUPPORTED)],
    "GlobalSettings/Settings": [(374, 374), (384, 416), (419, 477, UNSUPPORTED), (481, 490, UNSUPPORTED), (493, 526)],
    "Interfaces/IFileDatabaseProvider": [(1, 1), (7, 7)],
    "SharedClasses/Misc/FOSSEEFlowsheets": [(56, 101, UNSUPPORTED), (105, 147, UNSUPPORTED)],
    "FlowsheetBase/FlowsheetBase": [
        (307, 307, UNSUPPORTED), (333, 334), (3368, 3368, UNSUPPORTED), (3390, 3391),
        (3631, 3636), (3648, 3648), (3652, 3701), (3707, 3767, CATALOG),
        (3918, 3976, UNSUPPORTED), (3980, 4024, UNSUPPORTED), (4029, 4034, UNSUPPORTED),
        (4179, 4179, 'Public Property FileDatabaseProvider As IFileDatabaseProvider Implements IFlowsheet.FileDatabaseProvider'),
        (4198, 4247, UNSUPPORTED), (4251, 4377, UNSUPPORTED), (5011, 5014),
        (5391, 5391, UNSUPPORTED), (5404, 5405),
    ],
    "Thermodynamics/PropertyPackages/CoolPropIncompressibleMixture": [(87, 99, MIXTURES)],
    "Thermodynamics/PropertyPackages/Base/PropertyPackage": [
        (313, 349, UNSUPPORTED), (7270, 7282), (7284, 7328, "If PropertyOverrides.Count > 0 Then " + UNSUPPORTED),
        (12271, 12310)],
    "Thermodynamics/BaseClasses/ThermodynamicsBase": [
        (325, 326), (349, 370, UNSUPPORTED), (428, 455)],
    "UnitOperations/Controllers/PythonController": [(51, 53), (386, 446, UNSUPPORTED)],
    "UnitOperations/UnitOperations/PythonScriptUO": [(71, 73), (179, 434, UNSUPPORTED)],
    "UnitOperations/Reactors/BaseReactor": [(282, 283), (299, 341, UNSUPPORTED)],
    "UnitOperations/Reactors/BioReactor": [(357, 386, UNSUPPORTED)],
    "UnitOperations/UnitOperations/FlowsheetUO": [(217, 249, UNSUPPORTED), (633, 633, UNSUPPORTED), (654, 655), (831, 916, UNSUPPORTED)],
    "UnitOperations/BaseClasses/UnitOperations": [
        (210, 218, 'SetDirtyStatus(Not XNode.DeepEquals(xdoc, XDocument.Parse(LastSolutionInputSnapshot)))')],
    "Thermodynamics/Databases/Databases": [(76, 100, UNSUPPORTED)],
    "Thermodynamics/HelperClasses/ChemSepIDConverter": [(43, 73, UNSUPPORTED)],
    "Thermodynamics/PropertyPackages/Models/NRTL": [(61, 76), (94, 213, UNSUPPORTED)],
}
for model, first, last in [
    ("LIQUAC2", 142, 227), ("LeeKeslerPlocker", 63, 91), ("PRSV2-VL", 38, 94), ("PRSV2", 72, 128),
    ("PengRobinson", 78, 124), ("PengRobinson78", 42, 81), ("SoaveRedlichKwong", 37, 78), ("UNIQUAC", 91, 236),
]:
    CUTS["Thermodynamics/PropertyPackages/Models/" + model] = [(first, last, UNSUPPORTED)]


HERE = Path(__file__).resolve().parent
MATHNET = json.loads((HERE / "managed-sources.json").read_text())["MathNet.Numerics"]


def add_numerics(dest):
    # Build from the reviewed source rather than relying on a tag-to-DLL inference.
    cache = Path(os.environ.get("DWSIM_SOURCE_CACHE") or os.environ.get("COOLPROP_CACHE")
                 or dest.parent / "inputs")
    relative = Path("managed/MathNet.Numerics.tar.gz")
    if not (cache / relative).exists():
        if os.environ.get("DWSIM_DOWNLOAD") != "1":
            raise ValueError("Missing MathNet.Numerics source in DWSIM_SOURCE_CACHE. Set DWSIM_DOWNLOAD=1 to fetch.")
        fetch(cache, MATHNET, relative)
    target = dest / "third-party/MathNet.Numerics"
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "mathnet"
        extract(cache / relative, MATHNET, source)
        shutil.copytree(source / "src/Numerics", target, ignore=shutil.ignore_patterns("Numerics.csproj"))
        shutil.copyfile(source / "LICENSE.md", target / "LICENSE.md")
    (target / "MathNet.Numerics.csproj").write_text("""<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <AssemblyName>MathNet.Numerics</AssemblyName>
    <RootNamespace>MathNet.Numerics</RootNamespace>
    <Version>5.0.0</Version>
    <FileVersion>5.0.0.0</FileVersion>
    <AssemblyVersion>5.0.0.0</AssemblyVersion>
    <Authors>Math.NET</Authors>
    <Company>Math.NET</Company>
    <Product>Math.NET Numerics</Product>
    <Copyright>Copyright (c) 2002-2022 Math.NET</Copyright>
    <PackageLicenseExpression>MIT</PackageLicenseExpression>
    <RepositoryUrl>https://github.com/mathnet/mathnet-numerics</RepositoryUrl>
  </PropertyGroup>
</Project>
""")


def reduce_tree(dest):
    engine = dest / "engine"
    for name in REMOVE_PROJECTS:
        shutil.rmtree(engine / name)
    for folder in ("Thermodynamics/Assets", "UnitOperations/Assets", "UnitOperations/Reactors/ADM1/Samples",
                   "SharedClasses/IronPythonSnippets", "SharedClasses/Patrons", "SharedClasses/ProcessCatalog"):
        shutil.rmtree(engine / ("DWSIM." + folder))
    for file in (engine / "DWSIM.Automation.DynamicRunner").rglob("*.cs"):
        if file.name not in ("Flowsheet.cs", "IntegratorRunner.cs", "Runner.cs"):
            file.unlink()
    # Keep error logging in the same location using only System.IO.
    logger = engine / "DWSIM.Logging/Logger.cs"
    code = logger.read_text(encoding="utf-8-sig")
    code = code[code.index("using System;"):code.index("        private static NLog.Logger")] + """
        private static readonly object Gate = new object();
        private static void Write(string severity, string message, Exception ex = null)
        {
            try
            {
""" + code[code.index("            // The documents folder"):code.index("            // Targets where")] + """
                lock (Gate)
                    File.AppendAllText(Path.Combine(logfiledir, "errors.log"),
                        $"{DateTime.Now:O} {severity} {message} {ex}{Environment.NewLine}");
            }
            catch (Exception failure) when (failure is IOException || failure is UnauthorizedAccessException)
            {
                Console.Error.WriteLine($"{severity} {message} {ex} (log: {failure.Message})");
            }
        }

        public static void LogError(string message, Exception ex) => Write("Error", message, ex);
        public static void LogUnhandled(string message, Exception ex) => Write("Fatal", message, ex);
        public static void LogWarning(string message, Exception ex) => Write("Warning", message, ex);
        public static void LogInfo(string message) => Write("Info", message);

""" + code[code.index("        private static Platform RunningPlatform"):]
    logger.write_text(code)
    add_numerics(dest)
    (engine / "DWSIM.SharedClasses/Scripting/IronPythonHost.vb").unlink()
    (engine / "DWSIM.ExtensionMethods/OxyPlotExtensions.vb").unlink()
    central = dest / "Directory.Packages.props"
    versions = ET.parse(central)
    for group in versions.findall("ItemGroup"):
        for item in list(group):
            if item.get("Include") not in ("SkiaSharp", "Newtonsoft.Json",
                                          "SkiaSharp.NativeAssets.Win32", "SkiaSharp.NativeAssets.macOS"):
                group.remove(item)
        if not len(group):
            versions.getroot().remove(group)
    versions.write(central, encoding="utf-8")
    for project in dest.rglob("*.*proj"):
        tree = ET.parse(project)
        for group in tree.findall("ItemGroup"):
            for item in list(group):
                name = item.get("Include", "").replace(chr(92), "/")
                if item.tag == "PackageReference" and name == "MathNet.Numerics":
                    group.remove(item)
                    ET.SubElement(group, "ProjectReference",
                                  Include="../../third-party/MathNet.Numerics/MathNet.Numerics.csproj")
                elif ((item.tag == "PackageReference" and name in REMOVE_PACKAGES)
                    or (item.tag == "ProjectReference" and name.split("/")[-2] in REMOVE_PROJECTS)
                    or (item.tag == "EmbeddedResource" and name.startswith(
                        ("Assets/", "IronPythonSnippets/", "ProcessCatalog/", "Patrons/")))):
                    group.remove(item)
        if project.stem == "DWSIM.WaterTankReference":
            # Override transitive native assets of the managed SkiaSharp type library.
            group = ET.SubElement(tree.getroot(), "ItemGroup")
            for system in ("Win32", "macOS"):
                ET.SubElement(group, "PackageReference", Include="SkiaSharp.NativeAssets." + system,
                              ExcludeAssets="all", PrivateAssets="all")
        tree.write(project, encoding="utf-8")
    for name, ranges in CUTS.items():
        file = engine / ("DWSIM." + name + ".vb")
        lines = file.read_text(encoding="utf-8-sig").splitlines(keepends=True)
        end = len(lines)
        for first, last, *body in reversed(ranges):
            if not 1 <= first <= last <= end:
                raise ValueError(f"Check source lines in {name}")
            end = first - 1
            indent = re.match(r" *", lines[first - 1])[0] or "            "
            lines[first - 1:last] = [indent + line + "\n" for block in body for line in block.splitlines()]
        file.write_text("".join(lines), encoding="utf-8")
    for file in engine.rglob("*.vb"):
        raw = file.read_bytes()
        data = re.sub(rb"(?im)^([ \t]*)(?:\xef\xbb\xbf)?Imports (?:OxyPlot|DWSIM\.Drawing\.SkiaSharp\.GraphicObjects\.Charts|FileHelpers|IronPython|Microsoft\.Scripting|"
                      rb"Python\.Runtime|Mages\.Core|HtmlAgilityPack|Org\.XmlUnit|ICSharpCode\.SharpZipLib)\b[^\n]*\n", b"", raw)
        if "DWSIM.Thermodynamics" in file.parts:
            data = re.sub(rb"<(?:DelimitedRecord|IgnoreFirst|FieldHidden|FieldConverter|FieldNullValue)\b[^>]*> *", b"", data)
        if b"GetChartModel(" in data and b"OxyPlot" in raw:
            data = re.sub(rb"(?ms)^( +)(Public [^\n]*Function GetChartModel\([^\n]*\n).*?^\1End Function",
                          rb"\1\2\1    " + UNSUPPORTED.encode() + rb"\n\1End Function", data)
        if data != raw:
            file.write_bytes(data)
