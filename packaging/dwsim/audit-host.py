"""Inventory desktop Cargo dependencies and Go dependencies linked into a Linux stand."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess

TARGETS = ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "x86_64-apple-darwin",
           "aarch64-apple-darwin", "aarch64-unknown-linux-gnu")


def notices(source, destination):
    files = []
    for path in sorted(source.iterdir()):
        if path.is_file() and path.name.upper().startswith(("LICENSE", "LICENCE", "NOTICE",
                                                             "COPYING", "COPYRIGHT", "UNLICENSE", "EDL-V")):
            destination.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination / path.name)
            files.append(path.name)
    if (source / "LICENSES").is_dir():
        for license_path in sorted((source / "LICENSES").glob("*.txt")):
            destination.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(license_path, destination / license_path.name)
            files.append(license_path.name)
    return files


def cargo(out):
    items = {}
    for target in TARGETS:
        options = ["--locked", "--offline", "--features", "desktop-package"]
        metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1",
                                                       "--filter-platform", target, *options]))
        packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
        tree = subprocess.check_output(["cargo", "tree", "-p", "factory-sim", "--prefix", "none",
                                        "--format", "{p}", "--target", target, "-e", "normal", *options],
                                       text=True)
        for line in sorted(set(tree.splitlines())):
            name, version, *_ = line.split()
            version = version.removeprefix("v")
            package = packages[name, version]
            if package["id"] in metadata["workspace_members"]:
                continue
            key = f"{name}-{version}"
            if key not in items:
                folder = Path(package["manifest_path"]).parent
                files = notices(folder, out / "Cargo" / key)
                vcs = folder / ".cargo_vcs_info.json"
                revision = json.loads(vcs.read_text()).get("git", {}).get("sha1") if vcs.exists() else None
                if name == "epaint_default_fonts":
                    for text in (folder / "fonts").glob("*.txt"):
                        dest = out / "Cargo" / key / "fonts"
                        dest.mkdir(parents=True, exist_ok=True)
                        shutil.copyfile(text, dest / text.name)
                items[key] = {"name": name, "version": version, "source": package["source"],
                              "repository": package["repository"], "revision": revision,
                              "license": package["license"], "notices": files, "targets": []}
            if target not in items[key]["targets"]:
                items[key]["targets"].append(target)
    return items


def go_dependencies(binary, cache, out):
    data = binary.read_bytes()
    deps = sorted(set(re.findall(rb"\ndep\t([^\t\n]+)\t([^\t\n]+)\t", data)))
    if not deps or b"mod\tgithub.com/joyautomation/nautilus\t" not in data:
        raise ValueError(f"Cannot identify Nautilus modules in {binary}")
    items = {}
    for module, version in deps:
        key = module.decode() + "@" + version.decode()
        if ".." in key.split("/") or not re.fullmatch(r"[a-zA-Z0-9_./@+~-]+", key) or key.startswith("/"):
            raise ValueError(key)
        path = cache / re.sub("[A-Z]", lambda m: "!" + m[0].lower(), key)
        items[key] = notices(path, out / "Go" / key)
    return {"sha256": hashlib.sha256(data).hexdigest(), "dependencies": items}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("stand", "adapter_notices", "go_cache", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    out = args.output
    out.mkdir(parents=True)
    items = cargo(out)
    modules = {name: go_dependencies(args.stand / "bin" / name, args.go_cache, out)
               for name in ("naut", "libfactory_nautilus.so")}
    shutil.copytree(args.adapter_notices, out / "adapter")
    report = {"cargo": items, "go": modules,
              "missingCargoDeclarations": [k for k, v in items.items() if not v["license"]],
              "missingRootNotices": [k for k, v in items.items() if not v["notices"]],
              "missingGoNotices": sorted({k for m in modules.values()
                                          for k, v in m["dependencies"].items() if not v})}
    (out / "inventory.json").write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print("Cargo", len(items), "by target", [sum(t in x["targets"] for x in items.values()) for t in TARGETS])
    for k, v in report.items():
        if k.startswith("missing"):
            print(k, len(v), v[:10])
    print("Go", {name: len(value["dependencies"]) for name, value in modules.items()})


if __name__ == "__main__":
    main()
