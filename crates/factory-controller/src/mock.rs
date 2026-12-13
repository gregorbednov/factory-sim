use crate::Direction;
use crate::{
    Backend, Binding, Capabilities, Config, SoftPlc, TimeCapabilities, Value, matches_type,
};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

pub struct MockBackend;
struct Mock {
    ports: Vec<Binding>,
    rules: Vec<(usize, usize)>,
    image: Vec<Option<Value>>,
    input_count: usize,
}
impl Backend for MockBackend {
    fn starter_program(&self) -> &'static str {
        "{}"
    }
    fn version(&self) -> &'static str {
        "1"
    }
    fn id(&self) -> &'static str {
        "mock"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn create_at_hz(&self, config: &Config, _: u32) -> Result<Box<dyn SoftPlc>> {
        ensure!(
            config.tasks.is_empty() && config.libraries.is_empty() && config.initial.is_empty(),
            "mock does not support libraries or initial variables"
        );
        let mut mapping: BTreeMap<String, String> = serde_json::from_str(&config.program)
            .context("mock program expects an output-to-input JSON map")?;
        let mut rules = Vec::new();
        for (out, port) in config
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction == Direction::Actuator)
        {
            let src = mapping
                .remove(&port.signal)
                .with_context(|| format!("missing mock output {}", port.signal))?;
            let input = config
                .bindings
                .iter()
                .position(|p| {
                    p.signal == src
                        && p.direction == Direction::Sensor
                        && p.value_type == port.value_type
                })
                .context("incompatible mock input")?;
            rules.push((out, input));
        }
        ensure!(mapping.is_empty(), "unknown mock output");
        Ok(Box::new(Mock {
            ports: config.bindings.clone(),
            rules,
            image: vec![None; config.bindings.len()],
            input_count: config
                .bindings
                .iter()
                .filter(|p| p.direction == Direction::Sensor)
                .count(),
        }))
    }
}
impl SoftPlc for Mock {
    fn ports(&self) -> &[Binding] {
        &self.ports
    }
    fn scan(
        &mut self,
        _: u64,
        inputs: &[(usize, Value)],
        outputs: &mut Vec<(usize, Value)>,
    ) -> Result<()> {
        self.image.fill(None);
        for &(idx, val) in inputs {
            let port = self.ports.get(idx).context("unknown mock port")?;
            ensure!(
                port.direction == Direction::Sensor
                    && matches_type(val, port.value_type)
                    && self.image[idx].replace(val).is_none(),
                "invalid mock input {}",
                port.signal
            );
        }
        ensure!(
            inputs.len() == self.input_count,
            "incomplete mock input image"
        );
        for &(out, src) in &self.rules {
            outputs.push((out, self.image[src].context("missing mock input")?));
        }
        Ok(())
    }
}
