const revision = new URL(import.meta.url).search;
const moduleUrl = new URL("./pkg/factory_sim.js" + revision, import.meta.url);
const wasmUrl = new URL("./pkg/factory_sim_bg.wasm" + revision, import.meta.url);

self.onmessage = async ({ data }) => {
  try {
    const wasm = await import(moduleUrl);
    await wasm.default({ module_or_path: wasmUrl });
    if (data.kind === "validate") {
      wasm.validate_des(data.scenario);
      self.postMessage({ result: true });
    } else if (data.kind === "run") {
      self.postMessage({ result: JSON.parse(wasm.run_des(data.scenario)) });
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
      const result = wasm.apply_physics_observations(
        data.scenario, data.observations, data.physicalNode, data.node, data.operation, data.mode
      );
      self.postMessage({ result });
    }
  } catch (error) {
    self.postMessage({ error: error instanceof Error ? error.message : String(error) });
  }
};
