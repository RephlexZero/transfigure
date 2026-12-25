// For tabs opened on version 0.2, which start their workers from this address.
// Newer pages use engine.js. Safe to delete once 0.2 is out of use.
let engine;

onmessage = async ({ data: m }) => {
  if (m.glue) {
    engine = import(m.glue).then(async (glue) => {
      await glue.default({ module_or_path: m.module });
      return glue;
    });
    engine.then(
      () => postMessage({ ready: true }),
      (e) => postMessage({ fatal: String(e) }),
    );
    return;
  }
  let glue;
  try {
    glue = await engine;
  } catch {
    return; // already reported as fatal
  }
  try {
    const out = m.names
      ? glue.worker_archive(m.names, m.files, m.format)
      : glue.worker_convert(m.bytes, m.config);
    postMessage({ out }, [out.buffer]);
  } catch (e) {
    // The engine reports problems as strings. Anything else is a wasm trap,
    // which leaves the instance unusable.
    postMessage(typeof e === "string" ? { error: e } : { crash: true });
  }
};
