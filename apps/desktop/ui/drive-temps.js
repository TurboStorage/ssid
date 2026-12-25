"use strict";
/* Temperatures over time: keeps what the drives reported since SSID started, for a day at most, and draws it. */
const DriveTemps = (() => {
  const EVERY = 10000, KEEP = 24 * 3600000, GAP = 25000;
  // Name, length, the step between times below the chart, and how far to each side the average reaches.
  const RANGES = [["10 min", 600000, 120000, 45000], ["1 hour", 3600000, 600000, 150000], ["24 hours", KEEP, 4 * 3600000, 720000]];
  // Four colors that stay apart. A fifth drive starts over with a dashed line.
  const LOOKS = ["read", "link", "mem", "ctrl"];

  /* ---- What is kept ---- */
  const lines = new Map();
  let started = 0;
  /* A drive keeps its color for as long as SSID runs, whatever comes or goes around it. */
  function add(key, time, celsius) {
    if (typeof celsius !== "number" || !Number.isFinite(celsius)) return;
    if (!lines.has(key)) lines.set(key, { order: lines.size, points: [] });
    const points = lines.get(key).points, last = points[points.length - 1];
    if (last && time <= last[0]) return;
    started = started || time;
    points.push([time, celsius]);
    let old = 0;
    while (points[old][0] < time - KEEP) old++;
    if (old) points.splice(0, old);
  }
  const look = (key) => { const order = lines.get(key)?.order || 0; return { color: LOOKS[order % LOOKS.length], dashed: order >= LOOKS.length }; };
  const pointsOf = (key) => lines.get(key)?.points || [];
  const clear = () => { lines.clear(); started = 0; };

  /* The points of one line between two times, as unbroken pieces. Where nothing was read there is a break.
     Several readings that fall on one step of the width become the hottest of them, so a short peak is never lost. */
  function pieces(points, from, to, steps, gap = GAP) {
    const out = [], size = Math.max((to - from) / Math.max(steps, 1), 1);
    let piece = null, last = null, slot = -1;
    for (const [time, celsius] of points) {
      if (time < from || time > to) continue;
      if (!piece || time - last > gap) { piece = []; out.push(piece); slot = -1; }
      const now = Math.floor(time / size);
      if (now !== slot) piece.push([time, celsius]);
      else if (celsius > piece[piece.length - 1][1]) piece[piece.length - 1] = [time, celsius];
      slot = now;
      last = time;
    }
    return out;
  }
  /* The average of the readings around a time, the near ones counting more. It follows a slope, so the ends do not lag. */
  function average(points, time, reach) {
    let low = 0, high = points.length;
    while (low < high) { const mid = low + high >> 1; if (points[mid][0] < time - reach) low = mid + 1; else high = mid; }
    let n = 0, sx = 0, sy = 0, sxx = 0, sxy = 0, least = Infinity, most = -Infinity;
    for (let i = low; i < points.length && points[i][0] <= time + reach; i++) {
      const x = (points[i][0] - time) / reach, y = points[i][1], share = 1 - Math.abs(x) * 0.9;
      n += share; sx += share * x; sy += share * y; sxx += share * x * x; sxy += share * x * y;
      least = Math.min(least, y); most = Math.max(most, y);
    }
    const spread = n * sxx - sx * sx, level = spread > 1e-9 ? (sxx * sy - sx * sxy) / spread : sy / n;
    return Math.min(Math.max(level, least), most);
  }
  /* Real peaks: the middle of each highest stretch that stands at least 3 degrees above both sides, and the highest of all. */
  function peaks(line) {
    const out = [], top = Math.max(...line.map((point) => point[1]));
    for (let i = 0; i < line.length;) {
      let end = i;
      while (end + 1 < line.length && line[end + 1][1] === line[i][1]) end++;
      const value = line[i][1], drop = (from, by) => { let least = value; for (let k = from; k >= 0 && k < line.length && line[k][1] <= value; k += by) least = Math.min(least, line[k][1]); return value - least; };
      const rises = (i === 0 || line[i - 1][1] < value) && (end === line.length - 1 || line[end + 1][1] < value);
      if (rises && (value === top || drop(i - 1, -1) >= 3 && drop(end + 1, 1) >= 3)) out.push([(line[i][0] + line[end][0]) / 2, value]);
      i = end + 1;
    }
    return out;
  }
  /* The soft line through one unbroken piece: averages at even steps, bound to the readings where it matters. A real peak keeps
     its height, and the line passes the heat limit at the moment the readings do and stays on their side of it in between. */
  function smooth(points, reach, limit, steps) {
    if (points.length < 3) return points.map((point) => point.slice());
    const first = points[0][0], last = points[points.length - 1][0], line = pieces(points, first, last, steps || 700, Infinity)[0], bound = new Map();
    const bind = (time, value) => bound.set(time, Math.max(value, bound.get(time) ?? -Infinity));
    for (const [time, value] of peaks(line)) bind(time, value);
    if (limit != null) for (let i = 1; i < line.length; i++) {
      const [from, a] = line[i - 1], [to, b] = line[i];
      if (a >= limit !== b >= limit) bind(from + (limit - a) / (b - a) * (to - from), limit);
    }
    const fixed = [...bound].sort((a, b) => a[0] - b[0]), knots = fixed.slice(), step = reach / 2, times = [first];
    // The averages stand at fixed moments of the clock, so the line does not change its shape while it moves along.
    for (let time = (Math.floor(first / step) + 1) * step; time < last; time += step) if (time - first > step / 4 && last - time > step / 4) times.push(time);
    times.push(last);
    let near = 0, at = 0;
    for (const time of times) {
      while (near + 1 < fixed.length && Math.abs(fixed[near + 1][0] - time) <= Math.abs(fixed[near][0] - time)) near++;
      if (fixed.length && Math.abs(fixed[near][0] - time) < (time === first || time === last ? 1 : step * 0.9)) continue;
      while (at + 1 < line.length && line[at + 1][0] <= time) at++;
      const value = average(points, time, reach);
      knots.push([time, limit == null ? value : line[at][1] >= limit ? Math.max(value, limit) : Math.min(value, limit - 0.2)]);
    }
    return knots.sort((a, b) => a[0] - b[0]);
  }
  /* A curve through the knots that never swings past them, as the drawing's own path. */
  function curve(knots, x, y) {
    const p = knots.map(([time, value]) => [x(time), y(value)]), show = (n) => +n.toFixed(2), slopes = [], tangents = [];
    for (let i = 0; i < p.length - 1; i++) slopes.push((p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]));
    for (let i = 0; i < p.length; i++) {
      const a = slopes[i - 1], b = slopes[i];
      if (a == null || b == null) { tangents.push(a ?? b ?? 0); continue; }
      const before = p[i][0] - p[i - 1][0], after = p[i + 1][0] - p[i][0];
      tangents.push(a * b <= 0 ? 0 : 3 * (before + after) / ((2 * after + before) / a + (after + 2 * before) / b));
    }
    let path = "M" + show(p[0][0]) + " " + show(p[0][1]);
    for (let i = 0; i < p.length - 1; i++) {
      const third = (p[i + 1][0] - p[i][0]) / 3;
      path += "C" + [p[i][0] + third, p[i][1] + tangents[i] * third, p[i + 1][0] - third, p[i + 1][1] - tangents[i + 1] * third, ...p[i + 1]].map(show).join(" ");
    }
    return path;
  }
  /* The reading nearest to a time, or nothing when none was taken around then. */
  function nearest(points, time) {
    let low = 0, high = points.length - 1;
    if (high < 0) return null;
    while (low < high) { const mid = low + high >> 1; if (points[mid][0] < time) low = mid + 1; else high = mid; }
    const best = low && Math.abs(points[low - 1][0] - time) <= Math.abs(points[low][0] - time) ? points[low - 1] : points[low];
    return Math.abs(best[0] - time) <= GAP / 2 ? best : null;
  }
  /* The scale: whole tens around the readings, at least 20 degrees high. */
  function scale(values) {
    if (!values.length) return [20, 60];
    let low = Math.floor((Math.min(...values) - 2) / 10) * 10, high = Math.ceil((Math.max(...values) + 2) / 10) * 10;
    while (high - low < 20) { if (Math.min(...values) - low < high - Math.max(...values)) low -= 10; else high += 10; }
    return [low, high];
  }
  /* Labels in one column, each at least one step from the next, as near to their lines as they fit. */
  function spread(wanted, step, top, bottom) {
    const order = wanted.map((y, i) => [y, i]).sort((a, b) => a[0] - b[0]), placed = [];
    order.forEach(([y], n) => placed.push(Math.max(y, n ? placed[n - 1] + step : top)));
    let limit = bottom;
    for (let n = placed.length - 1; n >= 0; n--) { placed[n] = Math.min(placed[n], limit); limit = placed[n] - step; }
    const out = [];
    order.forEach(([, i], n) => { out[i] = placed[n]; });
    return out;
  }

  /* ---- The drawing ---- */
  const svg = (name, attributes, text) => {
    const made = document.createElementNS("http://www.w3.org/2000/svg", name);
    for (const [key, value] of Object.entries(attributes || {})) made.setAttribute(key, value);
    if (text != null) made.textContent = text;
    return made;
  };
  const el = (name, cls, text) => { const made = document.createElement(name); if (cls) made.className = cls; if (text != null) made.textContent = text; return made; };
  const clock = (time, seconds) => new Date(time).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit", ...(seconds ? { second: "2-digit" } : {}) });

  /* drives() gives { key, name, tone, limit } for every drive to show. options: range, onRange, degrees, tip. */
  function chart(drives, options) {
    const box = el("section", "box temps"), head = el("div", "bars-head"), words = el("div", "chart-head"), choice = el("div", "seg"), plot = el("div", "temps-plot"), popup = el("div", "tip-popup ui-float temps-popup");
    let range = RANGES.find(([, length]) => length === options.range) || RANGES[0], at = null, drawn = null;
    words.append(el("h3", "", "Temperatures"), options.tip);
    choice.setAttribute("role", "group");
    choice.setAttribute("aria-label", "How far back");
    for (const each of RANGES) {
      const button = el("button", "", each[0]);
      button.type = "button";
      button.setAttribute("aria-pressed", String(each === range));
      button.addEventListener("click", () => {
        range = each;
        for (const other of choice.children) other.setAttribute("aria-pressed", String(other === button));
        options.onRange(each[1]);
        draw();
      });
      choice.append(button);
    }
    head.append(words, choice);
    plot.tabIndex = 0;
    plot.setAttribute("role", "img");
    popup.hidden = true;
    popup.setAttribute("popover", "manual");
    box.append(head, plot, popup);
    const shown = (celsius) => options.degrees() === "F" ? Math.round(celsius * 1.8 + 32) : Math.round(celsius), unit = () => options.degrees() === "F" ? " °F" : " °C";

    function draw() {
      const width = plot.clientWidth, height = plot.clientHeight, list = drives();
      if (width < 80 || height < 40) return;
      const to = Date.now(), from = to - range[1], left = 36, right = 116, top = 9, bottom = 22, wide = width - left - right, high = height - top - bottom;
      const seen = list.map((drive) => ({ ...drive, ...look(drive.key), // A little of what lies further back, so the line comes in from the edge with its true shape.
        pieces: pieces(pointsOf(drive.key), from - range[3] * 2, to, Infinity), now: pointsOf(drive.key).at(-1) }));
      const values = seen.flatMap((drive) => drive.pieces.flatMap((piece) => piece.filter((point) => point[0] >= from).map((point) => point[1])));
      // A drive's limit is drawn once its line comes near, so a cool drive keeps the scale it needs.
      const near = seen.filter((drive) => drive.limit && drive.pieces.some((piece) => piece.some((point) => point[0] >= from && point[1] >= drive.limit - 10)));
      const limit = near.length ? Math.min(...near.map((drive) => drive.limit)) : null, [low, up] = scale(limit == null ? values : [...values, limit]);
      const x = (time) => left + (time - from) / range[1] * wide, y = (celsius) => top + (up - celsius) / (up - low) * high;
      const face = svg("svg", { class: "ui-chart", width, height, viewBox: "0 0 " + width + " " + height, "aria-hidden": "true" });
      const step = [10, 20, 40].find((each) => (up - low) / each * 16 <= high) || 40;
      for (let mark = low; mark <= up; mark += step) {
        face.append(svg("line", { class: mark === low ? "axis" : "grid", x1: left, x2: left + wide, y1: Math.round(y(mark)) + 0.5, y2: Math.round(y(mark)) + 0.5 }), svg("text", { x: left - 8, y: y(mark) + 4, "text-anchor": "end" }, shown(mark)));
      }
      // Times stand at whole minutes and hours of the clock.
      const away = new Date(to).getTimezoneOffset() * 60000;
      for (let mark = Math.ceil((from - away) / range[2]) * range[2] + away; mark <= to; mark += range[2]) {
        if (x(mark) < left + 24 || x(mark) > left + wide - 40) continue;
        face.append(svg("line", { class: "axis", x1: x(mark), x2: x(mark), y1: top + high, y2: top + high + 4 }), svg("text", { x: x(mark), y: height - 5, "text-anchor": "middle" }, clock(mark)));
      }
      face.append(svg("text", { x: left + wide, y: height - 5, "text-anchor": "end" }, "Now"));
      if (limit != null) {
        const owner = near.find((drive) => drive.limit === limit);
        const words = owner.name + (/:$/.test(owner.name) ? " " : ", ") + "slows itself down at " + shown(limit) + unit(), room = words.length * 6 + 12;
        // The words stand where no line runs through them: above or below the limit, at one end or the other.
        const free = (from, base) => base - 12 >= top && base + 2 <= top + high && seen.every((drive) => drive.pieces.every((piece) => piece.every(([time, celsius]) => x(time) < from - 8 || x(time) > from + room || y(celsius) < base - 13 || y(celsius) > base + 5)));
        const spots = [left + 6, left + wide - room, left + (wide - room) / 2].flatMap((from) => [[from, y(limit) - 5], [from, y(limit) + 14]]), [at, base] = spots.find(([from, base]) => free(from, base)) || spots[0];
        face.append(svg("line", { class: "limit", x1: left, x2: left + wide, y1: y(limit), y2: y(limit) }), svg("text", { x: at, y: base }, words));
      }
      // Cuts the lines off at the left edge of the chart.
      const inside = svg("svg", { x: left, y: 0, width: wide + 2, height, viewBox: left + " 0 " + (wide + 2) + " " + height });
      face.append(inside);
      for (const drive of seen) for (const piece of drive.pieces) {
        drive.end = [x(piece.at(-1)[0]), y(piece.at(-1)[1])];
        if (piece.length === 1) inside.append(svg("circle", { class: "dot k-" + drive.color, cx: x(piece[0][0]), cy: y(piece[0][1]), r: 2 }));
        else {
          const soft = smooth(piece, range[3], drive.limit ?? null, wide / 2);
          drive.end = [x(soft.at(-1)[0]), y(soft.at(-1)[1])];
          inside.append(svg("path", { class: "ln k-" + drive.color + (drive.dashed ? " again" : ""), d: curve(soft, x, y) }));
        }
      }
      const ends = seen.filter((drive) => drive.now && drive.now[0] >= from), places = spread(ends.map((drive) => drive.end[1]), Math.min(16, Math.max(11, (high - 4) / Math.max(ends.length - 1, 1))), top + 2, top + high - 2);
      ends.forEach((drive, i) => {
        const start = left + wide;
        // The name is tied to the end of its line. A line that ended earlier has nothing there to tie it to, so only its color is shown.
        const tied = to - drive.now[0] <= GAP;
        face.append(svg("path", { class: "ln k-" + drive.color + (drive.dashed ? " again" : "") + " lead", d: tied ? "M" + (start + 3) + " " + drive.end[1].toFixed(1) + "L" + (start + 12) + " " + places[i].toFixed(1) + "H" + (start + 20) : "M" + (start + 12) + " " + places[i].toFixed(1) + "H" + (start + 20) }),
          svg("text", { class: "v", x: start + 26, y: places[i] + 4 }, drive.name));
        if (drive.tone === "bad") face.append(svg("rect", { class: "hot", x: width - 48, y: places[i] - 4, width: 8, height: 8, rx: 1 }));
        face.append(svg("text", { class: "v", x: width, y: places[i] + 4, "text-anchor": "end" }, shown(drive.now[1]) + "°"));
      });
      // The empty part before the first reading says why it is empty.
      const first = Math.min(...seen.flatMap((drive) => drive.pieces.slice(0, 1).map((piece) => piece[0][0])));
      if (Number.isFinite(first) && x(first) - left > 230) face.append(svg("text", { class: "early", x: left + (x(first) - left) / 2, y: top + high / 2, "text-anchor": "middle" }, started && started >= from ? "SSID started reading at " + clock(started) : "Nothing was read here"));
      if (!values.length) face.append(svg("text", { class: "early", x: left + wide / 2, y: top + high / 2, "text-anchor": "middle" }, "Waiting for the first reading"));
      const cross = svg("line", { class: "cross", y1: top, y2: top + high, visibility: "hidden" });
      face.append(cross);
      plot.replaceChildren(face);
      plot.setAttribute("aria-label", "Temperatures over the last " + range[0].replace("min", "minutes") + ". " + (ends.map((drive) => drive.name + " " + shown(drive.now[1]) + unit()).join(", ") || "Nothing read yet") + ".");
      drawn = { from, to, left, wide, top, high, x, seen, cross };
      if (at != null) point(at);
    }

    /* Points at one moment: a line through the chart and every drive's temperature then. */
    function point(place) {
      if (!drawn) return;
      const time = drawn.from + Math.min(Math.max((place - drawn.left) / drawn.wide, 0), 1) * range[1];
      const found = drawn.seen.map((drive) => [drive, nearest(pointsOf(drive.key), time)]).filter(([, reading]) => reading && reading[0] >= drawn.from);
      at = place;
      showPopup(found.length > 0);
      drawn.cross.setAttribute("visibility", found.length ? "visible" : "hidden");
      if (!found.length) return;
      const when = found[0][1][0], line = drawn.x(when), rect = plot.getBoundingClientRect();
      drawn.cross.setAttribute("x1", line);
      drawn.cross.setAttribute("x2", line);
      popup.replaceChildren(el("strong", "", clock(when, true)), ...found.sort((a, b) => b[1][1] - a[1][1]).map(([drive, reading]) => {
        const row = el("span", "temps-row");
        row.append(el("i", "k-" + drive.color + (drive.dashed ? " again" : "")), el("span", "", drive.name), el("b", "", shown(reading[1]) + unit()));
        return row;
      }));
      const wide = popup.offsetWidth, tall = popup.offsetHeight, side = rect.left + line + 14;
      popup.style.left = (side + wide > innerWidth - 8 ? rect.left + line - wide - 14 : side) + "px";
      popup.style.top = Math.max(8, Math.min(rect.top + drawn.top, innerHeight - tall - 8)) + "px";
    }
    /* In the top layer, so the scrolling page does not cut it. */
    function showPopup(open) {
      popup.hidden = !open;
      if (popup.showPopover && box.isConnected && popup.matches(":popover-open") !== open) popup[open ? "showPopover" : "hidePopover"]();
    }
    function leave() { at = null; showPopup(false); if (drawn) drawn.cross.setAttribute("visibility", "hidden"); }
    plot.addEventListener("pointermove", (event) => point(event.clientX - plot.getBoundingClientRect().left));
    plot.addEventListener("pointerleave", leave);
    plot.addEventListener("focus", () => { if (plot.matches(":focus-visible") && drawn) point(drawn.left + drawn.wide); });
    plot.addEventListener("blur", leave);
    plot.addEventListener("keydown", (event) => {
      if (!drawn || !["ArrowLeft", "ArrowRight", "Home", "End", "Escape"].includes(event.key)) return;
      if (event.key === "Escape") { if (at == null) return; leave(); event.stopPropagation(); return; }
      event.preventDefault();
      const by = drawn.wide / 60, end = drawn.left + drawn.wide;
      point(event.key === "Home" ? drawn.left : event.key === "End" ? end : Math.min(Math.max((at ?? end) + (event.key === "ArrowLeft" ? -by : by), drawn.left), end));
    });
    new ResizeObserver(() => { if (box.isConnected) draw(); }).observe(plot);
    box.redraw = draw;
    return box;
  }

  return { EVERY, RANGES, add, look, pointsOf, pieces, average, peaks, smooth, curve, nearest, scale, spread, clear, chart };
})();
if (typeof module !== "undefined") module.exports = DriveTemps;
