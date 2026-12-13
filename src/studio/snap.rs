use glam::{Quat, Vec3};

use crate::{
    production::{
        CHUTE_SLOPE, Equipment,
        catalog::{CraneLayout, PalletizerLayout, lift_deck_y},
    },
    project::{Part, PartKind, Project, Value},
};

const SNAP_RADIUS: f32 = 0.28;
const HEIGHT_TOLERANCE: f32 = 0.08;
// A new belt can be one half-deck (11 cm) above a run lowered to a machine intake.
const FLAT_HEIGHT_CAPTURE: f32 = 0.12;
const ANGLE_TOLERANCE: f32 = 12.0;
const HALF_GAP: f32 = 0.005;

pub(super) struct Placement {
    pub position: Vec3,
    pub yaw: f32,
}

pub(super) struct Snap {
    pub placement: Placement,
    pub marker: Vec3,
    distance: f32,
}

struct Port {
    local: Vec3,
    flow: Vec3,
    input: bool,
}

struct Deck {
    size: Vec3,
    flow: Vec3,
}

impl Deck {
    fn new(project: &Project, part: &Part) -> Option<Self> {
        let size = Vec3::from(part.kind.feed_surface()?);
        let command = |role| project.initial_commands.get(&format!("{}.{role}", part.id));
        let reverse = match part.kind {
            PartKind::Conveyor { .. } => {
                matches!(command("target_speed"), Some(Value::Float(speed)) if *speed < 0.0)
            }
            _ => {
                matches!(command("reverse"), Some(Value::Bool(true)))
                    && !matches!(command("forward"), Some(Value::Bool(true)))
            }
        };
        let flow = if reverse { Vec3::NEG_X } else { Vec3::X };
        Some(Self { size, flow })
    }

    fn ports(&self) -> Vec<Port> {
        [true, false]
            .into_iter()
            .map(|input| {
                let outward = if input { -self.flow } else { self.flow };
                Port::edge(
                    Vec3::Y * (self.size.y * 0.5) + outward * (self.size.x * 0.5),
                    outward,
                    input,
                )
            })
            .collect()
    }
}

impl Port {
    fn edge(at: Vec3, outward: Vec3, input: bool) -> Self {
        Self {
            local: at + outward * HALF_GAP,
            flow: if input { -outward } else { outward },
            input,
        }
    }

    fn reversible(at: Vec3, outward: Vec3) -> [Self; 2] {
        [true, false].map(|input| Self::edge(at, outward, input))
    }

    fn contact(&self, machine_pad: bool) -> Vec3 {
        if machine_pad {
            let outward = if self.input { -self.flow } else { self.flow };
            let pad_edge = (outward.x.abs() + outward.z.abs()) * 0.225;
            self.local + outward * (pad_edge + HALF_GAP)
        } else {
            self.local
        }
    }
}

fn ports(part: &Part, deck: Option<&Deck>) -> Vec<Port> {
    if let Some(deck) = deck {
        return deck.ports();
    }
    if let PartKind::Machine { machine } = &part.kind {
        return [
            (machine.intake, true),
            (machine.outlet, false),
            (machine.reject, false),
        ]
        .into_iter()
        .filter(|(_, input)| *input || machine.unload_robot.is_none())
        .filter_map(|(at, input)| {
            let local = Vec3::from(at);
            let outward = Vec3::new(local.x, 0.0, local.z).try_normalize()?;
            Some(Port {
                local,
                flow: if input { -outward } else { outward },
                input,
            })
        })
        .collect();
    }
    let PartKind::Equipment {
        equipment,
        size: [length, height, width],
        ..
    } = part.kind
    else {
        return Vec::new();
    };
    let top = Vec3::Y * (height * 0.5);
    let ends = [Vec3::NEG_X, Vec3::X];
    match equipment {
        Equipment::Turntable | Equipment::ChainTransfer => {
            // An indexed turntable presents the same roller span on both axes.
            let side = if equipment == Equipment::Turntable {
                length
            } else {
                width
            };
            [
                (Vec3::X, length),
                (Vec3::NEG_X, length),
                (Vec3::Z, side),
                (Vec3::NEG_Z, side),
            ]
            .into_iter()
            .flat_map(|(outward, span)| Port::reversible(top + outward * (span * 0.5), outward))
            .collect()
        }
        Equipment::FreeRoller | Equipment::Elevator => {
            let surface = if equipment == Equipment::Elevator {
                Vec3::Y * lift_deck_y(height)
            } else {
                top
            };
            ends.into_iter()
                .flat_map(|outward| Port::reversible(surface + outward * (length * 0.5), outward))
                .collect()
        }
        Equipment::Chute => {
            let tilt = Quat::from_rotation_z(-CHUTE_SLOPE);
            ends.into_iter()
                .map(|outward| {
                    Port::edge(
                        tilt * (top + outward * (length * 0.5)),
                        outward,
                        outward == Vec3::NEG_X,
                    )
                })
                .collect()
        }
        Equipment::Palletizer => {
            let layout = PalletizerLayout::new([length, height, width]);
            vec![
                Port::edge(
                    Vec3::from(layout.intake) - Vec3::X * (layout.intake_deck[0] * 0.5),
                    Vec3::NEG_X,
                    true,
                ),
                Port::edge(
                    Vec3::from(layout.pallet) + Vec3::X * (layout.pallet_deck[0] * 0.5),
                    Vec3::X,
                    false,
                ),
            ]
        }
        Equipment::StackerCrane => {
            let layout = CraneLayout::new([length, height, width]);
            let edge = Vec3::from(layout.exchange()) - Vec3::X * (layout.shelf_deck()[0] * 0.5);
            Port::reversible(edge, Vec3::NEG_X).into()
        }
        _ => Vec::new(),
    }
}

// Flat conveyor runs can have a small, intentional step. Station handoffs
// and the ends of a sloped chute need the two working surfaces level.
fn level_handoff(part: &Part) -> bool {
    matches!(
        part.kind,
        PartKind::Machine { .. }
            | PartKind::Equipment {
                equipment: Equipment::Chute
                    | Equipment::Elevator
                    | Equipment::Palletizer
                    | Equipment::StackerCrane,
                ..
            }
    )
}

fn rotation(yaw: f32) -> Quat {
    Quat::from_rotation_y(yaw.to_radians())
}

fn align_yaw(moving: Vec3, fixed: Vec3, yaw: f32) -> Option<f32> {
    let angle = |axis: Vec3| (-axis.z).atan2(axis.x).to_degrees();
    let delta = (angle(fixed) - angle(rotation(yaw) * moving) + 180.0).rem_euclid(360.0) - 180.0;
    (delta.abs() <= ANGLE_TOLERANCE).then_some(yaw + delta)
}

fn consider(best: &mut Option<Snap>, distance: f32, position: Vec3, yaw: f32, marker: Vec3) {
    if distance <= SNAP_RADIUS
        && best
            .as_ref()
            .is_none_or(|candidate| distance < candidate.distance)
        && position.abs().max_element() <= 1000.0
    {
        *best = Some(Snap {
            placement: Placement { position, yaw },
            marker,
            distance,
        });
    }
}

// From the equipment's current location, find a point along the belt that suits its role.
fn mount(
    part: &Part,
    position: Vec3,
    yaw: f32,
    belt: &Part,
    belt_placement: &Placement,
    deck: &Deck,
) -> Option<(Vec3, f32, Vec3)> {
    let belt_rotation = rotation(belt_placement.yaw);
    let local = belt_rotation.inverse() * (position - belt_placement.position);
    let deck_y = deck.size.y * 0.5;
    let half_length = deck.size.x * 0.5;
    let (x, aligned) = match &part.kind {
        PartKind::FlowGuide {
            length,
            height,
            inlet,
            ..
        } if *length <= deck.size.x
            && *inlet <= deck.size.z + 0.05
            && (local.y - height * 0.5 - deck_y).abs() <= HEIGHT_TOLERANCE =>
        {
            let travel = half_length - length * 0.5;
            (
                local.x.clamp(-travel, travel),
                align_yaw(Vec3::X, belt_rotation * deck.flow, yaw)?,
            )
        }
        PartKind::Emitter {
            random_spawn_belt, ..
        } if random_spawn_belt.as_ref().is_none_or(|id| *id == belt.id)
            && (0.02..=0.60).contains(&(local.y - deck_y)) =>
        {
            let margin = half_length.min(0.12);
            (
                local.x.clamp(-half_length + margin, half_length - margin),
                yaw,
            )
        }
        PartKind::Remover { size } if (local.y - deck_y - 0.08).abs() <= size[1] * 0.5 => {
            ((half_length - half_length.min(0.10)) * deck.flow.x, yaw)
        }
        _ => return None,
    };
    let at = |y| belt_placement.position + belt_rotation * Vec3::new(x, y, 0.0);
    Some((at(local.y), aligned, at(deck_y)))
}

pub(super) fn find(project: &Project, moving: &Part, raw: &Placement) -> Option<Snap> {
    let moving_deck = Deck::new(project, moving);
    let moving_ports = ports(moving, moving_deck.as_ref());
    let moving_machine = matches!(moving.kind, PartKind::Machine { .. });
    let raw_rotation = rotation(raw.yaw);
    let mut links = None;
    let mut mounts = None;
    for other in &project.parts {
        if other.id == moving.id {
            continue;
        }
        let other_deck = Deck::new(project, other);
        let fixed = Placement {
            position: Vec3::from(other.position),
            yaw: other.yaw,
        };
        let fixed_rotation = rotation(fixed.yaw);

        let other_machine = matches!(other.kind, PartKind::Machine { .. });
        let level = level_handoff(moving) || level_handoff(other);
        // A direct machine handoff shares a pickup point. A conveyor meets the pad edge.
        for port in ports(other, other_deck.as_ref()) {
            let marker =
                fixed.position + fixed_rotation * port.contact(other_machine && !moving_machine);
            for own in moving_ports.iter().filter(|own| own.input != port.input) {
                let own_contact = own.contact(moving_machine && !other_machine);
                let mut gap = marker - (raw.position + raw_rotation * own_contact);
                if !level && gap.y.abs() > FLAT_HEIGHT_CAPTURE {
                    continue;
                }
                let keep_height = !level && gap.y.abs() <= HEIGHT_TOLERANCE;
                if keep_height {
                    gap.y = 0.0;
                }
                let Some(yaw) = align_yaw(own.flow, fixed_rotation * port.flow, raw.yaw) else {
                    continue;
                };
                let mut position = marker - rotation(yaw) * own_contact;
                if keep_height {
                    position.y = raw.position.y;
                }
                // Capture at the dragged end even when rotating a long belt shifts its center.
                consider(&mut links, gap.length(), position, yaw, marker);
            }
        }

        if let Some(deck) = &other_deck
            && let Some((position, yaw, mark)) =
                mount(moving, raw.position, raw.yaw, other, &fixed, deck)
        {
            consider(
                &mut mounts,
                raw.position.distance(position),
                position,
                yaw,
                mark,
            );
        }
        if let Some(deck) = &moving_deck
            && let Some((position, yaw, mark)) = mount(other, fixed.position, fixed.yaw, moving, raw, deck)
            // Moving the belt can center an accessory, while its authored orientation stays fixed.
            && (yaw - fixed.yaw).abs() <= 0.01
        {
            let correction = fixed.position - position;
            consider(
                &mut mounts,
                correction.length(),
                raw.position + correction,
                raw.yaw,
                mark + correction,
            );
        }
    }
    links.or(mounts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut project = Project::demo();
        project.parts.clear();
        project.initial_commands.clear();
        project
    }

    fn belt(id: &str, position: [f32; 3], yaw: f32) -> Part {
        Part {
            id: id.into(),
            name: id.into(),
            position,
            yaw,
            product: None,
            accumulator_capacity: None,
            kind: PartKind::Conveyor {
                size: [2.0, 0.22, 1.0],
                speed: 1.0,
                surface: Default::default(),
            },
        }
    }

    #[test]
    fn snaps_aligned_belts_at_deck_ends_and_preserves_height() {
        let mut project = project();
        let moving = belt("moving", [0.0; 3], 6.0);
        project.parts.push(belt("fixed", [0.0, 0.59, 0.0], 0.0));
        let mut raw = Placement {
            position: Vec3::new(2.14, 0.56, 0.09),
            yaw: 6.0,
        };
        let aligned = find(&project, &moving, &raw).unwrap();
        assert!(
            aligned
                .placement
                .position
                .distance(Vec3::new(2.01, 0.56, 0.0))
                < 0.001
        );
        assert!(aligned.placement.yaw.abs() < 0.001);

        raw.position.y = 0.8;
        assert!(find(&project, &moving, &raw).is_none());
        raw.position.y = 0.56;
        raw.yaw = 180.0;
        assert!(find(&project, &moving, &raw).is_none());
        project
            .initial_commands
            .insert("moving.target_speed".into(), Value::Float(-0.5));
        assert!(find(&project, &moving, &raw).is_some());
    }

    #[test]
    fn conveyor_meets_machine_pads_at_catalog_heights_from_either_side() {
        use super::super::library::placement_height;
        let mut project = Project::empty("New line");
        let mut station = Part {
            kind: PartKind::Machine {
                machine: Default::default(),
            },
            ..belt("station", [3.0, 0.0, 2.0], 90.0)
        };
        station.position[1] = placement_height(&station.kind, None);
        let origin = Vec3::from(station.position);
        let mut conveyor = belt("belt", [0.0; 3], 0.0);
        let default_y = placement_height(&conveyor.kind, None);
        // Intake, good outlet and reject outlet of the rotated machine.
        for (axis, belt_yaw) in [(Vec3::Z, 90.0), (Vec3::NEG_Z, 90.0), (Vec3::X, 0.0)] {
            let expected = origin + 2.085 * axis - 0.11 * Vec3::Y;
            let raw = Placement {
                position: Vec3::new(expected.x + 0.08, default_y, expected.z - 0.06),
                yaw: belt_yaw + 4.0,
            };
            project.parts = vec![station.clone()];
            let snapped = find(&project, &conveyor, &raw).unwrap();
            assert!(snapped.placement.position.distance(expected) < 0.001);
            assert!((snapped.placement.yaw - belt_yaw).abs() < 0.001);
            assert!(
                find(
                    &project,
                    &conveyor,
                    &Placement {
                        position: raw.position + Vec3::Y,
                        yaw: raw.yaw
                    }
                )
                .is_none()
            );
            assert!(
                find(
                    &project,
                    &conveyor,
                    &Placement {
                        position: raw.position,
                        yaw: raw.yaw + 180.0
                    }
                )
                .is_none()
            );

            conveyor.position = [expected.x, default_y, expected.z];
            conveyor.yaw = belt_yaw;
            project.parts = vec![conveyor.clone()];
            let raw = Placement {
                position: origin + 0.09 * Vec3::X,
                yaw: 94.0,
            };
            let snapped = find(&project, &station, &raw).unwrap();
            assert!(
                snapped.placement.position.distance(Vec3::new(
                    origin.x,
                    default_y + 0.11,
                    origin.z
                )) < 0.001
            );
            assert!((snapped.placement.yaw - 90.0).abs() < 0.001);
        }
    }

    #[test]
    fn a_long_catalog_belt_can_extend_a_run_lowered_to_a_machine() {
        let mut project = Project::empty("Run");
        project.parts.push(belt("lowered", [0.0, 0.49, 0.0], 0.0));
        let moving = Part {
            kind: PartKind::Conveyor {
                size: [6.0, 0.22, 1.0],
                speed: 1.0,
                surface: Default::default(),
            },
            ..belt("long", [0.0; 3], 0.0)
        };
        let yaw = 9.0;
        let raw = Placement {
            position: Vec3::new(1.08, 0.60, 0.02) + rotation(yaw) * Vec3::X * 3.0,
            yaw,
        };
        let snapped = find(&project, &moving, &raw).unwrap();
        assert!(
            snapped
                .placement
                .position
                .distance(Vec3::new(4.01, 0.49, 0.0))
                < 0.001
        );
        assert!(snapped.placement.yaw.abs() < 0.001);
    }

    #[test]
    fn direct_handoff_snaps_to_the_shared_pickup_in_a_saved_project() {
        let project: Project =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/handoff-scene.json"))).unwrap();
        let receiving = project.parts.iter().find(|part| part.id == "m2").unwrap();
        let expected = Vec3::from(receiving.position);
        let raw = Placement {
            position: expected + Vec3::new(0.10, 0.04, -0.08),
            yaw: -3.0,
        };
        let snapped = find(&project, receiving, &raw).unwrap();
        assert!(snapped.placement.position.distance(expected) < 0.001);
        assert!(snapped.placement.yaw.abs() < 0.001);
    }

    #[test]
    fn conveyor_snaps_to_material_handling_equipment_at_its_working_surface() {
        let mut project = Project::empty("Transport");
        let conveyor = belt("belt", [0.0; 3], 0.0);
        let tilt = Quat::from_rotation_z(-CHUTE_SLOPE);
        for (equipment, edge, outward) in [
            (
                Equipment::FreeRoller,
                Vec3::new(-0.07, 0.06, 0.0),
                Vec3::NEG_X,
            ),
            (
                Equipment::Chute,
                tilt * Vec3::new(-1.0, 0.04, 0.0),
                Vec3::NEG_X,
            ),
            (Equipment::Chute, tilt * Vec3::new(1.0, 0.04, 0.0), Vec3::X),
            (Equipment::Elevator, Vec3::new(0.725, 0.336, 0.0), Vec3::X),
            (
                Equipment::Palletizer,
                Vec3::new(-1.296, 0.735, 0.0),
                Vec3::NEG_X,
            ),
            (Equipment::Palletizer, Vec3::new(1.296, 0.735, 0.0), Vec3::X),
            (
                Equipment::StackerCrane,
                Vec3::new(-2.90, 0.38, -0.689),
                Vec3::NEG_X,
            ),
        ] {
            project.parts = vec![Part {
                kind: PartKind::Equipment {
                    equipment,
                    size: equipment.size(),
                    scale_capacity: 20,
                },
                ..belt("fixed", [0.0; 3], 0.0)
            }];
            let expected = edge + outward * 1.01 - Vec3::Y * 0.11;
            let raw = Placement {
                position: expected + 0.12 * Vec3::Z,
                yaw: -3.0,
            };
            let snapped = find(&project, &conveyor, &raw).unwrap();
            assert!(
                snapped.placement.position.distance(expected) < 0.001,
                "{equipment:?}"
            );
        }
    }

    #[test]
    fn turntable_snaps_at_both_indexed_positions_when_either_part_moves() {
        let mut project = project();
        let table = Part {
            kind: PartKind::Equipment {
                equipment: Equipment::Turntable,
                size: [1.1, 0.22, 0.9],
                scale_capacity: 20,
            },
            ..belt("table", [0.0, 0.59, 0.0], 90.0)
        };

        for (offset, yaw) in [(Vec3::Z, 90.0), (Vec3::X, 0.0)] {
            let expected = Vec3::new(0.0, 0.59, 0.0) + 1.56 * offset;
            let conveyor = belt("belt", expected.into(), yaw);
            project.parts = vec![table.clone()];
            let raw = Placement {
                position: expected + Vec3::new(0.08, -0.02, 0.08),
                yaw: yaw + 4.0,
            };
            let snapped = find(&project, &conveyor, &raw).unwrap();
            assert!(
                snapped
                    .placement
                    .position
                    .distance(expected - 0.02 * Vec3::Y)
                    < 0.001
            );
            assert!((snapped.placement.yaw - yaw).abs() < 0.001);
            assert!(
                find(
                    &project,
                    &conveyor,
                    &Placement {
                        position: raw.position,
                        yaw: yaw + 45.0,
                    }
                )
                .is_none()
            );

            project.parts = vec![conveyor];
            let raw = Placement {
                position: Vec3::new(0.08, 0.61, 0.08),
                yaw: 86.0,
            };
            let snapped = find(&project, &table, &raw).unwrap();
            assert!(snapped.placement.position.distance(Vec3::Y * 0.61) < 0.001);
            assert!((snapped.placement.yaw - 90.0).abs() < 0.001);
        }
    }

    #[test]
    fn chain_transfer_snaps_to_conveyors_along_rollers_and_chains() {
        let mut project = project();
        let transfer = Part {
            kind: PartKind::Equipment {
                equipment: Equipment::ChainTransfer,
                size: [1.4, 0.22, 0.8],
                scale_capacity: 20,
            },
            ..belt("transfer", [0.0, 0.59, 0.0], 90.0)
        };

        // Rotating the transfer puts its roller axis along Z and its chain axis along X.
        for (outward, distance, yaw) in [
            (Vec3::NEG_Z, 1.71, 90.0),
            (Vec3::Z, 1.71, 90.0),
            (Vec3::X, 1.41, 0.0),
            (Vec3::NEG_X, 1.41, 0.0),
        ] {
            let expected = Vec3::Y * 0.59 + outward * distance;
            let conveyor = belt("belt", expected.into(), yaw);
            project.parts = vec![transfer.clone()];
            let raw = Placement {
                position: expected + Vec3::new(0.07, -0.01, -0.09),
                yaw: yaw - 5.0,
            };
            let snapped = find(&project, &conveyor, &raw).unwrap();
            assert!(
                snapped
                    .placement
                    .position
                    .distance(expected - 0.01 * Vec3::Y)
                    < 0.001
            );
            assert!((snapped.placement.yaw - yaw).abs() < 0.001);
            assert!(
                find(
                    &project,
                    &conveyor,
                    &Placement {
                        position: raw.position + Vec3::Y * 0.15,
                        yaw: raw.yaw,
                    },
                )
                .is_none()
            );

            project.parts = vec![conveyor];
            let raw = Placement {
                position: Vec3::new(-0.06, 0.61, 0.08),
                yaw: 96.0,
            };
            let snapped = find(&project, &transfer, &raw).unwrap();
            assert!(snapped.placement.position.distance(Vec3::Y * 0.61) < 0.001);
            assert!((snapped.placement.yaw - 90.0).abs() < 0.001);
        }
    }

    #[test]
    fn guide_snaps_to_a_rotated_deck_and_remains_above_it() {
        let mut project = project();
        project.parts.push(belt("fixed", [2.0, 0.59, -1.0], 90.0));
        let moving = Part {
            kind: PartKind::FlowGuide {
                length: 1.5,
                height: 0.18,
                inlet: 0.84,
                outlet: 0.44,
            },
            ..belt("guide", [0.0; 3], 85.0)
        };
        let raw = Placement {
            position: Vec3::new(2.16, 0.80, -0.80),
            yaw: 85.0,
        };
        let aligned = find(&project, &moving, &raw).unwrap();
        assert!(
            aligned
                .placement
                .position
                .distance(Vec3::new(2.0, 0.80, -0.80))
                < 0.001
        );
        assert!((aligned.placement.yaw - 90.0).abs() < 0.001);
    }
}
