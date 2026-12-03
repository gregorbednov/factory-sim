//! Isolated, externally clocked equipment modules. No host imports or WASI.
use super::state_machine::{numeric, typed};
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use wasmi::{Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

const FUEL: u64 = 100_000;
const MAX_BYTES: usize = 1024 * 1024;

pub(super) struct Wasm;
struct Instance {
    store: Store<StoreLimits>,
    set_input: TypedFunc<(i32, f64), ()>,
    scan: TypedFunc<(i64, i32), i32>,
    get_output: TypedFunc<i32, f64>,
    ports: Vec<Binding>,
    hz: i32,
}

fn module_bytes(program: &str) -> Result<Vec<u8>> {
    ensure!(program.len() <= MAX_BYTES * 2, "equipment module too large");
    let bytes = if program.trim_start().starts_with('(') {
        program.as_bytes().to_vec()
    } else {
        STANDARD
            .decode(program.trim())
            .context("expected WAT or base64 WebAssembly")?
    };
    ensure!(bytes.len() <= MAX_BYTES, "equipment module too large");
    Ok(bytes)
}

fn instantiate(config: &Config, bytes: &[u8], hz: u32) -> Result<Instance> {
    ensure!(
        config.tasks.is_empty() && config.libraries.is_empty() && config.initial.is_empty(),
        "unsupported WebAssembly configuration"
    );
    let mut options = wasmi::Config::default();
    options.consume_fuel(true);
    let engine = Engine::new(&options);
    let module = Module::new(&engine, bytes)?;
    ensure!(
        module.imports().next().is_none(),
        "equipment module must be self-contained"
    );
    let limits = StoreLimitsBuilder::new()
        .memory_size(4 * 1024 * 1024)
        .table_elements(4096)
        .memories(1)
        .tables(1)
        .instances(1)
        .build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|limits| limits);
    store.set_fuel(FUEL)?;
    let instance = Linker::new(&engine).instantiate_and_start(&mut store, &module)?;
    Ok(Instance {
        set_input: instance.get_typed_func(&store, "set_input")?,
        scan: instance.get_typed_func(&store, "scan")?,
        get_output: instance.get_typed_func(&store, "get_output")?,
        ports: config.bindings.clone(),
        hz: hz.try_into()?,
        store,
    })
}

impl Backend for Wasm {
    fn id(&self) -> &'static str {
        "wasm"
    }
    fn version(&self) -> &'static str {
        "ABI 1 / wasmi 2.0.5"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn create(&self, c: &Config) -> Result<Box<dyn SoftPlc>> {
        self.create_at_hz(c, crate::sim::HZ)
    }
    fn create_at_hz(&self, c: &Config, hz: u32) -> Result<Box<dyn SoftPlc>> {
        let bytes = module_bytes(&c.program)?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let granted = std::env::var("FACTORY_TRUSTED_WASM_SHA256").unwrap_or_default();
        ensure!(
            granted
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case(&digest)),
            "WebAssembly module {digest} requires explicit permission in FACTORY_TRUSTED_WASM_SHA256"
        );
        Ok(Box::new(instantiate(c, &bytes, hz)?))
    }
}
impl SoftPlc for Instance {
    fn ports(&self) -> &[Binding] {
        &self.ports
    }
    fn scan(&mut self, tick: u64, inputs: &[(usize, Value)]) -> Result<Vec<(usize, Value)>> {
        self.store.set_fuel(FUEL)?;
        for &(i, value) in inputs {
            self.set_input
                .call(&mut self.store, (i.try_into()?, numeric(value)))?;
        }
        let status = self
            .scan
            .call(&mut self.store, (tick.try_into()?, self.hz))?;
        ensure!(status == 0, "WebAssembly scan returned {status}");
        self.ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction == Direction::Actuator)
            .map(|(i, p)| {
                let value = self.get_output.call(&mut self.store, i.try_into()?)?;
                Ok((i, typed(value, p.value_type)?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_equipment_modules_and_bounded_scan() -> Result<()> {
        let c: Config = serde_json::from_value(
            serde_json::json!({"id":"counter","period_ticks":2,"backend":"wasm","program":"",
            "bindings":[{"signal":"n","tag":"n","direction":"actuator","value_type":"int"}]}),
        )?;
        let wat=br#"(module (global $n (mut i32) (i32.const 0))
        (func (export "set_input") (param i32 f64))
        (func (export "scan") (param i64 i32) (result i32) global.get $n i32.const 1 i32.add global.set $n i32.const 0)
        (func (export "get_output") (param i32) (result f64) global.get $n f64.convert_i32_s))"#;
        let mut left = instantiate(&c, wat, 1000)?;
        let mut right = instantiate(&c, wat, 1000)?;
        assert_eq!(left.scan(2, &[])?, vec![(0, Value::Int(1))]);
        assert_eq!(left.scan(4, &[])?, vec![(0, Value::Int(2))]);
        assert_eq!(right.scan(2, &[])?, vec![(0, Value::Int(1))]);
        let slow = std::str::from_utf8(wat)?.replace(
            "global.get $n i32.const 1 i32.add global.set $n",
            "(loop $work (br $work))",
        );
        assert!(
            instantiate(&c, slow.as_bytes(), 1000)?
                .scan(2, &[])
                .is_err()
        );
        Ok(())
    }
}
