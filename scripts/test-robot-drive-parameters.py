"""Check GP7 evidence and portable user-supplied drive data through the CLI."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from xml.etree import ElementTree
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def check(binary, work):
    def parameters(package):
        return json.loads(subprocess.check_output([binary, "model", "parameters", package]))

    # Compare CLI output with the archived source, including releases kept for local import.
    catalog = json.loads((ROOT / "equipment/industrial/catalog.json").read_text())
    for entry in catalog:
        directory = "examples" if entry["kind"] == "robot_cell" else "equipment"
        package = ROOT / directory / entry["asset"]
        with ZipFile(package) as archive:
            content = json.loads(archive.read("content.json"))
        model = content.get("model", content)
        field = "expanded_urdf" if model.get("expanded_urdf") is not None else "original"
        robot = ElementTree.fromstring(model[field])
        report = parameters(package)
        assert report["source_documents"] == dict(
            source_name=model["source_name"], original_sha256=hashlib.sha256(model["original"].encode()).hexdigest(),
            urdf_field=field, urdf_sha256=hashlib.sha256(model[field].encode()).hexdigest())
        identity = json.loads(base64.b64decode(model["resources"]["factory-equipment.json"]))
        assert report["equipment"] == identity and identity["revision"].strip()
        for joint in robot.findall("joint"):
            if joint.get("type") not in ("revolute", "continuous", "prismatic"):
                continue
            name = joint.attrib["name"]
            row = report["joints"][name]
            dynamics = joint.find("dynamics")
            linear = joint.get("type") == "prismatic"
            for attr, field, unit in [("friction", "urdf_friction", "N" if linear else "N m"),
                                      ("damping", "viscous_damping", "N s/m" if linear else "N m s/rad")]:
                raw = dynamics.get(attr) if dynamics is not None else None
                expected = dict(value=None if raw is None else float(raw), unit=unit,
                                origin="Unknown" if raw is None else entry["joint_parameter_origin"],
                                source=None if raw is None else entry["passport"]["source"], uncertainty=None)
                assert row[field] == expected, (package.name, name, field, row[field], expected)

    # A URDF effort limit is a model declaration. Even an official model limit
    # does not supply either of the physical output ratings.
    for archive, origin, zero in [
        ("industrial/abb-irb120-3-58-1.0.0.equipment.factory", "ThirdPartyModel", True),
        ("experimental/fanuc-lrmate200id-2.0.0.equipment.factory", "ManufacturerModel", False),
    ]:
        arm = parameters(ROOT / "equipment" / archive)
        axes = [row for row in arm["joints"].values() if "drive" in row]
        assert len(axes) == 6
        for row in axes:
            limit = row["effort_limit"]
            assert limit["origin"] == origin
            expected_limit = limit["value"] == 0 if zero else limit["value"] > 0
            assert expected_limit, (archive, limit)
            for name in ("continuous_output_effort", "peak_output_effort"):
                rating = row["drive"][name]
                assert rating["value"] is None and rating["origin"] == "Unknown"
                assert rating["unit"] == "N m"

    gp7 = parameters(ROOT / "equipment/industrial/yaskawa-motoman-gp7-1.0.0.equipment.factory")
    assert "GP7 studied" in gp7["drive_parameter_sources"]["ladisk-2024"]["applicability"]
    expected = [[54000, 78000, 98000], [31000, 50000, 57000], [16000, 25000, 29000],
                [13000, 18000, 23000], [8400, 9400, 13000], [3400, 4700, 5700]]
    modal_fit = [68000, 77000, 50000, 18000, 9400, 4700]
    for name, values, fitted in zip(["joint_1_s", "joint_2_l", "joint_3_u", "joint_4_r", "joint_5_b", "joint_6_t"],
                            expected, modal_fit, strict=True):
        drive = gp7["joints"][name]["drive"]
        fit = drive["stiffness"]
        assert (fit["value"], fit["unit"], fit["origin"]) == (fitted, "N m/rad", "ExperimentalIdentification")
        assert "six-degree-of-freedom" in gp7["drive_parameter_sources"][fit["source"]]["applicability"]
        for region, value in enumerate(values, 1):
            record = drive[f"torsional_stiffness_K{region}"]
            assert record["value"] == value and record["unit"] == "N m/rad"
            assert record["source"] in gp7["drive_parameter_sources"]
            assert record["checks"][0]["reference"].startswith("https://www.harmonicdrive.net/products/")
        axis_index = int(name.split("_")[1]) - 1
        for k, expected_t in enumerate([(29, 108), (14, 48), (7, 25), (None, None),
                                        (None, None), (None, None)][axis_index], 1):
            breakpoint = drive[f"torsional_breakpoint_T{k}"]
            assert breakpoint["unit"] == "N m" and breakpoint["value"] == expected_t
            if expected_t is not None:
                assert breakpoint["origin"] == "ManufacturerSpecification"
        assert drive["brake_holding_effort"]["value"] is None

    # Older archives could preserve the first of conflicting physical declarations in reports.
    source_model = work / "declarations.urdf"
    good = work / "declarations.factory"
    mass = '<mass value="1"/>'
    bounds = '<limit lower="-1" upper="1" velocity="1" effort="1"/>'
    source_xml = (f'<robot name="fixture"><link name="base"><inertial>{mass}'
                  '<inertia ixx="1" ixy="0" ixz="0" iyy="1" iyz="0" izz="1"/></inertial></link>'
                  '<link name="tip"/><joint name="joint" type="revolute"><parent link="base"/>'
                  f'<child link="tip"/>{bounds}</joint></robot>')
    source_model.write_text(source_xml)
    prefix = [binary, "model", "import", source_model]
    subprocess.run([*prefix, "--kinematics-only", "--output", good], check=True, stdout=subprocess.DEVNULL)
    with ZipFile(good) as archive:
        manifest = archive.read("manifest.json")
        content = json.loads(archive.read("content.json"))
    for bad_xml, message in [
        (source_xml.replace(mass, mass+'<mass value="3"/>'), "link base: multiple mass"),
        (source_xml.replace(bounds, bounds+bounds.replace('effort="1"', 'effort="0"')), "joint joint: multiple limit"),
        (source_xml.replace('name="tip"', 'name="base"'), "duplicate link name: base"),
        (source_xml.replace('</robot>', '<joint name="joint" type="fixed"/></robot>'), "duplicate joint name: joint"),
        (source_xml.replace('name="tip"', 'name=" "'), "missing link name"),
        (source_xml.replace('name="joint"', ''), "missing joint name"),
    ]:
        source_model.write_text(bad_xml)
        invalid = work / "ambiguous.factory"
        for mode in ([], ["--kinematics-only"]):
            result = subprocess.run([*prefix, *mode, "--output", invalid], text=True, capture_output=True)
            assert result.returncode and message in result.stderr and not invalid.exists(), result.stderr
        legacy = work / "legacy.factory"
        with ZipFile(legacy, "w") as archive:
            archive.writestr("manifest.json", manifest)
            archive.writestr("content.json", json.dumps(dict(content, original=bad_xml, kinematic_urdf=bad_xml)))
        result = subprocess.run([binary, "model", "parameters", legacy], text=True, capture_output=True)
        assert result.returncode and message in result.stderr and not result.stdout, result.stderr

    # Links and joints have distinct name spaces in URDF.
    source_model.write_text(source_xml.replace('name="joint"', 'name="tip"'))
    shared = work / "shared-name.factory"
    subprocess.run([*prefix, "--kinematics-only", "--output", shared], check=True, stdout=subprocess.DEVNULL)
    shared_report = parameters(shared)
    assert "tip" in shared_report["links"] and "tip" in shared_report["joints"]

    model = work / "slide.urdf"
    model.write_text('<robot name="fixture"><link name="base"/><link name="carriage"/>'
                     '<joint name="slide" type="prismatic"><parent link="base"/><child link="carriage"/>'
                     '<dynamics damping="0.25" friction="0"/>'
                     '<limit lower="0" upper=".5" velocity="1" effort="2"/></joint></robot>')
    file = work / "factory-drive-parameters.json"
    package = work / "slide.factory"
    command = [binary, "model", "import", model, "--kinematics-only", "--output", package]
    source = dict(origin="Assumed", reference="synthetic test fixture", revision="1", method="defined for this test")
    profile = dict(schema_version=1, sources={"fixture": source},
                   joints={"slide": {"backlash": dict(value=0, source="fixture", uncertainty=.0001)}})
    profile["joints"]["slide"]["continuous_output_effort"] = dict(value=1.5, unit="N", source="fixture")
    profile["joints"]["slide"]["peak_output_effort"] = dict(value=3, source="fixture")
    file.write_text(json.dumps(profile))
    subprocess.run(command, check=True, stdout=subprocess.DEVNULL)
    file.unlink()
    report = parameters(package)
    slide = report["joints"]["slide"]
    assert (slide["viscous_damping"]["value"], slide["viscous_damping"]["unit"]) == (.25, "N s/m")
    assert (slide["urdf_friction"]["value"], slide["urdf_friction"]["unit"]) == (0, "N")
    drive = slide["drive"]
    assert report["joints"]["slide"]["effort_limit"]["value"] == 2
    for name, expected_force in [("continuous_output_effort", 1.5), ("peak_output_effort", 3.)]:
        assert drive[name]["value"] == expected_force and drive[name]["unit"] == "N"
        assert drive[name]["source"] == "fixture" and drive[name]["origin"] == "Assumed"
    assert drive["backlash"] == dict(value=0, source="fixture", unit="m", origin="Assumed", uncertainty=.0001)
    assert drive["static_friction"]["value"] is None and drive["static_friction"]["unit"] == "N"
    assert report["drive_parameter_sources"]["fixture"] == source
    source["applicability"] = "Only the synthetic prismatic fixture"
    verification = dict(method="Compare exported value to the fixture definition",
                        reference="slide fixture revision 1", result="Signed clearance is zero metres")
    profile["joints"]["slide"]["backlash"]["checks"] = [verification]
    file.write_text(json.dumps(profile))
    checked = work / "checked.factory"
    subprocess.run([*command[:-1], checked], check=True, stdout=subprocess.DEVNULL)
    file.unlink()
    checked_report = parameters(checked)
    assert checked_report["drive_parameter_sources"]["fixture"] == source
    assert checked_report["joints"]["slide"]["drive"]["backlash"]["checks"] == [verification]
    for joints, message in [
        ({"slide": {"backlash": dict(value=0, source="fixture", checks=[dict(verification, result=" ")])}},
         "incomplete check for slide.backlash"),
        ({"slide": {"continuous_output_effort": dict(value=1.5, unit="N m", source="fixture")}},
         "invalid unit for slide.continuous_output_effort: expected N, got N m"),
        ({"slide": {"backlash": dict(value=5, unit="mm", source="fixture")}},
         "invalid unit for slide.backlash: expected m, got mm"),
        ({"typo": {}}, "absent or unsupported joint"),
        ({"slide": {"backlash": dict(value=-1, source="fixture")}}, "invalid slide.backlash"),
        ({"slide": {"gear_ratio": dict(value=0, source="fixture")}}, "invalid slide.gear_ratio"),
        ({"slide": {"peak_output_effort": dict(value=-1, source="fixture")}}, "invalid slide.peak_output_effort"),
        ({"slide": {"backlash": dict(value=1, source="absent")}}, "unknown source"),
        ({"slide": {"torsional_stiffness_K1": dict(value=1, source="fixture")}}, "unknown drive parameter"),
    ]:
        file.write_text(json.dumps(dict(profile, joints=joints)))
        result = subprocess.run([*command[:-1], work / "invalid.factory"], text=True, capture_output=True)
        assert result.returncode and message in result.stderr and not (work / "invalid.factory").exists(), result.stderr

    model.write_text(model.read_text().replace('type="prismatic"', 'type="revolute"'))
    file.write_text(json.dumps(profile))
    result = subprocess.run([*command[:-1], work / "invalid.factory"], text=True, capture_output=True)
    assert result.returncode and "expected N m, got N" in result.stderr and not (work / "invalid.factory").exists()
    for t1, t2, diagnostic in [(0, 10, "invalid slide.torsional_breakpoint_T1"),
                               (10, 5, "unordered torsional breakpoints"),
                               (10, 10, "unordered torsional breakpoints")]:
        records = {f"torsional_breakpoint_T{i}": dict(value=t, source="fixture")
                   for i, t in enumerate((t1, t2), 1)}
        file.write_text(json.dumps(dict(profile, joints={"slide": records})))
        invalid = work / "invalid.factory"
        result = subprocess.run([*command[:-1], invalid], text=True, capture_output=True)
        assert result.returncode and diagnostic in result.stderr and not invalid.exists(), result.stderr


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        check(args.binary.resolve(), Path(tmp))
    print("GP7 evidence and portable drive parameter checks passed")
