//! Orbit view of packaged STL collision geometry, in the robot's base frame.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::{collections::BTreeMap, io::Cursor};

struct LinkMesh {
    link: String,
    vertices: Vec<Vec3>,
    faces: Vec<[usize; 3]>,
}
pub(crate) struct Geometry {
    chain: backend::kinematic::Kinematic,
    meshes: Vec<LinkMesh>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    cache: Option<(egui::Rect, [f32; 3], BTreeMap<String, f64>, Arc<egui::Mesh>)>,
}

fn vector(v: [f64; 3]) -> Vec3 {
    Vec3::from_array(v.map(|n| n as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributed_models_have_renderable_collision_meshes() -> Result<()> {
        let entries: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../equipment/industrial/catalog.json"
        ))?;
        assert!(!entries.is_empty());
        for entry in entries {
            if entry["local_import_only"].as_bool() == Some(true) {
                continue;
            }
            let asset = std::path::Path::new(entry["asset"].as_str().context("catalog asset")?);
            let root = if asset.starts_with("robotics") { "examples" } else { "equipment" };
            let path = std::path::Path::new(root).join(asset);
            let arm = Geometry::stand_arm(&path).with_context(|| path.display().to_string())?;
            let kin = arm.kin()?;
            let (poses, tcp) = kin.poses(&kin.home())?;
            assert!(
                arm.meshes.iter().all(|(link, _)| poses.contains_key(link)),
                "missing link in {}",
                path.display()
            );
            assert!(tcp.translation.vector.iter().all(|v| v.is_finite()));
            let model = ModelDocument::read(&path)?;
            let geometry = Geometry::new(&model).with_context(|| path.display().to_string())?;
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 255.));
            let projected = geometry.project(rect, &BTreeMap::new())?;
            assert!(
                projected.indices.len() > 100
                    && projected.vertices.iter().all(|p| p.pos.is_finite())
            );
        }
        Ok(())
    }
}

impl Geometry {
    pub fn new(doc: &ModelDocument) -> Result<Self> {
        let chain = backend::kinematic::Kinematic::new(doc)?;
        let meshes = Self::load_meshes(doc)?;
        Ok(Self {
            chain,
            meshes,
            yaw: 0.7,
            pitch: 0.35,
            zoom: 1.,
            cache: None,
        })
    }
    fn load_meshes(doc: &ModelDocument) -> Result<Vec<LinkMesh>> {
        let robot = urdf_rs::read_from_string(doc.urdf().context("URDF required")?)?;
        let mut meshes = Vec::new();
        let mut count = 0;
        for link in robot.links {
            for collision in link.collision {
                let urdf_rs::Geometry::Mesh { filename, scale } = collision.geometry else {
                    anyhow::bail!("3D preview requires STL collision geometry");
                };
                let package_path = filename
                    .strip_prefix("package://")
                    .and_then(|s| s.split_once('/').map(|(_, path)| path));
                let bytes = doc
                    .resources
                    .get(&filename)
                    .or_else(|| filename.strip_prefix("package://").and_then(|p| doc.resources.get(p)))
                    .or_else(|| package_path.and_then(|p| doc.resources.get(p)))
                    .with_context(|| format!("collision mesh missing: {filename}"))?;
                anyhow::ensure!(
                    filename.to_ascii_lowercase().ends_with(".stl")
                        && bytes.len() <= 44 * 1024 * 1024,
                    "unsupported collision mesh {filename}"
                );
                let mesh = stl_io::read_stl(&mut Cursor::new(STANDARD.decode(bytes)?))?;
                count += mesh.faces.len();
                anyhow::ensure!(
                    count <= 300_000,
                    "collision preview exceeds 300000 triangles"
                );
                let [r, p, y] = collision.origin.rpy.0.map(|n| n as f32);
                let transform = Mat4::from_scale_rotation_translation(
                    scale.map_or(Vec3::ONE, |s| vector(s.0)),
                    Quat::from_euler(EulerRot::ZYX, y, p, r),
                    vector(collision.origin.xyz.0),
                );
                let vertices: Vec<_> = mesh
                    .vertices
                    .iter()
                    .map(|p| transform.transform_point3(Vec3::from_array(p.0)))
                    .collect();
                anyhow::ensure!(
                    vertices.iter().all(|p| p.is_finite()),
                    "non-finite collision vertices"
                );
                meshes.push(LinkMesh {
                    link: link.name.clone(),
                    vertices,
                    faces: mesh.faces.into_iter().map(|f| f.vertices).collect(),
                });
            }
        }
        anyhow::ensure!(count > 0, "missing collision geometry");
        Ok(meshes)
    }
    pub(crate) fn stand_arm(path: &Path) -> Result<Arc<crate::project::stand_robot::Arm>> {
        let doc = ModelDocument::read(path)?;
        let urdf = doc.urdf().context("A robot URDF is required")?;
        let robot = urdf_rs::read_from_string(urdf)?;
        // Validate the tree before traversing candidate end links.
        backend::kinematic::Kinematic::new(&doc)?;
        let tree = k::Chain::<f64>::from(&robot);
        let leaves = robot
            .links
            .iter()
            .filter(|l| !robot.joints.iter().any(|j| j.parent.link == l.name));
        let tip = leaves
            .filter(|l| {
                tree.find_link(&l.name)
                    .is_some_and(|n| k::SerialChain::from_end(n).dof() == tree.dof())
            })
            .max_by_key(|l| {
                (
                    l.name == "tool0",
                    l.name.contains("tool"),
                    l.name.contains("flange"),
                )
            })
            .context("No serial tool chain")?
            .name
            .clone();
        let meshes = Self::load_meshes(&doc)?
            .into_iter()
            .map(|m| {
                (
                    m.link,
                    Arc::new(crate::product::Mesh {
                        positions: m.vertices.iter().map(|p| p.to_array()).collect(),
                        triangles: m.faces.into_iter().map(|f| f.map(|i| i as u32)).collect(),
                        normals: None,
                    }),
                )
            })
            .collect();
        let name = doc
            .identity()?
            .map(|i| format!("{} {}", i.manufacturer, i.model))
            .unwrap_or(robot.name);
        let mut arm = crate::project::stand_robot::Arm::new(name, urdf.into(), tip, meshes);
        for (path, raw) in &doc.resources {
            let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
            if file.starts_with("license")
                || file.starts_with("copying")
                || file == "notice"
                || file == "factory-equipment.json"
            {
                arm.notices
                    .insert(path.clone(), String::from_utf8(STANDARD.decode(raw)?)?);
            }
        }
        arm.kin()?;
        Ok(Arc::new(arm))
    }
    fn project(&self, rect: egui::Rect, joints: &BTreeMap<String, f64>) -> Result<egui::Mesh> {
        let poses = self.chain.preview_poses(joints)?;
        let right = Vec3::new(self.yaw.cos(), self.yaw.sin(), 0.);
        let front = Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            -self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
        );
        let up = front.cross(right);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let mut faces = Vec::new();
        for (index, mesh) in self.meshes.iter().enumerate() {
            let pose = poses.get(&mesh.link).context("missing link transform")?;
            let placement = Mat4::from_rotation_translation(
                Quat::from_array(pose.quaternion_xyzw.map(|v| v as f32)),
                vector(pose.position),
            );
            let points: Vec<_> = mesh
                .vertices
                .iter()
                .map(|v| {
                    let p = placement.transform_point3(*v);
                    let view = Vec3::new(right.dot(p), up.dot(p), front.dot(p));
                    min = min.min(view);
                    max = max.max(view);
                    view
                })
                .collect();
            for face in &mesh.faces {
                let [a, b, c] = face.map(|i| points[i]);
                let normal = (b - a).cross(c - a).normalize_or_zero();
                let light = 0.32 + 0.68 * normal.dot(Vec3::new(-0.36, 0.48, 0.8)).abs();
                let rgb = if index % 2 == 0 {
                    [114., 156., 179.]
                } else {
                    [181., 193., 198.]
                };
                let [r, g, bv] = rgb.map(|v| (v * light) as u8);
                faces.push((
                    (a.z + b.z + c.z) / 3.,
                    [a, b, c],
                    egui::Color32::from_rgb(r, g, bv),
                ));
            }
        }
        faces.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let size = max - min;
        let scale = self.zoom
            * ((rect.width() - 30.) / size.x.max(0.001))
                .min((rect.height() - 20.) / size.y.max(0.001));
        let center = (min + max) * 0.5;
        let (x0, y0) = (center.x, center.y);
        let mut result = egui::Mesh::default();
        for (_, triangle, color) in faces {
            let i = result.vertices.len() as u32;
            for p in triangle {
                result.colored_vertex(
                    rect.center() + egui::vec2((p.x - x0) * scale, -(p.y - y0) * scale),
                    color,
                );
            }
            result.add_triangle(i, i + 1, i + 2);
        }
        Ok(result)
    }
    pub fn draw(&mut self, ui: &mut egui::Ui, state: &Value) -> Result<()> {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 255.), egui::Sense::drag());
        if response.dragged() {
            let d = response.drag_motion();
            self.yaw += d.x * 0.012;
            self.pitch = (self.pitch + d.y * 0.012).clamp(-1.52, 1.52);
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            self.zoom = (self.zoom * (scroll * 0.003).exp()).clamp(0.3, 4.);
        }
        let q: BTreeMap<String, f64> = state["joints"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
            .collect();
        let view = [self.yaw, self.pitch, self.zoom];
        if self
            .cache
            .as_ref()
            .is_none_or(|(r, a, j, _)| *r != rect || *a != view || j != &q)
        {
            self.cache = Some((rect, view, q.clone(), Arc::new(self.project(rect, &q)?)));
        }
        ui.painter_at(rect)
            .add(egui::Shape::Mesh(self.cache.as_ref().unwrap().3.clone()));
        Ok(())
    }
}
