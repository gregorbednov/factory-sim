"""Regression checks for release archive integrity, CPU selection and native isolation."""
import hashlib
import json
from pathlib import Path
import struct
import tempfile
import unittest
import zipfile

from package import verify_archive, verify_native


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

    def test_wrong_target_unlisted_and_changed_file(self):
        payload = json.dumps({"rid": "win-x64"}).encode()
        for change in ("none", "tamper", "extra"):
            with zipfile.ZipFile(self.path, "w") as archive:
                archive.writestr("dwsim/components.json", payload if change != "tamper" else b"changed")
                archive.writestr("dwsim/SHA256SUMS", hashlib.sha256(payload).hexdigest() + "  components.json\n")
                if change == "extra":
                    archive.writestr("dwsim/other.dll", b"unexpected")
            if change == "none":
                verify_archive(self.path, "win-x64")
                with self.assertRaises(ValueError):
                    verify_archive(self.path, "osx-x64")
            else:
                with self.assertRaises(ValueError):
                    verify_archive(self.path, "win-x64")


if __name__ == "__main__":
    unittest.main()
