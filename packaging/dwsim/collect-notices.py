"""Collect missing Cargo notices at the crate's recorded upstream revision. Network opt-in."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import subprocess
from urllib.parse import urlsplit


def get_notice(task):
    base, name = task
    response = subprocess.run(["curl", "--max-time", "10", "-fsS", base + "/" + name],
                              capture_output=True)
    data = response.stdout
    if response.returncode or not 400 < len(data) < 200000 or b"<html" in data.lower():
        return task, None
    if not re.search(rb"(?i)permission|license|redistribution|copyright", data):
        return task, None
    return task, data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inventory", type=Path)
    args = parser.parse_args()
    root = args.inventory.parent
    audit = json.loads(args.inventory.read_text())
    jobs = {}
    for key in audit["missingRootNotices"]:
        item = audit["cargo"][key]
        repo = urlsplit(item.get("repository") or "")
        owner, project, *_ = repo.path.lstrip("/").split("/") + [""]
        revision = item.get("revision") or ""
        if not re.fullmatch("[0-9a-f]{40}", revision) or not all(
                re.fullmatch(r"[A-Za-z0-9_.-]+", x) and x not in (".", "..") for x in (owner, project)):
            continue
        project = project.removesuffix(".git")
        if repo.hostname == "github.com":
            base = f"https://raw.githubusercontent.com/{owner}/{project}/{revision}"
        elif repo.hostname == "codeberg.org":
            base = f"https://codeberg.org/{owner}/{project}/raw/commit/{revision}"
        else:
            continue
        names = ["LICENSE", "LICENSE.txt", "LICENSE.md", "NOTICE"]
        for license_id in ("MIT", "Apache", "MPL", "Zlib"):
            if license_id in item["license"]:
                names.append("LICENSE-" + license_id.upper())
        for name in names:
            jobs.setdefault((base, name), []).append(key)
    with ThreadPoolExecutor(6) as executor:
        for (base, name), data in executor.map(get_notice, jobs):
            if data is None:
                continue
            for key in jobs[base, name]:
                folder = root / "Cargo" / key / "upstream"
                folder.mkdir(parents=True, exist_ok=True)
                (folder / name).write_bytes(data)
                audit["cargo"][key].setdefault("upstreamNotices", {})[name] = {
                    "url": base + "/" + name, "sha256": hashlib.sha256(data).hexdigest()}
    # Release tags are secondary evidence. Never label them as an exact commit match.
    for key in audit["missingRootNotices"]:
        item = audit["cargo"][key]
        if item.get("upstreamNotices"):
            continue
        if (item["repository"] or "").startswith("https://github.com/emilk/egui"):
            base = "https://raw.githubusercontent.com/emilk/egui/" + item["version"]
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                _, data = get_notice((base, name))
                if data is not None:
                    folder = root / "Cargo" / key / "release-tag"
                    folder.mkdir(parents=True, exist_ok=True)
                    (folder / name).write_bytes(data)
                    item.setdefault("tagNotices", {})[name] = {
                        "url": base + "/" + name, "sha256": hashlib.sha256(data).hexdigest()}
    audit["withoutCollectedNotice"] = [k for k in audit["missingRootNotices"]
                                       if not (audit["cargo"][k].get("upstreamNotices")
                                               or audit["cargo"][k].get("tagNotices"))]
    args.inventory.write_text(json.dumps(audit, indent=2, sort_keys=True) + "\n")
    print("No notice collected:", audit["withoutCollectedNotice"])


if __name__ == "__main__":
    main()
