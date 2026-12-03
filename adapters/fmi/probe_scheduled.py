"""Run the Scheduled Execution example from Reference-FMUs 0.0.42 with FMPy."""

import argparse
import hashlib
import heapq
from pathlib import Path
import tempfile
from zipfile import ZipFile

from fmpy import extract, read_model_description
from fmpy import fmi3

SHA256 = "baee92f2a34b2f22985d443ca92a982bbf3e43da7dfffa63dc9b4eadcb291e44"


def schedule(path, directory):
    model = read_model_description(path)
    variables = {v.name: v for v in model.modelVariables}
    clocks = [variables[f"inClock{i}"] for i in (1, 2, 3)]
    one, two, three = clocks
    queue = []
    for t in range(10):
        heapq.heappush(queue, (t, one.priority, one.valueReference))
    for t in (0, 1, 8, 9):
        heapq.heappush(queue, (t, two.priority, two.valueReference))
    fmu = fmi3.FMU3ScheduledExecution(
        guid=model.instantiationToken,
        modelIdentifier=model.scheduledExecution.modelIdentifier,
        unzipDirectory=str(directory),
        instanceName="clock_probe",
    )
    output_ticks = []
    errors = []
    activation = 0
    locks = 0

    def update_clock(_):
        try:
            intervals = (fmi3.fmi3Float64 * 1)()
            qualifiers = (fmi3.fmi3IntervalQualifier * 1)()
            refs = (fmi3.fmi3ValueReference * 1)(three.valueReference)
            fmu.getIntervalDecimal(refs, intervals, qualifiers)
            if qualifiers[0] == fmi3.fmi3IntervalChanged:
                heapq.heappush(
                    queue,
                    (activation + intervals[0], three.priority, three.valueReference),
                )
            if fmu.getClock([variables["outClock"].valueReference])[0]:
                output_ticks.append(activation)
        except Exception as exc:
            errors.append(str(exc))

    def lock():
        nonlocal locks
        locks += 1

    def unlock():
        nonlocal locks
        locks -= 1
        if locks < 0:
            errors.append("unbalanced preemption callbacks")

    callbacks = (
        fmi3.fmi3LogMessageCallback(fmi3.printLogMessage),
        fmi3.fmi3ClockUpdateCallback(update_clock),
        fmi3.fmi3LockPreemptionCallback(lock),
        fmi3.fmi3UnlockPreemptionCallback(unlock),
    )
    resources = (str(directory / "resources") + "/").encode()
    fmu.component = fmu.fmi3InstantiateScheduledExecution(
        b"clock_probe",
        fmu.guid.encode(),
        resources,
        False,
        False,
        fmi3.fmi3InstanceEnvironment(),
        *callbacks,
    )
    if not fmu.component:
        raise RuntimeError("could not instantiate reference FMU")
    visited = set()
    try:
        fmu.enterInitializationMode(startTime=0.0)
        fmu.exitInitializationMode()
        while queue:
            activation, _, clock = heapq.heappop(queue)
            assert (activation, clock) not in visited
            visited.add((activation, clock))
            if clock == two.valueReference:
                fmu.setInt32([variables["input2"].valueReference], [1])
            fmu.activateModelPartition(clock, activation)
            if errors:
                raise RuntimeError(errors)
        names = [
            "inClock1Ticks",
            "inClock2Ticks",
            "inClock3Ticks",
            "totalInClockTicks",
            "result2",
            "output3",
        ]
        counts = fmu.getInt32([variables[n].valueReference for n in names])
        assert counts == [10, 4, 1, 15, 4, 1000] and locks == 0
        assert (4, three.valueReference) in visited and len(output_ticks) == 3
        fmu.terminate()
        return dict(zip(names, counts)), output_ticks
    finally:
        fmu.freeInstance()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("release_zip", type=Path)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with ZipFile(parser.parse_args().release_zip) as release:
            data = release.read("3.0/Clocks.fmu")
        if hashlib.sha256(data).hexdigest() != SHA256:
            raise ValueError("expected Clocks.fmu from Reference-FMUs 0.0.42")
        model = root / "Clocks.fmu"
        model.write_bytes(data)
        directory = Path(extract(model, unzipdir=root / "Clocks"))
        first = schedule(model, directory)
        assert schedule(model, directory) == first
        print(first)
