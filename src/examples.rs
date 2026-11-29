#[cfg(any(feature = "studio", feature = "web", test))]
use crate::project::Project;

pub struct Example {
    pub id: &'static str,
    pub title: &'static str,
    pub json: &'static str,
}

#[cfg(any(feature = "studio", feature = "web", test))]
impl Example {
    pub fn project(&self) -> serde_json::Result<Project> {
        serde_json::from_str(self.json)
    }
}

pub const PRODUCTION_CELL: Example = Example {
    id: "production-cell",
    title: "Production cell",
    json: include_str!("../examples/production-cell.json"),
};

pub const PROJECTS: &[Example] = &[
    PRODUCTION_CELL,
    HANDOFF_SCENE,
    Example {
        id: "sorting",
        title: "Parcel sorting",
        json: include_str!("../examples/sorting.json"),
    },
    Example {
        id: "catalog-devices",
        title: "Catalog equipment",
        json: include_str!("../examples/catalog-devices.json"),
    },
    Example {
        id: "flow-alignment",
        title: "Flow alignment",
        json: include_str!("../examples/flow-alignment.json"),
    },
    Example {
        id: "heated-tank",
        title: "Tank temperature control",
        json: include_str!("../examples/heated-tank.json"),
    },
    Example {
        id: "water-treatment-filling",
        title: "Filtration, heat exchange and filling",
        json: include_str!("../examples/water-treatment-filling.json"),
    },
    Example {
        id: "glycol-cooling",
        title: "Glycol cooling circuit",
        json: include_str!("../examples/glycol-cooling.json"),
    },
    Example {
        id: "pneumatic-pusher",
        title: "Pneumatic pusher",
        json: include_str!("../examples/pneumatic-pusher.json"),
    },
    Example {
        id: "steam-water-heating",
        title: "Steam water heating",
        json: include_str!("../examples/steam-water-heating.json"),
    },
];

#[cfg(any(feature = "studio", feature = "web"))]
pub fn project_description(id: &str) -> &'static str {
    match id {
        "production-cell" => "Machining, inspection and robot sorting",
        "handoff-scene" => "Material handoff between two machines",
        "sorting" => "Conveyors, sensors and parcel sorting",
        "catalog-devices" => "Inspect, lift, palletize and store loads",
        "flow-alignment" => "Align parts along a conveyor",
        "heated-tank" => "Control water level and temperature",
        "water-treatment-filling" => "Treat, heat and bottle water",
        "glycol-cooling" => "Cool water with a closed glycol loop",
        "steam-water-heating" => "Heat water with steam and drain condensate",
        "pneumatic-pusher" => "Charge a receiver and operate a spring-return cylinder",
        _ => "",
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub const DES_LINE: Example = Example {
    id: "des-line",
    title: "Two machines and a buffer",
    json: include_str!("../examples/des-line.json"),
};
#[cfg(not(target_arch = "wasm32"))]
pub const DES_ASSEMBLY: Example = Example {
    id: "des-assembly",
    title: "Parallel assembly",
    json: include_str!("../examples/des-assembly.json"),
};

#[cfg(not(target_arch = "wasm32"))]
pub const DES_HANDOFF: Example = Example {
    id: "handoff-des",
    title: "Handoff between machines",
    json: include_str!("../examples/handoff-des.json"),
};
pub const HANDOFF_SCENE: Example = Example {
    id: "handoff-scene",
    title: "Handoff scene example",
    json: include_str!("../examples/handoff-scene.json"),
};
#[cfg(not(target_arch = "wasm32"))]
pub const HANDOFF_LATE_SCRIPT: Example = Example {
    id: "handoff-late-script",
    title: "Delay receiving machine",
    json: include_str!("../examples/handoff-late-script.json"),
};
#[cfg(not(target_arch = "wasm32"))]
const SORTING_SCRIPT: Example = Example {
    id: "divert-first",
    title: "Divert the first parcel",
    json: include_str!("../examples/divert-first.json"),
};
#[cfg(not(target_arch = "wasm32"))]
const HEATED_TANK_SCRIPT: Example = Example {
    id: "heated-tank-scenario",
    title: "Tank command script",
    json: include_str!("../examples/heated-tank-scenario.json"),
};

#[cfg(not(target_arch = "wasm32"))]
pub const SCENARIOS: &[Example] = &[DES_LINE, DES_ASSEMBLY, DES_HANDOFF];
#[cfg(not(target_arch = "wasm32"))]
const COMMAND_SCRIPTS: &[Example] = &[HANDOFF_LATE_SCRIPT, SORTING_SCRIPT, HEATED_TANK_SCRIPT];

#[cfg(not(target_arch = "wasm32"))]
pub fn catalog() -> impl Iterator<Item = (&'static str, &'static Example)> {
    [
        ("des", SCENARIOS),
        ("physical", PROJECTS),
        ("commands", COMMAND_SCRIPTS),
    ]
    .into_iter()
    .flat_map(|(kind, rows)| rows.iter().map(move |example| (kind, example)))
}
