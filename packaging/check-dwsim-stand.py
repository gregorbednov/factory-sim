"""Verify a staged stand after moving it outside the source checkout."""

import argparse
from hashlib import file_digest
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def check_manifest():
    manifest = json.loads((ROOT / "manifest.json").read_text(encoding="utf-8"))
    if manifest["FormatVersion"] != 1:
        raise ValueError("unsupported commissioning manifest")
    for name, expected in manifest["Files"].items():
        path = (ROOT / name).resolve()
        if not path.is_relative_to(ROOT):
            raise ValueError(f"manifest path escapes the stand: {name}")
        with path.open("rb") as payload:
            actual = file_digest(payload, "sha256").hexdigest()
        if actual != expected:
            raise ValueError(f"stand file hash differs: {name}")
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for acceptance logs and traces")
    args = parser.parse_args()
    manifest = check_manifest()
    output = args.output.resolve()
    output.mkdir(parents=True)
    binary = ROOT / "bin/factory-sim"
    worker = ROOT / manifest["DwsimAssembly"]
    examples = ROOT / "examples"
    commissioning = examples / "commissioning"
    assembled = commissioning / "dwsim-temperature-assembled.factory"
    env = dict(os.environ, PATH=os.pathsep.join((str(ROOT / "bin"), os.environ.get("PATH", os.defpath))))
    env.pop("FACTORY_SIM_DWSIM_WORKER", None)
    env.pop("DOTNET_ROLL_FORWARD", None)

    def capture(label, command):
        with (output / f"{label}.log").open("wb") as log:
            subprocess.run(command, cwd=output, env=env, stdout=log, check=True)

    # Asset lookup in these runs uses the installed location of the executable.
    # The working directory has only the acceptance output.
    for label, scene, ticks in [
        ("explicit-legacy", examples / "heated-tank.factory", "120"),
        ("automatic-assembled", assembled, "900"),
        ("automatic-coolant", commissioning / "dwsim-coolant-valves.factory", "1440"),
        ("automatic-glycerol", commissioning / "dwsim-glycerol-cooling.factory", "1440"),
        ("automatic-calcium-chloride", commissioning / "dwsim-calcium-chloride-cooling.factory", "1440"),
    ]:
        flags = ["--dwsim"] if label == "explicit-legacy" else []
        capture(label, [binary, "run", scene, "--ticks", ticks, "--trace-every", "60", *flags])

    assembled_rows = [json.loads(line) for line in
                      (output / "automatic-assembled.log").read_text().splitlines() if line.startswith("{")]
    powers = [next(tag["value"] for name,tag in row["tags"].items() if name.endswith(".heater_actual_w"))
              for row in assembled_rows]
    assert len(powers) == 15 and max(powers) > 0 and powers[-1] == 0
    coolant_rows = [json.loads(line) for line in
                    (output / "automatic-coolant.log").read_text().splitlines() if line.startswith("{")]
    assert len(coolant_rows) == 24
    assert coolant_rows[-1]["tags"]["valve-a.flow_l_s"]["value"] > 0

    for label in ("automatic-glycerol", "automatic-calcium-chloride"):
        rows = [json.loads(line) for line in
                (output / f"{label}.log").read_text().splitlines() if line.startswith("{")]
        assert len(rows) == 24
        assert rows[-1]["tags"]["circulator.flow_l_s"]["value"] > 0

    capture("automatic-coupled-steam-quarter-step", [binary, "run",
            commissioning / "dwsim-coupled-steam-quarter-step.factory", "--ticks", "900", "--trace-every", "30"])
    combined = [json.loads(line) for line in
                (output / "automatic-coupled-steam-quarter-step.log").read_text().splitlines() if line.startswith("{")]
    assert len(combined) == 30 and combined[-1]["tick"] == 900
    assert max(row["tags"]["steam-exchanger.heat_w"]["value"] for row in combined) > 0
    capture("legacy-migration", [sys.executable, ROOT / "scripts/test-dwsim-migration.py",
                                 binary, worker, examples / "heated-tank.factory"])
    result = {"Builds": manifest["Builds"], "VerifiedBundleFiles": len(manifest["Files"]),
              "AutomaticWorkerSelection": True, "Cases": {}}
    capture("mixed-migration", [sys.executable, ROOT / "scripts/test-dwsim-mixed-migration.py",
                                 binary, worker])
    result["MixedMigration"] = json.loads((output / "mixed-migration.log").read_text(encoding="utf-8"))
    legacy_solver = output / "legacy-water-diagnostic"
    capture("legacy-water-diagnostic", [sys.executable, ROOT / "scripts/test-dwsim-legacy-water-diagnostic.py",
                                       binary, worker, legacy_solver])
    result["LegacyWaterDiagnostic"] = json.loads((legacy_solver / "report.json").read_text(encoding="utf-8"))
    media = output / "legacy-media-migration"
    capture("legacy-media-migration", [sys.executable, ROOT / "scripts/test-dwsim-media-migration.py",
                                      binary, worker, media])
    result["LegacyMediaMigration"] = json.loads((media / "report.json").read_text(encoding="utf-8"))
    network = output / "legacy-network-migration"
    capture("legacy-network-migration", [sys.executable, ROOT / "scripts/test-dwsim-network-migration.py",
                                        binary, worker, network])
    result["LegacyNetworkMigration"] = json.loads((network / "report.json").read_text(encoding="utf-8"))
    full_water = output / "full-water-circuit"
    capture("full-water-circuit", [sys.executable, ROOT / "scripts/test-dwsim-full-water.py",
                                  binary, worker, full_water])
    result["FullWaterCircuit"] = json.loads((full_water / "report.json").read_text(encoding="utf-8"))
    tanks = [
        ("LegacyCommissioning", commissioning / "dwsim-temperature.factory"),
        ("StudioAssembled", assembled),
        ("StudioQuarterStep", commissioning / "dwsim-temperature-quarter-step.factory"),
    ]
    for name, project in tanks:
        case = output / name
        capture(name, [sys.executable, ROOT / "scripts/test-dwsim-nautilus-modbus.py",
                       binary, worker, case, "--project", project])
        result["Cases"][name] = json.loads((case / "report.json").read_text(encoding="utf-8"))
    modbus_client = output / "modbus-client"
    capture("modbus-client", [sys.executable, ROOT / "scripts/test-dwsim-modbus-client.py",
                              binary, worker, modbus_client, "--project", assembled])
    result["ModbusClient"] = json.loads((modbus_client / "report.json").read_text(encoding="utf-8"))
    plc_ready = output / "plc-ready"
    capture("plc-ready", [sys.executable, ROOT / "scripts/test-dwsim-plc-ready.py",
                         binary, worker, plc_ready])
    result["PlcReadyGate"] = json.loads((plc_ready / "report.json").read_text(encoding="utf-8"))
    command_timing = output / "modbus-command-timing"
    capture("modbus-command-timing", [sys.executable, ROOT / "scripts/test-dwsim-command-timing.py",
                                      binary, worker, command_timing, "--project", assembled])
    result["ModbusCommandTiming"] = json.loads((command_timing / "report.json").read_text(encoding="utf-8"))
    realtime_lag = output / "realtime-lag"
    capture("realtime-lag", [sys.executable, ROOT / "scripts/test-dwsim-realtime-lag.py",
                            binary, worker, realtime_lag])
    result["RealTimeLagLogging"] = json.loads((realtime_lag / "report.json").read_text(encoding="utf-8"))
    thermal = output / "coupled-thermal-control"
    capture("coupled-thermal-control", [sys.executable, ROOT / "scripts/test-dwsim-coupled-plc.py",
                                        binary, worker, thermal])
    result["CoupledThermalControl"] = json.loads((thermal / "report.json").read_text(encoding="utf-8"))
    result["RuntimePause"] = {}
    for name, project in tanks:
        case = output / "runtime-pause" / name
        case.parent.mkdir(exist_ok=True)
        capture(f"{name}-runtime-pause", [sys.executable, ROOT / "scripts/test-dwsim-runtime-pause.py",
                                         binary, worker, case, "--project", project])
        result["RuntimePause"][name] = json.loads((case / "report.json").read_text(encoding="utf-8"))
    (output / "report.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(output / "report.json")


if __name__ == "__main__":
    main()
