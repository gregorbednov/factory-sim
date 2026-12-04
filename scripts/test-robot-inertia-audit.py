"""Regressions for the exact physical-admissibility checks on URDF tensors."""
from contextlib import redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile
from xml.etree.ElementTree import Element, fromstring

module = runpy.run_path(str(Path(__file__).with_name("audit-robot-inertias.py")))
issues = module["tensor_issues"]


def tensor(xx, yy, zz, xy="0", xz="0", yz="0"):
    return Element("inertia", dict(ixx=xx, iyy=yy, izz=zz, ixy=xy, ixz=xz, iyz=yz))


class InertiaAudit(unittest.TestCase):
    def test_scale_and_planar_limit(self):
        self.assertEqual(issues(tensor("0.02", "0.15", "0.17")), [])
        for scale in ("1e-150", "1e150"):
            self.assertEqual(issues(tensor(scale, scale, scale)), [])
        self.assertIn("principal moments violate triangle inequality",
                      issues(tensor("0.02", "0.15", "0.17000000000000001")))

    def test_off_diagonal_terms(self):
        # Rotation of diag(1, 2, 3) through 45 degrees about z.
        self.assertEqual(issues(tensor("1.5", "1.5", "3", "-0.5")), [])
        self.assertIn("principal moments violate triangle inequality",
                      issues(tensor("1", "1", "1", "0.75")))
        self.assertIn("inertia tensor is not positive definite",
                      issues(tensor("1", "1", "1", "1.1")))

    def test_missing_malformed_and_unrepresentable(self):
        self.assertEqual(issues(None), ["missing inertia tensor"])
        node = tensor("1", "1", "1")
        del node.attrib["ixz"]
        self.assertEqual(issues(node), ["missing inertia components: ixz"])
        for value, diagnostic in [("bad", "nonnumeric inertia tensor"),
                                  ("nan", "nonfinite inertia tensor"),
                                  ("1e-400", "inertia component outside floating-point range")]:
            self.assertEqual(issues(tensor(value, "1", "1")), [diagnostic])


class LinkMassAudit(unittest.TestCase):
    def test_only_identifiable_links_contribute_mass(self):
        xml = "<robot>" + "".join(f'<link name="{name}"><inertial><mass value="{mass}"/></inertial></link>'
                                  for name, mass in [("base", 2), ("tip", 1), ("tip", 3), (" ", 4)]) + "</robot>"
        report = module["audit"](xml)
        self.assertEqual(report["links_with_mass"], 1)
        self.assertEqual(report["reported_mass_sum_kg"], 2)
        self.assertCountEqual(report["source_mass_kg"].values(), [["2"], ["1"], ["3"], ["4"]])

    def test_ambiguous_masses_do_not_contribute_to_total(self):
        inertia = '<inertia ixx="1" ixy="0" ixz="0" iyy="1" iyz="0" izz="1"/>'
        def group(fields):
            return f'<inertial>{fields}{inertia}</inertial>'
        base = '<link name="base">' + group('<mass value="2"/>') + '</link>'
        m1, m2 = '<mass value="1.00"/>', '<mass value="3"/>'
        for bad, message in ((group(m1 + m2), "multiple inertial mass elements"),
                             (group(m1) + group(m2), "multiple inertial elements")):
            report = module["audit"](f'<robot>{base}<link name="tip">{bad}</link></robot>')
            self.assertEqual(report["source_mass_kg"]["tip"], ["1.00", "3"])
            self.assertIn(message, report["link_issues"]["tip"])
            self.assertEqual(report["links_with_mass"], 1)
            self.assertEqual(report["reported_mass_sum_kg"], 2)
        report = module["audit"]('<robot><link name="tip">' + group(m1 + inertia) + '</link></robot>')
        self.assertIn("multiple inertial inertia elements", report["link_issues"]["tip"])
        self.assertEqual(report["reported_mass_sum_kg"], 1)


class JointAudit(unittest.TestCase):
    def check_joint(self, kind, extra=""):
        xml = f'<joint {kind}><parent link="a"/><child link="b"/>{extra}</joint>'
        return module["joint_issues"](fromstring(xml), {"a", "b"})

    def test_types_and_endpoints(self):
        for kind in ("fixed", "floating", "planar"):
            self.assertEqual(self.check_joint(f'type="{kind}"'), [])
        self.assertIn("missing joint type", self.check_joint(""))
        self.assertIn("unknown joint type: rotation", self.check_joint('type="rotation"'))
        self.assertIn("invalid or non-unit axis", self.check_joint('type="planar"', '<axis xyz="0 0 0"/>'))
        self.assertIn("multiple child elements", self.check_joint('type="fixed"', '<child link="b"/>'))

    def test_axis_and_limits(self):
        limits = '<limit lower="-1" upper="2" velocity="3" effort="4"/>'
        axis = '<axis xyz="0 -1 0"/>'
        for kind in ("revolute", "prismatic"):
            self.assertEqual(self.check_joint(f'type="{kind}"', axis + limits), [])
            for field, new, message in (('lower="-1"', 'lower="3"', "lower limit exceeds upper limit"),
                                        ('upper="2"', '', "missing or invalid upper limit"),
                                        ('velocity="3"', 'velocity="0"', "nonpositive velocity limit"),
                                        ('effort="4"', 'effort="inf"', "missing or invalid effort limit")):
                self.assertIn(message, self.check_joint(f'type="{kind}"', axis+limits.replace(field, new)))
        for key, first, second in (("axis", axis, '<axis xyz="1 0 0"/>'),
                                    ("limit", limits, limits.replace('effort="4"', 'effort="0"')),
                                    ("origin", '<origin/>', '<origin xyz="0 1 0"/>'),
                                    ("dynamics", '<dynamics damping="0"/>', '<dynamics damping="-1"/>')):
            self.assertIn(f"multiple {key} elements", self.check_joint('type="revolute"', first+second))

    def test_source_axis_defaults_and_limits(self):
        xml = ('<robot><link name="a"/><link name="b"/><joint name="r" type="continuous">'
               '<parent link="a"/><child link="b"/><limit effort="0" velocity="3.00"/>{}</joint></robot>')
        for source, value, defaulted in (("", None, True), ('<axis/>', None, False),
                                          ('<axis xyz="1 0 0"/>', "1 0 0", False)):
            audit = module["audit"](xml.format(source))
            result = audit["source_joint_axes_and_limits"]["r"]
            self.assertEqual(result, dict(type="continuous", axis_xyz=value, axis_defaulted=defaulted,
                             limits=dict(lower=None, upper=None, velocity="3.00", effort="0")))
            self.assertEqual("invalid or non-unit axis" in audit["joint_issues"]["r"], source == "<axis/>")

    def test_passive_dynamics(self):
        limit = '<limit effort="10" velocity="1"/>'
        for data in ('', '<dynamics damping="0" friction="0.2"/>'):
            self.assertEqual(self.check_joint('type="continuous"', limit + data), [])
        for field in ("damping", "friction"):
            for invalid in ("-0.1", "inf", "nan", "bad"):
                self.assertIn(f"invalid passive {field}", self.check_joint(
                    'type="continuous"', limit + f'<dynamics {field}="{invalid}"/>'))


class TreeAudit(unittest.TestCase):
    def inspect(self, names, edges):
        links = "".join(f'<link name="{name}"/>' for name in names)
        joints = "".join(f'<joint name="{name}" type="fixed"><parent link="{a}"/>'
                         f'<child link="{b}"/></joint>' for name, a, b in edges)
        return module["audit"](f"<robot>{links}{joints}</robot>")["kinematic_tree"]

    def test_valid_branch_with_fixed_frames(self):
        result = self.inspect(["base", "left", "right"],
                              [("left", "base", "left"), ("other", "base", "right")])
        self.assertEqual(result["issues"], [])
        self.assertEqual(result["root_links"], ["base"])

    def test_disconnected_cycle_with_one_root(self):
        result = self.inspect("abc", [("x", "b", "c"), ("y", "c", "b")])
        self.assertEqual(result["root_links"], ["a"])
        self.assertEqual(result["components"], [["a"], ["b", "c"]])
        self.assertTrue(any(issue.startswith("cycle:") for issue in result["issues"]))

    def test_invalid_names_and_endpoints(self):
        result = self.inspect(["a", "a", "b", ""],
                              [("x", "a", "b"), ("x", "a", "b"), ("", "b", "unknown")])
        diagnostics = " ".join(result["issues"])
        for message in ("link[1] a: duplicate", "joint[1] x: duplicate", "missing name",
                        "multiple incoming joints", "unknown endpoint"):
            self.assertIn(message, diagnostics)

    def test_self_loop_and_extra_root(self):
        self.assertTrue(any(issue.startswith("cycle:") for issue in
                            self.inspect(["a"], [("x", "a", "a")])["issues"]))
        self.assertIn("expected one root link, found 2", self.inspect("ab", [])["issues"])


class CatalogIntegrity(unittest.TestCase):
    def test_ambiguous_mass_withholds_manufacturer_comparison(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            industrial = root / "equipment/industrial"
            industrial.mkdir(parents=True)
            package = industrial / "arm.factory"
            xml = ('<robot><link name="base"><inertial><mass value="2"/></inertial></link>'
                   '<link name="tip"><inertial><mass value="1"/><mass value="3"/></inertial></link></robot>')
            with ZipFile(package, "w") as archive:
                archive.writestr("content.json", json.dumps(dict(original=xml)))
            entry = dict(id="arm", version="1", asset="industrial/arm.factory", kind="model",
                         archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest())
            (industrial / "catalog.json").write_text(json.dumps([entry]))
            (industrial / "nominal-masses.json").write_text('{"arm":{"mass_kg":4}}')
            main = module["main"]
            with patch.dict(main.__globals__, ROOT=root), patch("sys.argv", ["audit"]), redirect_stdout(io.StringIO()) as out:
                main()
            report = json.loads(out.getvalue())["arm@1"]
            self.assertEqual(report["reported_mass_sum_kg"], 2)
            self.assertIsNone(report["mass_difference_kg"])

    def test_hash_mismatch_and_duplicate_release_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            industrial = root / "equipment" / "industrial"
            industrial.mkdir(parents=True)
            package = industrial / "arm.factory"
            with ZipFile(package, "w") as archive:
                archive.writestr("content.json", json.dumps({"original": '<robot><link name="base"/></robot>'}))
            entry = dict(id="arm", version="1.0.0", asset="industrial/arm.factory", kind="model",
                         archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest())
            (industrial / "nominal-masses.json").write_text("{}")
            main = module["main"]
            with patch.dict(main.__globals__, ROOT=root), patch("sys.argv", ["audit"]):
                for entries, diagnostic in [([dict(entry, archive_sha256="0"*64)], "archive SHA-256"),
                                            ([entry, entry], "duplicate catalog release")]:
                    (industrial / "catalog.json").write_text(json.dumps(entries))
                    with self.assertRaisesRegex(ValueError, diagnostic):
                        main()


if __name__ == "__main__":
    unittest.main()
