// Large videos are written to the browser's own disk, which no other site can
// see, because a phone hasn't the memory for them. Whoever uses such a file
// holds a lock by its name, so what a stop, a reload or a crash left behind
// can be told from what is still needed.
const START = "film-";

export const ours = (name) => name?.startsWith(START);
export const disk = async () => navigator.locks && (await navigator.storage?.getDirectory?.().catch(() => {}));

/** Resolves once the lock is held, to what lets go of it. */
export const hold = (name) =>
  new Promise((ok) => {
    navigator.locks.request(name, { mode: "shared" }, () => new Promise((done) => ok(done)));
  });

/** A new file, held. */
export async function fresh() {
  const folder = await disk();
  if (!folder) return null;
  const name = START + crypto.randomUUID();
  await hold(name);
  return folder.getFileHandle(name, { create: true });
}

/** Deletes what nobody holds on to any more. */
export async function sweep() {
  const folder = await disk();
  if (!folder) return;
  const names = [];
  for await (const name of folder.keys()) if (ours(name)) names.push(name);
  const { held } = await navigator.locks.query();
  const used = new Set(held.map((lock) => lock.name));
  for (const name of names) if (!used.has(name)) await folder.removeEntry(name).catch(() => {});
}
