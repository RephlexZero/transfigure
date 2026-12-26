// Takes files from the first moment: chosen, dropped or pasted, before the
// converter has arrived and after. Runs from inside the page.
(() => {
  const $ = (s) => document.querySelector(s);
  const set = (s, text) => ($(s).textContent = text);
  // What the page said at first, for the app to come back to.
  const keep = (s) => ($(s).dataset.start ??= $(s).innerHTML);
  const many = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;
  const root = document.documentElement;
  /** The two formats a conversion page is about. */
  const home = () => (document.body.dataset.home ?? "").split(" ");
  let pair;
  let loaded = 0;
  let depth = 0;
  root.classList.add("js");

  const early = (globalThis.early = {
    files: [],
    /** Someone asked for the samples. */
    samples: false,
    /** Opens the chooser: for one format, for what it should become, or for a folder. */
    pick(from = "", to = "", folder = false) {
      const input = $("#picker");
      pair = [from, to];
      // The list of formats comes with the scripts; a page knows its own.
      const own = from === home()[0] ? document.body.dataset.ends.split(" ") : [];
      input.accept = (early.ends?.(from) ?? own).map((e) => `.${e}`).join();
      input.webkitdirectory = folder;
      input.click();
    },
    /** How much of the converter has arrived, from 0 to 1; less than 0 when it can't. */
    load(share) {
      loaded = share;
      if (early.take) return;
      const n = early.files.length;
      const button = $("#main-btn");
      const parts = ["#facts", "#main-btn", "#links"];
      parts.forEach(keep);
      if (!n && !early.samples) button.removeAttribute("data-state");
      if (share < 0) {
        set("#facts", "The converter didn’t load. Check your connection.");
        button.removeAttribute("data-state");
        set("#main-btn", "Try again");
        set("#links", "");
      } else if (n || early.samples) {
        button.dataset.state = "busy";
        button.style.setProperty("--p", 5 + share * 95);
        button.innerHTML = "<span>Getting ready</span>";
        set("#facts", `${n ? `${many(n, "file")} waiting` : "The samples are next"}. This loads once.`);
        set("#links", "");
      } else {
        for (const s of parts) if ($(s).innerHTML !== $(s).dataset.start) $(s).innerHTML = $(s).dataset.start;
      }
    },
  });

  function add(files, how) {
    files = [...files];
    if (!files.length) return flood("");
    dispatchEvent(new Event("added"));
    if (early.take) return early.take(files, how, ...pair);
    early.files.push(...files.map((f) => [f, ...pair]));
    flood("");
    early.load(loaded);
  }
  const flood = (how) => ($("#flood").className = `flood ${how}`);

  async function walk(transfer) {
    // Entries have to be taken at once: the list is emptied after the event.
    const items = [...transfer.items].filter((i) => i.kind === "file");
    const roots = items.map((i) => [i.webkitGetAsEntry?.(), i.getAsFile()]);
    const files = [];
    const look = async (entry) => {
      if (entry.name[0] === ".") return;
      if (entry.isFile) {
        const file = await new Promise((ok, no) => entry.file(ok, no));
        file.path = entry.fullPath.slice(1);
        return files.push(file);
      }
      const reader = entry.createReader();
      for (let some; (some = await new Promise((ok, no) => reader.readEntries(ok, no))).length; ) {
        for (const one of some) await look(one).catch(() => {});
      }
    };
    for (const [entry, file] of roots) {
      if (entry?.isDirectory) await look(entry).catch(() => {});
      else if (file) files.push(file);
    }
    if (!files.length && roots.length) early.empty?.();
    return files;
  }

  const holds = (e) => e.dataTransfer?.types.includes("Files");
  const KINDS = { image: "picture", audio: "recording", video: "video", text: "text file" };
  addEventListener("dragenter", (e) => {
    if (!holds(e)) return;
    e.preventDefault();
    if (depth++) return;
    const items = [...e.dataTransfer.items].filter((i) => i.kind === "file");
    const n = items.length;
    const kinds = {};
    let known = 0;
    for (const { type } of items) {
      const kind = KINDS[type.split("/")[0]];
      if (kind) known++, (kinds[kind] = (kinds[kind] ?? 0) + 1);
    }
    const seen = Object.entries(kinds).map(([kind, count]) => many(count, kind)).join(", ");
    set("#flood-n", n ? many(n, "file") : "Drop");
    set("#flood-what", n > 1 && seen ? `${known < n ? "Including " : ""}${seen}.` : "");
    set("#flood-how", `Let go to add ${n === 1 ? "it. It stays" : `${n ? "them" : "your files"}. They stay`} on this device.`);
    flood("over");
  });
  addEventListener("dragover", (e) => {
    if (!holds(e)) return;
    e.preventDefault();
    const { style } = $("#flood");
    style.setProperty("--x", `${e.clientX}px`);
    style.setProperty("--y", `${e.clientY}px`);
  });
  addEventListener("dragleave", (e) => {
    if (!holds(e) || --depth > 0) return;
    depth = 0;
    flood("out");
    setTimeout(() => depth || flood(""), 310);
  });
  addEventListener("drop", async (e) => {
    if (!holds(e)) return;
    depth = 0;
    e.preventDefault();
    pair = home();
    add(await walk(e.dataTransfer), "drop");
  });
  addEventListener("paste", (e) => {
    const { files } = e.clipboardData ?? {};
    pair = home();
    if (files?.length) add(files, "paste");
  });
  addEventListener("change", (e) => {
    if (e.target.id !== "picker") return;
    pair ??= home();
    add(e.target.files, "pick");
    e.target.value = "";
  });
  addEventListener("click", (e) => {
    const asked = e.target.closest?.("[data-choose]");
    if (asked) return early.pick(...asked.dataset.choose.split(" "));
    if (e.target.closest?.("#hero-plates") || (!early.take && e.target.closest?.("#main-btn"))) return press();
    const act = !early.take && e.target.closest?.("[data-act]")?.dataset.act;
    if (act === "folder") early.pick("", "", true);
    if (act === "samples") {
      early.samples = true;
      early.load(loaded);
    }
  });
  /** Scripts are cached for good, so a wrong answer is asked for once more. */
  async function again() {
    const parts = [...document.querySelectorAll("script[src], link[rel=modulepreload]")].map((e) => e.src || e.href);
    await Promise.allSettled(parts.map((url) => fetch(url, { cache: "reload" })));
    location.reload();
  }
  function press() {
    if (loaded < 0) (early.retry ?? again)();
    else if (!early.files.length) early.pick(...home());
  }
  addEventListener("error", (e) => e.target.tagName === "SCRIPT" && early.load(-1), true);
})();
