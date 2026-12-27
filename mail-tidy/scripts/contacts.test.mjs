import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

// A page script, not a module, because the window loads it as one.
const page = vm.createContext({});
vm.runInContext(readFileSync(new URL("../ui/contacts.js", import.meta.url), "utf8"), page);
const plain = (value) => JSON.parse(JSON.stringify(value));

test("a selection is found in the field's text", () => {
  const text = (start, length, from, to) => ({ start, length, dots: false, from, to });
  const dots = (start, length, from, to) => ({ ...text(start, length, from, to), dots: true });
  const range = (...picked) => plain(page.pickedRange(picked));
  assert.deepEqual(range(text(0, 20, 6, 12)), { start: 6, end: 12 });
  assert.deepEqual(range(text(0, 20, 15, 20), dots(20, 12, 0, 2)), { start: 15, end: 32 });
  assert.deepEqual(range(dots(20, 4, 3, 5)), { start: 20, end: 24 });
  // Only its edge is touched.
  assert.deepEqual(range(text(0, 20, 20, 20), dots(20, 12, 0, 8), text(32, 5, 0, 0)), { start: 20, end: 32 });
  assert.equal(range(text(0, 20, 4, 4)), null);
  assert.equal(range(), null);
});

test("the practice contacts can be shown, picked from, changed and saved", async () => {
  const ask = page.practiceContacts();
  const list = async () => plain(await ask("contact_finds"));
  const shown = JSON.stringify([await list(), plain(await ask("review_edits", { reveal: false }))]);
  assert.ok(shown.includes("nora.w") && !/Sunny|4821|6789/.test(shown));
  assert.ok(JSON.stringify(await ask("reveal_contact", { id: 1 })).includes("Sunny-Day-24"));
  for (const contact of await list()) {
    for (const { pieces } of contact.fields) assert.ok(pieces.every((p, i) => p.start === (i ? pieces[i - 1].start + pieces[i - 1].length : 0)));
  }

  await ask("highlight_text", { id: 1, field: 1, start: 0, end: 7 });
  assert.equal((await list())[0].parts.length, 3);
  await assert.rejects(async () => { try { await ask("stage_edit", { id: 1, texts: [[0, " "]] }); } catch (e) { throw new Error(e); } }, /needs a name/);
  await ask("stage_removal", { id: 3, item: 90, confirmed: true });
  await ask("stage_edit", { id: 1, texts: [[1, "Router in the hall"]] });
  const review = plain(await ask("review_edits", { reveal: false }));
  assert.ok(!/Sunny|6789/.test(JSON.stringify(review)));
  assert.ok(/Sunny.*6789/.test(JSON.stringify(await ask("review_edits", { reveal: true }))));
  assert.deepEqual(review.contacts.map((c) => c.leaving.map((l) => l.in_1password)), [[false, false], [true]]);
  await ask("save_edits", { token: 0 });
  assert.deepEqual((await list()).map((c) => [c.id, c.changed]), [[1, false], [2, false]]);
});
