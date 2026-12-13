use std::{
    sync::{
        Arc, RwLock,
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(any(feature = "mcp", feature = "studio"))]
use anyhow::ensure;
use anyhow::{Context, Result, anyhow};

use crate::{
    project::{Direction, Disconnect, Driver, Project, Value},
    sim::{HZ, Simulation, Snapshot},
};

pub enum Action {
    Run,
    Pause,
    #[cfg(any(feature = "mcp", feature = "studio"))]
    Reset,
    #[cfg(any(feature = "mcp", feature = "studio"))]
    Step(u32),
    #[cfg(feature = "studio")]
    SetPipes(Vec<crate::project::Pipe>),
    #[cfg(feature = "studio")]
    SetRobot(String, Option<crate::project::stand_robot::StandRobot>),
    #[cfg(feature = "studio")]
    SetSignalFault(String, Option<crate::project::signal_fault::SignalFault>),
    #[cfg(feature = "studio")]
    SetTagName(String, Option<String>),
    #[cfg(feature = "studio")]
    PlaybackSpeed(f64),
    #[cfg(feature = "studio")]
    InspectController(String),
    Write(Vec<(String, Value)>),
    DriverStatus {
        driver: String,
        status: String,
        disconnected: bool,
    },
    Shutdown,
}

struct Message {
    action: Action,
    reply: Option<mpsc::Sender<Result<()>>>,
}

#[derive(Clone)]
pub struct Handle {
    sender: SyncSender<Message>,
    snapshot: Arc<RwLock<Arc<Snapshot>>>,
}

impl Handle {
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.read().unwrap().clone()
    }

    #[cfg(feature = "studio")]
    pub(crate) fn request_controller_inspection(&self, id: String) -> bool {
        self.sender.try_send(Message {
            action: Action::InspectController(id),
            reply: None,
        }).is_ok()
    }

    pub fn execute(&self, action: Action) -> Result<()> {
        let (send, receive) = mpsc::channel();
        self.sender
            .try_send(Message {
                action,
                reply: Some(send),
            })
            .map_err(|e| anyhow!("simulation command queue: {e}"))?;
        receive.recv().context("simulation stopped")?
    }
}

pub struct Runtime {
    pub handle: Handle,
    thread: Option<JoinHandle<()>>,
}

impl Runtime {
    pub fn new(mut simulation: Simulation) -> Result<Self> {
        #[cfg(feature = "studio")]
        {
            simulation.monitor_controller_scans = true;
        }
        for driver in simulation.project.drivers.clone() {
            simulation.drivers.insert(
                driver.id.clone(),
                if driver.enabled {
                    "starting"
                } else {
                    "disabled"
                }
                .into(),
            );
            if driver.enabled {
                for id in driver.mapped_tags() {
                    if simulation.project.tags()[id].direction == Direction::Actuator {
                        simulation.stale(id, false);
                    }
                }
            }
        }
        let snapshot = Arc::new(RwLock::new(Arc::new(simulation.snapshot())));
        let published = snapshot.clone();
        let (sender, receiver) = mpsc::sync_channel::<Message>(256);
        let thread = thread::Builder::new()
            .name("factory-simulation".into())
            .spawn(move || {
                let mut clock = TickClock::new(Instant::now(), 1.0);
                let mut published_tick = simulation.tick;
                loop {
                    if simulation.running {
                        for _ in 0..clock.take_due(Instant::now()) {
                            if let Err(error) = simulation.controlled_step() {
                                simulation.running = false;
                                simulation
                                    .drivers
                                    .insert("SoftPLC".into(), format!("{error:#}"));
                                publish(&simulation, &published);
                                break;
                            }
                            if !simulation.running {
                                publish(&simulation, &published);
                                break;
                            }
                        }
                        if simulation.tick.saturating_sub(published_tick) >= 2 {
                            publish(&simulation, &published);
                            published_tick = simulation.tick;
                        }
                    }
                    let message = if simulation.running {
                        match receiver
                            .recv_timeout(clock.next.saturating_duration_since(Instant::now()))
                        {
                            Ok(message) => message,
                            Err(RecvTimeoutError::Timeout) => continue,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        match receiver.recv() {
                            Ok(message) => message,
                            Err(_) => break,
                        }
                    };
                    if matches!(message.action, Action::Shutdown) {
                        break;
                    }
                    #[cfg(feature = "studio")]
                    if let Action::PlaybackSpeed(speed) = message.action {
                        let result = if crate::sim::PLAYBACK_SPEED_RANGE.contains(&speed) {
                            clock = TickClock::new(Instant::now(), speed);
                            Ok(())
                        } else {
                            Err(anyhow!("unsupported simulation speed"))
                        };
                        if let Some(reply) = message.reply {
                            let _ = reply.send(result);
                        }
                        continue;
                    }
                    let was_running = simulation.running;
                    let result = apply(&mut simulation, message.action);
                    if simulation.running && !was_running {
                        clock.next = Instant::now() + clock.period;
                    }
                    publish(&simulation, &published);
                    published_tick = simulation.tick;
                    if let Some(reply) = message.reply {
                        let _ = reply.send(result);
                    }
                }
            })?;
        Ok(Self {
            handle: Handle { sender, snapshot },
            thread: Some(thread),
        })
    }
}

const TICK_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / HZ as u64);
const MAX_TICKS_PER_BATCH: u32 = 8;

struct TickClock {
    next: Instant,
    period: Duration,
}

impl TickClock {
    fn new(now: Instant, speed: f64) -> Self {
        let period = Duration::from_nanos((TICK_PERIOD.as_nanos() as f64 / speed) as u64);
        Self {
            next: now + period,
            period,
        }
    }

    fn take_due(&mut self, now: Instant) -> u32 {
        let Some(late) = now.checked_duration_since(self.next) else {
            return 0;
        };
        let due = (late.as_nanos() / self.period.as_nanos() + 1)
            .min(u128::from(MAX_TICKS_PER_BATCH)) as u32;
        // Yield to pending commands between batches, keeping every outstanding tick.
        self.next += self.period * due;
        due
    }
}

fn publish(simulation: &Simulation, destination: &RwLock<Arc<Snapshot>>) {
    let snapshot = Arc::new(simulation.snapshot());
    *destination.write().unwrap() = snapshot;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduler_advances_four_fixed_steps_per_period_at_four_times_speed() {
        let now = Instant::now();
        let mut clock = TickClock::new(now, 4.0);
        assert_eq!(clock.take_due(now), 0);
        assert_eq!(clock.take_due(now + TICK_PERIOD), 4);
        assert_eq!(clock.take_due(now + TICK_PERIOD * 2), 4);
    }

    #[test]
    fn scheduler_respects_fractional_playback_speed() {
        let now = Instant::now();
        let mut clock = TickClock::new(now, 0.25);
        assert_eq!(clock.take_due(now + TICK_PERIOD * 3), 0);
        assert_eq!(clock.take_due(now + TICK_PERIOD * 4), 1);
    }

    #[test]
    fn scheduler_retains_ticks_after_a_long_stall() {
        let now = Instant::now();
        let mut clock = TickClock::new(now, 1.0);
        assert_eq!(clock.take_due(now), 0);
        let resumed = now + TICK_PERIOD * 35;
        for count in [8, 8, 8, 8, 3, 0] {
            assert_eq!(clock.take_due(resumed), count);
        }
        assert_eq!(clock.take_due(resumed + TICK_PERIOD), 1);
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.handle.sender.send(Message {
            action: Action::Shutdown,
            reply: None,
        });
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn apply(sim: &mut Simulation, action: Action) -> Result<()> {
    match action {
        Action::Run => sim.start_playback()?,
        Action::Pause => sim.running = false,
        #[cfg(any(feature = "mcp", feature = "studio"))]
        Action::Reset => sim.reset()?,
        #[cfg(any(feature = "mcp", feature = "studio"))]
        Action::Step(ticks) => {
            ensure!(!sim.running, "pause the simulation before stepping");
            ensure!(
                (1..=1200).contains(&ticks),
                "step count must be in 1..=1200"
            );
            for _ in 0..sim.steps_available(ticks.into()) {
                sim.controlled_step()?;
            }
        }
        #[cfg(feature = "studio")]
        Action::SetPipes(pipes) => sim.set_pipes(pipes)?,
        #[cfg(feature = "studio")]
        Action::SetRobot(id, robot) => sim.set_robot(id, robot)?,
        #[cfg(feature = "studio")]
        Action::SetSignalFault(id, fault) => sim.set_signal_fault(&id, fault)?,
        #[cfg(feature = "studio")]
        Action::SetTagName(id, name) => {
            sim.set_tag_name(&id, name.as_deref())?;
        }
        #[cfg(feature = "studio")]
        Action::PlaybackSpeed(_) => unreachable!("playback speed is handled by the scheduler"),
        #[cfg(feature = "studio")]
        Action::InspectController(id) => sim.inspect_controller(id),
        Action::Write(values) => sim.command_batch(values)?,
        Action::DriverStatus {
            driver,
            status,
            disconnected,
        } => {
            if disconnected {
                let config = sim
                    .project
                    .drivers
                    .iter()
                    .find(|d| d.id == driver)
                    .with_context(|| format!("unknown driver {driver}"))?;
                let reset = matches!(config.on_disconnect, Disconnect::Reset);
                let tags = sim.project.tags();
                let mapped: Vec<_> = config
                    .mapped_tags()
                    .into_iter()
                    .filter(|id| tags[*id].direction == Direction::Actuator)
                    .map(str::to_string)
                    .collect();
                for id in mapped {
                    sim.stale(&id, reset);
                }
            }
            sim.drivers.insert(driver, status);
        }
        Action::Shutdown => unreachable!("handled by scheduler"),
    }
    Ok(())
}

pub struct Session {
    // Network tasks stop before the simulation thread is joined.
    network: Option<crate::network::Network>,
    drivers: Vec<Driver>,
    replay: bool,
    pub runtime: Runtime,
}

impl Session {
    pub fn new(project: Project, io: bool) -> Result<Self> {
        Self::from_simulation(Simulation::new(project)?, io)
    }

    pub(crate) fn from_simulation(simulation: Simulation, io: bool) -> Result<Self> {
        let mut session = Self {
            network: None,
            drivers: simulation.project.drivers.clone(),
            replay: simulation.project.replay.is_some(),
            runtime: Runtime::new(simulation)?,
        };
        if io && !session.replay {
            session.enable_external_io()?;
        } else {
            session.set_external_io_status("disabled for this run", true)?;
        }
        Ok(session)
    }

    fn set_external_io_status(&self, status: &str, disconnected: bool) -> Result<()> {
        for driver in self.drivers.iter().filter(|d| d.enabled) {
            self.runtime.handle.execute(Action::DriverStatus {
                driver: driver.id.clone(),
                status: status.into(),
                disconnected,
            })?;
        }
        Ok(())
    }

    pub(crate) fn can_enable_external_io(&self) -> bool {
        !self.replay && self.drivers.iter().any(|d| d.enabled)
    }

    pub(crate) fn enable_external_io(&mut self) -> Result<()> {
        if self.network.is_some() || !self.can_enable_external_io() {
            return Ok(());
        }
        self.set_external_io_status("starting", false)?;
        match crate::network::Network::start(&self.drivers, &self.runtime.handle) {
            Ok(network) => {
                self.network = network;
                Ok(())
            }
            Err(error) => {
                self.set_external_io_status("disabled for this run", true)?;
                Err(error)
            }
        }
    }

    #[cfg(any(feature = "studio", test))]
    pub(crate) fn external_io_enabled(&self) -> bool {
        self.network.is_some()
    }

    #[cfg(any(feature = "studio", test))]
    pub(crate) fn disable_external_io(&mut self) -> Result<()> {
        drop(self.network.take());
        self.set_external_io_status("disabled for this run", true)
    }
}

#[cfg(test)]
#[test]
fn external_io_permission_is_session_local() -> Result<()> {
    use crate::project::Protocol;
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let mut project = Project::empty("Local I/O");
    project.drivers.push(Driver {
        id: "loopback".into(),
        enabled: true,
        poll_ms: 33,
        on_disconnect: Disconnect::Hold,
        protocol: Protocol::ModbusClient {
            address: listener.local_addr()?,
            unit_id: 1,
            bindings: vec![],
        },
    });
    let mut session = Session::new(project.clone(), false)?;
    assert!(!session.external_io_enabled());
    assert_eq!(
        session.runtime.handle.snapshot().drivers["loopback"],
        "disabled for this run"
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );

    session.enable_external_io()?;
    assert!(session.external_io_enabled());
    let probe = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (peer, _) = probe.block_on(async {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let peer = tokio::time::timeout(Duration::from_secs(2), listener.accept()).await??;
        Ok::<_, anyhow::Error>(peer)
    })?;
    session.disable_external_io()?;
    assert!(!session.external_io_enabled());
    assert_eq!(
        session.runtime.handle.snapshot().drivers["loopback"],
        "disabled for this run"
    );
    let new_session = Session::new(project, false)?;
    assert!(!new_session.external_io_enabled());
    drop(peer);
    Ok(())
}

#[cfg(all(test, feature = "studio"))]
#[test]
fn plc_step_pause_and_playback_agree_at_the_same_boundary() -> Result<()> {
    use crate::project::replay::Replay;
    let mut project:Project=serde_json::from_str(include_str!(concat!(env!("OUT_DIR"),"/heated-tank.json")))?;
    project.drivers.clear();
    project.controllers=serde_json::from_value(serde_json::json!([{
        "id":"clock","backend":"mock","program":"{\"power\":\"time\"}","period_ticks":3,
        "bindings":[{"signal":"time","tag":"sim.time","direction":"sensor","value_type":"float"},
                    {"signal":"power","tag":"tank.heater_pct","direction":"actuator","value_type":"float"}]
    }]))?;
    project.replay=Some(Replay{stop_tick:12,..Default::default()});
    let rt=Runtime::new(Simulation::new(project)?)?;
    rt.handle.execute(Action::Step(120))?;
    assert_eq!(rt.handle.snapshot().tick, 12);
    rt.handle.execute(Action::Run)?;
    assert!(!rt.handle.snapshot().running);
    rt.handle.execute(Action::Step(1))?;
    assert_eq!(rt.handle.snapshot().tick, 12);
    let expected=rt.handle.snapshot();
    assert_eq!(expected.tags["tank.heater_pct"].value,Value::Float(0.1));
    for speed in [0.5,16.] {
        rt.handle.execute(Action::Reset)?;
        rt.handle.execute(Action::PlaybackSpeed(speed))?;
        rt.handle.execute(Action::Run)?;
        let deadline=Instant::now()+Duration::from_secs(10);
        while rt.handle.snapshot().running {
            ensure!(Instant::now()<deadline,"runtime failed to reach replay boundary");
            thread::sleep(Duration::from_millis(1));
        }
        let actual=rt.handle.snapshot();
        assert_eq!(actual.tick,expected.tick);
        for (key,state) in &expected.tags {assert_eq!(actual.tags[key].value,state.value,"{key}");}
        rt.handle.execute(Action::Pause)?;
        thread::sleep(Duration::from_millis(25));
        assert_eq!(rt.handle.snapshot().tick,12);
    }
    Ok(())
}
