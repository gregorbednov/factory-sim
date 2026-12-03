const revision = new URL(import.meta.url).search;
const moduleUrl = new URL("./pkg/factory_sim.js" + revision, import.meta.url);
const wasmUrl = new URL("./pkg/factory_sim_bg.wasm" + revision, import.meta.url);

self.onmessage = async ({ data }) => {
  try {
    const wasm = await import(moduleUrl);
    await wasm.default({ module_or_path: wasmUrl });
    if(data.kind==="admission"){
      const rows=wasm.check_admission(data.scenario,JSON.stringify(data.request),()=>self.postMessage({completed:0}));
      self.postMessage({result:JSON.parse(rows)});
    } else if (data.kind === "validate") {
      wasm.validate_des(data.scenario);
      self.postMessage({ result: true });
    } else if (data.kind === "optimize") {
      const result = wasm.optimize_des(data.scenario, JSON.stringify(data.config),
        (completed, total) => self.postMessage({completed, total}));
      self.postMessage({result:JSON.parse(result)});
    } else if (data.kind === "run") {
      self.postMessage({ result: JSON.parse(wasm.run_des(data.scenario, completed => self.postMessage({completed}))) });
    } else if (data.kind === "observe") {
      const progress = (completed) => self.postMessage({ completed });
      const inputs = [data.scene, data.commands, data.ticks, data.seeds, progress];
      const result = data.capture === "assignment"
        ? wasm.replay_transfer_assignment(data.assignment, ...inputs)
        : data.capture === "transfers"
          ? wasm.trace_physics_transfers(...inputs)
          : wasm.observe_physics(...inputs);
      self.postMessage({ result });
    } else if (data.kind === "export-assignment") {
      const result = wasm.export_transfer_assignment(data.scenario, data.instance, data.node,
        data.fromPort, data.toPort, data.inputProduct, data.withinMs);
      self.postMessage({ result });
    } else if (data.kind === "apply-transfer") {
      const result = wasm.apply_transfer_feedback(data.scenario, data.feedback, data.replication);
      self.postMessage({ result: JSON.parse(result) });
    } else if (data.kind === "apply") {
      const result = wasm.import_equipment_durations(
        data.scenario, data.observations, JSON.stringify(data.choices), data.newLine
      );
      self.postMessage({ result });
    }
  } catch (error) {
    self.postMessage({ error: error instanceof Error ? error.message : String(error) });
  }
};
