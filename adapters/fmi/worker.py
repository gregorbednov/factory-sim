"""FMI 2.0 Co-Simulation scalar signal adapter for the Factory Linux sandbox."""

import json
import os
from pathlib import Path, PurePosixPath
import resource
import shutil
import signal
import stat
import sys
import zipfile

# Preserve the protocol stream when a native FMU writes to stdout.
reply = os.fdopen(os.dup(1), "w", buffering=1)
os.dup2(2, 1)


def send(value):
    print(json.dumps(value, allow_nan=False), file=reply, flush=True)


def unpack():
    root = Path("/tmp/model")
    root.mkdir()
    seen = set()
    with zipfile.ZipFile("/model.fmu") as archive:
        items = archive.infolist()
        if len(items) > 4096 or sum(i.file_size for i in items) > 128 * 1024**2:
            raise ValueError("FMU exceeds expanded archive limits")
        for item in items:
            name = PurePosixPath(item.filename)
            mode = stat.S_IFMT(item.external_attr >> 16)
            if (
                not name.parts
                or name.is_absolute()
                or ".." in name.parts
                or "\\" in item.filename
                or name in seen
                or mode not in (0, stat.S_IFREG, stat.S_IFDIR)
            ):
                raise ValueError("invalid or duplicate archive member")
            seen.add(name)
            dest = root / name
            if item.is_dir():
                dest.mkdir(parents=True, exist_ok=True)
            else:
                dest.parent.mkdir(parents=True, exist_ok=True)
                with archive.open(item) as src, dest.open("xb") as out:
                    shutil.copyfileobj(src, out)
    return root


def main():
    resource.setrlimit(resource.RLIMIT_AS, (1024**3, 1024**3))
    resource.setrlimit(resource.RLIMIT_FSIZE, (128 * 1024**2, 128 * 1024**2))
    resource.setrlimit(resource.RLIMIT_NOFILE, (96, 96))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_NPROC, (32, 32))
    signal.alarm(60)
    from fmpy import read_model_description
    from fmpy.fmi2 import FMU2Slave

    init = json.loads(sys.stdin.readline())
    root = unpack()
    model = read_model_description(root, validate=False)
    if model.fmiVersion != "2.0" or model.coSimulation is None:
        raise ValueError("requires FMI 2.0 Co-Simulation")
    if model.coSimulation.needsExecutionTool:
        raise ValueError("FMU requires a separate execution tool")
    slave = FMU2Slave(
        guid=model.guid,
        unzipDirectory=str(root),
        modelIdentifier=model.coSimulation.modelIdentifier,
        instanceName="equipment",
    )
    vars_by_name = {v.name: v for v in model.modelVariables}
    kinds = {"bool": "Boolean", "int": "Integer", "float": "Real"}
    for port in init["ports"]:
        var = vars_by_name[port["signal"]]
        direction = "input" if port["direction"] == "sensor" else "output"
        if var.type != kinds[port["value_type"]] or var.causality != direction:
            raise ValueError(f"FMU port type or causality mismatch for {var.name}")

    def write(name, value):
        var = vars_by_name[name]
        if var.type == "Boolean":
            value = bool(value)
        elif var.type == "Integer":
            value = int(value)
        elif var.type != "Real":
            raise ValueError("unsupported FMI scalar")
        getattr(slave, "set" + var.type)([var.valueReference], [value])

    slave.instantiate()
    try:
        slave.setupExperiment(startTime=0.0)
        slave.enterInitializationMode()
        for name, value in init["initial"].items():
            if vars_by_name[name].causality not in ("input", "parameter"):
                raise ValueError("initialization requires an input or parameter")
            write(name, value)
        slave.exitInitializationMode()
        send({"ready": True, "model": model.modelName})
        previous = 0
        signal.alarm(0)
        for line in sys.stdin:
            signal.alarm(15)
            request = json.loads(line)
            tick = request["tick"]
            if tick - previous != init["period"]:
                raise ValueError("FMU requires its declared communication interval")
            # Inputs sampled at this boundary govern the next communication interval.
            slave.doStep(
                currentCommunicationPoint=previous / init["hz"],
                communicationStepSize=(tick - previous) / init["hz"],
            )
            outputs = {}
            for port in init["ports"]:
                if port["direction"] == "actuator":
                    var = vars_by_name[port["signal"]]
                    outputs[var.name] = float(
                        getattr(slave, "get" + var.type)([var.valueReference])[0]
                    )
            for name, value in request["inputs"].items():
                write(name, value)
            previous = tick
            send({"outputs": outputs})
            signal.alarm(0)
    finally:
        slave.freeInstance()


try:
    main()
except Exception as error:
    send({"error": str(error)})
    sys.exit(1)
