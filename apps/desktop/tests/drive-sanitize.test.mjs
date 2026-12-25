// Run with: node --test apps/desktop/tests/drive-sanitize.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
const load = createRequire(import.meta.url), Health = load("../ui/drive-health.js");
const runs = JSON.parse(readFileSync(new URL("./sanitize-runs.json", import.meta.url)));
const fresh = () => { delete load.cache[load.resolve("../ui/drive-sanitize.js")]; return load("../ui/drive-sanitize.js"); };
const log = ([, progress, state], more = {}) => ({ running: state === 2, failed: state === 3, progress, estimateSeconds: null, ...more });
/* The long recording has one reading every few minutes. SSID reads every ten seconds, so the same value is played that often. */
runs.stuckLong.readings = runs.stuckLong.readings.flatMap(([from, progress, state], i, all) => { const to = all[i + 1]?.[0] ?? from + 1, out = []; for (let at = from; at < to; at += 10) out.push([at, progress, state]); return out; });
/* Plays a recorded run and returns what was said after every reading. */
function play(run, more) {
  const Sanitize = fresh();
  return run.readings.map((reading) => { const now = 1e6 + reading[0] * 1000; Sanitize.take("d", log(reading, more), now); return Sanitize.of("d", now); });
}

test("the recorded H10 that stood at 1% is called out after two minutes, with the time", () => {
  const said = play(runs.stuck), last = said.at(-1), first = said.findIndex((state) => state.state === "still");
  assert.equal(said[0].state, "running");
  assert.ok(runs.stuck.readings[first][0] >= 120 && runs.stuck.readings[first - 1][0] < 120);
  assert.deepEqual([last.state, last.percent, last.stillText], ["still", 1, "3 min"]);
});

test("after ten minutes without movement it is stuck", () => {
  const said = play(runs.stuckLong);
  assert.deepEqual([...new Set(said.map((state) => state.state))], ["running", "still", "stuck"]);
  assert.equal(said.at(-1).stillText, "25 min");
});

test("no recorded run that finished is ever called still or stuck", () => {
  for (const name of ["normal", "slow", "steps"]) {
    const said = play(runs[name]);
    assert.deepEqual([...new Set(said.slice(0, -1).map((state) => state.state))], ["running"], name);
    assert.equal(said.at(-1), null, name);
  }
});

test("a drive that says its erase takes long is given that time", () => {
  assert.equal(play(runs.stuckLong, { estimateSeconds: 1200 }).at(-1).state, "still");
  assert.equal(play(runs.stuckLong, { estimateSeconds: 60 }).at(-1).state, "stuck");
});

test("movement starts the clock again, and a clock set back does not break it", () => {
  const Sanitize = fresh(), watch = (from, to, progress) => { for (let second = from * 60; second <= to * 60; second += 10) Sanitize.take("d", log([0, progress, 2]), second * 1000); return Sanitize.of("d").state; };
  assert.deepEqual([watch(100, 115, 655), watch(116, 117, 700), watch(50, 50.5, 700)], ["stuck", "running", "running"]);
});

test("time nobody watched does not count, such as while the computer sleeps", () => {
  const Sanitize = fresh();
  Sanitize.take("d", log([0, 655, 2]), 0);
  Sanitize.take("d", log([0, 655, 2]), 11 * 6e4);
  assert.equal(Sanitize.of("d").state, "running");
});

test("without answers SSID soon says nothing, so another drive in the same place does not inherit it", () => {
  for (const state of [2, 3]) {
    const Sanitize = fresh();
    Sanitize.take("d", log([0, 655, state]), 0);
    for (let i = 0; i < 5; i++) Sanitize.take("d", undefined, i * 1e4);
    assert.ok(Sanitize.of("d"));
    Sanitize.take("d", undefined, 6e4);
    assert.equal(Sanitize.of("d"), null);
  }
});

test("a missed reading changes nothing, and each drive has its own clock", () => {
  const Sanitize = fresh();
  for (let second = 0; second <= 660; second += 10) Sanitize.take("a", second === 300 ? undefined : log([0, 655, 2]), second * 1000);
  Sanitize.take("b", log([0, 655, 2]), 660 * 1000);
  assert.deepEqual([Sanitize.of("a").state, Sanitize.of("b").state], ["stuck", "running"]);
});

test("the words say what it means and what helped, and promise nothing", () => {
  const state = play(runs.stuckLong).at(-1), text = fresh().lines(state).map((line) => line.join(" ")).join(" ");
  assert.match(text, /refuses reads and writes until the Sanitize ends/);
  assert.match(text, /newer firmware/);
  assert.match(text, /4 of 6/);
  assert.doesNotMatch(text, /will fix|guarantee/);
  assert.match(fresh().lines({ ...state, state: "failed" }).map((line) => line.join(" ")).join(" "), /failed/i);
});

test("a stuck or failed Sanitize needs attention, a running one is neither healthy nor a warning", () => {
  const disk = (sanitize) => ({ health: "Healthy", sanitize, smart: { ok: true, criticalWarning: 0, temperatureC: 40, availableSparePercent: 100, spareThresholdPercent: 5, percentageUsed: 1, mediaErrors: "0" } });
  const stuck = Health.of(disk({ state: "stuck", percent: 1, stillText: "25 min" })), busy = Health.of(disk({ state: "running", percent: 40 })), fine = Health.of(disk(null));
  assert.deepEqual([stuck.attention, stuck.badge], [true, "Needs attention: sanitize stuck"]);
  assert.match(stuck.why[0].say, /stood at 1% for 25 min/);
  assert.equal(Health.of(disk({ state: "failed" })).attention, true);
  assert.deepEqual([busy.attention, busy.healthy, busy.unread, busy.word], [false, false, false, "Erasing"]);
  assert.equal(Health.count([busy, fine]).text, "1 of 2 healthy, 1 erasing");
  const unread = Health.of({ health: "Healthy" });
  assert.equal(Health.count([busy, unread, fine]).short, "1 of 3 healthy, 1 erasing", "the narrow card names one thing");
  assert.equal(Health.count([stuck, fine]).text, "1 of 2 healthy, 1 with a stuck Sanitize");
});
