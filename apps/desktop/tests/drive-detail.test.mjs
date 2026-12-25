// Run with: node --test apps/desktop/tests/drive-detail.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
const load = createRequire(import.meta.url), around = { addEventListener() {}, documentElement: {}, body: {} };
const page = readFileSync(new URL("../ui/drive-detail.js", import.meta.url), "utf8");
const Detail = new Function("DriveWays", "DriveHealth", "document", "window", "addEventListener", page + "\nreturn DriveDetail;")(load("../ui/drive-ways.js"), load("../ui/drive-health.js"), around, around, () => {});

test("a value nobody asked for is never marked as a fault", () => {
  for (const word of ["Not checked", "No verdict", "Unknown", "Unavailable", "Not read yet"]) assert.equal(Detail.tone("Health", word), "none", word);
  assert.equal(Detail.tone("Storage driver", "Not known: Linux names no driver for this drive's controller."), "none");
  assert.equal(Detail.tone("Health", "Healthy"), "on");
  assert.equal(Detail.tone("Health", "Linux says healthy"), "");
  for (const word of ["Warning", "Unhealthy"]) assert.equal(Detail.tone("Health", word), "bad", word);
});
