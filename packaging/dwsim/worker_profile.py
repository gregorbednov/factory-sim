"""Prepare a dedicated Factory Sim source tree, never edit the upstream checkout.

The ranges below use 1-based inclusive lines of the pinned git archive, before substitutions.
A new pin requires review of the cuts, even when the upstream files happen to compile.
"""
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import xml.etree.ElementTree as ET

REVISION = "357a33da035b678686d6deaeca0a2933a5dbcb73"
HERE = Path(__file__).resolve().parent
UNSUPPORTED = "Throw New System.NotSupportedException()"
THERMO = "engine/DWSIM.Thermodynamics/"
UNITS = "engine/DWSIM.UnitOperations/"
OMIT = {
    THERMO + name for name in (
        "FlashAlgorithms/Seawater.vb", "PropertyPackages/SeaWater.vb", "PropertyPackages/Models/Seawater.vb",
        "Interfaces/Thermodynamics.vb", "Interfaces/ExcelNoAttr.vb",
        "FlashAlgorithms/CAPEOPEN_Equilibrium_Server.vb",
        "PropertyPackages/CAPEOPENSocket.vb", "PropertyPackages/CAPEOPENSocketSelection.vb",
    )
} | {
    UNITS + name for name in (
        "BaseClasses/CapeOpen.vb", "UnitOperations/CapeOpenUO.vb", "CAPE-OPEN/CustomUO_CO.vb",
        "UnitOperations/CapeOpenUOChemSepProfiles.vb", "UnitOperations/Spreadsheet.vb",
        "Reactors/ReaktoroGibbs.vb", "UnitOperations/CleanEnergies/WindTurbine.vb",
    )
}

# Keep ordinary DWSIM methods shared with the former COM implementations, in particular
# Initialize, CalcEquilibrium, GetProp, ClearAllProps, GetSinglePhaseProp and the energy API.
EDITS = {
    THERMO + "FlashAlgorithms/GibbsMinimization3P.vb": [(1489, 1584)],  # unused SwarmOps adapter
    THERMO + "PropertyPackages/PropertyPackageFactory.vb": [(86, 88)],
    "engine/DWSIM.Drawing.SkiaSharp/GraphicsSurface/DesignSurface.vb": [
        (9, 12), (158, 178), (183, 199),  # no font loading in a headless flowsheet
        (204, 206, UNSUPPORTED), (210, 212, UNSUPPORTED),
        (216, 218, UNSUPPORTED), (222, 224, UNSUPPORTED),
        (2288, 2431, UNSUPPORTED),  # automatic layout
    ],
    UNITS + "Reactors/PFR.vb": [(33, 33), (1363, 1373, UNSUPPORTED)],  # Oslo RK45 only
    UNITS + "BaseClasses/UnitOperations.vb": [(45, 45, "Implements IUnitOperation")],
    UNITS + "EnergyStream/Streams.vb": [
        (47, 47, "Implements IEnergyStream"), (50, 50), (55, 57), (119, 119),
        (124, 134), (321, 366), (481, 506), (523, 588),
    ],
    UNITS + "UnitOperations/FlowsheetUO.vb": [(427, 430)],
    THERMO + "BaseClasses/ThermodynamicsBase.vb": [
        (774, 777), (868, 871), (873, 1390), (1396, 1421),
        (3297, 3902, UNSUPPORTED),  # spreadsheet export
    ],
    THERMO + "PropertyPackages/Base/PropertyPackage.vb": [
        (136, 147), (12208, 12226),
        (12229, 12230, "Me.CurrentMaterialStream = DirectCast(materialObject, Interfaces.IMaterialStream)"),
        (12257, 13851), (13887, 14602), (14607, 14636), (14695, 15000), (15008, 15044),
    ],
    THERMO + "MaterialStream/MaterialStream.vb": [
        (53, 60), (4130, 4180), (4195, 4222), (4225, 4226), (4228, 4233),
        (4235, 4363), (4375, 4375), (4379, 4385), (4387, 4398), (4402, 4402),
        (4614, 4616, UNSUPPORTED), (4624, 5507), (5529, 5530), (5532, 5780),
        (5787, 5798), (5802, 5802),
        (5820, 5822, 'Throw New ArgumentException(L10n.T("Invalid Phase ID"))'),
        (6068, 6070, UNSUPPORTED), (6076, 7502),
    ],
    "engine/DWSIM.FlowsheetBase/FlowsheetBase.vb": [
        (29, 29), (2131, 2146, UNSUPPORTED), (2165, 2185, UNSUPPORTED),
        (2187, 2201, UNSUPPORTED), (2203, 2217, UNSUPPORTED),
        (2930, 2937), (3692, 3695),
        # The protocol creates only these two property packages. Do not load plugins.
        (4117, 4314, '''Dim coolant As New CoolPropIncompressibleMixturePropertyPackage()
        coolant.ComponentName = "CoolProp (Incompressible Mixtures)"
        coolant.ComponentDescription = coolant.ComponentName
        AvailablePropPacks.Add(coolant.ComponentName, coolant)
        Dim steam As New SteamTablesPropertyPackage()
        steam.ComponentName = "Steam Tables (IAPWS-IF97)"
        AvailablePropPacks.Add(steam.ComponentName, steam)'''),
        (5572, 5579), (5927, 5927), (5944, 5946), (5968, 5975), (6027, 6030),
    ],
}


def transform(path, text):
    if path in EDITS:
        lines = text.splitlines(keepends=True)
        end = len(lines)
        for start, stop, *replacement in reversed(EDITS[path]):
            if not 1 <= start <= stop <= end:
                raise ValueError(f"Invalid source range in {path}")
            indent = re.match(r" *", lines[start - 1])[0]
            lines[start - 1:stop] = [indent + s + "\n" for s in replacement]
            end = start - 1
        text = "".join(lines)

    if path.startswith((THERMO, UNITS)):
        text = text.replace(', "IAPWS-08 Seawater"', '')
        text = text.replace("Imports CapeOpen\n", "")
        text = text.replace(", CapeOpen.ICapeIdentification,", ",")
        text = text.replace("CapeOpen.ECapeRoot.Name, ", "")
        text = text.replace("ICapeThermoMaterial.ClearAllProps, ", "")
        text = re.sub(r" Implements (?:CapeOpen\.)?ICape\w+\.\w+ *$", "", text, flags=re.M)
        text = text.replace(" And Not TypeOf Me Is CAPEOPENPropertyPackage", "")
        text = text.replace("SkipEquilibriumCalculationOnDefinedStreams And\n"
                            "                    Not TypeOf PropertyPackage Is CAPEOPENPropertyPackage Then",
                            "SkipEquilibriumCalculationOnDefinedStreams Then")
        text = re.sub(r"DirectCast\((\w+), (?:CapeOpen\.)?ICapeIdentification\).ComponentName",
                      r"\1.ComponentName", text)
        text = re.sub(r"Dim ex As Exception = New CapeOpen\.CapeThrmPropertyNotAvailableException"
                      r"\s*ThrowCAPEException\(ex, [^\n]+", UNSUPPORTED, text)
        text = text.replace("CapeBadArgumentException", "ArgumentException")
        text = text.replace("CapeLimitedImplException", "NotSupportedException")
        text = text.replace("CapeOpen.CapeNoImplException", "NotSupportedException")
    if path.startswith(UNITS) and "Imports DWSIM.UI.Shared.Avalonia" in text:
        text = text.replace("Imports DWSIM.UI.Shared.Avalonia", "")
        text = re.sub(r"(?ms)^        Private Sub \w+Avalonia\(.*?^        End Sub *$", "", text)
        text = re.sub(r"(?ms)^(        Public (?:Overrides )?Sub PopulateEditorPanel\(ctner As Object\)"
                      r"[^\n]*\n).*?^        End Sub", r"\1            " + UNSUPPORTED + "\n        End Sub", text)
        text = text.replace("Private _adm1FullParamsWindow As EditorWindow = Nothing", "")
    return text


def prepare(source, dest):
    """Copy only the worker's project graph. No lib/ binaries or desktop solution."""
    dest.mkdir()
    for filename in ("LICENSE", "Directory.Build.props", "Directory.Build.targets", "Directory.Packages.props",
                     "nuget.config"):
        shutil.copyfile(source / filename, dest / filename)
    pending = [Path("tools/DWSIM.WaterTankReference/DWSIM.WaterTankReference.csproj")]
    seen = set()
    while pending:
        project = pending.pop()
        if project in seen:
            continue
        seen.add(project)
        folder = project.parent
        tree = ET.parse(source / project)
        for group in tree.findall("ItemGroup"):
            for item in list(group):
                name = item.get("Include", "").replace("\\", "/")
                if item.tag == "Reference" and name in ("CapeOpen", "Interop.CAPEOPEN110", "Microsoft.Research.Oslo"):
                    group.remove(item)
                elif item.tag == "PackageReference" and name in ("AutomaticGraphLayout", "EPPlus"):
                    group.remove(item)
                elif item.tag == "ProjectReference":
                    if any(blocked in name for blocked in ("AdvancedEOS", "ReaktoroPropertyPackage", "UI.Shared.Avalonia",
                                                           "MathOps.SwarmOps", "MathOps.RandomOps")):
                        group.remove(item)
                    else:
                        pending.append((source / folder / name).resolve().relative_to(source))
        omit = ["obj", "bin"]
        if folder.name == "DWSIM.Thermodynamics.CoolPropInterface":
            omit.append("native")  # never ship imported binaries from the upstream tree
        elif folder.name == "DWSIM.Drawing.SkiaSharp":
            omit.extend(["Fonts", "Bitmaps", "Icons"])
        elif folder.name == "DWSIM.UnitOperations":
            omit.extend(["Icons", "Resources"])
        elif folder.name == "DWSIM.Thermodynamics":
            omit.append("Icons")
        shutil.copytree(source / folder, dest / folder, ignore=shutil.ignore_patterns(*omit))
        tree.write(dest / project, encoding="utf-8")
    for path in OMIT:
        (dest / path).unlink()
    for path in EDITS:
        if not (dest / path).is_file():
            raise ValueError(f"Missing profile input {path}")
    for file in (dest / "engine").rglob("*.vb"):
        path = file.relative_to(dest).as_posix()
        if path not in EDITS and not path.startswith((THERMO + "PropertyPackages/", UNITS)):
            continue
        original = file.read_bytes().decode()
        modified = transform(path, original)
        if modified != original:
            file.write_bytes(modified.encode())
    # Keep the original license and file headers. Record the derivative build separately.
    from worker_reduction import reduce_tree
    reduce_tree(dest)
    for name in ("build_coolprop.py", "worker_profile.py", "worker_reduction.py", "managed-sources.json", "FACTORY-SIM.txt", "build-worker.sh", "coolprop.json", "REVISION"):
        shutil.copyfile(HERE / name, dest / name)
    for name in ("CoolProp-dependencies.txt", "CoolProp-runtime.txt"):
        shutil.copyfile(HERE / "notices" / name, dest / name)


def main():
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    if (HERE / "REVISION").read_text().strip() != REVISION:
        raise ValueError("Review the worker profile before changing the upstream revision")
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp).resolve()
        with subprocess.Popen(["git", "-C", args.repo, "archive", REVISION, "engine", "tools/DWSIM.WaterTankReference",
                               "Directory.Build.props", "Directory.Build.targets", "Directory.Packages.props",
                               "nuget.config", "LICENSE"], stdout=subprocess.PIPE) as git:
            with tarfile.open(fileobj=git.stdout, mode="r|") as archive:
                archive.extractall(source, filter="data")
            if git.wait():
                raise RuntimeError("Unable to extract pinned DWSIM sources")
        prepare(source, args.dest)


if __name__ == "__main__":
    main()
