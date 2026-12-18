#[cfg(any(feature = "studio", feature = "web", test))]
use crate::project::Project;

pub struct Example {
    pub id: &'static str,
    pub title: &'static str,
    pub json: &'static str,
    #[cfg(not(target_arch="wasm32"))]
    pub archive: &'static [u8],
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
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/production-cell.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/production-cell.json")),
};

pub const PROJECTS: &[Example] = &[
    PRODUCTION_CELL,
    HANDOFF_SCENE,
    Example {
        id: "sorting",
        title: "Parcel sorting",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/sorting.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/sorting.json")),
    },
    Example {
        id: "catalog-devices",
        title: "Catalog equipment",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/catalog-devices.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/catalog-devices.json")),
    },
    Example {
        id: "flow-alignment",
        title: "Flow alignment",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/flow-alignment.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/flow-alignment.json")),
    },
    Example {
        id: "heated-tank",
        title: "Tank temperature control",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/heated-tank.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/heated-tank.json")),
    },
    Example {
        id: "water-treatment-filling",
        title: "Filtration, heat exchange and filling",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/water-treatment-filling.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/water-treatment-filling.json")),
    },
    Example {
        id: "glycol-cooling",
        title: "Glycol cooling circuit",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/glycol-cooling.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/glycol-cooling.json")),
    },
    Example {
        id: "pneumatic-pusher",
        title: "Pneumatic pusher",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/pneumatic-pusher.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/pneumatic-pusher.json")),
    },
    Example {
        id: "steam-water-heating",
        title: "Steam water heating",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/steam-water-heating.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/steam-water-heating.json")),
    },
    Example {
        id: "fast-and-precise-machines",
        title: "Fast and precise machines",
        #[cfg(not(target_arch="wasm32"))]
        archive: include_bytes!("../examples/fast-and-precise-machines.factory"),
        json: include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")),
    },
];

#[cfg(any(feature = "studio", feature = "web"))]
pub fn project_description(id: &str) -> &'static str {
    match id {
        "production-cell" => "Machining, inspection and robot sorting",
        "handoff-scene" => "Material handoff between two machines",
        "fast-and-precise-machines" => "Compare two strategies for 8 good parts in 1100 ms",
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
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/des-line.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/des-line.planning.json")),
};
#[cfg(not(target_arch = "wasm32"))]
pub const DES_ASSEMBLY: Example = Example {
    id: "des-assembly",
    title: "Parallel assembly",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/des-assembly.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/des-assembly.planning.json")),
};

#[cfg(not(target_arch = "wasm32"))]
pub const DES_HANDOFF: Example = Example {
    id: "handoff-des",
    title: "Handoff between machines",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/handoff-des.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/handoff-des.planning.json")),
};
pub const HANDOFF_SCENE: Example = Example {
    id: "handoff-scene",
    title: "Handoff scene example",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/handoff-scene.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/handoff-scene.json")),
};
#[cfg(not(target_arch = "wasm32"))]
pub const HANDOFF_LATE_SCRIPT: Example = Example {
    id: "handoff-late-script",
    title: "Delay receiving machine",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/handoff-late-script.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/handoff-late-script.json")),
};
#[cfg(not(target_arch = "wasm32"))]
const SORTING_SCRIPT: Example = Example {
    id: "divert-first",
    title: "Divert the first parcel",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/divert-first.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/divert-first.json")),
};
#[cfg(not(target_arch = "wasm32"))]
const HEATED_TANK_SCRIPT: Example = Example {
    id: "heated-tank-scenario",
    title: "Tank command script",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/heated-tank-scenario.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/heated-tank-scenario.json")),
};

#[cfg(not(target_arch = "wasm32"))]
pub const SCENARIOS: &[Example] = &[DES_LINE, DES_ASSEMBLY, DES_HANDOFF];
#[cfg(not(target_arch = "wasm32"))]
const COMMAND_SCRIPTS: &[Example] = &[HANDOFF_LATE_SCRIPT, SORTING_SCRIPT, HEATED_TANK_SCRIPT];

#[cfg(not(target_arch = "wasm32"))]
const EQUIPMENT: &[Example] = &[Example {
    id:"sorting-pusher.equipment",
    title:"Sorting pusher",
    #[cfg(not(target_arch="wasm32"))]
    archive: include_bytes!("../examples/sorting-pusher.equipment.factory"),
    json: include_str!(concat!(env!("OUT_DIR"), "/sorting-pusher.equipment.json")),
}];

#[cfg(not(target_arch = "wasm32"))]
pub fn catalog() -> impl Iterator<Item = (&'static str, &'static Example)> {
    [
        ("des", SCENARIOS),
        ("physical", PROJECTS),
        ("commands", COMMAND_SCRIPTS),
        ("equipment", EQUIPMENT),
    ]
    .into_iter()
    .flat_map(|(kind, rows)| rows.iter().map(move |example| (kind, example)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::des::{
        OutputMode,
        optimization::{self, Objective},
    };

    #[test]
    fn gallery_sample_compares_both_machine_strategies_on_one_plan() -> anyhow::Result<()> {
        let sample = PROJECTS
            .iter()
            .find(|s| s.id == "fast-and-precise-machines")
            .unwrap();
        let project = sample.project()?;
        project.validate()?;
        let scenario = project.production_model.unwrap();
        scenario.validate()?;
        let graph = scenario.technology.as_ref().unwrap();
        let system = graph.system.as_ref().unwrap();
        let mappings = system.legacy_material_candidates(graph);
        assert_eq!(mappings.len(), 2);
        assert!(mappings.iter().all(|m| m.candidates.len() == 1));
        let mut config = scenario.optimization_preset.clone().unwrap();
        assert_eq!(Some(config.target), scenario.target_good);
        assert_eq!(Some(config.horizon_ms), scenario.horizon_ms);
        for (goal, mode, hits) in [
            (Objective::Material, OutputMode::Good, 489),
            (Objective::Reliability, OutputMode::Fixed, 498),
        ] {
            config.objective = goal;
            let result = optimization::run(&scenario, config.clone(), |_, _| Ok(()))?;
            assert_eq!(result.winner.mode, mode);
            assert_eq!(
                (result.validation.hits, result.validation.trials),
                (hits, 500)
            );
        }
        Ok(())
    }
}
