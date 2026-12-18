"""Regression checks for release archive integrity, CPU selection and native isolation."""
import hashlib
import json
from pathlib import Path
import struct
import tempfile
import unittest
import zipfile
from unittest.mock import patch

from package import COOLPROP, HERE, check_coolprop, check_profile, is_notice, verify_archive, verify_native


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
        pe[68:70] = b"\x4c\x01"
        self.path.write_bytes(pe)
        with self.assertRaises(ValueError):
            verify_native(self.path, "win-x64")

    def test_excluded_references_and_archives(self):
        for name in ("AutomaticGraphLayout", "Microsoft.Research.Oslo", "CapeOpen",
                     "Interop.CAPEOPEN110", "EPPlus", "Avalonia.Controls",
                     "DWSIM.MathOps.RandomOps", "DWSIM.MathOps.SwarmOps"):
            with self.subTest(name=name):
                with self.assertRaises(ValueError):
                    check_profile("runtimes/win-x64/" + name.upper() + ".DLL")
                report = {"rid": "win-x64", "profile": "factory-headless-v1", "requiresReview": {},
                          "components": {name + "/1.0": {"type": "package", "files": []}}}
                payload = json.dumps(report).encode()
                with zipfile.ZipFile(self.path, "w") as archive:
                    archive.writestr("dwsim/components.json", payload)
                    archive.writestr("dwsim/SHA256SUMS",
                                     hashlib.sha256(payload).hexdigest() + "  components.json\n")
                with self.assertRaisesRegex(ValueError, "Excluded dependency"):
                    verify_archive(self.path, "win-x64")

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
        record = {"type": "native", "files": ["CoolProp.dll"], "sha256": sha(native),
                  "revision": COOLPROP["revision"]}
        report = {"rid": "win-x64", "profile": "factory-headless-v1",
                  "revision": (HERE / "REVISION").read_text().strip(),
                  "requiresReview": {}, "components": {"CoolProp": record}}
        base = {"components.json": json.dumps(report).encode(), "CoolProp.dll": native,
                "licenses/DWSIM-GPL-3.0.txt": b"license"}
        for name in ("REVISION", "FACTORY-SIM.txt", "coolprop.json", "worker_profile.py"):
            base[name] = (HERE / name).read_bytes()
        for name in ("CoolProp.txt", "CoolProp-dependencies.txt", "SOURCES"):
            base["licenses/" + name] = (HERE / "notices" / name).read_bytes()
        with patch("package.GPL_SHA256", sha(b"license")), patch.dict(
                COOLPROP["binaries"]["win-x64"], sha256=sha(native)):
            for change in ("none", "tamper", "extra", "CoolProp.dll", "licenses/DWSIM-GPL-3.0.txt",
                           "licenses/CoolProp-dependencies.txt", "FACTORY-SIM.txt"):
                files = dict(base)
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


if __name__ == "__main__":
    unittest.main()
