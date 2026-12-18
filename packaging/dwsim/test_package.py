"""Regression checks for release archive integrity, CPU selection and native isolation."""
import hashlib
import json
import runpy
from pathlib import Path
import struct
import tarfile
import io
import tempfile
import unittest
import zipfile
from unittest.mock import patch

from build_coolprop import extract, order_fluid_tables, sha
from package import MANAGED, NUGET, TARGETS, COOLPROP, HERE, build_record, check_coolprop, check_profile, is_notice, verify_archive, verify_native


class PackageTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "fixture"

    def test_cpu_and_format(self):
        self.path.write_bytes(struct.pack("<II", 0xfeedfacf, 0x0100000c))
        verify_native(self.path, "osx-arm64")
        with self.assertRaises(ValueError):
            verify_native(self.path, "osx-x64")
        self.path.write_bytes(struct.pack(">II", 0xcafebabe, 2) +
                              struct.pack(">5I", 0x01000007, 0, 0, 0, 0) +
                              struct.pack(">5I", 0x0100000c, 0, 0, 0, 0))
        verify_native(self.path, "osx-arm64")
        verify_native(self.path, "osx-x64")
        pe = bytearray(128)
        pe[:2] = b"MZ"
        pe[60] = 64
        pe[64:70] = b"PE\0\0\x64\x86"
        self.path.write_bytes(pe)
        verify_native(self.path, "win-x64")
        with self.assertRaises(ValueError):
            verify_native(self.path, "win-arm64")
        pe[68:70] = b"\x64\xaa"
        self.path.write_bytes(pe)
        verify_native(self.path, "win-arm64")
        with self.assertRaises(ValueError):
            verify_native(self.path, "win-x64")
        pe[68:70] = b"\x4c\x01"
        self.path.write_bytes(pe)
        with self.assertRaises(ValueError):
            verify_native(self.path, "win-x64")

    def test_linux_targets(self):
        for rid, machine, other in [("linux-x64", 62, "linux-arm64"), ("linux-arm64", 183, "linux-x64")]:
            self.path.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + struct.pack("<H", machine))
            verify_native(self.path, rid)
            with self.assertRaises(ValueError):
                verify_native(self.path, other)

    def test_excluded_references_and_archives(self):
        for name in ("FileHelpers", "LiteDB", "OxyPlot", "OxyPlot.Core", "HtmlAgilityPack", "IronPython",
                     "SkiaSharp.NativeAssets.macOS", "libSkiaSharp.so", "libMono.Unix.dylib", "Mono.Unix",
                     "Python.Runtime", "NLog", "XMLUnit.Core", "Microsoft.Scripting", "Mages.Core", "SharpZipLib",
                     "AutomaticGraphLayout", "Microsoft.Research.Oslo", "CapeOpen",
                     "Interop.CAPEOPEN110", "EPPlus", "Avalonia.Controls",
                     "DWSIM.MathOps.RandomOps", "DWSIM.MathOps.SwarmOps"):
            with self.subTest(name=name):
                with self.assertRaises(ValueError):
                    check_profile("runtimes/win-x64/" + name.upper() + ".DLL")
                report = {"rid": "win-x64", "profile": "factory-headless-v2", "requiresReview": {},
                          "components": {name + "/1.0": {"type": "package", "files": []}}}
                payload = json.dumps(report).encode()
                with zipfile.ZipFile(self.path, "w") as archive:
                    archive.writestr("dwsim/components.json", payload)
                    archive.writestr("dwsim/SHA256SUMS",
                                     hashlib.sha256(payload).hexdigest() + "  components.json\n")
                with self.assertRaisesRegex(ValueError, "Excluded dependency"):
                    verify_archive(self.path, "win-x64")

    def test_source_and_recipe_pins(self):
        self.assertEqual(COOLPROP["builderSHA256"], sha(HERE / "build_coolprop.py"))
        self.assertEqual(COOLPROP["revision"], COOLPROP["sources"]["CoolProp"]["revision"])
        self.assertEqual(TARGETS.keys(), COOLPROP["binaries"].keys())
        for rid, pin in COOLPROP["binaries"].items():
            self.assertEqual(pin["filename"], TARGETS[rid][0])
            self.assertRegex(pin["sha256"], r"^[a-f0-9]{64}$")
        for pin in [COOLPROP["compiler"], *COOLPROP["sources"].values()]:
            self.assertRegex(pin["sha256"], r"^[a-f0-9]{64}$")

    def test_deterministic_fluid_tables(self):
        lines = [
            "for file in glob.glob(os.path.join(root_dir, 'dev', 'fluids', '*.json')):",
            "for file in glob.glob(os.path.join(root_dir, 'dev', 'incompressible_liquids', 'json', '*.json')):",
        ]
        self.path.write_text("\n".join(lines))
        order_fluid_tables(self.path)
        for line, actual in zip(lines, self.path.read_text().splitlines(), strict=True):
            self.assertEqual(actual, "for file in sorted(" + line[len("for file in "):-1] + "):")
        self.path.write_text(lines[0])
        with self.assertRaisesRegex(ValueError, "fluid table generation"):
            order_fluid_tables(self.path)

    def test_reject_unconfirmed_archive_before_extraction(self):
        with tarfile.open(self.path, "w", pax_headers={"comment": "revision"}) as archive:
            member = tarfile.TarInfo("root/file")
            member.size = 1
            archive.addfile(member, io.BytesIO(b"x"))
        dest = self.path.parent / "source"
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            extract(self.path, {"sha256": "0" * 64}, dest)
        with self.assertRaisesRegex(ValueError, "revision"):
            extract(self.path, {"sha256": sha(self.path), "revision": "other"}, dest)
        self.assertFalse(dest.exists())
        extract(self.path, {"sha256": sha(self.path), "revision": "revision"}, dest)
        self.assertEqual((dest / "file").read_bytes(), b"x")

    def test_notice_names(self):
        for name in ("THIRD-PARTY-NOTICES.TXT", "thirdparty.txt", "COPYING", "LICENSE.md", "Third_Party_Notices"):
            self.assertTrue(is_notice(name))
        self.assertFalse(is_notice("something.dll"))

    def test_native_pin_and_revision(self):
        pin = COOLPROP["binaries"]["win-x64"]
        for payload in (b"wrong", COOLPROP["revision"].encode()):
            with self.assertRaisesRegex(ValueError, "Unapproved"):
                check_coolprop("win-x64", pin["filename"], payload)
        with patch.dict(pin, sha256=hashlib.sha256(b"wrong").hexdigest()):
            with self.assertRaisesRegex(ValueError, "revision"):
                check_coolprop("win-x64", pin["filename"], b"wrong")

    def test_target_inventory_and_pinned_materials(self):
        # Use small stand-ins for the GPL and DLL, retaining the independent digest checks.
        def sha(data):
            return hashlib.sha256(data).hexdigest()

        native = COOLPROP["revision"].encode()
        record = {"type": "native", "build": build_record("win-x64"), "files": ["CoolProp.dll"], "sha256": sha(native),
                  "revision": COOLPROP["revision"]}
        report = {"rid": "win-x64", "profile": "factory-headless-v2",
                  "revision": (HERE / "REVISION").read_text().strip(),
                  "requiresReview": {}, "components": {"CoolProp": record}}
        base = {"components.json": json.dumps(report).encode(), "CoolProp.dll": native,
                "licenses/DWSIM-GPL-3.0.txt": b"license"}
        for name in ("REVISION", "FACTORY-SIM.txt", "coolprop.json", "worker_profile.py", "worker_reduction.py", "managed-sources.json"):
            base[name] = (HERE / name).read_bytes()
        for name in ("CoolProp.txt", "CoolProp-dependencies.txt", "CoolProp-runtime.txt", "SOURCES"):
            base["licenses/" + name] = (HERE / "notices" / name).read_bytes()
        for name, source in MANAGED.items():
            if "project" in source:
                report["components"][source["project"]] = {
                    "type": "project", "declared": "MIT", "revision": source["revision"], "files": [],
                    "csSHA256": source["csSHA256"]}
                base["licenses/MathNet.Numerics.txt"] = b"MIT"
            else:
                for key, pin in source["packages"].items():
                    report["components"][key] = {
                        "type": "package", "declared": "MIT", "revision": source["revision"], "files": [],
                        "nugetContentHash": pin["nugetContentHash"], "notices": ["LICENSE"]}
                    base[f"licenses/{name}/LICENSE"] = b"MIT"
            ctx = patch.dict(source, licenseSHA256=sha(b"MIT"))
            ctx.start()
            self.addCleanup(ctx.stop)
        for name in ("DotNumerics.txt", "QDLDL-Apache-2.0.txt", "DWSIM-numerics.txt",
                     "SkiaSharp/THIRD-PARTY-NOTICES.txt"):
            base["licenses/" + name] = b"notice"
        base["components.json"] = json.dumps(report).encode()
        with patch("package.GPL_SHA256", sha(b"license")), patch.dict(
                COOLPROP["binaries"]["win-x64"], sha256=sha(native)):
            for change in ("none", "recipe", "unapproved", "wrong-source", "lost-notice",
                           "licenses/SkiaSharp/LICENSE", "licenses/MathNet.Numerics.txt", "licenses/Newtonsoft.Json/LICENSE", "tamper", "extra", "CoolProp.dll", "licenses/DWSIM-GPL-3.0.txt",
                           "licenses/CoolProp-dependencies.txt", "FACTORY-SIM.txt"):
                files = dict(base)
                if change == "recipe":
                    edited = json.loads(files["components.json"])
                    edited["components"]["CoolProp"]["build"]["builderSHA256"] = "0" * 64
                    files["components.json"] = json.dumps(edited).encode()
                if change in ("unapproved", "wrong-source"):
                    edited = json.loads(files["components.json"])
                    if change == "unapproved":
                        edited["components"]["Unexpected/1"] = {"type": "package", "files": []}
                    else:
                        edited["components"][next(iter(NUGET))]["revision"] = "0" * 40
                    files["components.json"] = json.dumps(edited).encode()
                if change == "lost-notice":
                    del files["licenses/DotNumerics.txt"]
                if change in files:
                    files[change] = b"changed"  # regenerate internal hashes as well
                checks = "".join(f"{sha(data)}  {name}\n" for name, data in files.items())
                if change == "extra":
                    files["other.dll"] = b"unexpected"
                if change == "tamper":
                    files["components.json"] = b"changed"
                with zipfile.ZipFile(self.path, "w") as archive:
                    for name, payload in files.items():
                        archive.writestr("dwsim/" + name, payload)
                    archive.writestr("dwsim/SHA256SUMS", checks)
                with self.subTest(change=change):
                    if change == "none":
                        verify_archive(self.path, "win-x64")
                        with self.assertRaisesRegex(ValueError, "Incorrect archive target"):
                            verify_archive(self.path, "osx-x64")
                    else:
                        with self.assertRaises(ValueError):
                            verify_archive(self.path, "win-x64")


class HostNoticeTests(unittest.TestCase):
    def test_paho_edl_collected_and_changed_sources_rejected(self):
        audit = runpy.run_path(str(HERE / "audit-host.py"))
        host = runpy.run_path(str(HERE / "supplement-notices.py"))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "edl-v10").write_text("EDL")
            self.assertEqual(audit["notices"](root, root / "copy"), ["edl-v10"])
            self.assertEqual((root / "copy/edl-v10").read_text(), "EDL")
            module, version = host["PAHO"].split("@")
            path = root / "cache/download" / module / "@v" / (version + ".zip")
            path.parent.mkdir(parents=True)
            with zipfile.ZipFile(path, "w") as z:
                z.writestr(host["PAHO"] + "/LICENSE", b"changed")
            inventory = {"cargo": {}, "go": {"naut": {"dependencies": {host["PAHO"]: []}}}}
            with self.assertRaisesRegex(ValueError, "Go checksum database"):
                host["collect_sources"](root, inventory, {}, root, root)
            key = "async-opcua-0.19.0"
            inventory["cargo"][key] = {"license": "MPL-2.0"}
            (root / (key + ".crate")).write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "Review MPL source"):
                host["collect_sources"](root, inventory, {key: "0" * 64}, root, root)


if __name__ == "__main__":
    unittest.main()
