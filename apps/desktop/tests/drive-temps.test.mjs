// Run with: node --test apps/desktop/tests/drive-temps.test.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";
const Temps = createRequire(import.meta.url)("../ui/drive-temps.js");
const HOUR = 3600000, START = 1_800_000_000_000;

test("readings are kept for a day and nothing without a number is kept", () => {
  Temps.clear();
  for (let hour = 0; hour <= 30; hour++) Temps.add("a", START + hour * HOUR, 40 + hour);
  for (const wrong of [null, undefined, NaN, "50"]) Temps.add("a", START + 31 * HOUR, wrong);
  Temps.add("a", START, 99);
  const points = Temps.pointsOf("a");
  assert.deepEqual([points.length, points[0], points.at(-1)], [25, [START + 6 * HOUR, 46], [START + 30 * HOUR, 70]]);
  assert.deepEqual(Temps.pointsOf("nobody"), []);
});

test("a drive keeps its color, and the fifth starts over dashed", () => {
  Temps.clear();
  ["a", "b", "c", "d", "e"].forEach((key) => Temps.add(key, START, 40));
  assert.deepEqual(["a", "b", "c", "d", "e"].map((key) => Object.values(Temps.look(key)).join(" ")), ["read false", "link false", "mem false", "ctrl false", "read true"]);
  Temps.add("a", START + 10000, 41);
  assert.equal(Temps.look("e").dashed, true);
});

test("where nothing was read the line breaks", () => {
  const points = [0, 10, 30, 60, 70].map((seconds) => [START + seconds * 1000, 50]);
  assert.deepEqual(Temps.pieces(points, START, START + 600000, 600).map((piece) => piece.length), [3, 2]);
  assert.deepEqual(Temps.pieces(points, START + 40000, START + 65000, 600).map((piece) => piece.length), [1]);
  assert.deepEqual(Temps.pieces([], START, START + 1, 10), []);
});

test("a long view keeps every short peak", () => {
  const points = Array.from({ length: 8640 }, (_, i) => [START + i * 10000, i === 4321 ? 88 : 45]);
  const [piece, ...more] = Temps.pieces(points, START, START + 24 * HOUR, 700);
  assert.equal(more.length, 0);
  assert.ok(piece.length <= 702);
  assert.equal(Math.max(...piece.map((point) => point[1])), 88);
  assert.ok(piece.every((point, i) => !i || point[0] > piece[i - 1][0]));
});

test("pointing finds the nearest reading, or none in a break", () => {
  const points = [[START, 40], [START + 10000, 41], [START + 600000, 60]];
  assert.deepEqual(Temps.nearest(points, START + 4000), points[0]);
  assert.deepEqual(Temps.nearest(points, START + 6000), points[1]);
  assert.equal(Temps.nearest(points, START + 300000), null);
  assert.deepEqual(Temps.nearest(points, START + 9000000), null);
  assert.equal(Temps.nearest([], START), null);
});

test("the scale is whole tens with room, and at least 20 degrees high", () => {
  assert.deepEqual(Temps.scale([]), [20, 60]);
  for (const values of [[45], [40, 50], [39, 88], [-5, 3], [44, 46, 47]]) {
    const [low, high] = Temps.scale(values);
    assert.ok(low % 10 === 0 && high % 10 === 0 && high - low >= 20 && low < Math.min(...values) && high > Math.max(...values), values + " gives " + low + " to " + high);
  }
});

test("labels never overlap, keep their order and stay inside", () => {
  for (const wanted of [[50, 50, 50, 50], [0, 1, 99, 100], [100, 100, 100], [10]]) {
    const placed = Temps.spread(wanted, 16, 0, 100), sorted = [...placed].sort((a, b) => a - b);
    assert.ok(placed.every((y) => y >= 0 && y <= 100), String(placed));
    assert.ok(sorted.every((y, i) => !i || y - sorted[i - 1] >= 16 - 1e-9), String(placed));
    wanted.forEach((y, i) => wanted.forEach((other, j) => assert.ok(y >= other || placed[i] < placed[j])));
  }
});

/* What the drawn curve says at a moment, worked out from its own path with time and degrees as the axes. */
function drawn(knots) {
  const path = Temps.curve(knots, (time) => time - START, (value) => value * 1000), numbers = path.match(/-?[\d.]+/g).map(Number), out = [];
  let [x0, y0] = numbers;
  for (let i = 2; i < numbers.length; i += 6) {
    const [x1, y1, x2, y2, x3, y3] = numbers.slice(i, i + 6);
    for (let k = 0; k <= 20; k++) { const t = k / 20, u = 1 - t, mix = (a, b, c, d) => u ** 3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t ** 3 * d; out.push([mix(x0, x1, x2, x3) + START, mix(y0, y1, y2, y3) / 1000]); }
    [x0, y0] = [x3, y3];
  }
  return out;
}
const run = (count, celsius) => Array.from({ length: count }, (_, i) => [START + i * 10000, celsius(i)]);
const REACH = Temps.RANGES.map((range) => range[3]);

test("steps of one degree become a soft line close to the readings", () => {
  const points = run(60, (i) => 45 + (i > 20 && i < 40 ? 1 : 0)), line = drawn(Temps.smooth(points, REACH[0], null));
  assert.ok(line.every((point, i) => !i || Math.abs(point[1] - line[i - 1][1]) < 0.15), "no step is left");
  assert.ok(line.every(([, value]) => value >= 45 - 1e-6 && value <= 46 + 1e-6));
  assert.deepEqual([line[0][0], Math.round(line.at(-1)[0])], [points[0][0], points.at(-1)[0]]);
});

test("a real peak keeps its height and its moment in every view", () => {
  for (const reach of REACH) for (const width of [1, 3, 30]) {
    const points = run(1000, (i) => i >= 500 && i < 500 + width ? 78 : i >= 700 && i < 703 ? 60 : 45), line = drawn(Temps.smooth(points, reach, null));
    const at = (from, to) => Math.max(...line.filter(([time]) => time >= points[from][0] && time <= points[to][0]).map((point) => point[1]));
    assert.ok(Math.abs(at(498, 502 + width) - 78) < 0.05, reach + " " + width);
    if (reach < 200000) assert.ok(Math.abs(at(698, 705) - 60) < 0.05, reach + " second peak");
    assert.ok(Math.max(...line.map((point) => point[1])) <= 78.001);
  }
});

test("the line passes the limit when the readings do, and stays on their side in between", () => {
  const shapes = { slow: (i) => Math.min(86, 60 + Math.floor(i / 10)), sudden: (i) => i > 300 && i < 420 ? 86 : 50, exact: (i) => i > 300 ? 83 : 82, twice: (i) => i > 200 && i < 260 || i > 400 && i < 480 ? 84 : 81 };
  for (const reach of REACH.slice(0, 2)) for (const [name, shape] of Object.entries(shapes)) {
    const points = run(600, shape), line = drawn(Temps.smooth(points, reach, 83, 3000)), over = (list) => list.flatMap((point, i) => i && point[1] >= 83 - 1e-4 !== list[i - 1][1] >= 83 - 1e-4 ? [point[0]] : []);
    const real = over(points), shown = over(line);
    assert.equal(shown.length, real.length, name + " " + reach);
    real.forEach((time, i) => assert.ok(Math.abs(time - shown[i]) <= 10001, name + " " + reach + " off by " + (time - shown[i])));
  }
});

test("the curve never swings past its knots and few readings are drawn as they are", () => {
  const points = [[START, 40], [START + 10000, 50]];
  assert.deepEqual(Temps.smooth(points, 45000, null), points);
  assert.deepEqual(Temps.smooth(points.slice(0, 1), 45000, null), points.slice(0, 1));
  const line = drawn([[START, 40], [START + 10000, 60], [START + 20000, 60], [START + 30000, 45]]);
  assert.ok(line.every((point) => point[1] >= 40 - 1e-6 && point[1] <= 60 + 1e-6));
});

test("a rising end does not lag behind the last reading", () => {
  const points = run(100, (i) => 40 + Math.floor(i / 4));
  assert.ok(Math.abs(Temps.smooth(points, REACH[0], null).at(-1)[1] - points.at(-1)[1]) < 1);
});

test("the line keeps its shape while time moves on", () => {
  const all = run(400, (i) => 45 + Math.round(3 * Math.sin(i / 9)) + (i % 17 === 0 ? 1 : 0)), at = (line, time) => { const i = line.findIndex((point) => point[0] >= time), [a, b] = [line[i - 1], line[i]]; return a[1] + (b[1] - a[1]) * (time - a[0]) / (b[0] - a[0] || 1); };
  const before = drawn(Temps.smooth(all.slice(0, 300), REACH[0], null)), after = drawn(Temps.smooth(all.slice(20, 330), REACH[0], null));
  for (let i = 60; i < 270; i++) assert.ok(Math.abs(at(before, all[i][0]) - at(after, all[i][0])) < 0.35, "moment " + i);
});
