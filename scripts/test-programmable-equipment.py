"""Pack, duplicate and execute three authored devices plus a variable-duration machine."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def check(cli, work):
    def command(*args):
        return subprocess.check_output([cli, *map(str, args)])

    scene = ROOT / "examples/pneumatic-pusher.factory"
    ids = {}
    kinds = ["cyclic-pusher", "intermittent-conveyor", "level-tank", "variable-machine"]
    next_x = 5
    for kind in kinds:
        definition = ROOT / "examples/robotics" / (kind + ".json")
        package = work / (kind + ".factory")
        command("pack-equipment", definition, "--output", package)
        ids[kind] = []
        for suffix in ["a", "b"]:
            instance = kind + suffix
            ids[kind].append(instance)
            out = work / (instance + ".factory")
            out.write_bytes(
                command(
                    "import-equipment",
                    scene,
                    package,
                    "--id",
                    instance,
                    "--position",
                    next_x,
                    0.6,
                    0,
                )
            )
            scene = out
            next_x += 4
        exported = work / (kind + "-export.factory")
        exported.write_bytes(
            command("export-equipment", scene, ids[kind][0], "--package-id", kind)
        )
        command("validate", exported)
    command("validate", scene)

    def run():
        return [
            json.loads(line)
            for line in command(
                "run", scene, "--ticks", 240, "--trace-every", 1
            ).splitlines()
        ]

    frames = run()
    again = run()
    for kind, members in ids.items():
        for instance in members:

            def history(role, samples=frames):
                return [
                    frame["tags"][instance + "." + role]["value"] for frame in samples
                ]

            if kind == "cyclic-pusher":
                assert any(history("front")) and any(history("back"))
            if kind == "intermittent-conveyor":
                assert (
                    set(history("enabled")) == {False, True}
                    and max(history("speed")) > 0
                )
            if kind == "level-tank":
                assert (
                    max(history("level_pct")) >= 60 and min(history("level_pct")) < 35
                ), (min(history("level_pct")), max(history("level_pct")))
                assert max(history("drain_l_s")) == 1 and max(history("feed_l_s")) == 1
            if kind == "variable-machine":
                assert any(history("start")) and not any(history("busy"))
            for role in {
                "cyclic-pusher": ["front"],
                "intermittent-conveyor": ["enabled"],
                "level-tank": ["level_pct"],
                "variable-machine": ["start"],
            }[kind]:
                assert history(role) == history(role, again)
        print(kind, "two instances, package round trip, reproducible output")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as d:
        check(args.binary.resolve(), Path(d))
