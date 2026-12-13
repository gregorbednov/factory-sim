use super::*;
use anyhow::bail;
use factory_controller::{ControllerVariables, ExtendedValue, matches_type};
use libloading::Library;
use sha2::{Digest, Sha256};
use std::ffi::c_char;
use std::sync::OnceLock;

type Version = unsafe extern "C" fn(*mut u8, u32) -> u32;
type GoMaxProcs = unsafe extern "C" fn(u32, *mut u32, *mut c_char, u32) -> i32;
type Create = unsafe extern "C" fn(*const u8, u32, *mut u64, *mut c_char, u32) -> i32;
type CreatePrepared = unsafe extern "C" fn(u64, *mut u64, *mut c_char, u32) -> i32;
type Destroy = unsafe extern "C" fn(u64, *mut c_char, u32) -> i32;
type Scan = unsafe extern "C" fn(u64, u64, *mut f64, u32, *mut c_char, u32) -> i32;
type ScanTyped = unsafe extern "C" fn(u64, u64, *mut WireValue, u32, *mut c_char, u32) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WireValue {
    kind: u32,
    reserved: u32,
    bits: u64,
}

impl From<Value> for WireValue {
    fn from(value: Value) -> Self {
        let kind = value.kind().wire_kind();
        let bits = match value {
            Value::Bool(value) => u64::from(value),
            Value::Int(value) => value as i64 as u64,
            Value::Float(value) => u64::from(value.to_bits()),
            Value::Extended(value) => value.bits(),
        };
        Self {
            kind,
            reserved: 0,
            bits,
        }
    }
}

impl WireValue {
    fn decode(self, kind: ValueType) -> Result<Value> {
        ensure!(
            self.reserved == 0 && self.kind == kind.wire_kind(),
            "invalid Nautilus output type or flags"
        );
        let bits = self.bits;
        let extended = match kind {
            ValueType::Bool => {
                ensure!(bits <= 1, "invalid Nautilus BOOL output");
                return Ok(Value::Bool(bits == 1));
            }
            ValueType::Int => return Ok(Value::Int(i32::try_from(bits as i64)?)),
            ValueType::Float => {
                let value = f32::from_bits(u32::try_from(bits)?);
                ensure!(value.is_finite(), "nonfinite Nautilus REAL output");
                return Ok(Value::Float(value));
            }
            ValueType::I16 => ExtendedValue::I16(i16::try_from(bits as i64)?),
            ValueType::I64 => ExtendedValue::I64(bits as i64),
            ValueType::U16 => ExtendedValue::U16(u16::try_from(bits)?),
            ValueType::U32 => ExtendedValue::U32(u32::try_from(bits)?),
            ValueType::U64 => ExtendedValue::U64(bits),
            ValueType::F64 => {
                let value = f64::from_bits(bits);
                ensure!(value.is_finite(), "nonfinite Nautilus LREAL output");
                ExtendedValue::F64(value)
            }
            ValueType::Time => ExtendedValue::Time(bits),
        };
        Ok(Value::Extended(extended))
    }
}

enum ScanImage {
    Legacy {
        scan: Scan,
        values: Vec<f64>,
    },
    Typed {
        scan: ScanTyped,
        values: Vec<WireValue>,
    },
}

impl ScanImage {
    fn write(&mut self, index: usize, value: Value) -> Result<()> {
        match self {
            Self::Legacy { values, .. } => {
                values[index] = match value {
                    Value::Bool(value) => u8::from(value).into(),
                    Value::Float(value) => value.into(),
                    Value::Int(value) => value.into(),
                    Value::Extended(_) => {
                        bail!("installed Nautilus adapter needs the typed scan API")
                    }
                };
            }
            Self::Typed { values, .. } => values[index] = value.into(),
        }
        Ok(())
    }

    fn read(&self, index: usize, kind: ValueType) -> Result<Value> {
        match self {
            Self::Legacy { values, .. } => {
                let value = values[index];
                Ok(match kind {
                    ValueType::Bool => Value::Bool(value != 0.),
                    ValueType::Int => Value::Int(value as i32),
                    ValueType::Float => Value::Float(value as f32),
                    _ => bail!("installed Nautilus adapter needs the typed scan API"),
                })
            }
            Self::Typed { values, .. } => values[index].decode(kind),
        }
    }

    fn run(&mut self, handle: u64, tick: u64, count: u32) -> Result<()> {
        checked(|msg, n| unsafe {
            match self {
                Self::Legacy { scan, values } => {
                    scan(handle, tick, values.as_mut_ptr(), count, msg, n)
                }
                Self::Typed { scan, values } => {
                    scan(handle, tick, values.as_mut_ptr(), count, msg, n)
                }
            }
        })
    }
}

type GetSchema = unsafe extern "C" fn(
    u64,
    *mut WirePort,
    u32,
    *mut u8,
    u32,
    *mut u32,
    *mut u32,
    *mut c_char,
    u32,
) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct WirePort {
    signal_id: u32,
    direction: u32,
    wire_kind: u32,
    iec_kind: u32,
    name_offset: u32,
    name_length: u32,
}

type GetSchedule =
    unsafe extern "C" fn(u64, *mut WireTask, u32, *mut u32, *mut u32, *mut c_char, u32) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct WireTask {
    task_id: u32,
    period_ticks: u32,
    interval_ns: u64,
}

type Inspect = unsafe extern "C" fn(u64, *mut u8, u32, *mut u32, *mut c_char, u32) -> i32;

struct PreparationApi {
    prepare: Create,
    instantiate: CreatePrepared,
}

struct Api {
    artifact_sha256: String,
    create: Create,
    preparation: Option<PreparationApi>,
    max_clock_hz: u32,
    destroy: Destroy,
    scan: Scan,
    scan_typed: Option<ScanTyped>,
    go_max_procs: Option<GoMaxProcs>,
    get_schedule: Option<GetSchedule>,
    get_schema: Option<GetSchema>,
    inspect: Option<Inspect>,
}

impl Api {
    fn load() -> Result<Self> {
        let file = libloading::library_filename("factory_nautilus");
        let path = std::env::current_exe()?.with_file_name(file);
        let image = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let artifact_sha256 = format!("{:x}", Sha256::digest(image));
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
            let prepare = library.get::<Create>(b"plc_prepare").ok();
            let instantiate = library.get::<CreatePrepared>(b"plc_create_prepared").ok();
            Ok(Self {
                artifact_sha256,
                create: *library.get(b"plc_create")?,
                preparation: prepare.zip(instantiate).map(|(prepare, instantiate)| {
                    PreparationApi {
                        prepare: *prepare,
                        instantiate: *instantiate,
                    }
                }),
                max_clock_hz: library
                    .get::<unsafe extern "C" fn() -> u32>(b"plc_max_clock_hz")
                    .map_or(0, |maximum| maximum()),
                destroy: *library.get(b"plc_destroy")?,
                scan: *library.get(b"plc_scan")?,
                scan_typed: library
                    .get::<ScanTyped>(b"plc_scan_typed_v1")
                    .ok()
                    .map(|symbol| *symbol),
                go_max_procs: library
                    .get::<GoMaxProcs>(b"plc_go_max_procs")
                    .ok()
                    .map(|symbol| *symbol),
                get_schedule: library
                    .get::<GetSchedule>(b"plc_get_schedule_v1")
                    .ok()
                    .map(|symbol| *symbol),
                get_schema: library
                    .get::<GetSchema>(b"plc_get_schema_v1")
                    .ok()
                    .map(|symbol| *symbol),
                inspect: library
                    .get::<Inspect>(b"plc_inspect")
                    .ok()
                    .map(|symbol| *symbol),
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

pub(super) fn configure_go_budget(
    rust_workers: usize,
    requested: Option<std::num::NonZeroU32>,
) -> Result<Option<u32>> {
    let api = match api() {
        Ok(api) => api,
        Err(error) if requested.is_some() => return Err(error),
        Err(_) => return Ok(None),
    };
    let Some(set_budget) = api.go_max_procs else {
        ensure!(
            requested.is_none(),
            "this Nautilus library does not support --go-max-procs"
        );
        return Ok(None);
    };
    let call = |limit| {
        let mut actual = 0;
        checked(|msg, n| unsafe { set_budget(limit, &mut actual, msg, n) })?;
        ensure!(actual > 0, "Nautilus returned an invalid Go CPU budget");
        Ok(actual)
    };
    if let Some(requested) = requested {
        return call(requested.get()).map(Some);
    }
    let current = call(0)?;
    let budget = rust_workers.max(1).min(current as usize) as u32;
    if std::env::var_os("GOMAXPROCS").is_none() && budget < current {
        return call(budget).map(Some);
    }
    Ok(Some(current))
}

pub(super) struct Nautilus;
struct Instance {
    api: &'static Api,
    handle: u64,
    ports: Vec<Binding>,
    image: ScanImage,
    seen_inputs: Vec<bool>,
    sensor_count: usize,
}
fn validate_signal_value(value: Value) -> Result<()> {
    match value {
        Value::Extended(ExtendedValue::U64(value)) => ensure!(
            value <= i64::MAX as u64,
            "Nautilus ULINT value {value} exceeds INT64_MAX"
        ),
        Value::Extended(ExtendedValue::Time(nanos)) => ensure!(
            nanos.is_multiple_of(1_000_000),
            "Nautilus TIME value {nanos} ns must be a whole number of milliseconds"
        ),
        _ => {}
    }
    Ok(())
}

impl Backend for Nautilus {
    fn starter_program(&self) -> &'static str {
        "PROGRAM Main\nEND_PROGRAM"
    }
    fn version(&self) -> &'static str {
        include_str!("../../adapters/nautilus/REVISION").trim()
    }
    fn artifact_sha256(&self) -> Option<&'static str> {
        api().ok().map(|api| api.artifact_sha256.as_str())
    }
    fn id(&self) -> &'static str {
        "nautilus"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            inspect_variables: api().is_ok_and(|api| api.inspect.is_some()),
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn validate_signal_value(&self, value: Value) -> Result<()> {
        validate_signal_value(value)
    }
    fn create_at_hz(&self, config: &Config, hz: u32) -> Result<Box<dyn SoftPlc>> {
        Definition::new(config, hz)?.instantiate(0)
    }
    fn prepare(&self, config: &Config, hz: u32) -> Result<Option<Box<dyn ControllerProgram>>> {
        Ok(Some(Box::new(Definition::new(config, hz)?)))
    }
}

struct PreparedHandle {
    api: &'static Api,
    handle: u64,
}

impl Drop for PreparedHandle {
    fn drop(&mut self) {
        let _ = checked(|msg, n| unsafe { (self.api.destroy)(self.handle, msg, n) });
    }
}

struct Definition {
    bytes: Vec<u8>,
    size: u32,
    ports: Vec<Binding>,
    hz: u32,
    schedule: Vec<WireTask>,
    prepared: OnceLock<Result<PreparedHandle, String>>,
}

impl Definition {
    fn new(config: &Config, hz: u32) -> Result<Self> {
        for (name, &value) in &config.initial {
            validate_signal_value(value).with_context(|| format!("initial variable {name}"))?;
        }
        let clock = ClockRate::new(hz)?;
        let schedule = config
            .scan_schedule()?
            .tasks()
            .iter()
            .map(|task| {
                let period_ticks = task.period_ticks.get();
                Ok(WireTask {
                    task_id: task.id,
                    period_ticks,
                    interval_ns: clock.elapsed(u64::from(period_ticks))?.0,
                })
            })
            .collect::<Result<_>>()?;
        let mut definition = serde_json::to_value(config)?;
        definition["clock_hz"] = hz.into();
        let bytes = serde_json::to_vec(&definition)?;
        let size = bytes.len().try_into()?;
        Ok(Self {
            bytes,
            size,
            ports: config.bindings.clone(),
            hz,
            schedule,
            prepared: OnceLock::new(),
        })
    }
}

impl ControllerProgram for Definition {
    fn instantiate(&self, _: u64) -> Result<Box<dyn SoftPlc>> {
        let api = api()?;
        let hz = self.hz;
        ensure!(
            hz > 0 && (hz == crate::sim::HZ || hz <= api.max_clock_hz),
            "installed Nautilus adapter cannot use the requested {hz} Hz timebase"
        );
        ensure!(
            api.scan_typed.is_some()
                || self.ports.iter().all(|port| !port.value_type.is_extended()),
            "installed Nautilus adapter needs the typed scan API"
        );
        let mut handle = 0;
        if let Some(preparation) = &api.preparation {
            let prepared = self
                .prepared
                .get_or_init(|| {
                    let mut handle = 0;
                    checked(|msg, n| unsafe {
                        (preparation.prepare)(self.bytes.as_ptr(), self.size, &mut handle, msg, n)
                    })
                    .map(|()| PreparedHandle { api, handle })
                    .map_err(|error| format!("{error:#}"))
                })
                .as_ref()
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            checked(|msg, n| unsafe {
                (preparation.instantiate)(prepared.handle, &mut handle, msg, n)
            })?;
        } else {
            checked(|msg, n| unsafe {
                (api.create)(self.bytes.as_ptr(), self.size, &mut handle, msg, n)
            })?;
        }
        let instance = Instance {
            api,
            handle,
            seen_inputs: vec![false; self.ports.len()],
            sensor_count: self
                .ports
                .iter()
                .filter(|port| port.direction == Direction::Sensor)
                .count(),
            ports: self.ports.clone(),
            image: match api.scan_typed {
                Some(scan) => ScanImage::Typed {
                    scan,
                    values: vec![WireValue::default(); self.ports.len()],
                },
                None => ScanImage::Legacy {
                    scan: api.scan,
                    values: vec![0.; self.ports.len()],
                },
            },
        };
        instance.check_schema()?;
        instance.check_schedule(hz, &self.schedule)?;
        Ok(Box::new(instance))
    }
}

impl Instance {
    fn check_schema(&self) -> Result<()> {
        let Some(read) = self.api.get_schema else {
            return Ok(());
        };
        let mut actual = vec![WirePort::default(); self.ports.len()];
        let mut names = vec![0; self.ports.iter().map(|port| port.signal.len()).sum()];
        let capacity = actual.len().try_into()?;
        let name_capacity = names.len().try_into()?;
        let (mut count, mut name_count) = (0, 0);
        checked(|msg, n| unsafe {
            read(
                self.handle,
                actual.as_mut_ptr(),
                capacity,
                names.as_mut_ptr(),
                name_capacity,
                &mut count,
                &mut name_count,
                msg,
                n,
            )
        })?;
        ensure!(
            count == capacity && name_count == name_capacity,
            "Nautilus signal schema returned {count} records and {name_count} name bytes, expected {capacity} and {name_capacity}"
        );
        let mut offset = 0;
        for (index, (record, port)) in actual.iter().zip(&self.ports).enumerate() {
            let signal = port.signal.as_bytes();
            let kind = port.value_type.wire_kind();
            // The legacy float binding projects either REAL or LREAL onto a REAL wire value.
            let declared_kind = record.iec_kind == kind
                || (port.value_type == ValueType::Float
                    && record.iec_kind == ValueType::F64.wire_kind());
            let direction = match port.direction {
                Direction::Sensor => 1,
                Direction::Actuator => 2,
            };
            let end = offset + signal.len();
            ensure!(
                record.signal_id as usize == index
                    && record.direction == direction
                    && record.wire_kind == kind
                    && declared_kind
                    && record.name_offset as usize == offset
                    && record.name_length as usize == signal.len()
                    && names[offset..end] == *signal,
                "Nautilus signal schema mismatch at port {index} ({})",
                port.signal
            );
            offset = end;
        }
        Ok(())
    }

    fn check_schedule(&self, expected_hz: u32, expected: &[WireTask]) -> Result<()> {
        let Some(read) = self.api.get_schedule else {
            return Ok(());
        };
        let mut actual = vec![WireTask::default(); expected.len()];
        let capacity = actual.len().try_into()?;
        let (mut count, mut hz) = (0, 0);
        checked(|msg, n| unsafe {
            read(
                self.handle,
                actual.as_mut_ptr(),
                capacity,
                &mut count,
                &mut hz,
                msg,
                n,
            )
        })?;
        ensure!(
            hz == expected_hz,
            "Nautilus schedule timebase is {hz} Hz, expected {expected_hz} Hz"
        );
        ensure!(
            count == capacity,
            "Nautilus schedule contains {count} tasks, expected {capacity}"
        );
        for (index, (&task, &expected)) in actual.iter().zip(expected).enumerate() {
            ensure!(
                task == expected,
                "Nautilus schedule mismatch at task {index}: {task:?}, expected {expected:?}"
            );
        }
        Ok(())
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
    fn inspect_variables(&self) -> Result<Option<ControllerVariables>> {
        const MAX_BYTES: usize = 1024 * 1024;
        let Some(inspect) = self.api.inspect else {
            return Ok(None);
        };
        let mut buffer = vec![0; 4096];
        let mut used = 0;
        let read = |buffer: &mut [u8], used: &mut u32| {
            checked(|msg, n| unsafe {
                inspect(
                    self.handle,
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    used,
                    msg,
                    n,
                )
            })
        };
        read(&mut buffer, &mut used)?;
        let required = used as usize;
        ensure!(required <= MAX_BYTES, "controller inspection exceeds 1 MiB");
        if required > buffer.len() {
            buffer.resize(required, 0);
            read(&mut buffer, &mut used)?;
        }
        let payload = buffer
            .get(..used as usize)
            .context("controller inspection size changed")?;
        Ok(Some(
            serde_json::from_slice(payload).context("invalid controller inspection")?,
        ))
    }

    fn scan(
        &mut self,
        tick: u64,
        inputs: &[(usize, Value)],
        outputs: &mut Vec<(usize, Value)>,
    ) -> Result<()> {
        self.seen_inputs.fill(false);
        for &(i, v) in inputs {
            let port = self.ports.get(i).context("unknown Nautilus input")?;
            ensure!(
                port.direction == Direction::Sensor
                    && matches_type(v, port.value_type)
                    && !std::mem::replace(&mut self.seen_inputs[i], true),
                "invalid input {}",
                port.signal
            );
            self.image.write(i, v)?;
        }
        ensure!(inputs.len() == self.sensor_count, "incomplete input image");
        self.image
            .run(self.handle, tick, self.ports.len().try_into()?)?;
        let start = outputs.len();
        for (index, port) in self.ports.iter().enumerate() {
            if port.direction == Direction::Actuator {
                match self.image.read(index, port.value_type) {
                    Ok(value) => outputs.push((index, value)),
                    Err(error) => {
                        outputs.truncate(start);
                        return Err(error).with_context(|| format!("output {}", port.signal));
                    }
                }
            }
        }
        Ok(())
    }
}
