"use strict";
// Drives drawn to measure, with their specs written on the parts or on leader lines.
// The M.2 board and the 2.5-inch case come from look/boards.js. A board is a typical one of its kind, not a survey of this drive.
const DriveArt = (() => {
  const SHAPES = { m2: { label: "M.2 2280" }, sata: { label: "2.5-inch SATA" }, u2: { label: "2.5-inch U.2" }, card: { label: "PCIe card" }, plain: { label: "Shape unknown" } };
  const M2_MODELS = /SB-RKT|HBRPEKN|SSDPEKK[WF]|SSDPEKNW|Samsung SSD 9[6789]0 (EVO|PRO)|WDS\d+[GT]\dX0E|CT\d+P[1235]|CT\d+T[57]00/i;

  function shapeOf(disk, chosen) {
    if (SHAPES[chosen]) return { kind: chosen, assumed: false };
    const model = String(disk?.model || ""), bus = String(disk?.bus || "").toUpperCase();
    if (disk?.thunderbolt) return { kind: "plain", assumed: true };
    if (M2_MODELS.test(model)) return { kind: "m2", assumed: false };
    if (bus === "NVME") return { kind: Number(disk.maxLinkWidth) >= 8 ? "card" : "m2", assumed: true };
    if (bus === "SATA" || bus === "ATA") return { kind: "sata", assumed: true };
    return { kind: "plain", assumed: true };
  }

  const NS = "http://www.w3.org/2000/svg";
  function node(tag, attrs, text) {
    const el = document.createElementNS(NS, tag);
    for (const [key, value] of Object.entries(attrs || {})) el.setAttribute(key, value);
    if (text != null) el.textContent = text;
    return el;
  }
  const measure = document.createElement("canvas").getContext("2d");
  const r1 = (v) => Math.round(v * 10) / 10;
  // Text that does not fit is shortened. The full text stays in a tooltip.
  function label(x, y, text, cls, room, anchor) {
    const small = cls !== "" && cls !== "on", sizeOf = (name, other) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || other;
    let size = small ? sizeOf("--t-small", 12) : sizeOf("--t-body", 14);
    measure.font = small && cls !== "s" ? size + "px 'Barlow Semi Condensed', 'Segoe UI', sans-serif" : "500 " + size + "px Barlow, 'Segoe UI', sans-serif";
    let shown = String(text), narrow = "";
    // A name that is too long is set narrower, then smaller, before it is cut.
    for (const next of small ? [] : [" narrow", " narrow less", " narrow least"]) if (measure.measureText(shown).width > room) {
      narrow = next;
      if (next.endsWith("less")) { size = sizeOf("--t-small", 12); room += 8; } else if (next.endsWith("least")) size = 12;
      measure.font = "600 " + size + "px 'Barlow Semi Condensed', 'Segoe UI', sans-serif";
    }
    while (shown.length > 2 && measure.measureText(shown).width > room) shown = shown.replace(/…$/, "").slice(0, -1).trimEnd() + "…";
    const el = node("text", { x: r1(x), y: r1(y), "font-size": size, class: cls + narrow, "text-anchor": anchor || "start" }, shown);
    if (shown !== String(text)) el.append(node("title", {}, text));
    return el;
  }

  // Shapes with no measured drawing: an outline, a plug and a label. Sizes in millimeters.
  function pins(count, first, step, line) { let d = ""; for (let i = 0; i < count; i++) d += line(first + i * step); return d; }
  const CLOSED = {
    card: { W: 168, H: 69, label: [16, 7, 144, 48], edge: "M4 0H168V62H82V69H38V63.500H36V69H22V62H4Z", fine: "M4 0H1V69H4Z", gold: pins(43, 23.4, 1.36, (x) => x < 35.4 || x > 38.6 ? `M${x - 0.35} 63.600h.7v4.600h-.7z` : "") },
    plain: { W: 80, H: 22, label: [2, 2, 76, 18], edge: "M.8 0H79.200Q80 0 80 .8V21.200Q80 22 79.200 22H.8Q0 22 0 21.200V.8Q0 0 .8 0Z" },
  };
  function plan(kind) {
    if (CLOSED[kind]) return CLOSED[kind];
    if (kind === "u2") return { ...BOARDS.sata, hair: "", fine: BOARDS.sata.edge, gold: pins(34, 15.4, 1.19, (y) => `M1 ${y - 0.3}h3v.6h-3z`) };
    return BOARDS[kind];
  }

  // One drawing at x, y with u pixels for each millimeter. Line weights do not scale.
  function drawing(kind, x, y, u, missing = {}) {
    const K = plan(kind), g = node("g", { class: "ui-board", transform: `translate(${r1(x)} ${r1(y)}) scale(${u})` });
    const add = (d, cls) => { const all = Array.isArray(d) ? d.join("") : d; if (all) g.append(node("path", { d: all, class: cls, "vector-effect": "non-scaling-stroke" })); };
    const rect = (r, cls) => g.append(node("rect", { x: r[0], y: r[1], width: r[2], height: r[3], rx: 0.15, class: cls, "vector-effect": "non-scaling-stroke" }));
    const chip = (r) => { rect(r, "chip"); rect([r[0] + 0.3, r[1] + 0.3, r[2] - 0.6, r[3] - 0.6], "hair"); };
    add(K.edge, kind === "m2" ? "mask" : kind === "plain" ? "case open" : "case");
    if (kind !== "m2") { add(K.hidden, "hidden"); add(K.fine, "fine"); add(K.hair, "hair"); add(K.gold, "gold"); return g; }
    for (const [part, cls] of [["copper", "copper"], ["trace", "trace"], ["via", "via"], ["pad", "pad"], ["finger", "gold"], ["ring", "gold"], ["silk", "silk"], ["small", "small"], ["ends", "ends"], ["coil", "coil"], ["coilIn", "hair"], ["can", "can"]]) add(K[part], cls);
    chip(K.parts.pmic); chip(K.parts.sensor);
    for (const [part, spot] of [["flash", "nand-0"], ["flash", "nand-1"], ["flash", "nand-2"], ["flash", "nand-3"], ["mem", "dram"], ["ctrl", "controller"]]) if (missing[part]) rect(K.parts[spot], "unread"); else chip(K.parts[spot]);
    return g;
  }

  // The same drives at the size of a word: the shape and its large parts only.
  function icon(kind, w, h) {
    const K = plan(kind), u = Math.min((w - 2) / K.W, (h - 2) / K.H), x = (w - K.W * u) / 2, y = (h - K.H * u) / 2;
    const svg = node("svg", { class: "ui-outline", width: w, height: h, viewBox: `0 0 ${w} ${h}`, "aria-hidden": "true" });
    if (w > 120) { svg.append(drawing(kind, x, y, u)); return svg; }
    const g = node("g", { transform: `translate(${x} ${y}) scale(${u})` }), line = (d, o = 1) => g.append(node("path", { d, "vector-effect": "non-scaling-stroke", opacity: o })), solid = (d, o) => g.append(node("path", { d, class: "solid", opacity: o }));
    const box = ([a, b, c, d]) => `M${a} ${b}h${c}v${d}h${-c}z`, tight = ([a, b, c, d]) => box([a + 0.75, b + 0.75, c - 1.5, d - 1.5]);
    line(K.edge);
    if (kind === "m2") { solid(box([0.3, 5.8, 2.2, 14.8]) + box([0.3, 1.4, 2.2, 2.6]), 0.55); solid(tight(K.parts.controller), 1); solid(tight(K.parts.dram) + [0, 1, 2, 3].map((i) => tight(K.parts["nand-" + i])).join(""), 0.6); }
    else if (kind === "sata") { solid("M0 15h7v11H0zM0 28.500h7v22H0z", 0.7); line("M16 12H88V58H16Z", 0.5); }
    else if (kind === "u2") { solid("M0 15h7v40H0z", 0.7); line("M16 12H88V58H16Z", 0.5); }
    else if (kind === "card") { solid("M23 63h12v6H23zM39 63h43v6H39z", 0.7); line("M16 8H158V54H16Z", 0.5); }
    svg.append(g);
    return svg;
  }

  const fmt = (n) => n.toLocaleString("en-US");
  function dieName(spec, index) {
    const channel = Math.floor(index / (spec.perChannel * spec.perCe)), rest = index % (spec.perChannel * spec.perCe);
    const parts = ["Channel " + channel, "chip enable " + Math.floor(rest / spec.perCe)];
    if (spec.diesKnown) parts.push("die " + (rest % spec.perCe));
    return parts.join(", ");
  }

  // spec: { kind, controller:{name,rows,known}, memory:{name,rows,known,none}, flash:{name,marks,rows,side,known}, connection, connectionNote,
  //         channels, perChannel, perCe, diesKnown, blocksPerDie, pagesPerBlock, planes, endurance, message, detail }
  function view(spec) {
    const root = document.createElement("div");
    root.className = "drive-art";
    const hasMap = !!(spec.channels && spec.perChannel && spec.perCe && spec.channels <= 32 && spec.channels * spec.perChannel * spec.perCe <= 1024);
    const total = hasMap ? spec.channels * spec.perChannel * spec.perCe : 0;
    let selected = hasMap ? Math.min(total - 1, (Math.floor((spec.channels - 1) / 2) + 1) * spec.perChannel * spec.perCe - 1) : -1;
    const svg = node("svg", { class: "outline ui-hw", role: "group", "aria-label": "Outline of the drive" });
    const panel = document.createElement("div");
    panel.className = "die-panel" + (hasMap ? "" : " quiet");
    const head = document.createElement("div");
    head.className = "die-head";
    const title = document.createElement("h3"), info = document.createElement("p");
    title.setAttribute("aria-live", "polite");
    head.append(title, info);
    panel.append(head);
    const canvas = document.createElement("canvas");
    const showBlocks = hasMap && spec.diesKnown && spec.blocksPerDie > 0 && spec.blocksPerDie <= 60000;
    if (showBlocks) { canvas.setAttribute("role", "img"); canvas.setAttribute("aria-label", fmt(spec.blocksPerDie) + " blocks in each die"); panel.append(canvas); }
    root.append(svg, panel);
    let width = 0, grid = null, hover = -1;

    function blockText() {
      if (!hasMap) { title.textContent = spec.message || "Flash layout not reported"; info.textContent = spec.detail || ""; return; }
      title.textContent = dieName(spec, selected);
      info.textContent = hover >= 0 ? `Block ${fmt(hover)} of ${fmt(spec.blocksPerDie)}`
        : spec.blocksPerDie ? `${fmt(spec.blocksPerDie)} blocks${spec.pagesPerBlock ? `, ${fmt(spec.pagesPerBlock)} pages in each` : ""}` : "Blocks per die not reported";
    }
    function drawBlocks() {
      if (!showBlocks || !width) return;
      const ratio = window.devicePixelRatio || 1, w = width - 26, h = 96, planes = spec.planes > 1 && spec.blocksPerDie % spec.planes === 0 ? spec.planes : 1;
      const each = spec.blocksPerDie / planes, gap = planes > 1 ? 12 : 0, pw = (w - gap * (planes - 1)) / planes, ideal = Math.sqrt((each * h) / pw);
      let rows = 0;
      for (let r = 4; r <= 90; r++) if (each % r === 0 && Math.abs(Math.log(r / ideal)) < Math.abs(Math.log((rows || 1) / ideal))) rows = r;
      if (!rows || Math.abs(Math.log(rows / ideal)) > 0.6) rows = Math.max(1, Math.round(ideal));
      const cols = Math.ceil(each / rows), cw = pw / cols, ch = h / rows;
      grid = { rows, cols, cw, ch, pw, gap, planes, each };
      canvas.width = Math.round(w * ratio); canvas.height = Math.round(h * ratio); canvas.style.height = h + "px";
      const ctx = canvas.getContext("2d"), css = getComputedStyle(root), cell = css.getPropertyValue("--data").trim(), pick = css.getPropertyValue("--pick").trim();
      ctx.scale(ratio, ratio);
      ctx.fillStyle = cell;
      ctx.globalAlpha = 0.62;
      const gx = Math.min(1.25, cw * 0.25), gy = Math.min(1.25, ch * 0.25);
      for (let p = 0; p < planes; p++) for (let i = 0; i < each; i++) {
        const on = p * each + i === hover; if (on) { ctx.fillStyle = pick; ctx.globalAlpha = 1; }
        ctx.fillRect(p * (pw + gap) + Math.floor(i / rows) * cw, (i % rows) * ch, cw - gx, ch - gy);
        if (on) { ctx.fillStyle = cell; ctx.globalAlpha = 0.62; }
      }
    }
    canvas.addEventListener("mousemove", (event) => {
      if (!grid) return;
      const p = Math.floor(event.offsetX / (grid.pw + grid.gap)), x = Math.floor((event.offsetX - p * (grid.pw + grid.gap)) / grid.cw), y = Math.floor(event.offsetY / grid.ch), i = x * grid.rows + y;
      const next = p < grid.planes && x < grid.cols && y < grid.rows && i < grid.each ? p * grid.each + i : -1;
      if (next !== hover) { hover = next; drawBlocks(); blockText(); }
    });
    canvas.addEventListener("mouseleave", () => { hover = -1; drawBlocks(); blockText(); });

    function draw() {
      const W = Math.floor(root.clientWidth);
      if (!W) return;
      width = W;
      const K = plan(spec.kind), board = spec.kind === "m2", small = parseFloat(getComputedStyle(root).getPropertyValue("--t-small")) || 12, big = small + 2, leadRoom = small * (small > 13 ? 7.8 : 9);
      const roomy = W > 700 && (hasMap || !board) && (spec.connection || spec.flash.side?.length), most = board || spec.kind === "plain" ? hasMap ? Math.max(164, Math.min(300, innerHeight * 0.215)) : 260 : 250;
      let dw = roomy ? W - 2 - leadRoom * 2 : W - 2, dh = dw * K.H / K.W;
      if (dh > most) { dh = most; dw = dh * K.W / K.H; }
      const gx = (W - dw) / 2, gy = 1, u = dh / K.H, at = (r) => ({ x: gx + r[0] * u, y: gy + r[1] * u, w: r[2] * u, h: r[3] * u });
      const per = hasMap ? spec.perChannel * spec.perCe : 0;
      svg.replaceChildren();
      const noMemory = !spec.memory.known || spec.memory.none;
      svg.append(drawing(spec.kind, gx, gy, u, { ctrl: !spec.controller.known, mem: noMemory, flash: !spec.flash.known }));
      const put = (...args) => svg.append(label(...args)), group = (cls, areas) => areas.forEach((q) => svg.append(node("rect", { x: r1(q.x), y: r1(q.y), width: r1(q.w), height: r1(q.h), class: "part " + cls })));
      const tab = (q, f) => svg.append(node("rect", { x: r1(q.x), y: r1(q.y), width: r1(q.w), height: 2, class: "tab f-" + f }));
      // Side by side with the drive there is room for the connection. In a narrow page it goes on the controller.
      const controls = roomy || !spec.connection ? spec.controller.rows : [["Connection", spec.connection], ...spec.controller.rows];
      if (board) {
        const mark = (q, part, f, marks) => {
          if (part.known && !part.none) { tab(q, f); svg.append(node("circle", { cx: r1(q.x + q.w - 7), cy: r1(q.y + 9), r: 1.6, class: "pin1" })); }
          put(q.x + 7, q.y + big + 5, part.name, "on", q.w - 18);
          marks.slice(0, Math.floor((q.h - big - 12) / (small + 3))).forEach((text, i) => put(q.x + 7, q.y + big + 9 + (i + 1) * (small + 3) - 2, text, "on2", q.w - 9));
        };
        const flash = [0, 1, 2, 3].map((i) => at(K.parts["nand-" + i])), values = (rows) => rows.map((row) => row[1]);
        mark(at(K.parts.controller), spec.controller, "logic", values(controls));
        mark(at(K.parts.dram), spec.memory, "memory", values(spec.memory.rows));
        flash.forEach((q) => mark(q, spec.flash, "data", spec.flash.marks || []));
        tab(at(K.parts.pmic), "link");
        group("at-ctrl", [at(K.parts.controller)]); group("at-mem", [at(K.parts.dram)]); group("at-flash", flash);
      } else {
        // A closed case, or a shape nobody knows: what the drive reports is set out on its label.
        const L = at(K.label), col = L.w / 3, step = small + big + 12, room = Math.max(1, Math.floor((L.h - big - 26) / step));
        svg.append(node("rect", { x: r1(L.x), y: r1(L.y), width: r1(L.w), height: r1(L.h), rx: 2, class: "label" }));
        [[spec.controller, "logic", controls, "at-ctrl"], [spec.memory, "memory", spec.memory.rows, "at-mem"], [spec.flash, "data", spec.flash.rows || [], "at-flash"]].forEach(([part, f, rows, cls], c) => {
          const x = L.x + c * col;
          if (c) svg.append(node("path", { d: `M${r1(x)} ${r1(L.y + 12)}V${r1(L.y + L.h - 12)}`, class: "rule" }));
          if (part.known && !part.none) tab({ x: x + 12, y: L.y + 12, w: col - 24 }, f);
          put(x + 12, L.y + 18 + big, part.name, "", col - 20);
          rows.slice(0, room).forEach(([key, value], i) => {
            if (!key) { put(x + 12, L.y + 24 + big + small + i * step, value, "k", col - 20); return; }
            put(x + 12, L.y + 24 + big + small + i * step, key, "k", col - 12); put(x + 12, L.y + 27 + 2 * big + small + i * step - 2, value, "", col - 20); });
          group(cls, [{ x, y: L.y, w: col, h: L.h }]);
        });
      }
      if (roomy) {
        const list = spec.flash.side || [];
        const lead = (tx, x2, y, right, [key, value, note]) => {
          const rim = r1(right ? gx + dw : gx), anchor = right ? "start" : "end";
          svg.append(node("path", { d: `M${right ? tx - 8 : tx + 8} ${y}H${rim}`, class: "lead" }), node("path", { d: `M${rim} ${y}H${r1(x2)}`, class: board ? "lead over" : "lead" }), node("circle", { cx: r1(x2), cy: y, r: 3, class: "dot" }));
          const space = right ? W - tx : tx;
          put(tx, y - 7, key, "k", space, anchor); put(tx, y + big - 4, value, "", space, anchor);
          if (note && (!right || dh / list.length >= small * 2 + big + 14)) put(tx, y + big + small, note, "k", space, anchor);
        };
        if (spec.connection) lead(gx - 26, gx + (board ? 1.6 * u : 0), r1(gy + dh / 2), false, ["Connection", spec.connection, spec.connectionNote]);
        const end = board ? at(K.parts["nand-3"]) : null;
        list.forEach((row, i) => lead(gx + dw + 26, end ? end.x + end.w : gx + dw, r1(gy + dh * (i + 0.5) / list.length), true, row));
      }
      let total = dh + 2;
      if (hasMap) {
        // Every die the drive reports, by channel. Where a die sits on the board is not reported.
        const top = total + 12, between = Math.min(10, W / spec.channels * 0.14), cw = (W + between) / spec.channels - between;
        const dieCols = Math.max(1, Math.min(per, Math.floor((cw + 2) / 9), Math.max(Math.ceil(per / 8), Math.min(per, 8)))), dieRows = Math.ceil(per / dieCols), h = dieRows > 5 ? 7 : dieRows > 2 ? 10 : 14, w = (cw + 2) / dieCols - 2;
        const words = cw > small * 5;
        for (let c = 0; c < spec.channels; c++) if (words || cw > small * 1.4) put((c * (cw + between)), top + small - 2, words ? "Channel " + c : String(c), "k", cw + between);
        const map = node("g", { class: "dies", tabindex: 0, role: "listbox", "aria-label": `${fmt(per * spec.channels)} ${spec.diesKnown ? "flash dies" : "chip enables"}. Use the arrow keys to choose one.` }), y0 = top + small + 5;
        for (let c = 0; c < spec.channels; c++) for (let i = 0; i < per; i++) {
          const n = c * per + i;
          map.append(node("rect", { x: (c * (cw + between) + (i % dieCols) * (w + 2)).toFixed(2), y: (y0 + Math.floor(i / dieCols) * (h + 2)).toFixed(2), width: w.toFixed(2), height: h, rx: 1, class: "die", role: "option", id: "die-" + n, "data-n": n, "aria-label": dieName(spec, n) }));
        }
        total = y0 + dieRows * (h + 2) - 2 + 16;
        const edge = node("path", { class: "beam-edge" });
        svg.append(edge, map);
        const pick = (n) => {
          selected = n;
          for (const el of map.children) { const on = Number(el.dataset.n) === n; el.classList.toggle("on", on); el.setAttribute("aria-selected", on); }
          map.setAttribute("aria-activedescendant", "die-" + n);
          const el = map.children[n], x = +el.getAttribute("x"), y = +el.getAttribute("y") + h, r = x + w;
          edge.setAttribute("d", `M${x} ${y}L0.5 ${total}M${r} ${y}L${W - 0.5} ${total}`);
          blockText();
        };
        map.addEventListener("click", (event) => { if (event.target.dataset.n) pick(Number(event.target.dataset.n)); });
        map.addEventListener("keydown", (event) => {
          const move = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -dieCols, ArrowDown: dieCols }[event.key];
          if (!move) return;
          event.preventDefault();
          const next = selected + move, stays = event.key === "ArrowUp" || event.key === "ArrowDown";
          if (next >= 0 && next < per * spec.channels && (!stays || Math.floor(next / per) === Math.floor(selected / per))) pick(next);
        });
        pick(selected);
      }
      svg.setAttribute("width", W); svg.setAttribute("height", r1(total)); svg.setAttribute("viewBox", `0 0 ${W} ${r1(total)}`);
      drawBlocks();
    }
    blockText();
    new ResizeObserver(() => { if (Math.floor(root.clientWidth) !== width) draw(); }).observe(root);
    root.redraw = draw;
    void document.fonts.ready.then(draw);
    // Shows a running read: the part being read is outlined and the bar fills one step at a time.
    let bar = null;
    root.progress = (text, detail, step, steps) => {
      if (!bar) {
        bar = document.createElement("div");
        bar.className = "read-bar ui-steps";
        bar.setAttribute("role", "progressbar");
        bar.setAttribute("aria-label", "Drive check");
        bar.setAttribute("aria-valuemin", 0);
        bar.setAttribute("aria-valuemax", steps);
        for (let i = 0; i < steps; i++) bar.append(document.createElement("i"));
        head.after(bar);
        root.classList.add("reading");
      }
      root.dataset.step = step;
      bar.setAttribute("aria-valuenow", step);
      [...bar.children].forEach((part, i) => { part.className = i < step - 1 ? "done" : i === step - 1 ? "now" : ""; });
      if (title.textContent !== text) title.textContent = text;
      info.textContent = detail;
    };
    return root;
  }
  return { SHAPES, shapeOf, icon, view };
})();
