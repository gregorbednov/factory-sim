use super::*;
use anyhow::bail;
use libloading::Library;
use std::ffi::c_char;
use std::sync::OnceLock;

type Version = unsafe extern "C" fn(*mut u8, u32) -> u32;
type Create = unsafe extern "C" fn(*const u8, u32, *mut u64, *mut c_char, u32) -> i32;
type Destroy = unsafe extern "C" fn(u64, *mut c_char, u32) -> i32;
type Scan = unsafe extern "C" fn(u64, u64, *mut f64, u32, *mut c_char, u32) -> i32;

struct Api {
    create: Create,
    max_clock_hz: u32,
    destroy: Destroy,
    scan: Scan,
}

impl Api {
    fn load() -> Result<Self> {
        let file = libloading::library_filename("factory_nautilus");
        let path = std::env::current_exe()?.with_file_name(file);
        // A Go runtime cannot be unloaded safely. Keep even an incompatible
        // library resident once its initialization code has run.
        unsafe {
            let library =
                Library::new(&path).with_context(|| format!("load {}", path.display()))?;
            let library = Box::leak(Box::new(library));
            let mut rev = [0; 40];
            let version = library.get::<Version>(b"plc_version")?;
            ensure!(
                version(rev.as_mut_ptr(), 40) == 1
                    && rev.as_slice()
                        == include_str!("../../adapters/nautilus/REVISION")
                            .trim()
                            .as_bytes(),
                "incompatible Nautilus ABI or revision"
            );
            Ok(Self {
                create: *library.get(b"plc_create")?,
                max_clock_hz: library
                    .get::<unsafe extern "C" fn() -> u32>(b"plc_max_clock_hz")
                    .map_or(0, |maximum| maximum()),
                destroy: *library.get(b"plc_destroy")?,
                scan: *library.get(b"plc_scan")?,
            })
        }
    }
}

fn api() -> Result<&'static Api> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| Api::load().map_err(|e| format!("{e:#}")))
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))
}
fn checked(call: impl FnOnce(*mut c_char, u32) -> i32) -> Result<()> {
    let mut error = [0u8; 1024];
    let status = call(error.as_mut_ptr().cast(), error.len() as u32);
    if status != 0 {
        let n = error.iter().position(|v| *v == 0).unwrap_or(error.len());
        bail!("{}", String::from_utf8_lossy(&error[..n]))
    }
    Ok(())
}

pub(super) struct Nautilus;
struct Instance {
    api: &'static Api,
    handle: u64,
    ports: Vec<Binding>,
    image: Vec<f64>,
}
impl Backend for Nautilus {
    fn starter_program(&self) -> &'static str {
        "PROGRAM Main\nEND_PROGRAM"
    }
    fn version(&self) -> &'static str {
        include_str!("../../adapters/nautilus/REVISION").trim()
    }
    fn id(&self) -> &'static str {
        "nautilus"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn create(&self, config: &Config) -> Result<Box<dyn SoftPlc>> {
        self.create_at_hz(config, crate::sim::HZ)
    }
    fn create_at_hz(&self, config: &Config, hz: u32) -> Result<Box<dyn SoftPlc>> {
        let api = api()?;
        ensure!(
            hz > 0 && (hz == crate::sim::HZ || hz <= api.max_clock_hz),
            "installed Nautilus adapter cannot use the requested {hz} Hz timebase"
        );
        let mut definition = serde_json::to_value(config)?;
        definition["clock_hz"] = hz.into();
        let bytes = serde_json::to_vec(&definition)?;
        let size = bytes.len().try_into()?;
        let mut handle = 0;
        checked(|msg, n| unsafe { (api.create)(bytes.as_ptr(), size, &mut handle, msg, n) })?;
        Ok(Box::new(Instance {
            api,
            handle,
            ports: config.bindings.clone(),
            image: vec![0.; config.bindings.len()],
        }))
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        let _ = checked(|msg, n| unsafe { (self.api.destroy)(self.handle, msg, n) });
    }
}
impl SoftPlc for Instance {
    fn ports(&self) -> &[Binding] {
        &self.ports
    }
    fn scan(&mut self, tick: u64, inputs: &[(usize, Value)]) -> Result<Vec<(usize, Value)>> {
        let mut seen = BTreeSet::new();
        for &(i, v) in inputs {
            let port = self.ports.get(i).context("unknown Nautilus input")?;
            ensure!(
                port.direction == Direction::Sensor
                    && matches_type(v, port.value_type)
                    && seen.insert(i),
                "invalid input {}",
                port.signal
            );
            self.image[i] = match v {
                Value::Bool(b) => u8::from(b).into(),
                Value::Float(f) => f.into(),
                Value::Int(i) => i.into(),
            };
        }
        ensure!(
            seen.len()
                == self
                    .ports
                    .iter()
                    .filter(|p| p.direction == Direction::Sensor)
                    .count(),
            "incomplete input image"
        );
        let count = self.image.len().try_into()?;
        checked(|msg, n| unsafe {
            (self.api.scan)(self.handle, tick, self.image.as_mut_ptr(), count, msg, n)
        })?;
        Ok(self
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction == Direction::Actuator)
            .map(|(i, p)| {
                let x = self.image[i];
                (
                    i,
                    match p.value_type {
                        ValueType::Bool => Value::Bool(x != 0.),
                        ValueType::Int => Value::Int(x as i32),
                        ValueType::Float => Value::Float(x as f32),
                    },
                )
            })
            .collect())
    }
}
