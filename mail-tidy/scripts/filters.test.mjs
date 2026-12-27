import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

// A page script, not a module, because the window loads it as one.
const page = vm.createContext({});
vm.runInContext(readFileSync(new URL("../ui/filters.js", import.meta.url), "utf8"), page);
const plain = (value) => JSON.parse(JSON.stringify(value));

const rule = (email, topic, more = {}) => ({
  from_name: email, from_email: email, action: "folder", recent_count: 5, folder: null, theme_folder: null,
  theme: topic && { name: topic, by_ai: false }, site: null, ...more,
});
const site = (name, addresses, others = []) => ({ site: name, addresses, others: others.map((from_email) => ({ from_name: from_email, from_email, why: "Topic: Pets" })) });
const join = (wanted, more = {}) => plain(page.topicFilters({ wanted, all: wanted, choices: {}, bySite: true, useSite: () => undefined, ...more }));

test("senders of one topic share a filter, and the rest keep their own", () => {
  const { joined, single } = join([rule("a@a.example", "Recipes"), rule("b@b.example", "Recipes"), rule("c@c.example", "Pets", { recent_count: 50 }), rule("d@d.example", null)]);
  assert.deepEqual(joined.map((f) => [f.topic, f.searches]), [["Pets", ["from:c@c.example"]], ["Recipes", ["from:(a@a.example OR b@b.example)"]]]);
  assert.deepEqual(single.map((r) => r.from_email), ["d@d.example"]);
});

test("deleting and filing are never joined", () => {
  const { joined } = join([rule("a@a.example", "Recipes"), rule("b@b.example", "Recipes", { action: "trash" })]);
  assert.deepEqual(joined.map((f) => [f.action, f.terms, f.folder?.path]).sort(), [["folder", ["a@a.example"], "Recipes"], ["trash", ["b@b.example"], undefined]]);
});

test("the folder is the one in use, then one with the topic's name, then a new one", () => {
  const inUse = (path) => ({ folder: { path, reason: "Most of it is there.", by_ai: false } });
  const folders = (wanted) => join(wanted).joined.map((f) => [f.folder.path, Boolean(f.folder.isNew), f.rules.length]).sort();
  assert.deepEqual(folders([rule("a@a.example", "Recipes"), rule("b@b.example", "Recipes")]), [["Recipes", true, 2]]);
  assert.deepEqual(folders([rule("a@a.example", "Recipes", { theme_folder: "Home > Recipes" })]), [["Home > Recipes", false, 1]]);
  assert.deepEqual(folders([rule("a@a.example", "Recipes", inUse("Cooking")), rule("b@b.example", "Recipes", inUse("Cooking")), rule("c@c.example", "Recipes", inUse("Paper")), rule("d@d.example", "Recipes")]),
    [["Cooking", false, 3], ["Paper", false, 1]]);
});

test("a website stands in for its addresses only if nothing else comes from it", () => {
  const terms = (wanted, more) => join(wanted, more).joined[0].terms;
  const [a, b] = ["a@shop.example", "b@shop.example"];
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a]) })]), ["shop.example"]);
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a, b]) }), rule(b, "Recipes", { site: site("shop.example", [a, b]) })]), ["shop.example"]);
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a, b], [b]) })]), [a], "other mail comes from there");
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a], [a]) })]), [a], "its own mail may be important");
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a]) })], { bySite: false }), [a], "iCloud");

  // What the person chose for the other address counts too.
  const mine = rule(a, "Recipes", { site: site("shop.example", [a, b]) });
  const why = (choices, more) => join([mine], { all: [mine, rule(b, "Recipes", more)], choices }).joined[0].sites[0].others.map((o) => o.why);
  assert.deepEqual(why({ [b]: "keep" }), ["You chose Keep"]);
  assert.deepEqual(why({}), ["You haven't chosen Trash or Keep"]);
  assert.deepEqual(why({}, { action: "trash" }), ["Another filter deletes its mail"]);
});

test("the person can use a website anyway, or not at all", () => {
  const a = "a@shop.example";
  const terms = (others, chosen) => join([rule(a, "Recipes", { site: site("shop.example", [a, ...others], others) })], { useSite: (_, name) => (name === "shop.example" ? chosen : undefined) }).joined[0].terms;
  assert.deepEqual(terms(["b@shop.example"], true), ["shop.example"]);
  assert.deepEqual(terms([], false), [a]);
});

test("a filter that deletes never names a website", () => {
  const a = "a@shop.example";
  const { joined } = join([rule(a, "Recipes", { action: "trash", site: site("shop.example", [a]) })], { useSite: () => true });
  assert.deepEqual([joined[0].terms, joined[0].sites], [[a], []]);
});

test("a long search is split without losing or repeating a sender", () => {
  const emails = Array.from({ length: 90 }, (_, i) => `newsletter-${i}@company-${i}.example`);
  const { searches } = join(emails.map((email) => rule(email, "Recipes"))).joined[0];
  assert.ok(searches.length > 1 && searches.every((s) => s.length <= 1000 && s.startsWith("from:")));
  assert.deepEqual(searches.flatMap((s) => s.replace(/^from:\(?|\)$/g, "").split(" OR ")), emails);
});
