// Run with: node --test apps/desktop/tests/drive-health.test.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";
const Health = createRequire(import.meta.url)("../ui/drive-health.js");

const LIMITS = { warningC: 83, criticalC: 88 };
const smart = (changes = {}) => ({ ok: true, criticalWarning: 0, temperatureC: 45, availableSparePercent: 100, spareThresholdPercent: 5, percentageUsed: 3, mediaErrors: "0", ...changes });
const drive = (changes, health = "Healthy") => ({ health, smart: smart(changes) });
const ids = (disk, limits) => Health.reasons(disk, limits).map((reason) => reason.id);

test("a drive with no warning is healthy", () => {
  const state = Health.of(drive(), LIMITS);
  assert.deepEqual([state.attention, state.healthy, state.word, state.badge, state.tone], [false, true, "Healthy", "", "ok"]);
});

test("a drive past its own warning temperature needs attention, and heat is named as the reason", () => {
  assert.equal(Health.of(drive({ temperatureC: 82 }), LIMITS).healthy, true);
  for (const celsius of [83, 85, 91]) {
    const state = Health.of(drive({ temperatureC: celsius }), LIMITS);
    assert.deepEqual([state.attention, state.healthy, state.onlyHot, state.tone, state.badge], [true, false, true, "bad", "Needs attention: too hot"]);
    assert.match(state.why[0].say, new RegExp(celsius + " °C, past the 83 °C where it slows itself down"));
    assert.match(state.why[0].say, /Heat is the reason\. The drive does not report that it is failing\./);
  }
});

test("without the drive's limits, 85 degrees or the drive's own alarm decides", () => {
  assert.equal(Health.of(drive({ temperatureC: 84 })).healthy, true);
  assert.deepEqual(ids(drive({ temperatureC: 85 })), ["hot"]);
  assert.deepEqual(ids(drive({ temperatureC: 72, criticalWarning: 2 })), ["hot"]);
  assert.deepEqual(ids(drive({ temperatureC: null, criticalWarning: 2 })), ["hot"]);
  assert.deepEqual(ids(drive({ temperatureC: -4, criticalWarning: 2 })), ["cold"]);
});

test("every page reads heat the same way as the health badge", () => {
  const heat = (changes, limits) => [Health.heat(smart(changes), limits), Health.heatTone(smart(changes), limits), ids(drive(changes), limits).join()];
  assert.deepEqual(heat({ temperatureC: 45 }), ["fine", "on", ""]);
  assert.deepEqual(heat({ temperatureC: 84 }), ["warm", "warn", ""]);
  assert.deepEqual(heat({ temperatureC: 84, criticalWarning: 2 }), ["hot", "bad", "hot"]);
  assert.deepEqual(heat({ temperatureC: 84 }, LIMITS), ["hot", "bad", "hot"]);
  assert.deepEqual(heat({ temperatureC: 80 }, LIMITS), ["fine", "on", ""]);
  assert.deepEqual(heat({ temperatureC: 70, criticalWarning: 2 }, LIMITS), ["hot", "bad", "hot"]);
  assert.deepEqual(heat({ temperatureC: 2, criticalWarning: 2 }), ["cold", "bad", "cold"]);
  assert.deepEqual(heat({ temperatureC: null }), ["", "", ""]);
  assert.deepEqual([Health.heat(null), Health.heatTone(undefined)], ["", ""]);
});

test("every alarm the drive can raise needs attention", () => {
  for (const [bits, id] of [[1, "spare"], [2, "hot"], [4, "reliability"], [8, "readonly"], [16, "backup"], [32, "memory"], [64, "other"], [128, "other"]]) {
    const state = Health.of(drive({ criticalWarning: bits, temperatureC: 70 }), LIMITS);
    assert.deepEqual([state.healthy, state.why.map((reason) => reason.id)], [false, [id]], "alarm " + bits);
  }
  for (const [bits, id] of [[1, "spare"], [4, "reliability"], [8, "readonly"]]) assert.deepEqual(ids(drive({ groupWarning: bits })), [id], "group alarm " + bits);
});

test("low spare, used-up life and data errors need attention without an alarm", () => {
  assert.deepEqual(ids(drive({ availableSparePercent: 5 })), ["spare"]);
  assert.deepEqual(ids(drive({ availableSparePercent: 6 })), []);
  assert.deepEqual(ids(drive({ percentageUsed: 100 })), ["life"]);
  assert.deepEqual(ids(drive({ percentageUsed: 99 })), []);
  assert.deepEqual(ids(drive({ mediaErrors: "1" })), ["errors"]);
  assert.deepEqual(ids(drive({ mediaErrors: "340282366920938463463374607431768211455" })), ["errors"]);
});

test("heat is never called harmless next to a real fault", () => {
  const state = Health.of(drive({ temperatureC: 90, criticalWarning: 2 | 4 }), LIMITS);
  assert.deepEqual([state.why.map((reason) => reason.id), state.onlyHot, state.badge], [["reliability", "hot"], false, "Needs attention: 2 warnings"]);
  assert.ok(state.why.every((reason) => !/does not report that it is failing/.test(reason.say)));
  assert.doesNotMatch(Health.of(drive({ temperatureC: 90 }, "Unhealthy"), LIMITS).why.map((reason) => reason.say).join(), /does not report that it is failing/);
});

test("the system's word counts, and is not repeated when it only echoes the drive", () => {
  assert.equal(Health.of(drive({}, "Unhealthy")).word, "Unhealthy");
  assert.deepEqual(ids(drive({}, "Warning")), ["system"]);
  assert.deepEqual(ids(drive({ temperatureC: 85, criticalWarning: 2 }, "Warning"), LIMITS), ["hot"]);
  assert.deepEqual(ids(drive({ criticalWarning: 1 }, "Critical warning")), ["spare"]);
  // The drive raised no alarm of its own, so the system's warning is about something else and heat is not the whole story.
  const both = Health.of(drive({ temperatureC: 85 }, "Warning"), LIMITS);
  assert.deepEqual([both.why.map((reason) => reason.id), both.onlyHot], [["system", "hot"], false]);
  assert.ok(both.why.every((reason) => !/does not report that it is failing/.test(reason.say)));
  assert.equal(Health.of(drive({}, "No critical warnings")).word, "Healthy");
});

test("a drive nobody read is neither healthy nor in trouble", () => {
  for (const [health, word] of [["Not checked", "Not read"], ["", "Unknown"], [undefined, "Unknown"]]) {
    const state = Health.of({ health });
    assert.deepEqual([state.attention, state.healthy, state.word, state.tone], [false, false, word, "off"]);
  }
  // The system's word alone is not the drive's.
  for (const smart of [undefined, { ok: false, criticalWarning: 4 }]) {
    const state = Health.of({ health: "Healthy", smart });
    assert.deepEqual([state.healthy, state.unread, state.attention, state.word, state.short, state.tone], [false, true, false, "Not read", "Not read", "off"]);
  }
  assert.deepEqual([Health.of({ health: "Unhealthy" }).attention, Health.of({ health: "Unhealthy" }).unread], [true, false]);
});

test("the short word fits a card for every warning", () => {
  for (const changes of [{ criticalWarning: 1 }, { criticalWarning: 2 }, { criticalWarning: 2, temperatureC: 2 }, { criticalWarning: 4 }, { criticalWarning: 8 }, { criticalWarning: 16 }, { criticalWarning: 32 }, { criticalWarning: 64 }, { percentageUsed: 120 }, { mediaErrors: "9" }]) {
    const state = Health.of(drive(changes));
    assert.ok(state.attention && state.short.length <= 10, JSON.stringify(changes) + " " + state.short);
  }
  assert.deepEqual(["Unhealthy", "Warning", "Critical warning", "Predictive failure"].map((word) => Health.of(drive({}, word)).short), ["Unhealthy", "Warning", "Warning", "Unhealthy"]);
  assert.deepEqual([Health.of(drive()).short, Health.of({ health: "Not checked" }).short], ["Healthy", "Not read"]);
});

test("the count names one kind of problem and adds up several", () => {
  const fine = Health.of(drive()), hot = Health.of(drive({ temperatureC: 85 }), LIMITS), failing = Health.of(drive({}, "Unhealthy"));
  assert.equal(Health.count([fine, fine, fine, fine, fine, fine]).text, "6 of 6 healthy");
  const unread = Health.of({ health: "Healthy" });
  assert.deepEqual([Health.count([fine, fine, unread]).healthy, Health.count([fine, fine, unread]).text], [2, "2 of 3 healthy, 1 not read"]);
  assert.equal(Health.count([fine, unread, hot]).short, "1 of 3 healthy, 1 too hot");
  assert.equal(Health.count([fine, fine, fine, fine, fine, hot]).text, "5 of 6 healthy, 1 too hot");
  assert.equal(Health.count([fine, fine, fine, fine, hot, hot]).text, "4 of 6 healthy, 2 too hot");
  assert.equal(Health.count([fine, fine, fine, fine, hot, failing]).text, "4 of 6 healthy, 2 need attention");
  assert.equal(Health.count([fine, failing]).text, "1 of 2 healthy, 1 reported unhealthy");
  assert.equal(Health.count([fine, hot]).short, "1 of 2 healthy, 1 too hot");
  assert.equal(Health.count([fine, failing]).short, "1 of 2 needs attention");
  assert.equal(Health.count([fine, hot, failing]).short, "2 of 3 need attention");
});

test("a SATA drive's values are no verdict, and the system's word counts with them", () => {
  const ata = { temperatureC: 36, attributes: [] };
  assert.deepEqual([Health.of({ health: "Healthy", ata }).word, Health.of({ health: "Healthy" }).word], ["Healthy, says Windows", "Not read"]);
  const said = Health.of({ health: "Healthy", ata });
  assert.deepEqual([said.short, said.note, said.bySystem, said.healthy, said.tone], ["Healthy", "says Windows", true, true, "off"]);
  assert.deepEqual([Health.of(drive()).bySystem, Health.of(drive()).note], [false, ""]);
  assert.equal(Health.count([Health.of(drive()), said]).text, "2 of 2 healthy, 1 by Windows");
  assert.equal(Health.count([Health.of(drive()), said]).short, "2 of 2 healthy");
  const silent = Health.of({ health: "Not checked", ata });
  assert.deepEqual([silent.word, silent.unread, silent.healthy, silent.attention], ["No verdict", false, false, false]);
  assert.equal(Health.count([Health.of(drive()), silent]).text, "1 of 2 healthy, 1 without a verdict");
  assert.equal(Health.of({ health: "Predictive failure", ata }).attention, true);
});

test("values from before a failed read are old, with their time, and never healthy", () => {
  const at = Date.UTC(2026, 0, 2, 3, 4), time = new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }), aged = (changes) => ({ ...drive(changes), smartAt: at, smartOld: true });
  const old = Health.of(aged());
  assert.deepEqual([old.word, old.short, old.note, old.old, old.healthy, old.unread, old.tone], ["Old values, read at " + time, "Old", "from " + time, true, false, false, "off"]);
  assert.equal(Health.count([Health.of(drive()), old]).text, "1 of 2 healthy, 1 old");
  const bad = Health.of(aged({ mediaErrors: "2" }));
  assert.deepEqual([bad.attention, bad.old, bad.badge], [true, false, "Needs attention: data errors, old values from " + time]);
  assert.equal(Health.of({ ...drive(), smartAt: at, smartOld: false }).word, "Healthy");
});
