"""Compare nominal 200iD axis separations with Ye et al., Sensors 2024, Tables 4 and 7."""
import hashlib
import json
from pathlib import Path
import xml.etree.ElementTree as ET
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory"


def check():
    with ZipFile(PACKAGE) as archive:
        document = json.loads(archive.read("content.json"))
    document = document.get("model", document)
    xml = document.get("expanded_urdf") or document["original"]
    model = pin.buildModelFromXML(xml)
    data = model.createData()
    axes = {j.get("name"): np.fromstring(j.find("axis").get("xyz"), sep=" ")
            for j in ET.fromstring(xml).findall("joint") if j.get("type") == "revolute"}
    names = list(model.names)[1:]
    assert names == ["J1", "J2", "J3", "J4", "J5", "J6"]
    distances = []
    for q in (np.zeros(6), np.array([.1, -.3, .25, -.2, .15, .4])):
        pin.forwardKinematics(model, data, q)
        values = []
        for first, second in zip(names, names[1:]):
            p, r = (data.oMi[model.getJointId(n)] for n in (first, second))
            axis = p.rotation @ axes[first]
            normal = np.cross(axis, r.rotation @ axes[second])
            delta = r.translation - p.translation
            if np.linalg.norm(normal) < 1e-12:
                distance = np.linalg.norm(np.cross(delta, axis))
            else:
                distance = abs(delta @ normal) / np.linalg.norm(normal)
            values.append(float(distance * 1000))
        distances.append(values)
    np.testing.assert_allclose(*distances, atol=1e-10, rtol=0)
    # MDH a is signed; its magnitude can be compared to the unsigned separation.
    rotary_sensor = [49.780, 330.341, 34.969, -.0286, -.0766]
    tracker = [50.202, 330.049, 35.343, -.232, .125]
    pairs = []
    for i, (nominal, sensor, laser) in enumerate(zip(distances[0], rotary_sensor, tracker, strict=True)):
        pairs.append(dict(axes=names[i:i+2], nominal_separation_mm=nominal,
                          rotary_sensor_mdh_a_mm=sensor, tracker_mdh_a_mm=laser,
                          rotary_sensor_magnitude_minus_nominal_mm=abs(sensor)-nominal,
                          tracker_magnitude_minus_nominal_mm=abs(laser)-nominal,
                          difference_between_magnitudes_mm=abs(abs(sensor)-abs(laser))))
    return dict(package=str(PACKAGE.relative_to(ROOT)), sha256=hashlib.sha256(PACKAGE.read_bytes()).hexdigest(),
                source="https://doi.org/10.3390/s24082559", rotary_sensor_table=4, tracker_table=7,
                pinocchio=pin.__version__, pairs=pairs)


if __name__ == "__main__":
    print(json.dumps(check(), indent=2, allow_nan=False))
