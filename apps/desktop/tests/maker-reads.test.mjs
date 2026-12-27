// Run with: node --test apps/desktop/tests/maker-reads.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
const Reads = createRequire(import.meta.url)("../ui/maker-reads.js");
const ui = new URL("../ui/", import.meta.url);

test("neighbours with the same flash stand in one row", () => {
  const bank = (place, id, name) => ({ place, id, name });
  assert.deepEqual(Reads.banks([bank("Channel 0, chip 0", "2C C3", "B47R"), bank("Channel 0, chip 1", "2C C3", "B47R"), bank("Channel 1, chip 0", "45 48", null)]),
    [["Channel 0, chip 0 to Channel 0, chip 1", 2, "2C C3", "B47R"], ["Channel 1, chip 0", 1, "45 48", "SSID does not know this ID"]]);
  // One ID the controller names for all of its chips is not one chip.
  assert.deepEqual(Reads.banks([bank("Every bank", "2C C3", "B47R")]), [["Every bank", "All", "2C C3", "B47R"]]);
  assert.deepEqual(Reads.banks(undefined), []);
});

test("a result says how much was sent, and a failure why", () => {
  assert.match(Reads.summary({ ok: true, readAt: 1, commands: 1 }), /with 1 command\.$/);
  assert.match(Reads.summary({ ok: true, readAt: 1, commands: 1234 }), /with 1,234 commands\.$/);
  assert.equal(Reads.summary({ ok: false, error: "The drive refused this command." }), "The drive refused this command.");
  assert.equal(Reads.bytesOf([{ bytes: 512 }, { bytes: 4096 }]), 4608);
});

test("before the list of reads is there nobody knows whether one is made for the drive", () => {
  assert.equal(Reads.made("nvme-1-1"), undefined);
});

test("a maker's read counts as a flash read only when it brought flash back", () => {
  assert.equal(Reads.flashFound("nvme-1-1"), false);
  assert.equal(Reads.hasFlash({ ok: true, flash: [{ id: "2C C3" }] }), true);
  for (const result of [undefined, { ok: false, needsYes: true }, { ok: false, flash: [{ id: "2C C3" }] }, { ok: true, flash: [] }, { ok: true }]) assert.equal(Reads.hasFlash(result), false);
});

test("every read is offered, those for this controller first", () => {
  const offers = [{ id: "a", fits: false }, { id: "b", fits: true }, { id: "c", fits: false }];
  assert.deepEqual(Reads.sorted(offers).map((part) => part.map((offer) => offer.id)), [["b"], ["a", "c"]]);
});

test("only a press of its button starts a maker's read", () => {
  const all = readdirSync(ui).filter((name) => /\.(js|html)$/.test(name)).map((name) => [name, readFileSync(new URL(name, ui), "utf8")]);
  const with_ = (words) => all.flatMap(([name, text]) => Array(text.split(words).length - 1).fill(name));
  assert.deepEqual(with_('"ssid_maker_read"'), ["maker-reads.js"]);
  // The button itself, and the second one after the warning that the drive has another controller.
  assert.deepEqual(with_("void press(offer"), ["maker-reads.js", "maker-reads.js"]);
  assert.deepEqual(with_("void press(offer, true)"), ["maker-reads.js"]);
  assert.deepEqual(with_('button.addEventListener("click", () => void press(offer))'), ["maker-reads.js"]);
});

test("no page offers to write to a sector", () => {
  for (const name of readdirSync(ui).filter((name) => /\.(js|html|css)$/.test(name))) assert.ok(!/kept.?sectors|put back|unfinished\(/i.test(readFileSync(new URL(name, ui), "utf8")), name);
});
