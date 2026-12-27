import assert from "node:assert/strict";
import test from "node:test";
import { KINDS, manifestProblems, tagProblems, versions } from "./check-release.mjs";

const config = { plugins: { updater: { pubkey: "key", requireSignedVersion: true, endpoints: ["https://x.example/latest.json"] } } };

test("every file states the same version", () => {
  const found = Object.values(versions());
  assert.equal(found.length, 7);
  assert.equal(new Set(found).size, 1, JSON.stringify(versions()));
  assert.match(found[0], /^\d+\.\d+\.\d+$/);
});

test("a tag has to fit the files, and the app has to be able to update", () => {
  assert.deepEqual(tagProblems("v0.4.0", { a: "0.4.0", b: "0.4.0" }, config), []);
  assert.equal(tagProblems("v0.4.1", { a: "0.4.0", b: "0.4.1" }, config).length, 1);
  assert.equal(tagProblems("0.4.0", { a: "0.4.0" }, config).length, 2);
  assert.equal(tagProblems("v0.4.0", {}, {}).length, 3);
  const plain = { plugins: { updater: { ...config.plugins.updater, endpoints: ["http://x.example"] } } };
  assert.equal(tagProblems("v0.4.0", {}, plain).length, 1);
});

test("each kind of installed app needs a signed download", () => {
  const platforms = Object.fromEntries(KINDS.map((kind) => [kind, { url: "https://x.example/a", signature: "s" }]));
  assert.deepEqual(manifestProblems({ version: "0.4.0", platforms }, "0.4.0"), []);
  assert.equal(manifestProblems({ version: "0.3.0", platforms }, "0.4.0").length, 1);
  delete platforms[KINDS[2]].signature;
  assert.match(manifestProblems({ version: "0.4.0", platforms }, "0.4.0")[0], /deb/);
  assert.equal(manifestProblems({}, "0.4.0").length, 5);
});
