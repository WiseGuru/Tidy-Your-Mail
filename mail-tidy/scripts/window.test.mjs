import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

// The page scripts share one scope. There a second function with the same name silently replaces the first.
test("no two functions of the window have the same name", () => {
  const names = ["theme", "filters", "contacts", "app"].flatMap((file) =>
    [...readFileSync(new URL(`../ui/${file}.js`, import.meta.url), "utf8").matchAll(/^(?:async )?function (\w+)/gm)].map((found) => found[1]));
  assert.ok(names.length > 100);
  assert.deepEqual(names.filter((name, at) => names.indexOf(name) !== at), []);
});
