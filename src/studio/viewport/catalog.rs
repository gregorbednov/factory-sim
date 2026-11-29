use super::*;
use crate::production::catalog::{CRANE_SLOTS, CraneLayout, PalletizerLayout, lift_deck_y};

pub(super) fn render(
    scene: &mut Scene<'_>,
    part: &Part,
    snapshot: &Snapshot,
    preview: bool,
    highlighted: bool,
) {
    let PartKind::Equipment {
        equipment,
        size: [length, height, width],
        ..
    } = part.kind
    else {
        return;
    };
    let size = Vec3::new(length, height, width);
    let origin = Vec3::from(part.position);
    let rotation = Quat::from_rotation_y(part.yaw.to_radians());
    let read = |role| {
        if preview {
            0.0
        } else {
            float(snapshot, &part.id, role)
        }
    };
    let on = |role| !preview && flag(snapshot, &part.id, role);
    let mut block = |at: [f32; 3], size: [f32; 3], color| {
        scene.block(
            origin + rotation * Vec3::from(at),
            Vec3::from(size),
            rotation,
            color,
            highlighted,
        );
    };
    let yellow = Color32::from_rgb(230, 170, 62);
    let stainless = Color32::from_rgb(145, 163, 165);
    match equipment {
        Equipment::RfidReader => {
            block([0.0; 3], size.to_array(), DARK);
            block(
                [length * 0.50, 0.0, 0.0],
                [length * 0.10, height * 0.89, width * 0.89],
                stainless,
            );
            for z in [-0.23, 0.0, 0.23] {
                block(
                    [length * 0.56, -height * 0.04, width * z],
                    [length * 0.04, height * 0.50, width * 0.045],
                    DARK,
                );
            }
            block(
                [length * 0.54, height * 0.33, 0.0],
                [length * 0.06, height * 0.07, width * 0.42],
                if on("rfid_present") { ACTIVE } else { DRIVE },
            );
        }
        Equipment::VisionSensor => {
            block([0.0; 3], size.to_array(), DRIVE);
            block(
                [length * 0.54, 0.0, 0.0],
                [length * 0.20, height * 0.65, width * 0.72],
                DARK,
            );
            block(
                [length * 0.65, 0.0, 0.0],
                [length * 0.04, height * 0.40, width * 0.39],
                WATER_PIPE,
            );
            for z in [-0.36, 0.36] {
                block(
                    [length * 0.52, 0.0, width * z],
                    [length * 0.06, height * 0.45, width * 0.09],
                    if on("vision_present") {
                        ACTIVE
                    } else {
                        stainless
                    },
                );
            }
        }
        Equipment::Encoder => {
            block(
                [-length * 0.39, 0.0, 0.0],
                [length * 0.22, height, width],
                stainless,
            );
            block([0.0; 3], [length * 0.78, height * 0.82, width * 0.76], DARK);
            block(
                [length * 0.49, 0.0, 0.0],
                [length * 0.27, height * 0.24, width * 0.24],
                stainless,
            );
            for (role, z) in [("encoder_a", -0.20), ("encoder_b", 0.20)] {
                block(
                    [0.0, height * 0.43, z * width],
                    [length * 0.32, height * 0.05, width * 0.13],
                    if on(role) { ACTIVE } else { DRIVE },
                );
            }
        }
        Equipment::Elevator => {
            let top = lift_deck_y(height) + read("lift_height_m");
            let thickness = height * 0.045;
            for z in [-0.50, 0.50] {
                block(
                    [0.0, height * 0.48, width * z],
                    [length * 0.07, height * 0.96, width * 0.055],
                    yellow,
                );
                block(
                    [0.0, 0.025 * height, width * z],
                    [length * 0.58, height * 0.05, width * 0.13],
                    DARK,
                );
            }
            block(
                [0.0, height * 0.92, 0.0],
                [length * 0.11, height * 0.07, width],
                DRIVE,
            );
            block(
                [0.0, top - thickness * 0.52, 0.0],
                [length, thickness, width],
                DRIVE,
            );
            for stripe in -5..=5 {
                block(
                    [length * stripe as f32 / 12.0, top, 0.0],
                    [length * 0.049, thickness * 0.28, width * 0.9],
                    stainless,
                );
            }
        }
        Equipment::Palletizer => {
            let layout = PalletizerLayout::new(size.to_array());
            for (at, deck) in [
                (layout.intake, layout.intake_deck),
                (layout.pallet, layout.pallet_deck),
            ] {
                block([at[0], at[1] - deck[1] * 0.5, at[2]], deck, DRIVE);
                for stripe in -4..=4 {
                    block(
                        [at[0] + deck[0] * stripe as f32 / 10.0, at[1], at[2]],
                        [deck[0] * 0.062, deck[1] * 0.20, deck[2] * 0.93],
                        stainless,
                    );
                }
            }
            for x in [-0.43, 0.43] {
                for z in [-0.48, 0.48] {
                    block(
                        [length * x, height * 0.48, width * z],
                        [length * 0.036, height * 0.96, width * 0.056],
                        yellow,
                    );
                }
            }
            for z in [-0.48, 0.48] {
                block(
                    [0.0, height * 0.93, width * z],
                    [length * 0.87, height * 0.063, width * 0.073],
                    DRIVE,
                );
            }
            block(
                [0.0, height * 0.86, 0.0],
                [length * 0.16, height * 0.065, width * 0.91],
                stainless,
            );
            block(
                [0.0, height * 0.81, 0.0],
                [length * 0.15, height * 0.065, width * 0.19],
                if on("pallet_busy") { ACTIVE } else { DARK },
            );
        }
        Equipment::StackerCrane => {
            let layout = CraneLayout::new(size.to_array());
            let deck = layout.shelf_deck();
            for slot in 0..CRANE_SLOTS {
                let [x, y, z] = layout.shelf(slot);
                block([x, y - deck[1] * 0.5, z], deck, stainless);
                block(
                    [x, y - deck[1], z - deck[2] * 0.48],
                    [deck[0], deck[1], width * 0.028],
                    DRIVE,
                );
            }
            let first = layout.shelf(0);
            let last = layout.shelf(CRANE_SLOTS - 1);
            for index in 0..=3 {
                let x = first[0] - length * 0.14 + length * 0.28 * index as f32;
                for z in [first[2] - deck[2] * 0.49, first[2] + deck[2] * 0.49] {
                    let top = last[1] + height * 0.15;
                    block(
                        [x, top * 0.5, z],
                        [length * 0.013, top, width * 0.032],
                        DRIVE,
                    );
                }
            }
            let [ix, iy, iz] = layout.exchange();
            block([ix, iy - deck[1] * 0.5, iz], deck, yellow);
            block(
                [0.0, height * 0.024, iz],
                [length, height * 0.048, width * 0.075],
                DARK,
            );
            let [x, y, z] = if preview {
                [ix, iy, iz]
            } else {
                [
                    read("crane_col_m"),
                    read("crane_lift_m"),
                    read("crane_fork_m"),
                ]
            };
            block(
                [x, height * 0.46, iz],
                [length * 0.025, height * 0.91, width * 0.056],
                yellow,
            );
            block(
                [x, y - height * 0.026, iz],
                [length * 0.10, height * 0.062, width * 0.15],
                DARK,
            );
            for side in [-0.04, 0.04] {
                block(
                    [x + length * side, y - height * 0.012, (z + iz) * 0.5],
                    [
                        length * 0.024,
                        height * 0.023,
                        (z - iz).abs() + width * 0.23,
                    ],
                    stainless,
                );
            }
        }
        _ => unreachable!("legacy equipment has its own model"),
    }
}
