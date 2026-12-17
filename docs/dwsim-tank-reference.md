# DWSIM water tank reference

> For this release branch, use the [optional module and its acceptance test](dwsim-module.md).
> The separate PLC commissioning suite below also targets the development build with
> `--enable-io`, `--plc-scan-log` and `--lag-tolerance-ms`. Those options are outside the
> standalone module release. The full commissioning suite requires that build.

For a relocatable Linux bundle with the worker, Nautilus, commissioning projects and acceptance checks, see the [commissioning stand guide](dwsim-commissioning-stand.md). The [relocation acceptance report](commissioning/dwsim-portable-stand.json) covers the reference and Studio-assembled projects.

The native CLI can run the isolated water tank from the DWSIM reference experiment using the FactorySim physical clock. Build the DWSIM WaterTankReference console project first. Then build and verify the FactorySim command from the FactorySim repository root.

```sh
cargo build --locked --no-default-features --bin factory-sim
python3 scripts/test-dwsim-tank-reference.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

To emit a trace of a single run, use the CLI directly.

```sh
target/debug/factory-sim dwsim-tank-reference /path/to/DWSIM.WaterTankReference.dll
```

FactorySim starts one local .NET process. It advances the DWSIM calculation at 0.5 s boundaries while its own physical clock ticks at 120 Hz. A command sampled at the start of each interval applies for the duration of that interval. FactorySim publishes the returned temperature, level and heater power at the end of the interval. Between boundaries, its inputs retain the latest readings. The JSON trace includes the sample from DWSIM before conversion to FactorySim tag types, the converted tags, time spent in the engine and the remaining round-trip time. The engine time includes integrator callbacks for the step. The remaining time includes serialization, pipes and process scheduling.

The acceptance script runs the same scenario continuously and with a pause at 30 model seconds. Both traces must match the standalone DWSIM time series bit for bit before conversion. The exercise uses one fixed tank with zero material flows and has a native CLI entry point.

## Run a water circuit from a project

The native headless runner can select DWSIM explicitly for a project:

```sh
factory-sim run examples/heated-tank.factory --ticks 7200 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
```

This mode accepts the six-apparatus water network used by the example, with connections in the order source, pump, feed valve, heated tank, drain valve and drain. It follows the project's apparatus IDs and directed connections. It uses capacity and initial fill, temperatures, heater rating, pump head and free flow, valve resistance, pipe geometry and flow limits from the scene. The worker uses 1450 RPM as the nominal point of its pump curve. The commanded free-flow fraction is relative to that nominal point. Only this ratio affects speed in this model. The conversion from resistance to Kv is based on water at 1000 kg/m³.

The runtime samples actuator commands at each 0.5 s boundary, holds them over the interval, and publishes all DWSIM readings before the controller scan at the next boundary. Use aligned script events when testing command delays. Existing tags remain available for project scripts and controller profiles. Native real-time execution accepts the same option. The solver also runs in Studio. A supported old project selects DWSIM on opening as described below.

```sh
python3 scripts/test-dwsim-water-circuit.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll examples/heated-tank.factory
```

The full circuit acceptance check captures the worker exchanges from a FactorySim run and replays the same requests in standalone DWSIM. It compares the replies bit for bit before conversion, checks the tank tags after conversion and verifies the mass balance and an independent energy estimate. A separate run starts with an empty tank and requests both heating and drainage. The heater must be blocked and the outlet flow must stay at zero. See the [full circuit commissioning report](commissioning/dwsim-full-water.json).

```sh
python3 scripts/test-dwsim-full-water.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll /tmp/dwsim-full-water-results
```

## Select DWSIM in Studio

Open or assemble the six-apparatus water circuit. In the Simulation ribbon, use **Select DWSIM worker…** and select the `DWSIM.WaterTankReference.dll` assembly. Use **Use DWSIM** for the installed module. The Studio command selects DWSIM for the initial project only. Other tabs retain their own solver choice.

```sh
factory-sim studio examples/heated-tank.factory --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
```

The assembly can be selected while editing. Studio validates the topology and starts the worker when the simulation runs or takes its first step. Pause holds the worker and its inventory. Reset or rebuilding the simulation after edits retains the selected assembly and creates a fresh worker at the next run or step. **Use FactorySim solver** switches the selected tab back to its built-in water model.

## Embedded Nautilus temperature program

The commissioning project `examples/commissioning/dwsim-temperature.factory` binds the Nautilus program from `examples/commissioning/dwsim-temperature.st` to the tank's original temperature, level, heater and mixer tags. With both water valves closed, a 1 s IEC timer enables heating. The program switches the heater off when the published water temperature reaches 20.08 °C.

Use a FactorySim build with `plc-nautilus` enabled and its matching Nautilus adapter installed beside the executable.

```sh
python3 scripts/test-dwsim-nautilus-temperature.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The test verifies the timer edge, the first applied heating interval, cutoff on the measured temperature and reproducibility across two runs.

## Standalone Nautilus over Modbus TCP

Run from the FactorySim repository root with `naut` and `dotnet` on PATH. The script uses the same IEC program as the embedded test, starts Nautilus as a separate process, and keeps all TCP traffic on loopback.

```sh
python3 scripts/test-dwsim-nautilus-modbus.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll /tmp/dwsim-nautilus-acceptance
```

The output directory must be new. The script saves the standalone configuration, the configured FactorySim project, raw worker and Modbus traces, and `report.json`. It compares one Modbus read of eight consecutive registers with the corresponding DWSIM sample. The measurement uses the time at which the worker reply reached the proxy and the time at which the Modbus proxy forwarded the response. Command-to-effect latency starts at the Modbus write request and ends at the first read that shows the change in actual power.

The first run uses a 100 ms PLC scan and Modbus poll, an 11 s physical-clock run and a 250 ms tolerance on sample publication measured from the start at a 1:1 pace. The second adds 900 ms to one worker step around the thermostat threshold. It verifies that polling continues with the last complete snapshot, records every late step with its interval, and identifies the affected timing checks. Sample age also includes the time for which the model holds a published value between its half-second steps.

For real-time command-line runs, pass `--lag-tolerance-ms 250` to log intervals when the published model time falls more than 250 ms behind wall time. The run checks the latest snapshot about every 10 ms and logs the interval and peak observed lag to standard error. Times are relative to the start of playback. Worker initialization happens before this measurement. Logging leaves polling and JSON snapshots available during a late step.

The [native lag logging report](commissioning/dwsim-realtime-lag.json) verifies an ordinary run, a recovered delay with Nautilus polling and an interval still open when the run ends.

The commissioning example `examples/commissioning/dwsim-temperature-assembled.factory` was assembled and configured in Studio and then reopened. Pass it as `--project examples/commissioning/dwsim-temperature-assembled.factory` to exercise that scene. When the project has no PLC network profile, the script creates a test copy with the reference register addresses and scales bound to that scene's apparatus IDs. The original project remains available for embedded Nautilus.

The same script repeats the embedded scan with 250 ms of additional wall time per worker step. The model advances 900 ticks in both runs. The snapshots and the PLC scan logs must match byte for byte. For each scan the check compares the actual IEC inputs with the latest DWSIM reply and verifies the actuator values sent to DWSIM for each following interval. The synchronous report measures wall time separately after the DWSIM worker initializes.

Use `--plc-scan-log` with a fixed tick run to collect one JSON Lines record after every successful embedded PLC scan. Each record has the controller ID, the scan tick, model time in nanoseconds, and the inputs and outputs keyed by IEC signal name. The log path must be new. The snapshot interval set by `--trace-every` can be chosen independently.

```sh
factory-sim run examples/commissioning/dwsim-temperature-assembled.factory --ticks 900 \
  --trace-every 120 --plc-scan-log /tmp/temperature-plc-scans.jsonl
```

## Migrate older water projects

Opening an older project keeps its original solver. Explicitly select the [optional module](dwsim-module.md) with `run --dwsim` for one run or `migrate-water` for a new document. It recognizes the six-apparatus circuit and a heated tank with an internal feed. The native application also recognizes legacy glycol cooling, steam and condensate heating, and water networks within the supported DWSIM ranges. Water networks may include branched treatment and filling or recirculation through a tank that stores liquid. A loop through instantaneous equipment alone cannot establish an upstream state. A project can contain several independent circuits. Each supported legacy circuit is eligible for explicit migration. Independent non-liquid equipment and its connections can remain in the same project. FactorySim continues to simulate it using its native models. The saved parameter names, object IDs, positions, pipes, automation drawing and PLC bindings are preserved. Missing pump head, valve resistance, drain limit, initial volume or pipe resistance receive the historical FactorySim defaults. Studio lists those fields in the selected apparatus's properties. Edits to these values remove their default marker. If eligible and unsupported circuits coexist, the converted project uses mixed mode. DWSIM advances eligible circuits. FactorySim continues its native calculation for unsupported circuits. The mode uses complete connected circuits, including both sides of any heat exchanger. Studio shows DWSIM + FactorySim, and the CLI reports both solvers. If every circuit is unsupported, an explicit conversion fails without writing a file. The original still runs with the built-in solver. The [legacy solver diagnostic report](commissioning/dwsim-legacy-water-diagnostic.json) compares the migrated and native circuits in a mixed project with independent runs, repeats at both DWSIM steps, and verifies the diagnostic when every circuit is unsupported.

A migrated project selects DWSIM. Studio accepts a worker chosen in the Simulation ribbon. The CLI accepts `--dwsim-worker`, an installed worker alongside the FactorySim executable, or the machine-local `FACTORY_SIM_DWSIM_WORKER` path. The assembly path stays local to the installation. To deliberately run a comparison with the built-in model, pass `--factory-water`.

Saving in Studio saves the model choice and the default markers. The CLI can write the migrated result to a new file while preserving the original.

```sh
factory-sim migrate-water examples/heated-tank.factory --output migrated.factory
FACTORY_SIM_DWSIM_WORKER=/path/to/DWSIM.WaterTankReference.dll factory-sim run migrated.factory --ticks 7200
python3 scripts/test-dwsim-migration.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll examples/heated-tank.factory
```

The [mixed project migration report](commissioning/dwsim-mixed-migration.json) compares a legacy water circuit next to a pneumatic circuit against the same stand with the built-in water solver and against the isolated DWSIM water circuit.

```sh
python3 scripts/test-dwsim-mixed-migration.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

## Run the water and glycol cooling loop

Select the DWSIM worker in Studio or run the existing seven-apparatus example directly.

```sh
factory-sim run examples/glycol-cooling.factory --ticks 720 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-glycol-loop.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The worker owns both connected fluid paths. FactorySim matches the scene's apparatus and ports, passes their configuration and actuator values, and publishes the calculated temperatures, flow and power through the existing tags. The DWSIM exchanger uses IAPWS-IF97 water, 30% propylene glycol by mass and counterflow heat transfer. The coolant uses CoolProp's liquid MPG correlation for density, viscosity, heat capacity and enthalpy. The circulating buffer conserves mass and integrates enthalpy from the exchanger and cooler duties. Water heating uses the pressure–enthalpy flash for the specified heat input.

The example uses atmospheric through-flow on the water side, a quadratic pump curve and lumped pipe resistance. The ambient cooler uses the configured conductance and power limit. The model treats the exchanger and cooler as quasi-steady within each 0.5 s step, with thermal storage in the glycol buffer. The liquid-only model accepts 1–95 °C inlet temperatures and uses geometric and hydraulic settings from the example. Flow tags report volumetric rates at the inlets to their respective paths. FactorySim loads existing glycol projects with their saved model choice. The DWSIM choice can be saved in Studio.

## Cool a water network with a glycol ring

Open `examples/commissioning/dwsim-coupled-glycol.factory` in Studio and select the DWSIM worker. The example combines a heated tank and a water pump on one side of the exchanger with the glycol buffer, pump and cooler on the other. Connect the glycol buffer to its pump, then the pump to the exchanger's glycol inlet. Connect the glycol outlet to the cooler, and the cooler back to the buffer. The water side can use the supported water network topology, including branches and storage.

```sh
factory-sim run examples/commissioning/dwsim-coupled-glycol.factory --ticks 1680 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coupled-glycol.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The exchanger transfers heat between IAPWS-IF97 water and 30% propylene glycol by mass. The water flow uses the network's reference density of one kilogram per litre. The calculation uses coolant density at the buffer outlet to convert the computed glycol flow to mass flow. It updates both inventories at the same 0.5 s boundary and publishes the existing glycol pump, cooler and temperature signals. Turning off the glycol pump stops heat exchange while the water continues circulating. This example uses one exchanger, one buffer, one pump and one cooler. The liquid temperature range is 1–95 °C. The [commissioning report](commissioning/dwsim-coupled-glycol.json) includes the coupled energy balances, the independent-ring test and the 1:1 timing run.

## Select the coolant composition

In Studio, select the coolant buffer and change **Coolant composition** and **Coolant concentration (% by mass)**. The selected recipe applies to the entire coolant ring. The exchanger's secondary ports remain a coolant inlet and outlet. Use the DWSIM worker to run a configured recipe. Opening an older buffer with no recipe keeps the default of 30% propylene glycol by mass.

| Aqueous coolant | Solute, percent by mass | Liquid temperature |
| --- | ---: | ---: |
| Propylene glycol | 1–60% | 1–95 °C |
| Ethylene glycol | 1–60% | 1–95 °C |
| Sodium chloride brine | 1–23% | 1–40 °C |
| Glycerol solution | 1–60% | 1–40 °C |
| Calcium chloride brine | 1–30% | 1–40 °C |

The saved recipe is part of the buffer. The worker uses it to calculate the density, viscosity, enthalpy and heat capacity at the current temperature. The hydraulic pipe resistance is referenced to 30% propylene glycol at 20 °C, so changing the recipe can change the operating flow. The supported liquids use the atmospheric property reference and a fixed solute mass fraction. The [commissioning report](commissioning/dwsim-coolant-recipes.json) covers the four tested recipes, legacy compatibility and timing for the brine example.

```sh
factory-sim run examples/commissioning/dwsim-brine-cooling.factory --ticks 1440 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coolant-recipes.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The glycerol and calcium chloride projects use the same circuit with the CoolProp MGL and MCA property correlations. The [additional coolant commissioning report](commissioning/dwsim-additional-coolants.json) records the circuit checks and a real-time run for each solution. See the [CoolProp incompressible fluids reference](https://coolprop.org/fluid_properties/Incompressibles.html).

```sh
factory-sim run examples/commissioning/dwsim-glycerol-cooling.factory --ticks 1440 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
factory-sim run examples/commissioning/dwsim-calcium-chloride-cooling.factory --ticks 1440 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-additional-coolants.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll /tmp/dwsim-additional-coolants
```

## Recover heat across a series coolant circuit

Open `examples/commissioning/dwsim-coolant-series.factory` in Studio. Select the DWSIM worker before connecting the coolant outlet of one heat exchanger to the coolant inlet of the next. The example uses one buffer, pump and cooler with a pair of water-to-brine heat exchangers. The first exchanger collects heat from one water circuit and the second transfers part of it to a separate water circuit before the coolant returns through the cooler.

```sh
factory-sim run examples/commissioning/dwsim-coolant-series.factory --ticks 1440 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coolant-series.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

Each exchanger uses the coolant outlet of the preceding exchanger for that same 0.5 s step. All stages share the mass flow. The buffer absorbs the net heat after the cooler duty is applied. Their water piping and coolant piping must admit a common calculation order within the step. A water path that joins the same exchangers in reverse order needs storage to break that dependency. The [commissioning report](commissioning/dwsim-coolant-series.json) records both timing runs, including publication delays under CPU load.

## Split a coolant circuit into two branches

Open `examples/commissioning/dwsim-coolant-parallel.factory` in Studio. Select the DWSIM worker and use the **Coolant splitter** and **Coolant mixer** from the equipment library. Connect the common pump to the splitter, run each outlet through one or more coolant heat exchangers, and join the branches at the mixer. The common cooler and buffer complete the return path.

```sh
factory-sim run examples/commissioning/dwsim-coolant-parallel.factory --ticks 1440 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coolant-parallel.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

Each branch sees the same pressure head drop. Its rate is determined by the pipe and exchanger resistances, with the viscosity of the coolant leaving the buffer. The mixer combines the outlet enthalpies by mass flow. The branch flow tags on each junction follow the local port numbers. The model supports one splitter and one mixer per circuit, with a shared pump, cooler and buffer. The heat exchangers must admit a common calculation order with the water circuits. The [commissioning report](commissioning/dwsim-coolant-parallel.json) includes the branch flow and energy balances, the crossed mixer inputs, and the timing run.

## Regulate parallel coolant branches from a PLC

Open `examples/commissioning/dwsim-coolant-valves.factory` in Studio. Place **Coolant control valve** devices between the splitter and mixer. The adjacent pipes keep their own resistance. Each valve adds its fully-open resistance divided by the square of its opening fraction. At 0% opening, the branch flow is zero. When every branch is closed, the loop stops circulating while the independent water circuits keep their own flows.

The packaged Nautilus program uses the model time as an input and writes the two `opening_pct` commands. Its sequence throttles the first valve, closes it, closes the second valve and reopens both. Read each valve's `flow_l_s` or the two branch flow tags at the headers to observe the result. The actuator is instantaneous at the DWSIM step boundary.

```sh
factory-sim run examples/commissioning/dwsim-coolant-valves.factory --ticks 1440 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coolant-valves.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coolant-valves-modbus.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The embedded test delays the worker while comparing identical model-time traces. The Modbus test runs the same PLC program in standalone Nautilus and checks the flow registers while injecting a delayed DWSIM step. Pass `--record-directory` with a new path to retain the raw traces and configuration. The [commissioning report](commissioning/dwsim-coolant-valves.json) includes timing and identifies the affected closure check.

## Run the steam and condensate heating circuit

Open `examples/steam-water-heating.factory` in Studio with the DWSIM worker selected, or run it from the FactorySim repository root.

```sh
factory-sim run examples/steam-water-heating.factory --ticks 1200 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-steam-heating.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The worker reads the water pump target, steam-valve opening and steam-trap enable command. It publishes water flow and outlet temperature, steam and condensate mass flow, condensate level and high level, and receiver backpressure on the existing tags.

The model uses IAPWS-IF97 and the DWSIM heat exchanger. It assumes saturated steam at the configured shell pressure, liquid water at atmospheric pressure, and a lumped condensate inventory in the shell. The duty is bounded by the water-side heat-transfer area, steam supply and available condensate space. The model reduces effective heat-transfer area as condensate accumulates. The trap limits drain flow according to its capacity and differential pressure. The receiver flow tag reports total delivered mass. The worker reports the fraction that flashes on entering the receiver separately as a mass flow. Source pressure sets the steam supply capacity. The film model assumes saturation at the shell and uses no valve superheat, shell pressure dynamics or distribution-line holdup.

The check disables the steam trap, restores drainage, shuts off steam and stops the water pump. It also runs a receiver with pressure above the shell pressure and verifies zero drain flow and the backpressure indication. The worker's source and sink enthalpies provide independent water-side and steam-side heat duties for the energy balance. The test checks their agreement, condensate mass conservation and the exact sample sequence against the autonomous worker.

## Heat a closed water circuit with steam

Open `examples/commissioning/dwsim-coupled-steam.factory` in Studio and select the DWSIM worker. The water circulates from a tank and pump through a steam exchanger, then through a water-to-glycol exchanger and back to the tank. Connect the steam supply through its control valve to the shell. Connect the shell outlet to the trap and the trap to the condensate receiver. Use the ordinary water ports to connect the supported water apparatus on the other side.

```sh
factory-sim run examples/commissioning/dwsim-coupled-steam.factory --ticks 2400 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-coupled-steam.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The trap and the steam valve can be controlled independently. The test blocks the trap, checks the rise in condensate level and the drop in duty, restores the trap and closes the steam valve. It also checks a receiver at higher pressure than the shell. The water and glycol continue to circulate through those changes. Each shell uses one supply, valve, trap and receiver. The shell pressure and saturation reference are fixed, with the same limits as the steam heating example above. Water can still flow when it reaches the 95 °C heating limit. The [commissioning report](commissioning/dwsim-coupled-steam.json) records the thermal and mass balances and the timing run.

## Run several circuits in one scene

The commissioning example `examples/commissioning/dwsim-composed.factory` contains the water tank with its embedded Nautilus program, the water and glycol cooler, the steam heating circuit, and a pneumatic pusher. Open it in Studio with the DWSIM worker selected or run it from the repository root.

```sh
factory-sim run examples/commissioning/dwsim-composed.factory --ticks 900 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-composed.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

The ports and pipes determine which apparatus belong to the same liquid circuit. An exchanger joins its two paths in the same calculation. FactorySim assigns each independent liquid circuit to a persistent DWSIM worker. It sends all interval requests before waiting for the replies and publishes the readings together at the same model time. A failed response or incorrect clock stops the simulation before that interval is published. The pneumatic and discrete equipment continues to use the scene's regular physics and PLC bindings.

The glycol worker warms its property and exchanger calculations before the initial snapshot. In the combined example, compare the duration of initialization separately from the time model steps take after startup. The measured runs and the Modbus checks are recorded in [the commissioning report](commissioning/dwsim-composed.json).

Each liquid circuit in a DWSIM scene must currently have a supported topology. A missing connection or unsupported layout is reported with the ID of an apparatus in the affected circuit. For a newly assembled project, select the worker in Studio and save the project to retain the DWSIM solver choice.

## Run a branched water network and bottling line

The native DWSIM solver can run a water network of connected sources, pumps, valves, filters, instruments, heaters, splitters, mixers, water-to-water heat exchangers, drains and fillers. In Studio, open the example and select the DWSIM worker. The existing conveyor, bottle handling, controller and Modbus profiles remain part of the original project.

```sh
factory-sim run examples/water-treatment-filling.factory --ticks 3120 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-water-network.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

FactorySim solves the hydraulic network using the scene elevations, pump and valve settings and pipe losses. The DWSIM worker transports water enthalpy through those flows using IAPWS-IF97 and a DWSIM heat exchanger. Splitters preserve the inlet temperature and concentration. Mixers combine enthalpy and suspended solids by reference mass flow. For the incompressible hydraulic calculation, a litre of reference flow represents one kilogram of water. Filter loading and pump wear use the existing empirical parameters. Pressure instruments continue to use the hydraulic pressure at their position.

The liquid network updates every 0.5 s. At each boundary, the filler requests at most the amount that the bottle under the nozzle can accept, and the solved volume is applied to that bottle. Bottle presence and dose status are available to the controller at the native 120 Hz scene rate. Filter replacement and pump reset edges are captured at the same rate.

The supported network holds liquid water at an atmospheric thermodynamic reference pressure, with inlet temperatures from 1 to 95 °C. The pipes and two sides of each exchanger must admit a directed calculation order after the inlet dependencies of dynamic storage tanks are removed. The specialized water-tank, steam and glycol circuits remain available alongside it in the same scene.

## Run closed water circuits with storage

Open `examples/commissioning/dwsim-water-recirculation.factory` in Studio. To assemble a new circuit, select the DWSIM worker before closing the loop and use a networked heated tank as storage. The example has two closed paths, each with a tank and a pump. A counterflow exchanger couples the paths. FactorySim rejects a directed cycle without a storage tank.

```sh
factory-sim run examples/commissioning/dwsim-water-recirculation.factory --ticks 1680 --trace-every 60 --dwsim-worker /path/to/DWSIM.WaterTankReference.dll
python3 scripts/test-dwsim-water-recirculation.py target/debug/factory-sim /path/to/DWSIM.WaterTankReference.dll
```

Each 0.5 s interval uses the tank inventory at its start to supply the outlet. After calculating the circuit, the worker mixes the return flow into the tank and applies the heater and ambient heat exchange. FactorySim limits withdrawal to the available inventory and inflow to the space left after withdrawal. The heater requires an enabled mixer and water at both ends of the interval. The model assumes well-mixed atmospheric tanks, with one kilogram per litre for hydraulic accounting and IAPWS-IF97 for enthalpy. The liquid range is 1–95 °C.

The check switches off the hot tank heater after six seconds, compares the FactorySim samples with the standalone worker and checks conservation of mass, enthalpy and suspended solids. It also fills an initially empty tank to verify the heater interlock and the inlet flow limit.

The [commissioning report](commissioning/dwsim-water-recirculation.json) records the 1:1 timing run and the two Nautilus runs. Embedded Nautilus uses the model clock. Standalone Nautilus polls through Modbus TCP and can keep reading the last published values while a calculation is late.
