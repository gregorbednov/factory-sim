"""Compare full DWSIM and Nautilus trajectories with and without a runtime pause."""

import argparse
import asyncio
import importlib
import json
import subprocess
from pathlib import Path
import time
import zipfile

probe = importlib.import_module("test-dwsim-nautilus-modbus")
native_bits = importlib.import_module("test-dwsim-full-water").native_bits
END_TICK = 900
PAUSE_AFTER_TICK = 90
HOLD_SECONDS = 1.25


def replay_project(source, path):
    with zipfile.ZipFile(source) as original, zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as copy:
        for name in original.namelist():
            content = original.read(name)
            if name == "scene.json":
                scene = json.loads(content)
                assert not scene.get("replay"), "Expected a commissioning project without replay events."
                controller, = scene["controllers"]
                assert controller["backend"] == "nautilus" and controller["period_ticks"] == 60
                assert controller["program"] == probe.FIXTURE.with_suffix(".st").read_text()
                scene["replay"] = {"stop_tick": END_TICK, "events": {}}
                content = json.dumps(scene, ensure_ascii=False)
            copy.writestr(name, content)
    return probe.tank_id(scene)


class Mcp:
    def __init__(self, process):
        self.process = process
        self.request_id = 0

    async def send(self, method, params, *, notification=False):
        message = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notification:
            self.request_id += 1
            message["id"] = self.request_id
        self.process.stdin.write((json.dumps(message) + "\n").encode())
        await self.process.stdin.drain()
        if notification:
            return
        response = json.loads(await asyncio.wait_for(self.process.stdout.readline(), timeout=20))
        assert response.get("id") == self.request_id and "error" not in response, response
        return response["result"]

    async def initialize(self):
        await self.send("initialize", {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "dwsim-runtime-pause", "version": "1"},
        })
        await self.send("notifications/initialized", {}, notification=True)

    async def call(self, name):
        result = await self.send("tools/call", {"name": name, "arguments": {}})
        assert not result.get("isError"), result
        return result["structuredContent"]

    async def wait_at_least(self, tick):
        async with asyncio.timeout(18):
            while True:
                snapshot = await self.call("state")
                if snapshot["tick"] >= tick:
                    assert not snapshot.get("controller_error"), snapshot["controller_error"]
                    return snapshot
                assert snapshot["running"], snapshot.get("controller_error", snapshot["tick"])
                await asyncio.sleep(.025)


async def run(binary, worker, source, directory, pause):
    directory.mkdir()
    project = directory / "tank.factory"
    # A worker location must not implicitly change a legacy project's solver.
    converted = directory / "dwsim.factory"
    subprocess.run([binary, "migrate-water", source, "--output", converted], check=True)
    tank = replay_project(converted, project)
    trace, env = probe.worker_environment(directory)
    env["FACTORY_SIM_DWSIM_WORKER"] = str(worker)
    with (directory / "factory.log").open("w") as log:
        process = await asyncio.create_subprocess_exec(
            binary, "mcp", project, env=env, cwd=directory, stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE, stderr=log,
        )
        try:
            client = Mcp(process)
            await client.initialize()
            started = await client.call("start")
            assert started == {"running": True, "tick": 0}, started
            pause_report = None
            if pause:
                await client.wait_at_least(PAUSE_AFTER_TICK)
                stopped = await client.call("pause")
                before = await client.call("state")
                assert not stopped["running"]
                assert PAUSE_AFTER_TICK <= stopped["tick"] < 180, stopped
                assert stopped["tick"] == before["tick"]
                assert before["tags"][f"{tank}.heater_pct"]["value"] == 0
                assert not before["tags"][f"{tank}.mixer_on"]["value"]
                completed = trace.read_bytes()
                assert len(completed.splitlines()) > 1, "No dynamic sample was published before the pause."
                wait_start = time.monotonic()
                await asyncio.sleep(HOLD_SECONDS)
                after = await client.call("state")
                hold_ms = 1000 * (time.monotonic() - wait_start)
                assert after == before, (before["tick"], after["tick"])
                assert trace.read_bytes() == completed, "DWSIM exchanged data while paused."
                resumed = await client.call("start")
                assert resumed == {"running": True, "tick": stopped["tick"]}, resumed
                pause_report = {"StoppedAtTick": stopped["tick"], "ResumedAtTick": resumed["tick"],
                                "PauseWallMs": hold_ms, "WorkerRepliesDuringPause": 0}
            final = await client.wait_at_least(END_TICK)
            assert final["tick"] == END_TICK and not final["running"]
            assert final["tags"][f"{tank}.temperature_c"]["value"] >= probe.SETPOINT_C
            assert final["tags"][f"{tank}.heater_actual_w"]["value"] == 0
            (directory / "final-snapshot.json").write_text(json.dumps(final, indent=2) + "\n")
            process.stdin.close()
            assert await asyncio.wait_for(process.wait(), timeout=8) == 0
        finally:
            if process.returncode is None:
                process.kill()
                await process.wait()
    return final, probe.jsonlines(trace), pause_report


def compare(continuous, interrupted):
    ignored = {"start_ns", "reply_ns", "EngineSeconds"}
    assert len(continuous) == len(interrupted) > 1
    for first, second in zip(continuous, interrupted, strict=True):
        left = {key: value for key, value in first.items() if key not in ignored}
        right = {key: value for key, value in second.items() if key not in ignored}
        assert native_bits(left) == native_bits(right), first["tick"]
    assert interrupted[0]["tick"] == 0 and interrupted[-1]["tick"] == END_TICK
    assert sum(row["tick"] == 0 for row in interrupted) == 1
    first_heating = next(row for row in interrupted[1:] if row["requested"]["HeaterKW"] > 0)
    assert first_heating["requested"]["MixerOn"] is True
    step_ticks = interrupted[1]["tick"]
    assert first_heating["tick"] - step_ticks == 180
    first_cutoff = next(row for row in interrupted if row["tick"] > first_heating["tick"]
                        and row["requested"]["HeaterKW"] == 0)
    assert first_cutoff["tick"] - step_ticks == 600
    return {"WorkerStepsCompared": len(interrupted) - 1, "IntegrationStepTicks": step_ticks,
            "HeaterCommandOnTick": first_heating["tick"] - step_ticks,
            "HeaterCommandOffTick": first_cutoff["tick"] - step_ticks}


async def exercise(args):
    final, continuous, _ = await run(args.factory_sim, args.worker, args.project, args.output / "continuous", False)
    resumed, interrupted, pause = await run(args.factory_sim, args.worker, args.project, args.output / "paused", True)
    assert native_bits(final) == native_bits(resumed)
    report = {**pause, **compare(continuous, interrupted), "FinalSnapshotMatches": True,
              "WorkerRequestsAndPhysicalRepliesBitIdentical": True}
    payload = json.dumps(report, indent=2) + "\n"
    (args.output / "report.json").write_text(payload)
    print(payload, end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=probe.FIXTURE)
    args = parser.parse_args()
    args.factory_sim = args.factory_sim.resolve()
    args.worker = args.worker.resolve()
    args.project = args.project.resolve()
    args.output = args.output.resolve()
    args.output.mkdir()
    asyncio.run(exercise(args))


if __name__ == "__main__":
    main()
