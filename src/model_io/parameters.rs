//! Report source inertial parameters before SDF fixed-link reduction.
use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn numbers(text: &str, count: usize) -> Result<Vec<f64>> {
    let values: Vec<f64> = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    ensure!(
        values.len() == count && values.iter().all(|v| v.is_finite()),
        "invalid numeric parameter {text}"
    );
    Ok(values)
}

fn link_geometry(
    link: Node<'_, '_>,
    role: &str,
    portable_link: Option<Node<'_, '_>>,
    doc: &ModelDocument,
    digests: &mut BTreeMap<String, String>,
) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    let portable_nodes: Vec<_> = portable_link
        .into_iter()
        .flat_map(|n| n.children())
        .filter(|n| n.has_tag_name(role))
        .collect();
    for (index, item) in link.children().filter(|n| n.has_tag_name(role)).enumerate() {
        let origin = item.children().find(|n| n.has_tag_name("origin"));
        let geometry = item
            .children()
            .find(|n| n.has_tag_name("geometry"))
            .context("missing URDF geometry")?;
        let shape = geometry
            .first_element_child()
            .context("empty URDF geometry")?;
        let kind = shape.tag_name().name();
        let mut entry = json!({
            "name":item.attribute("name"), "shape":kind,
            "xyz_m":numbers(origin.and_then(|n| n.attribute("xyz")).unwrap_or("0 0 0"), 3)?,
            "rpy_rad":numbers(origin.and_then(|n| n.attribute("rpy")).unwrap_or("0 0 0"), 3)?,
        });
        match kind {
            "mesh" => {
                let uri = shape
                    .attribute("filename")
                    .context("mesh without filename")?;
                let portable = portable_nodes
                    .get(index)
                    .and_then(|n| n.descendants().find(|s| s.has_tag_name("mesh")))
                    .and_then(|s| s.attribute("filename"));
                let qualified = uri.strip_prefix("package://");
                let relative = qualified
                    .and_then(|s| s.split_once('/'))
                    .map(|(_, path)| path);
                let mesh = [portable, Some(uri), qualified, relative]
                    .into_iter()
                    .flatten()
                    .find_map(|key| doc.resources.get_key_value(key));
                entry["uri"] = json!(uri);
                entry["scale"] = json!(numbers(shape.attribute("scale").unwrap_or("1 1 1"), 3)?);
                if let Some((path, encoded)) = mesh.filter(|_| !doc.missing.contains(uri)) {
                    if !digests.contains_key(path) {
                        let digest = format!("{:x}", Sha256::digest(STANDARD.decode(encoded)?));
                        digests.insert(path.clone(), digest);
                    }
                    entry["resource"] = json!({"path":path, "sha256":digests[path]});
                } else {
                    entry["resource"] = Value::Null;
                }
            }
            "box" => {
                entry["size_m"] = json!(numbers(
                    shape.attribute("size").context("missing box size")?,
                    3
                )?)
            }
            "sphere" | "cylinder" | "capsule" => {
                entry["radius_m"] =
                    json!(numbers(shape.attribute("radius").context("missing radius")?, 1)?[0]);
                if kind != "sphere" {
                    entry["length_m"] =
                        json!(numbers(shape.attribute("length").context("missing length")?, 1)?[0]);
                }
            }
            _ => entry["source_xml"] = json!(&shape.document().input_text()[shape.range()]),
        }
        result.push(entry);
    }
    Ok(result)
}

pub(super) fn validate_declarations(robot: &Document<'_>) -> Result<()> {
    let mut names = BTreeSet::new();
    for node in robot.root_element().children().filter(Node::is_element) {
        let tag = node.tag_name().name();
        if !matches!(tag, "link" | "joint") {
            continue;
        }
        let name = node.attribute("name").unwrap_or_default();
        ensure!(!name.trim().is_empty(), "missing {tag} name");
        ensure!(names.insert((tag, name)), "duplicate {tag} name: {name}");
        let check = |parent: Node<'_, '_>, fields: &[&str]| -> Result<()> {
            for field in fields {
                ensure!(parent.children().filter(|child| child.has_tag_name(*field)).nth(1).is_none(),
                        "{tag} {name}: multiple {field} elements in {}", parent.tag_name().name());
            }
            Ok(())
        };
        match tag {
            "link" => {
                check(node, &["inertial"])?;
                if let Some(inertial) = node.children().find(|child| child.has_tag_name("inertial")) {
                    check(inertial, &["mass", "origin", "inertia"])?;
                }
            }
            "joint" => check(node, &["parent", "child", "origin", "axis", "limit", "dynamics"])?,
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn report(doc: &ModelDocument) -> Result<Value> {
    let hash = doc.fingerprint()?;
    let (profile, joint_source) = project::equipment_repository::parameter_sources(&hash)?;
    let (xml, urdf_field) = if let Some(expanded) = &doc.expanded_urdf {
        (expanded.as_str(), "expanded_urdf")
    } else {
        ensure!(doc.source_name.ends_with(".urdf"), "link parameters require a source URDF or expanded Xacro");
        (doc.original.as_str(), "original")
    };
    let source_documents = json!({
        "source_name": doc.source_name,
        "original_sha256": format!("{:x}", Sha256::digest(doc.original.as_bytes())),
        "urdf_field": urdf_field,
        "urdf_sha256": format!("{:x}", Sha256::digest(xml.as_bytes())),
    });
    let robot = Document::parse(xml)?;
    validate_declarations(&robot)?;
    let portable = doc
        .kinematic_urdf
        .as_deref()
        .map(Document::parse)
        .transpose()?;
    let portable_links: BTreeMap<_, _> = portable
        .iter()
        .flat_map(|d| d.root_element().children())
        .filter(|n| n.has_tag_name("link"))
        .filter_map(|n| Some((n.attribute("name")?, n)))
        .collect();
    let identity = doc.identity()?;
    let mut links = BTreeMap::new();
    let mut digests = BTreeMap::new();
    for link in robot
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("link"))
    {
        let name = link.attribute("name").context("unnamed link")?;
        let inertial = link.children().find(|n| n.has_tag_name("inertial"));
        let child =
            |tag: &str| inertial.and_then(|node| node.children().find(|n| n.has_tag_name(tag)));
        let field = |key: &str, value: Value, unit: &str| {
            let source = profile.as_ref().filter(|_| !value.is_null());
            let special = source.and_then(|p| p.overrides.get(name)?.get(key));
            let origin = special
                .map(|m| m.origin.as_str())
                .or_else(|| source.map(|p| p.origin.as_str()));
            let method = special
                .map(|m| m.method.as_str())
                .or_else(|| source.map(|p| p.method.as_str()));
            json!({"value":value, "unit":unit, "origin":origin.unwrap_or("Unknown"), "method":method,
                   "source":source.map(|p| &p.source), "uncertainty":null})
        };
        let mass = child("mass")
            .and_then(|m| m.attribute("value"))
            .map(|v| numbers(v, 1))
            .transpose()?
            .map(|v| v[0]);
        let origin = child("origin");
        // An omitted URDF inertial origin denotes an identity pose when the inertial exists.
        let coordinate = |key: &str| {
            inertial
                .map(|_| numbers(origin.and_then(|o| o.attribute(key)).unwrap_or("0 0 0"), 3))
                .transpose()
        };
        let tensor = child("inertia")
            .map(|node| -> Result<_> {
                let mut entries = BTreeMap::new();
                for key in ["ixx", "ixy", "ixz", "iyy", "iyz", "izz"] {
                    let value = node
                        .attribute(key)
                        .map(|v| numbers(v, 1))
                        .transpose()?
                        .map(|v| v[0]);
                    entries.insert(key, value);
                }
                Ok(entries)
            })
            .transpose()?;
        links.insert(
            name,
            json!({
                "visual":link_geometry(link, "visual", portable_links.get(name).copied(), doc, &mut digests)?,
                "collision":link_geometry(link, "collision", portable_links.get(name).copied(), doc, &mut digests)?,
                "mass":field("mass", json!(mass), "kg"),
                "center_of_mass_in_link":field("center_of_mass", json!(coordinate("xyz")?), "m"),
                "inertial_frame_rpy_in_link":field("orientation", json!(coordinate("rpy")?), "rad"),
                "inertia_about_com_in_inertial_axes":field("inertia", json!(tensor), "kg m²"),
            }),
        );
    }
    let drives = DriveProfile::read(doc, &hash)?;
    let mut joints = BTreeMap::new();
    for joint in robot
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("joint"))
    {
        let name = joint.attribute("name").context("unnamed joint")?;
        let kind = joint.attribute("type").context("missing joint type")?;
        let endpoint = |tag: &str| -> Result<&str> {
            joint.children().find(|n| n.has_tag_name(tag))
                .and_then(|n| n.attribute("link"))
                .with_context(|| format!("missing {tag} link for joint {name}"))
        };
        let origin = joint.children().find(|n| n.has_tag_name("origin"));
        let mut entry = json!({
            "type":kind, "parent_link":endpoint("parent")?, "child_link":endpoint("child")?,
            "origin_in_parent":{
                "xyz_m":numbers(origin.and_then(|n| n.attribute("xyz")).unwrap_or("0 0 0"), 3)?,
                "rpy_rad":numbers(origin.and_then(|n| n.attribute("rpy")).unwrap_or("0 0 0"), 3)?,
            }
        });
        if matches!(kind, "revolute" | "continuous" | "prismatic") {
            let linear = kind == "prismatic";
            entry["drive"] = drives.parameters(name, linear)?;
            let position_unit = if linear { "m" } else { "rad" };
            let speed_unit = if linear { "m/s" } else { "rad/s" };
            let effort_unit = if linear { "N" } else { "N m" };
            let limit = joint.children().find(|n| n.has_tag_name("limit"));
            let dynamics = joint.children().find(|n| n.has_tag_name("dynamics"));
            let axis = joint.children().find(|n| n.has_tag_name("axis"));
            entry["axis_in_joint_frame"] = json!(numbers(
                axis.and_then(|n| n.attribute("xyz")).unwrap_or("1 0 0"),
                3
            )?);
            for (key, node, attr, unit) in [
                ("lower", limit, "lower", position_unit),
                ("upper", limit, "upper", position_unit),
                ("max_velocity", limit, "velocity", speed_unit),
                ("effort_limit", limit, "effort", effort_unit),
                ("urdf_friction", dynamics, "friction", effort_unit),
                (
                    "viscous_damping",
                    dynamics,
                    "damping",
                    if linear { "N s/m" } else { "N m s/rad" },
                ),
            ] {
                let value = node
                    .and_then(|n| n.attribute(attr))
                    .map(|v| numbers(v, 1))
                    .transpose()?
                    .map(|v| v[0]);
                // Classify the declaration in the upstream model. Its value does
                // not establish the measured drive characteristic (including zeros).
                let source = joint_source.as_ref().filter(|_| value.is_some());
                entry[key] = json!({"value":value, "unit":unit,
                    "origin":source.map_or("Unknown", |(origin, _)| origin.as_str()),
                    "source":source.map(|(_, url)| url), "uncertainty":null});
            }
        }
        joints.insert(name, entry);
    }
    for joint in drives.joints.keys() {
        ensure!(
            joints
                .get(joint.as_str())
                .is_some_and(|row| row.get("drive").is_some()),
            "drive parameters refer to absent or unsupported joint {joint}"
        );
    }
    Ok(
        json!({"model_sha256":hash, "source_documents":source_documents, "payload_rating":crate::project::equipment_repository::payload_rating(&hash)?, "equipment":identity, "links":links, "joints":joints,
              "drive_parameter_sources":drives.sources}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DriveProfile {
    schema_version: u32,
    sources: BTreeMap<String, DriveSource>,
    joints: BTreeMap<String, BTreeMap<String, DriveParameter>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DriveSource {
    origin: String,
    reference: String,
    revision: String,
    method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    applicability: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DriveParameter {
    value: Value,
    unit: Option<String>,
    source: String,
    uncertainty: Option<f64>,
    #[serde(default)]
    checks: Vec<ParameterCheck>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ParameterCheck {
    method: String,
    reference: String,
    result: String,
}

impl DriveProfile {
    fn read(doc: &ModelDocument, hash: &str) -> Result<Self> {
        let profile: Self =
            if let Some(encoded) = doc.resources.get("factory-drive-parameters.json") {
                serde_json::from_slice(&STANDARD.decode(encoded)?)?
            } else {
                let mut catalog: BTreeMap<String, Self> = serde_json::from_str(include_str!(
                    "../../equipment/industrial/drive-parameters.json"
                ))?;
                catalog.remove(hash).unwrap_or(Self {
                    schema_version: 1,
                    sources: BTreeMap::new(),
                    joints: BTreeMap::new(),
                })
            };
        ensure!(
            profile.schema_version == 1,
            "unsupported drive parameter schema"
        );
        for source in profile.sources.values() {
            ensure!(
                matches!(
                    source.origin.as_str(),
                    "ManufacturerSpecification"
                        | "ManufacturerModel"
                        | "CadDerived"
                        | "ExperimentalIdentification"
                        | "ThirdPartyModel"
                        | "Assumed"
                        | "Unknown"
                ) && [&source.reference, &source.revision, &source.method]
                    .iter()
                    .all(|s| !s.trim().is_empty())
                    && source.applicability.as_ref().is_none_or(|s| !s.trim().is_empty()),
                "incomplete drive parameter provenance"
            );
        }
        Ok(profile)
    }

    fn parameters(&self, joint: &str, linear: bool) -> Result<Value> {
        let fields = [
            ("reducer_model", "identifier"),
            ("gear_ratio", "1"),
            (
                "reflected_motor_inertia",
                if linear { "kg" } else { "kg m²" },
            ),
            ("max_acceleration", if linear { "m/s²" } else { "rad/s²" }),
            ("continuous_output_effort", if linear { "N" } else { "N m" }),
            ("peak_output_effort", if linear { "N" } else { "N m" }),
            ("static_friction", if linear { "N" } else { "N m" }),
            ("dynamic_friction", if linear { "N" } else { "N m" }),
            ("stiffness", if linear { "N/m" } else { "N m/rad" }),
            ("backlash", if linear { "m" } else { "rad" }),
            ("brake_holding_effort", if linear { "N" } else { "N m" }),
            ("torsional_breakpoint_T1", "N m"),
            ("torsional_breakpoint_T2", "N m"),
            ("torsional_stiffness_K1", "N m/rad"),
            ("torsional_stiffness_K2", "N m/rad"),
            ("torsional_stiffness_K3", "N m/rad"),
        ];
        let records = self.joints.get(joint);
        let mut output = serde_json::Map::new();
        for (key, unit) in fields {
            if linear && key.starts_with("torsional_") {
                continue;
            }
            let record = records.and_then(|records| records.get(key));
            let mut parameter = json!({"value":null,"unit":unit,"origin":"Unknown","source":null,"uncertainty":null});
            if let Some(r) = record {
                let source = self
                    .sources
                    .get(&r.source)
                    .with_context(|| format!("unknown source for {joint}.{key}"))?;
                if let Some(declared) = &r.unit {
                    ensure!(declared == unit, "invalid unit for {joint}.{key}: expected {unit}, got {declared}");
                }
                let valid = if key == "reducer_model" {
                    r.value.as_str().is_some_and(|v| !v.trim().is_empty())
                        && r.uncertainty.is_none()
                } else {
                    r.value.as_f64().is_some_and(|v| {
                        v.is_finite()
                            && if key == "gear_ratio" {
                                v != 0.
                            } else if key.starts_with("torsional_breakpoint_") {
                                v > 0.
                            } else {
                                v >= 0.
                            }
                    })
                };
                ensure!(
                    valid && r.uncertainty.is_none_or(|v| v.is_finite() && v >= 0.),
                    "invalid {joint}.{key}"
                );
                parameter = json!({"value":r.value,"unit":unit,"origin":source.origin,"source":r.source,"uncertainty":r.uncertainty});
                if !r.checks.is_empty() {
                    for check in &r.checks {
                        ensure!(
                            [&check.method, &check.reference, &check.result]
                                .iter().all(|text| !text.trim().is_empty()),
                            "incomplete check for {joint}.{key}"
                        );
                    }
                    parameter["checks"] = serde_json::to_value(&r.checks)?;
                }
            }
            output.insert(key.into(), parameter);
        }
        if let Some(records) = records {
            if let (Some(t1), Some(t2)) = (
                records.get("torsional_breakpoint_T1").and_then(|r| r.value.as_f64()),
                records.get("torsional_breakpoint_T2").and_then(|r| r.value.as_f64()),
            ) {
                ensure!(t1 < t2, "unordered torsional breakpoints for {joint}");
            }
            ensure!(
                records.keys().all(|key| output.contains_key(key)),
                "unknown drive parameter for {joint}"
            );
        }
        Ok(Value::Object(output))
    }
}
