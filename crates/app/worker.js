// One conversion worker: runs the page's own wasm module on another thread.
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
