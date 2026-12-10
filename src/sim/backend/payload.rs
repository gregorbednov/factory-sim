//! Rigid payload and tool bodies for an isolated Gazebo model run.
use super::*;
use std::fmt::Write;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    frame: String,
    bodies: Vec<PayloadBody>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PayloadBody {
    // Position/orientation of the box center relative to the attachment frame.
    xyz_m: [f64; 3],
    rpy_rad: [f64; 3],
    size_m: [f64; 3],
    mass_kg: f64,
    // In body axes, about the center of mass: xx, xy, xz, yy, yz, zz.
    com_m: [f64; 3],
    inertia_kg_m2: [f64; 6],
}

fn triple(v: [f64; 3]) -> String {
    format!("{} {} {}", v[0], v[1], v[2])
}

impl PayloadBody {
    fn mass_properties_in_frame(&self) -> (nalgebra::Vector3<f64>, nalgebra::Matrix3<f64>) {
        let [roll, pitch, yaw] = self.rpy_rad;
        let rotation = nalgebra::Rotation3::from_euler_angles(roll, pitch, yaw);
        let center = nalgebra::Vector3::from(self.xyz_m) + rotation * nalgebra::Vector3::from(self.com_m);
        let [xx, xy, xz, yy, yz, zz] = self.inertia_kg_m2;
        let tensor = nalgebra::Matrix3::new(xx, xy, xz, xy, yy, yz, xz, yz, zz);
        (center, rotation.matrix() * tensor * rotation.matrix().transpose())
    }

    fn validate(&self) -> Result<()> {
        let [xx, xy, xz, yy, yz, zz] = self.inertia_kg_m2;
        ensure!(
            self.mass_kg.is_finite() && self.mass_kg > 0.,
            "payload mass must be positive"
        );
        ensure!(
            self.xyz_m
                .iter()
                .chain(&self.rpy_rad)
                .chain(&self.com_m)
                .chain(&self.inertia_kg_m2)
                .all(|x| x.is_finite()),
            "invalid payload pose or inertia"
        );
        for (length, com) in self.size_m.iter().zip(self.com_m) {
            ensure!(
                length.is_finite() && *length > 0. && com.abs() <= length / 2.,
                "payload box size or center of mass outside geometry"
            );
        }
        let tensor = nalgebra::Matrix3::new(xx, xy, xz, xy, yy, yz, xz, yz, zz);
        let moments = tensor.symmetric_eigenvalues();
        ensure!(
            moments.iter().all(|v| v.is_finite() && *v > 0.)
                && 2. * moments.max() <= moments.sum() * (1. + 1e-12),
            "nonphysical payload inertia tensor"
        );
        // For a body contained in a box, E[x²] cannot exceed the squared half extent.
        // In body axes the variance is (trace(I)/2 - Ixx) / mass, and analogously for y,z.
        for axis in 0..3 {
            let second_moment = (tensor.trace() / 2. - tensor[(axis, axis)]) / self.mass_kg
                + self.com_m[axis].powi(2);
            ensure!(
                second_moment <= (self.size_m[axis] / 2.).powi(2) * (1. + 1e-12),
                "payload inertia is incompatible with the box dimensions"
            );
        }
        // For any two faces on different axes every mass element has d_i*d_j >= 0.
        // E[d_i*d_j] = E[d_i]*E[d_j] + sign_i*sign_j*Cov(x_i,x_j).
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            let (hi, hj) = (self.size_m[i] / 2., self.size_m[j] / 2.);
            let covariance = -tensor[(i, j)] / self.mass_kg;
            for si in [-1., 1.] {
                for sj in [-1., 1.] {
                    let product = (hi + si*self.com_m[i]) * (hj + sj*self.com_m[j]);
                    ensure!(product + si*sj*covariance >= -1e-12*hi*hj,
                        "payload cross inertia is incompatible with the box dimensions on axes {i} and {j}");
                }
            }
        }
        Ok(())
    }
}

// Collapse only coincident origins that are rigidly attached. Frame rotations
// preserve a radial diagram. A coincident parent link across a moving joint does not.
enum Coincidence { Origin, Pose }

fn rigid_anchor<'a>(
    mut name: &'a str,
    nodes: &BTreeMap<&'a str, roxmltree::Node<'a, 'a>>,
    coincidence: Coincidence,
) -> Option<&'a str> {
    let mut visited = BTreeSet::new();
    while visited.insert(name) {
        let node = nodes.get(name)?;
        let pose = node.children().find(|n| n.has_tag_name("pose"));
        let relative = pose.and_then(|p| p.attribute("relative_to"));
        let next = match node.tag_name().name() {
            "frame" => node.attribute("attached_to").filter(|target| relative.is_none_or(|r| r == *target)),
            "link" => relative.filter(|target| nodes.get(target).is_some_and(|joint|
                joint.has_tag_name("joint") && joint.children().any(|c|
                    c.has_tag_name("child") && c.text().is_some_and(|child| child.trim() == name)))),
            _ => None,
        };
        let Some(target) = next else { return Some(name) };
        if let Some(pose) = pose {
            let mut fields = pose.text().unwrap_or("").split_whitespace();
            let count = match coincidence {
                Coincidence::Origin => 3,
                Coincidence::Pose if pose.attribute("rotation_format").unwrap_or("euler_rpy") == "euler_rpy" => 6,
                Coincidence::Pose => return Some(name),
            };
            if !(0..count).all(|_| fields.next().and_then(|v| v.parse::<f64>().ok()) == Some(0.)) {
                return Some(name);
            }
        }
        name = target;
    }
    None
}

impl Payload {
    pub fn attach(&self, doc: &mut ModelDocument) -> Result<serde_json::Value> {
        ensure!(
            !self.bodies.is_empty(),
            "payload requires at least one body"
        );
        let mass: f64 = self.bodies.iter().map(|b| b.mass_kg).sum();
        let model_sha256 = doc.fingerprint()?;
        let rating = crate::project::equipment_repository::payload_rating(&model_sha256)?;
        if let Some(limit) = &rating {
            ensure!(
                mass <= limit.max_mass_kg,
                "combined tool and payload mass {mass} kg exceeds rated maximum {} kg",
                limit.max_mass_kg
            );
        }
        let xml = Document::parse(&doc.sdf)?;
        let model = required(xml.root_element(), "model")?;
        let named_nodes: BTreeMap<_, _> = model
            .children()
            .filter_map(|n| n.attribute("name").map(|name| (name, n)))
            .collect();
        let mut parent = self.frame.as_str();
        let mut visited = BTreeSet::new();
        loop {
            ensure!(visited.insert(parent), "cyclic attachment frame");
            let node = named_nodes
                .get(parent)
                .with_context(|| format!("unknown payload frame {parent}"))?;
            match node.tag_name().name() {
                "link" => break,
                "frame" => {
                    parent = node
                        .attribute("attached_to")
                        .context("payload frame must be attached to a body")?
                }
                "joint" => {
                    parent = required(*node, "child")?
                        .text()
                        .context("missing joint child")?
                        .trim()
                }
                _ => bail!("payload must attach to a link, joint or frame"),
            }
        }
        let escape = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('"', "&quot;")
        };
        let frame = escape(&self.frame);
        let parent = escape(parent);
        let mut additions = String::new();
        for (i, b) in self.bodies.iter().enumerate() {
            b.validate()?;
            let link = format!("factory_payload_{i}");
            let joint = format!("{link}_joint");
            ensure!(
                !named_nodes.contains_key(link.as_str())
                    && !named_nodes.contains_key(joint.as_str()),
                "payload name collision"
            );
            let pos = triple(b.xyz_m);
            let rot = triple(b.rpy_rad);
            let com = triple(b.com_m);
            let size = triple(b.size_m);
            let kg = b.mass_kg;
            let [xx, xy, xz, yy, yz, zz] = b.inertia_kg_m2;
            write!(
                additions,
                r#"<link name="{link}"><pose relative_to="{frame}">{pos} {rot}</pose>
<inertial><pose>{com} 0 0 0</pose><mass>{kg}</mass><inertia><ixx>{xx}</ixx><ixy>{xy}</ixy><ixz>{xz}</ixz><iyy>{yy}</iyy><iyz>{yz}</iyz><izz>{zz}</izz></inertia></inertial>
<collision name="box"><geometry><box><size>{size}</size></box></geometry></collision>
<visual name="box"><geometry><box><size>{size}</size></box></geometry></visual></link>
<joint name="{joint}" type="fixed"><parent>{parent}</parent><child>{link}</child></joint>"#
            )?;
        }
        let properties: Vec<_> = self.bodies.iter().map(PayloadBody::mass_properties_in_frame).collect();
        let mut center = nalgebra::Vector3::zeros();
        for (body, (position, _)) in self.bodies.iter().zip(&properties) {
            center += position * (body.mass_kg / mass);
        }
        let mut inertia = nalgebra::Matrix3::zeros();
        for (body, (position, tensor)) in self.bodies.iter().zip(&properties) {
            let offset = position - center;
            inertia += tensor + body.mass_kg * (nalgebra::Matrix3::identity() * offset.norm_squared()
                - offset * offset.transpose());
        }
        ensure!(mass.is_finite() && center.iter().chain(inertia.iter()).all(|x| x.is_finite()),
                "nonfinite combined payload mass properties");
        let mut envelope = match rating.as_ref().and_then(|r| r.rated_payload.as_ref()) {
            Some(rated) if mass > rated.mass_kg => "above_rated_mass_conditions_unverified",
            _ => "unverified",
        };
        let mut diagram_check = None;
        if let Some(diagram) = rating.as_ref().and_then(|r| r.radial_load_diagram.as_ref())
            && (diagram.flange_center_frames.contains(&self.frame)
                || rigid_anchor(&self.frame, &named_nodes, Coincidence::Origin).is_some_and(|origin|
                    diagram.flange_center_frames.iter().any(|f| rigid_anchor(f, &named_nodes, Coincidence::Origin) == Some(origin))))
        {
            let radius = center.norm();
            // The sampled curve is nonincreasing. Bound the unknown ordinate between
            // its adjacent samples instead of assuming an interpolation law.
            let points = &diagram.offset_m_mass_kg;
            // Rotating a vector at a tabulated radius can change its norm by a few ulps.
            let lookup_radius = points.iter().map(|p| p[0]).find(|&sample|
                (sample - radius).abs() <= 4. * f64::EPSILON * sample.max(radius)
            ).unwrap_or(radius);
            let left = points.iter().rev().find(|p| p[0] <= lookup_radius);
            let right = points.iter().find(|p| p[0] >= lookup_radius);
            if let (Some(left), Some(right)) = (left, right) {
                let lower = right[1] - diagram.reading_margin_kg;
                let upper = left[1] + diagram.reading_margin_kg;
                ensure!(mass <= upper,
                    "combined payload {mass} kg exceeds load diagram at flange offset {radius} m (upper bound {upper} kg)");
                envelope = if mass <= lower { "within_sampled_mass_offset_diagram" }
                           else { "indeterminate_near_diagram_boundary" };
                diagram_check = Some(serde_json::json!({"flange_offset_m":radius,
                    "limit_lower_bound_kg":lower,"limit_upper_bound_kg":upper}));
            } else {
                envelope = "outside_published_offset_range";
                diagram_check = Some(serde_json::json!({"flange_offset_m":radius}));
            }
        }
        let mut wrist_inertia = None;
        let mut wrist_moment = None;
        let wrist = rating.as_ref().and_then(|r| r.wrist_axis_inertia.as_ref()).and_then(|limit| {
            let axes = &limit.axis_through_frame_origin;
            let frame = axes.get_key_value(&self.frame).or_else(|| {
                let anchor = rigid_anchor(&self.frame, &named_nodes, Coincidence::Pose)?;
                axes.iter().find(|(name, _)| rigid_anchor(name, &named_nodes, Coincidence::Pose) == Some(anchor))
            })?;
            Some((limit, frame))
        });
        if let Some((limit, (_, axis))) = wrist
        {
            let axis = nalgebra::Vector3::from(*axis);
            let lever = center.cross(&axis).norm();
            if let Some(maximum) = limit.maximum_load_moment_nm {
                // Maximum static load moment over gravity directions. A specific
                // trajectory can have a lower moment depending on wrist orientation.
                let standard_gravity = 9.80665;
                let moment = mass * standard_gravity * lever;
                wrist_moment = Some(serde_json::json!({"joint":limit.joint,
                    "radial_lever_m":lever, "reference_gravity_m_s2":standard_gravity,
                    "max_static_moment_over_orientations_nm":moment, "rated_moment_nm":maximum,
                    "within_rating_for_all_gravity_directions":moment <= maximum}));
            }
            let total: f64 = axis.dot(&(inertia * axis)) + mass * lever.powi(2);
            ensure!(
                total <= limit.maximum_kg_m2,
                "load inertia about {} ({total} kg m²) exceeds rated maximum {} kg m²",
                limit.joint, limit.maximum_kg_m2
            );
            wrist_inertia = Some(serde_json::json!({"joint":limit.joint,"inertia_kg_m2":total}));
        }
        let mut initial_wrist = BTreeMap::new();
        if let Some(rating) = &rating
            && let Some((axis_limit, (wrist_frame, _))) = wrist
            && (wrist_moment.is_some() || !rating.configuration_dependent_wrist_limits.is_empty())
        {
            let poses = kinematic::Kinematic::new(doc)?.body_poses();
            let transform = |name: &str| -> Result<_> {
                let pose = poses.get(name).with_context(|| format!("missing wrist link {name}"))?;
                let [x, y, z, w] = pose.quaternion_xyzw;
                let rotation = nalgebra::UnitQuaternion::new_normalize(nalgebra::Quaternion::new(w, x, y, z));
                Ok((nalgebra::Vector3::from(pose.position), rotation))
            };
            let (origin, rotation) = transform(wrist_frame)?;
            let world_center = origin + rotation * center;
            let robot = urdf_rs::read_from_string(doc.urdf().context("missing wrist URDF")?)?;
            let joint_geometry = |name: &str| -> Result<_> {
                let joint = robot.joints.iter().find(|joint| joint.name == name)
                    .with_context(|| format!("missing rated wrist joint {name}"))?;
                let (pivot, joint_rotation) = transform(&joint.child.link)?;
                let axis = joint_rotation * nalgebra::Vector3::from(joint.axis.xyz.0).normalize();
                let velocity = axis.cross(&(world_center - pivot));
                Ok((axis, velocity))
            };
            if let (Some(moment), Some(maximum)) = (&mut wrist_moment, axis_limit.maximum_load_moment_nm) {
                let (_, velocity) = joint_geometry(&axis_limit.joint)?;
                let holding = -mass * GAZEBO_GRAVITY_Z_M_S2 * velocity.z;
                moment["initial_pose"] = serde_json::json!({
                    "simulation_gravity_z_m_s2": GAZEBO_GRAVITY_Z_M_S2,
                    "holding_torque_nm": holding, "within_static_moment_rating": holding.abs() <= maximum
                });
            }
            for (name, limit) in &rating.configuration_dependent_wrist_limits {
                let (axis, velocity) = joint_geometry(name)?;
                let local_axis = rotation.inverse_transform_vector(&axis);
                let axial_inertia = local_axis.dot(&(inertia * local_axis)) + mass * velocity.norm_squared();
                ensure!(axial_inertia <= limit.maximum_kg_m2,
                    "load inertia about {name} in the initial pose ({axial_inertia} kg m²) exceeds rated maximum {} kg m²",
                    limit.maximum_kg_m2);
                let holding = mass * 9.80665 * velocity.z;
                let simulated_holding = -mass * GAZEBO_GRAVITY_Z_M_S2 * velocity.z;
                initial_wrist.insert(name, serde_json::json!({
                    "inertia_kg_m2":axial_inertia, "holding_torque_at_standard_vertical_gravity_nm":holding,
                    "within_static_moment_rating":holding.abs() <= limit.maximum_load_moment_nm,
                    "simulation_gravity_z_m_s2":GAZEBO_GRAVITY_Z_M_S2,
                    "holding_torque_at_simulation_gravity_nm":simulated_holding,
                    "within_static_moment_rating_at_simulation_gravity":simulated_holding.abs() <= limit.maximum_load_moment_nm
                }));
            }
        }
        let wrist_check_scope = match &rating {
            None => "model_rating_unavailable",
            Some(r) if r.wrist_axis_inertia.is_none() => "wrist_axis_rating_unavailable",
            Some(_) if wrist.is_none() => "attachment_frame_outside_rated_wrist_frames",
            Some(_) if initial_wrist.is_empty() => "rated_axis_only",
            Some(_) => "rated_axis_and_initial_pose",
        };
        let end = model
            .last_element_child()
            .context("empty SDF model")?
            .range()
            .end;
        doc.sdf.insert_str(end, &additions);
        Ok(
            serde_json::json!({"model_sha256":model_sha256, "payload":self, "mass_kg":mass,
            "combined_center_of_mass_m":[center.x,center.y,center.z],
            "combined_inertia_about_com_kg_m2":[inertia[(0,0)],inertia[(0,1)],inertia[(0,2)],
                                                inertia[(1,1)],inertia[(1,2)],inertia[(2,2)]],
            "wrist_check_scope":wrist_check_scope,"initial_pose_wrist_checks":initial_wrist,"nominal_rating":rating,"wrist_axis_inertia_check":wrist_inertia,"wrist_static_moment_check":wrist_moment,"mass_offset_diagram_check":diagram_check,"load_envelope_validation":envelope}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_ratings_follow_only_proven_coincident_origins() {
        let sdf = Document::parse(r#"<model>
            <link name="parent"/>
            <joint name="axis" type="revolute"><parent>parent</parent><child>wrist</child></joint>
            <link name="wrist"><pose relative_to="axis">0 0 0 0 0 0</pose></link>
            <frame name="flange" attached_to="wrist"><pose>0 0 0 0 0 1.57</pose></frame>
            <frame name="tool" attached_to="flange"/>
            <frame name="offset" attached_to="wrist"><pose>0 0.01 0 0 0 0</pose></frame>
            <frame name="other_reference" attached_to="wrist"><pose relative_to="parent">0 0 0 0 0 0</pose></frame>
        </model>"#).unwrap();
        let nodes = sdf.root_element().children().filter_map(|n| Some((n.attribute("name")?, n))).collect();
        for name in ["axis", "wrist", "flange", "tool"] {
            assert_eq!(rigid_anchor(name, &nodes, Coincidence::Origin), Some("axis"));
        }
        assert_eq!(rigid_anchor("tool", &nodes, Coincidence::Pose), Some("flange"));
        assert_eq!(rigid_anchor("wrist", &nodes, Coincidence::Pose), Some("axis"));
        for name in ["parent", "offset", "other_reference"] {
            assert_eq!(rigid_anchor(name, &nodes, Coincidence::Origin), Some(name));
        }
    }

    #[test]
    fn products_of_inertia_must_fit_pairs_of_box_faces() {
        for (i, j, off_diagonal) in [(0, 1, 1), (0, 2, 2), (1, 2, 4)] {
            for si in [-1., 1.] {
                for sj in [-1., 1.] {
                    let mut body = PayloadBody {
                        mass_kg: 1., size_m: [0.1; 3], xyz_m: [0.; 3], rpy_rad: [0.; 3],
                        com_m: [0.; 3], inertia_kg_m2: [0.001, 0., 0., 0.001, 0., 0.001],
                    };
                    body.com_m[i] = si*0.04;
                    body.com_m[j] = sj*0.04;
                    // Three point masses in the i,j plane, each on at least one
                    // of the selected faces. Independent spread along the third axis.
                    body.inertia_kg_m2[off_diagonal] = si*sj*0.0001;
                    body.validate().unwrap();
                    body.inertia_kg_m2[off_diagonal] = si*sj*0.0003;
                    assert!(body.validate().unwrap_err().to_string().contains("cross inertia"));
                }
            }
        }
    }
}
