"use strict";
/* A line icon from look/icons.js. */
function glyph(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "ui-i");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.innerHTML = ICONS[name] || "";
  return svg;
}
// Settings: one file shared by the normal and the administrator window, and the window that changes them.
const Settings = (() => {
  const DEFAULTS = { theme: "dark", colorSet: "gold", tone: "graphite", glass: "clear", textSize: "normal", degrees: "C", motion: "system", tips: true, shot: "window", autoCheck: false, tempChart: true, adminStart: "ask", shapes: {}, cellServer: "", cellModel: "", cellPort: 0, cellShare: true, cellSave: true, cellSteps: true,
    cellFolder: "", cellProgram: "", cellContext: 16384, cellCache: "q8_0", cellGpu: "auto", cellLayers: 0, cellProvider: "openai", cellCloud: {}, cellUrl: "" };
  const invoke = (command, args) => window.__TAURI__ ? window.__TAURI__.core.invoke(command, args) : Promise.reject(new Error("SSID is not running."));
  let values = { ...DEFAULTS }, about = { folder: "", version: "", built: 0 };
  const listeners = [];
  const get = (key) => values[key];
  const tell = (keys) => listeners.forEach((listen) => listen(keys));

  // The browser storage only remembers the look, so the first frame has the right colors before the file is read.
  const LOOK = { theme: "ssid-theme", colorSet: "ssid-color-set", tone: "ssid-tone", glass: "ssid-glass", textSize: "ssid-text-size", motion: "ssid-motion" };
  try { for (const [key, name] of Object.entries(LOOK)) values[key] = localStorage.getItem(name) || DEFAULTS[key]; } catch (_) {}

  let saving = Promise.resolve();
  function set(changes) {
    for (const [key, value] of Object.entries(changes)) values[key] = value ?? DEFAULTS[key];
    tell(Object.keys(changes));
    saving = saving.then(() => invoke("ssid_settings_change", { changes })).then(() => note("Saved."), () => note("The settings could not be saved."));
    return saving;
  }
  const ready = invoke("ssid_settings").then((saved) => {
    about = { folder: saved.folder || "", version: saved.version || "", built: Number(saved.built) || 0 };
    const file = saved.settings || {}, moved = {};
    // Choices made before the settings file existed are moved into it once.
    try {
      const theme = localStorage.getItem("ssid-theme");
      if (!("theme" in file) && theme) moved.theme = theme;
      if (!("shapes" in file)) {
        const shapes = {};
        for (const key of Object.keys(localStorage)) if (key.startsWith("ssid-shape:")) shapes[key.slice(11)] = localStorage.getItem(key);
        if (Object.keys(shapes).length) moved.shapes = shapes;
      }
    } catch (_) {}
    for (const key of Object.keys(DEFAULTS)) if (key in file && typeof file[key] === typeof DEFAULTS[key]) values[key] = file[key];
    tell(Object.keys(DEFAULTS));
    if (Object.keys(moved).length) return set(moved);
  }).catch(() => {});

  /* Another window may have changed the file. */
  async function reload() {
    await saving;
    const file = (await invoke("ssid_settings").catch(() => null))?.settings;
    if (!file) return;
    const next = (key) => key in file && typeof file[key] === typeof DEFAULTS[key] ? file[key] : DEFAULTS[key];
    const changed = Object.keys(DEFAULTS).filter((key) => JSON.stringify(values[key]) !== JSON.stringify(next(key)));
    for (const key of changed) values[key] = next(key);
    if (changed.length) tell(changed);
  }

  /* ---- Look ---- */
  const lightWindows = matchMedia("(prefers-color-scheme: light)"), lessMotion = matchMedia("(prefers-reduced-motion: reduce)");
  const THEMES = [["dark", "Dark"], ["medium", "Medium"], ["light", "Light"]];
  const themeNow = () => values.theme === "system" ? lightWindows.matches ? "light" : "dark" : THEMES.some(([id]) => id === values.theme) ? values.theme : "dark";
  /* A tone that is no longer offered gives the nearest one. */
  const toneNow = () => ({ copper: "amber", rust: "crimson" })[values.tone] || values.tone;
  const nextTheme = () => THEMES[(THEMES.findIndex(([id]) => id === themeNow()) + 1) % THEMES.length];
  /* Temperatures are kept in Celsius. This turns the ones in a text into the unit the person reads. */
  const warm = (text) => values.degrees !== "F" ? text : String(text).replace(/(-?\d+(?:\.\d+)?)( to )(-?\d+(?:\.\d+)?) °C/g, (_, a, to, b) => Math.round(a * 1.8 + 32) + to + Math.round(b * 1.8 + 32) + " °F")
    .replace(/(-?\d+(?:\.\d+)?) °C( below)?/g, (_, value, below) => Math.round(value * 1.8 + (below ? 0 : 32)) + " °F" + (below || ""));
  function applyLook() {
    const root = document.documentElement;
    Object.assign(root.dataset, { theme: themeNow(), set: values.colorSet, tone: toneNow(), glass: values.glass, size: values.textSize });
    root.classList.toggle("still", values.motion === "reduced" || values.motion === "system" && lessMotion.matches);
    root.classList.toggle("no-tips", !values.tips);
    try { for (const [key, name] of Object.entries(LOOK)) localStorage.setItem(name, values[key]); } catch (_) {}
    document.querySelectorAll(".drive-art").forEach((art) => art.redraw());
    document.dispatchEvent(new Event("ssid-look"));
    const toggle = document.getElementById("theme-toggle");
    if (toggle) toggle.dataset.tipText = "Switch to the " + nextTheme()[1].toLowerCase() + " theme.";
  }
  listeners.push((keys) => { if (keys.some((key) => (key in LOOK || key === "tips"))) applyLook(); });
  lightWindows.addEventListener("change", applyLook);
  lessMotion.addEventListener("change", applyLook);

  /* ---- The settings window ---- */
  const el = (tag, className, text) => { const node = document.createElement(tag); if (className) node.className = className; if (text != null) node.textContent = text; return node; };
  let dialog = null, page = "look";
  function note(text) { if (dialog?.open) dialog.querySelector("#settings-status").textContent = text; }
  function row(title, about, control) {
    const line = el("div", "set-row"), words = el("div", "set-words"), id = "set-" + title.toLowerCase().replace(/[^a-z]+/g, "-");
    const name = el("strong", "", title);
    name.id = id;
    words.append(name, el("small", "", about));
    control.setAttribute("aria-labelledby", id);
    line.append(words, control);
    return line;
  }
  /* A row of pictures to choose from. */
  function swatches(key, name, options, picture) {
    const group = el("div", "swatches");
    group.setAttribute("role", "group");
    group.setAttribute("aria-label", name);
    for (const [value, label] of options) {
      const button = el("button");
      button.type = "button";
      button.setAttribute("aria-pressed", String((key === "tone" ? toneNow() : values[key]) === value));
      button.innerHTML = picture(value);
      button.append(el("span", "", label));
      button.addEventListener("click", () => { set({ [key]: value }); [...group.children].forEach((other) => other.setAttribute("aria-pressed", String(other === button))); });
      group.append(button);
    }
    return group;
  }
  function stacked(line) { line.classList.add("stacked"); return line; }
  const SETS = [["gold", "Gold", "#d4af37"], ["silver", "Silver", "#edf3f5"], ["ice", "Ice", "#7fe3ff"], ["emerald", "Emerald", "#62dba2"], ["peridot", "Peridot", "#c5dc5a"]];
  const TONES = ["Graphite", "Steel", "Verdigris", "Sage", "Olive", "Bronze", "Cobalt", "Petrol", "Lagoon", "Jade", "Fern", "Lime", "Brass", "Amber", "Crimson", "Obsidian"].map((name) => [name.toLowerCase(), name]);
  const colorPicture = (id) => { const color = SETS.find((entry) => entry[0] === id)[2]; return `<svg viewBox="0 0 90 30" preserveAspectRatio="none" aria-hidden="true"><rect width="90" height="30" fill="#121416"/><rect x="34" width="22" height="8" fill="${color}"/><path d="M34 8L2 16M56 8L88 16" stroke="${color}" vector-effect="non-scaling-stroke"/><rect x="2" y="16" width="86" height="14" fill="#2a2f31"/></svg>`; };
  const metalPicture = (id) => `<svg viewBox="0 0 90 30" preserveAspectRatio="none" color="var(--tone-${id})" aria-hidden="true"><rect width="90" height="30" fill="currentColor"/><path d="M0 0H52L30 30H0Z" fill="#fff" opacity=".16"/><path d="M52 0L90 18V30H30Z" opacity=".34"/></svg>`;

  /* A text field. What is being typed is kept apart, so drawing the page again does not lose it. */
  const drafts = {};
  function field(id, className, value, placeholder = "") {
    const input = el("input", className);
    input.id = id;
    input.type = "text";
    input.spellcheck = false;
    input.placeholder = placeholder;
    input.value = drafts[id] ?? value;
    input.addEventListener("input", () => { drafts[id] = input.value; });
    input.addEventListener("change", () => setTimeout(() => { if (!input.hasAttribute("aria-invalid") && String(get({ "cell-port": "cellPort", "cell-context": "cellContext", "cell-layers": "cellLayers" }[id])) === input.value) delete drafts[id]; }, 0));
    return input;
  }
  function choice(key, options, after) {
    const group = el("div", "seg");
    group.setAttribute("role", "group");
    for (const [value, label] of options) {
      const button = el("button", "", label);
      button.type = "button";
      button.setAttribute("aria-pressed", String(values[key] === value));
      button.addEventListener("click", () => { set({ [key]: value }); [...group.children].forEach((other) => other.setAttribute("aria-pressed", String(other === button))); after?.(); });
      group.append(button);
    }
    return group;
  }
  function toggle(key) {
    const button = el("button", "set-switch");
    button.type = "button";
    button.setAttribute("role", "switch");
    const show = () => { button.setAttribute("aria-checked", String(!!values[key])); button.replaceChildren(el("i"), el("span", "", values[key] ? "On" : "Off")); };
    button.addEventListener("click", () => { set({ [key]: !values[key] }); show(); });
    show();
    return button;
  }
  function action(label, run, danger) {
    const button = el("button", danger ? "danger" : "", label);
    button.type = "button";
    button.addEventListener("click", () => run(button));
    return button;
  }
  /* The same words as in the release notes, in one time for everybody. */
  const builtText = (seconds) => new Date(seconds * 1000).toISOString().slice(0, 16).replace("T", " ") + " UTC";
  /* A button that changes or removes something asks once more in place. */
  function twice(label, sure, run) {
    let armed = 0;
    return action(label, (button) => {
      if (!armed) { button.textContent = sure; button.classList.add("danger"); armed = setTimeout(() => { armed = 0; button.textContent = label; button.classList.remove("danger"); }, 4000); return; }
      clearTimeout(armed);
      armed = 0;
      button.textContent = label;
      button.classList.remove("danger");
      run(button);
    });
  }

  const PAGES = {
    look: ["Look", () => [
      row("Theme", "System follows your desktop, dark or light.", choice("theme", [...THEMES, ["system", "System"]])),
      stacked(row("Color", "Marks what you chose.", swatches("colorSet", "Color", SETS, colorPicture))),
      stacked(row("Tone", "The color of the metal behind everything.", swatches("tone", "Tone", TONES, metalPicture))),
      row("Panels", "Solid is easier to read over a remote connection.", choice("glass", [["clear", "Crystal"], ["solid", "Solid"]])),
      row("Text size", "Large suits a big or distant screen.", choice("textSize", [["normal", "Normal"], ["large", "Large"]])),
      row("Movement", "Reduced stops pulsing and sliding parts.", choice("motion", [["system", "System"], ["reduced", "Reduced"], ["full", "Full"]])),
    ]],
    general: ["General", () => [
      row("Temperature in", "Used on every page and in saved reports.", choice("degrees", [["C", "Celsius"], ["F", "Fahrenheit"]])),
      row("Explain things I point at", "The i buttons work either way.", toggle("tips")),
      row("Screenshots start with", "You can switch in the screenshot window too.", choice("shot", [["window", "Window"], ["page", "Whole page"]])),
    ]],
    drives: ["Drives", () => {
      const shapes = Object.keys(values.shapes).length, windows = !/Linux/i.test(navigator.userAgent);
      const reset = twice("Reset", "Reset " + shapes + "?", () => { set({ shapes: {} }); draw(); });
      reset.disabled = !shapes;
      return [
        row("Opened without administrator rights", (windows ? "Windows" : "Linux") + " only shows flash and memory details to an administrator.", choice("adminStart", [["ask", "Ask me"], ["always", windows ? "Restart right away" : "Ask for the password"]])),
        row("Check a drive when I open it", "Reads it once, without pressing Check SSD.", toggle("autoCheck")),
        row("Temperatures over time", "Asks every NVMe drive for its health log every 10 seconds while SSID is open. When off, SSID still asks while a Sanitize runs.", toggle("tempChart")),
        row("Chosen drive outlines", shapes ? shapes + (shapes === 1 ? " drive has an outline you picked." : " drives have an outline you picked.") : "Every drive uses the outline SSID worked out.", reset),
      ];
    }],
    cell: ["Cell", () => Cell.settingsRows({ row, toggle, twice, field })],
    local: ["Local models", () => Cell.localRows({ row, choice, field, note })],
    cloud: ["Cloud models", () => Cell.cloudRows({ row, twice, field, note })],
    about: ["About", () => {
      const reset = twice("Reset", "Reset everything?", () => { set(Object.fromEntries(Object.keys(DEFAULTS).map((key) => [key, null]))); draw(); });
      return [
        row("SSID", "Reads what SSDs say about themselves.", el("span", "set-value", about.version ? "Version " + about.version : "")),
        ...(about.built ? [row("Built", "Tells two copies with the same version apart.", el("span", "set-value", builtText(about.built)))] : []),
        row("Data folder", about.folder || "Not known", action("Open folder", () => invoke("ssid_data_folder").catch(() => note("The folder could not be opened.")))),
        row("Keyboard", "Screenshot, settings and Cell.", el("span", "set-value", "Ctrl+Shift+S, Ctrl+Comma, Ctrl+K")),
        row("All settings", "Puts every setting back to how it started. Chats and captures stay.", reset),
      ];
    }],
  };
  function draw() {
    const nav = dialog.querySelector(".set-nav"), body = dialog.querySelector(".set-body"), top = body.dataset.page === page ? body.scrollTop : 0;
    const typing = document.activeElement?.matches("input[id]") && body.contains(document.activeElement) ? document.activeElement : null, caret = typing && [typing.selectionStart, typing.selectionEnd];
    nav.replaceChildren(...Object.entries(PAGES).map(([id, [name]]) => {
      const tab = el("button", "", name);
      tab.type = "button";
      tab.setAttribute("role", "tab");
      tab.setAttribute("aria-selected", String(id === page));
      tab.tabIndex = id === page ? 0 : -1;
      tab.addEventListener("click", () => { page = id; note(""); draw(); dialog.querySelector('.set-nav [aria-selected="true"]').focus(); });
      return tab;
    }));
    body.replaceChildren(...PAGES[page][1]());
    body.setAttribute("aria-label", PAGES[page][0]);
    body.dataset.page = page;
    body.scrollTop = top;
    const same = typing && document.getElementById(typing.id);
    if (same) { same.focus(); try { same.setSelectionRange(...caret); } catch (_) {} }
    if (["cell", "local", "cloud"].includes(page)) Cell.lookOnce();
  }
  function open(where) {
    if (where) page = where;
    dialog = document.getElementById("settings");
    if (!dialog.dataset.ready) {
      dialog.dataset.ready = "yes";
      dialog.querySelector("#settings-close").addEventListener("click", () => dialog.close());
      dialog.querySelector(".set-nav").addEventListener("keydown", (event) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key], ids = Object.keys(PAGES);
        if (!step) return;
        event.preventDefault();
        page = ids[(ids.indexOf(page) + step + ids.length) % ids.length];
        draw();
        dialog.querySelector('.set-nav [aria-selected="true"]').focus();
      });
    }
    draw();
    note("");
    if (!dialog.open) dialog.showModal();
  }
  return { get, set, ready, open, reload, drafts, applyLook, nextTheme, warm, invoke, onChange: (listen) => listeners.push(listen), redraw: () => { if (dialog?.open) draw(); } };
})();
