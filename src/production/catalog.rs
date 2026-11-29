pub const RFID_RANGE_M: f32 = 1.5;
pub const VISION_RANGE_M: f32 = 2.5;
pub const ENCODER_METRES_PER_COUNT: f64 = 0.025;
pub const PALLET_PRODUCT: &str = "pallet";
pub const PALLET_SLOTS: usize = 8;
pub const CRANE_SLOTS: usize = 9;

pub fn lift_stroke(height: f32) -> f32 {
    height * 0.75
}

pub fn lift_deck_y(height: f32) -> f32 {
    height * 0.12
}

#[derive(Clone, Copy)]
pub struct PalletizerLayout {
    pub intake: [f32; 3],
    pub pallet: [f32; 3],
    pub intake_deck: [f32; 3],
    pub pallet_deck: [f32; 3],
}

impl PalletizerLayout {
    pub fn new([length, height, width]: [f32; 3]) -> Self {
        let deck = height * 0.06;
        let surface = height * 0.30;
        Self {
            intake: [-length * 0.30, surface, 0.0],
            pallet: [length * 0.22, surface, 0.0],
            intake_deck: [length * 0.36, deck, width * 0.78],
            pallet_deck: [length * 0.52, deck, width * 0.92],
        }
    }
}

#[derive(Clone, Copy)]
pub struct CraneLayout {
    size: [f32; 3],
}

impl CraneLayout {
    pub fn new(size: [f32; 3]) -> Self {
        Self { size }
    }

    pub fn exchange(self) -> [f32; 3] {
        let [length, height, width] = self.size;
        [-length * 0.37, height * 0.10, -width * 0.26]
    }

    pub fn shelf(self, slot: usize) -> [f32; 3] {
        let [length, height, width] = self.size;
        [
            (slot % 3) as f32 * length * 0.28 - length * 0.17,
            height * (0.13 + (slot / 3) as f32 * 0.29),
            width * 0.27,
        ]
    }

    pub fn shelf_deck(self) -> [f32; 3] {
        let [length, height, width] = self.size;
        [length * 0.26, height * 0.022, width * 0.39]
    }

    pub fn clearance(self) -> f32 {
        self.size[1] * 0.25
    }
}
