// Run with: node --test apps/desktop/tests/page.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import { Script } from "node:vm";

const ui = new URL("../ui/", import.meta.url);

test("every script of the page can be read by a browser", () => {
  const page = readFileSync(new URL("index.html", ui), "utf8"), inline = [...page.matchAll(/<script(?![^>]*src=)[^>]*>([\s\S]*?)<\/script>/g)].map((found) => found[1]);
  assert.ok(inline.length > 0);
  for (const text of inline) assert.doesNotThrow(() => new Script(text));
  for (const name of readdirSync(ui).filter((name) => name.endsWith(".js"))) assert.doesNotThrow(() => new Script(readFileSync(new URL(name, ui), "utf8")), name);
});

test("only a press of its own button starts a read with an unknown effect", () => {
  const page = readFileSync(new URL("index.html", ui), "utf8"), rest = readdirSync(ui).filter((name) => name.endsWith(".js")).map((name) => readFileSync(new URL(name, ui), "utf8")).join("\n");
  const count = (text, words) => text.split(words).length - 1;
  assert.equal(count(page, "ssid_read_on_press"), 1);
  assert.equal(count(rest, "ssid_read_on_press") + count(rest, "readOnPress"), 0);
  // The function itself, and the two places that hand it to the button. Nothing else calls it.
  assert.equal(count(page, "readOnPress"), 3);
  assert.equal(count(page, "askFlashId: disk.controllerToken ? () => readOnPress(disk, live) : null"), 2);
  assert.equal(count(page, "askFlashId"), 4);
  assert.equal(count(page, 'button.addEventListener("click", data.askFlashId)'), 1);
  // No script looks the button up to press it by itself.
  assert.doesNotMatch(page + rest, /(querySelector|closest|matches)[^;\n]*id-line/);
  assert.equal(count(rest, "id-line") + count(rest, "Read the flash "), 0);
});
