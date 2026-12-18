# Commissioning stand for FactorySim and DWSIM

> For this release branch, use the [optional module and its acceptance test](dwsim-module.md).
> The separate PLC commissioning suite below also targets the development build with
> `--enable-io`, `--plc-scan-log` and `--lag-tolerance-ms`. Those options are outside the
> standalone module release. The full commissioning suite requires that build.

## Stage the Linux stand

Use the [headless module](dwsim-module.md) for release checks. Publishing the unrestricted upstream solution would reintroduce the desktop and COM dependencies. From the Factory Sim repository root run

```sh
packaging/dwsim/build-targets.sh ../dwsim11 /tmp/dwsim-packages linux-x64
python3 -m zipfile -e /tmp/dwsim-packages/factory-sim-dwsim-linux-x64.zip /tmp/dwsim-worker
```

From the FactorySim repository root, build the headless stand with Nautilus and the MCP live controls used by the playback check. Stage the native executable, its matching Nautilus adapter, standalone Nautilus and the published worker.

```sh
cargo build --locked --no-default-features --features plc-nautilus,mcp --bin factory-sim
python3 packaging/stage-dwsim-stand.py \
  --factory-sim target/debug/factory-sim \
  --nautilus-adapter target/debug/libfactory_nautilus.so \
  --naut "$(command -v naut)" \
  --worker-directory /tmp/dwsim-worker/dwsim \
  --dwsim-license /tmp/dwsim-worker/dwsim/licenses/DWSIM-GPL-3.0.txt \
  --output /tmp/factorysim-dwsim-stand
```

The native executable and adapter need a compatible Linux environment. For a Nix-built executable, its Nix runtime libraries need to be installed on the destination host. The stand uses the host's .NET runtime on PATH. The published worker targets .NET 10 and the commissioning checks also run on .NET 11 with the bundled runtime configuration. The stand includes the source programs in Structured Text, the saved projects and hashes of the staged files.

## Run and verify the stand

The CLI finds the DWSIM worker beside the executable. Invoke the stand from any working directory.

```sh
/path/to/stand/bin/factory-sim run /path/to/stand/examples/commissioning/dwsim-temperature-assembled.factory --ticks 900 --trace-every 60
python3 /path/to/stand/packaging/check-dwsim-stand.py /tmp/factorysim-dwsim-results
```

The check verifies the manifest, runs the original water example with `--dwsim` and the assembled scene via automatic worker discovery, and verifies the valve scene with the bundled worker and embedded adapter. A mixed legacy project verifies that the pneumatic circuit retains its native behavior when the water circuit migrates. The legacy solver check automatically migrates two independent water circuits, verifies their saved bindings and compares their traces with separate DWSIM runs. A mixed project verifies that a migrated DWSIM circuit and an independent native circuit match their separate runs at both integration steps. A separate case checks the warning when neither circuit can migrate. The media migration check automatically opens and resaves the built-in glycol and steam projects at both integration steps. It also verifies that a legacy glycol cooler outside the DWSIM range retains its native behavior alongside a water and steam circuit calculated by DWSIM. The water network migration check verifies treatment and filling and recirculation at both DWSIM steps. A cold-circuit case verifies native fallback, including when an independent recirculation loop uses DWSIM. The full circuit check compares the standalone DWSIM trace, checks the mass and energy balances, and exercises the heater interlocks for an empty tank and a stopped mixer. For both the reference and Studio-assembled tanks it then tests the PLC under the model clock and as a separate Nautilus process over loopback Modbus TCP. A separate run checks the native lag warnings with a delayed DWSIM worker and confirms that Nautilus continues polling. The report directory contains the staged device and Modbus configurations, command traces, raw worker replies, timing checks and migration output. The reference Modbus scan is 100 ms and uses a 250 ms lateness tolerance. The runs under the model clock also save `plc-scans.jsonl` with every embedded PLC scan, including its model tick, time in nanoseconds and the actual IEC inputs and outputs. The check compares those scans to the worker replies and requests.

## Pause and resume the complete tank

The portable check runs each commissioning tank to the same stop tick with and without a pause. While the heating enable timer is counting, it pauses playback through the native live controls and waits at least 1.25 seconds of wall time. It verifies that the clock, readings, commands and worker trace stay unchanged over that interval. On resuming, it checks the heater enable and cutoff ticks, compares the DWSIM requests and physical replies bit for bit and compares the final snapshots. The worker trace keeps its timing fields for inspection and excludes them from the physical comparison. See the `RuntimePause` section in the acceptance report.

## Select the water tank integration step

In Studio, use the DWSIM step control in the Water solver group. The setting is saved with the project. The default of 500 ms applies to existing projects. The 250 ms option also works with the DWSIM water networks, coolant circuits and steam and condensate loops. A 250 ms project requires a worker that acknowledges the shorter step before playback.

```sh
/path/to/stand/bin/factory-sim run /path/to/stand/examples/commissioning/dwsim-temperature-assembled.factory --dwsim-step-ms 250 --ticks 900 --trace-every 30
```

The portable check runs the saved 250 ms example in both Nautilus modes. The PLC scan settings stay in the controller profile. The [quarter-step report](commissioning/dwsim-quarter-step.json) includes the mass and energy checks and a comparison of Modbus command-to-effect timing at both integration steps.

The [network commissioning report](commissioning/dwsim-network-step.json) includes the 250 ms runs for a recirculation network, a bottle-filling line, coolant branches, a coupled steam and coolant network and the separate glycol and steam circuits. Open `examples/commissioning/dwsim-coupled-steam-quarter-step.factory` to see the coupled model with the shorter step.

## Wait for the DWSIM model before starting the PLC timer

Open `examples/commissioning/dwsim-temperature-ready.factory` in your FactorySim Studio installation. The headless stand includes the CLI. To use its worker from a separate Studio installation, start Studio with `FACTORY_SIM_DWSIM_WORKER` pointing to the stand’s `bin/DWSIM.WaterTankReference.dll`. In the PLC workspace, select the `tank_modbus` connection, check **Enabled**, choose **Apply profiles**, then choose **Connect external PLCs** while playback is paused. The loopback profile listens on port 1502 and exposes `sim.running` as the read-only discrete input at zero-based offset 1, unit ID 1. Start the external controller from the supplied project directory.

```sh
cd /path/to/stand/examples/commissioning/dwsim-readiness
/path/to/stand/bin/naut run
```

Start FactorySim playback. Once DWSIM has initialized and playback starts, Nautilus sees `Ready = TRUE`. The program waits until the level has exceeded 15% with `Ready = TRUE` for one second before enabling the mixer and heating. With `Ready = FALSE` the timer resets and both commands are zero. The running bit can stay true while a calculation is late. Use the stand's lag records to identify timing checks affected by delayed samples.

The [readiness report](commissioning/dwsim-plc-ready.json) covers the migrated and Studio-built tanks. The loopback test withholds the ready bit for 1.6 seconds while letting Nautilus read the normal temperature and level. It checks that both commands remain off, then verifies the timer and the heater cutoff at 20.08 °C.

## Connect a controller that serves Modbus TCP

Open `examples/commissioning/dwsim-temperature-client.factory` in Studio. The example already has the tank wired to an external Modbus TCP server profile. The profile starts disabled. In the PLC workspace, set the peer address, unit ID, poll period and bindings to match the controller. Apply the profile before running the stand. For a controller that initiates the connection, use a FactorySim Modbus TCP server profile instead.

The loopback profile uses unit ID 7 and polls every 100 ms. The following offsets are the addresses in the saved profile.

| Tank signal | Direction at FactorySim | Modbus data area | Offset | Encoding |
| --- | --- | --- | ---: | --- |
| Mixer enable | Read command | Coil | 17 | Boolean |
| Heater command | Read command | Holding register | 31 | Signed 16-bit value, 256 counts per percent |
| Temperature | Write measurement | Holding register | 80 | Signed 16-bit value, 128 counts per °C |
| Level | Write measurement | Holding register | 81 | Signed 16-bit value, 128 counts per percent |
| Actual heater power | Write measurement | Holding register | 82 | Signed 16-bit value, 1 count per watt |

The three measurement registers are adjacent so FactorySim writes them together from one published snapshot. With the profile’s disconnect action set to reset, the mixer and heater commands return to their default values after a failed exchange. The [loopback report](commissioning/dwsim-modbus-client.json) covers the shutdown by setpoint and the connection loss on the migrated and Studio-built tanks.

### Measure command-to-effect latency

Run the timing check with the Modbus client profile on loopback. Unlike a register read during startup, the measurement starts only after the first dynamic DWSIM step has completed.

```sh
python3 /path/to/stand/scripts/test-dwsim-command-timing.py /path/to/stand/bin/factory-sim /path/to/stand/bin/DWSIM.WaterTankReference.dll /tmp/dwsim-command-timing
```

The report separates worker initialization, reading the command register, waiting for the worker request, the calculation and its round trip, publishing the measurement register, and observing its new value. The model samples commands at the start of each half-second interval and publishes its result at the end. A write received just after a sampling boundary can therefore wait the rest of that interval and the next interval before its effect is published. The [timing report](commissioning/dwsim-command-timing.json) contains separate runs for the migrated example and the tank assembled in Studio.

## Run PLC control of steam heating and glycol cooling

Open `examples/commissioning/dwsim-coupled-thermal-control.factory` for the water loop shared by the steam and glycol exchangers. The saved project uses embedded Nautilus at a 250 ms model scan and has its external Modbus profile disabled. At 38.5 °C the program waits 500 ms, closes the steam valve and then starts the cooler once the steam duty drops. At 37.8 °C the program stops the cooler and waits until its measured heat removal drops before opening the steam valve.

For independent polling, use the saved `dwsim-coupled-thermal-control-external.factory` in the same directory. The external profile is already enabled and listens on loopback only. The two projects contain the same equipment, connections, initial state and integration step. The independent project takes both commands from its external driver.

In Studio, open the external project, choose **Connect external PLCs**, start Nautilus, then start playback. For a headless run, start these commands in separate terminals. Run the FactorySim command after Nautilus starts.

```sh
cd /path/to/stand/examples/commissioning
../../bin/naut run -m dwsim-coupled-thermal-control.yaml
```

```sh
cd /path/to/stand
bin/factory-sim run examples/commissioning/dwsim-coupled-thermal-control-external.factory --seconds 10 --enable-io --trace-every 30 --lag-tolerance-ms 250
```

The Nautilus profile uses the same `dwsim-coupled-thermal-control.st` as the embedded project. The following mapping uses Modbus TCP unit ID 1 and zero-based offsets. For other controllers, use the named IEC signals and the listed engineering units to configure the transport and scaling in the controller profile.

| IEC signal | FactorySim tag | Data area | Offset | Encoding |
| --- | --- | --- | ---: | --- |
| Temperature | `tank.temperature_c` | Input register | 0 | Unsigned, 100 counts per °C |
| SteamHeat | `steam-exchanger.heat_w` | Input register | 1 | Unsigned, 1 count per 10 W |
| CoolerHeat | `cooler.heat_removed_w` | Input register | 2 | Unsigned, 1 count per 10 W |
| ModelTick | `sim.time` | Input register | 3 | Unsigned, 120 ticks per second for the recorded run |
| SteamValve | `steam_valve.opening_pct` | Holding register | 0 | Unsigned, 100 counts per percent |
| Cooler | `cooler.enabled` | Coil | 0 | Boolean |

The portable check validates that the saved projects differ only in name, controller selection and profile activation. It uses the shipped program and bindings, overriding loopback ports for test isolation. It verifies the temperature delay, both heat duties, response to each command, steam restart and the energy and condensate balances. The `CoupledThermalControl` section reports the time from each Modbus write to its effect. A separate run injects a 900 ms delay at steam cutoff to verify continued polling of the last complete snapshot and identify the affected timing check.

## Run the additional coolant examples

The glycerol and calcium chloride example projects can be run with this same worker. Their [commissioning report](commissioning/dwsim-additional-coolants.json) records their physical and real-time checks. The archived [Nautilus loopback results](commissioning/dwsim-nautilus-loopback.json) and [coolant valve results](commissioning/dwsim-coolant-valves.json) are included for comparison.
