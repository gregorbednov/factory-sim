let loading;

export function loadEngine() {
  const revision = new URL(import.meta.url).search;
  loading ??= import("./pkg/factory_sim.js" + revision).then(async (module) => {
    await module.default({ module_or_path: new URL("./pkg/factory_sim_bg.wasm" + revision, import.meta.url) });
    return module;
  }).catch((error) => {
    loading = undefined;
    throw error;
  });
  return loading;
}
