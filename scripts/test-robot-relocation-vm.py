"""Boot an offline Linux VM and run a transferred UR5e cell using a Nix Gazebo runtime."""

import argparse
import gzip
import json
import lzma
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def check(args, work):
    initrd = work / "initramfs"
    runtime = work / "factory"
    transfer = work / "transfer"
    for path in [initrd / "bin", initrd / "modules", runtime, transfer]:
        path.mkdir(parents=True)
    shutil.copyfile(
        ROOT / "examples/robotics/ur5e-cell.factory", transfer / "received.factory"
    )
    shutil.copyfile(args.binary, runtime / "factory-sim")
    (runtime / "factory-sim").chmod(0o755)
    if shutil.which("strip"):
        subprocess.run(["strip", "--strip-debug", runtime / "factory-sim"], check=True)
    shutil.copyfile(args.nautilus, runtime / "libfactory_nautilus.so")
    shutil.copyfile(args.busybox, initrd / "bin/busybox")
    (initrd / "bin/busybox").chmod(0o755)
    (initrd / "bin/sh").symlink_to("busybox")
    modules = {}
    for target in ["virtio_pci", "9pnet_virtio", "9p"]:
        listing = subprocess.check_output(
            [
                "modprobe",
                "-d",
                args.module_root,
                "-S",
                args.kernel_version,
                "--show-depends",
                target,
            ],
            text=True,
        )
        for line in listing.splitlines():
            if not line.startswith("insmod "):
                continue
            source = Path(line.split()[1])
            name = source.name.removesuffix(".xz")
            if name in modules:
                continue
            data = source.read_bytes()
            (initrd / "modules" / name).write_bytes(
                lzma.decompress(data) if source.suffix == ".xz" else data
            )
            modules[name] = True
    library_path = os.environ.get("LD_LIBRARY_PATH", "")
    pythonpath = os.environ.get("PYTHONPATH", "")
    for path in [str(args.python), *library_path.split(":"), *pythonpath.split(":")]:
        if path and (
            not path.startswith("/nix/store/")
            or any(
                c
                not in "/-._+abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
                for c in path
            )
        ):
            raise ValueError("use an installed Nix runtime inside the guest")
    load = "\n".join("/bin/busybox insmod /modules/" + name for name in modules)
    (initrd / "init").write_text(f"""#!/bin/sh
/bin/busybox --install -s /bin
export PATH=/bin
mkdir -p /dev /proc /sys /tmp /nix/store /opt/factory /transfer /etc /root
mount -t devtmpfs dev /dev
exec </dev/console >/dev/console 2>&1
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t tmpfs tmp /tmp
run() {{
set -e
hostname factory-receiver
echo '127.0.0.1 localhost factory-receiver' > /etc/hosts
echo 'root:x:0:0:root:/root:/bin/sh' > /etc/passwd
ip link set lo up
{load}
mount -t 9p -o trans=virtio,version=9p2000.L,ro runtime /nix/store
mount -t 9p -o trans=virtio,version=9p2000.L,ro app /opt/factory
mount -t 9p -o trans=virtio,version=9p2000.L,ro transfer /transfer
cp /transfer/received.factory /tmp/project.factory
export HOME=/root FACTORY_GAZEBO_PYTHON='{args.python}' LD_LIBRARY_PATH='{library_path}' PYTHONPATH='{pythonpath}'
cd /tmp
/opt/factory/factory-sim validate project.factory
/opt/factory/factory-sim model program project.factory > /tmp/result.json
'{args.python}' -c 'import json; r=json.load(open("/tmp/result.json")); assert r["completed"] and not r["controller_errors"] and r["signals"]["outfeed.present"]; assert [e["held"] for e in r["grasp_events"]]==["blank",None,"blank",None]; print("FACTORY_RECEIVER_PASS",r["state"]["time_ns"],r["samples"])'
}}
(run)
poweroff -f
""")
    (initrd / "init").chmod(0o755)
    archive = work / "init.cpio.gz"
    names = [str(p.relative_to(initrd)) for p in initrd.rglob("*")]
    cpio = subprocess.run(
        ["cpio", "--quiet", "-o", "-H", "newc"],
        cwd=initrd,
        input=("\n".join(names) + "\n").encode(),
        capture_output=True,
        check=True,
    )
    archive.write_bytes(gzip.compress(cpio.stdout, compresslevel=3))
    cmd = [
        "qemu-system-x86_64",
        "-machine",
        "q35,accel=" + ("kvm" if os.access("/dev/kvm", os.R_OK | os.W_OK) else "tcg"),
        "-cpu",
        ("host" if os.access("/dev/kvm", os.R_OK | os.W_OK) else "max"),
        "-smp",
        "2",
        "-m",
        "2048",
        "-kernel",
        args.kernel,
        "-initrd",
        archive,
        "-append",
        "console=ttyS0 rdinit=/init panic=-1 loglevel=3",
        "-nographic",
        "-monitor",
        "none",
        "-no-reboot",
        "-nic",
        "none",
    ]
    for tag, path in [
        ("runtime", "/nix/store"),
        ("app", runtime),
        ("transfer", transfer),
    ]:
        cmd.extend(
            [
                "-virtfs",
                f"local,path={path},mount_tag={tag},security_model=none,readonly=on",
            ]
        )
    log = subprocess.run(
        cmd, capture_output=True, timeout=600, check=True
    ).stdout.decode(errors="replace")
    passed = [
        line for line in log.splitlines() if line.startswith("FACTORY_RECEIVER_PASS ")
    ]
    if len(passed) != 1:
        raise RuntimeError(log[-3500:])
    print(passed[0])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ["binary", "nautilus", "busybox", "python"]:
        p.add_argument("--" + name, required=True, type=Path)
    p.add_argument("--kernel", type=Path, default=Path("/run/current-system/kernel"))
    p.add_argument(
        "--module-root", type=Path, default=Path("/run/current-system/kernel-modules")
    )
    p.add_argument("--kernel-version", required=True)
    args = p.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        check(args, Path(temp))
