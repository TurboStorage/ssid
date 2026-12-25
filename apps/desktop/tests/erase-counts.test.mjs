// Run with: node --test apps/desktop/tests/erase-counts.test.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";
const Erases = createRequire(import.meta.url)("../ui/erase-counts.js");
const text = (counts) => Erases.explain(counts).join(" ");

test("says what is counted and compares the average with the highest", () => {
  const said = text({ unit: "super block", average: 66, min: 33, max: 126 });
  assert.match(said, /how often one super block has been erased/);
  assert.match(said, /average is 66/);
  assert.match(said, /most used super block is at 126, 1\.9 times the average/);
});

test("without a rating it claims nothing about the life left", () => {
  const said = text({ unit: "block", average: 66, min: 33, max: 126, ratings: [{ value: null, by: "the flash maker" }, { value: 0, by: "the controller" }] });
  assert.match(said, /does not know how many erases this flash is rated for/);
  assert.doesNotMatch(said, /%/);
});

test("with one or two ratings it gives the share of each and says whose number it is", () => {
  const said = text({ unit: "block", average: 15, min: 0, max: 300, ratings: [{ value: 3000, by: "the flash maker" }, { value: 1500, by: "the controller" }] });
  assert.match(said, /3,000 erases by the flash maker: the average is 0\.5% of it, the most used block 10%/);
  assert.match(said, /1,500 erases by the controller: the average is 1% of it, the most used block 20%/);
  assert.match(said, /not the point where a block fails/);
  assert.equal((text({ unit: "block", average: 5, min: 1, max: 9, ratings: [{ value: 3000, by: "the flash maker" }, { value: 3000, by: "the controller" }] }).match(/%/g) || []).length, 2, "the same number is not told twice");
});

test("blocks used as fast cache are not measured against the rating", () => {
  const said = text({ unit: "super block", average: 1900, min: 1797, max: 1952, cache: true, ratings: [{ value: 3000, by: "the flash maker" }] });
  assert.match(said, /one bit in each cell/);
  assert.doesNotMatch(said, /%/);
});

test("above the rating is said plainly, and mixed counts carry their warning", () => {
  const said = text({ unit: "block", average: 900, min: 2, max: 4000, mixed: true, ratings: [{ value: 3000, by: "the flash maker" }] });
  assert.match(said, /average is 30% of it\./);
  assert.doesNotMatch(said, /133%/, "the highest count can be a cache block");
  assert.match(said, /does not say which blocks work as fast cache/);
});

test("new flash and missing numbers", () => {
  assert.match(text({ unit: "block", average: 0, min: 0, max: 0 }), /No block has been erased yet/);
  assert.match(text({ unit: "block", average: 0, min: 0, max: 3 }), /most used block is at 3\./);
  assert.deepEqual(Erases.explain({ unit: "block", average: null, max: 3 }), []);
  assert.deepEqual(Erases.explain(null), []);
});
