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
