import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

// A page script, not a module, because the window loads it as one.
const page = vm.createContext({});
vm.runInContext(readFileSync(new URL("../ui/filters.js", import.meta.url), "utf8"), page);
const plain = (value) => JSON.parse(JSON.stringify(value));

const rule = (email, topic, more = {}) => ({
  from_name: email, from_email: email, action: "folder", recent_count: 5, folder: null, theme_folder: null, website: email.split("@")[1],
  theme: topic && { name: topic, by_ai: false }, site: null, ...more,
});
const inUse = (path, by_ai = false) => ({ folder: { path, reason: "Most of it is there.", by_ai } });
const toTrash = { action: "trash" };
const site = (name, addresses, others = []) => ({ site: name, addresses, others: others.map((from_email) => ({ from_name: from_email, from_email, why: "Topic: Pets" })) });
const join = (wanted, more = {}) => plain(page.joinFilters({ wanted, all: wanted, choices: {}, bySite: true, useSite: () => undefined, ...more }));
const emails = (filter) => filter.rules.map((r) => r.from_email);

test("one filter deletes, whatever the topics are, and it comes first", () => {
  const filters = join([rule("a@a.example", "Recipes", { recent_count: 90 }), rule("b@b.example", "Pets", toTrash), rule("c@c.example", null, toTrash), rule("d@d.example", "Pets", toTrash)]);
  assert.deepEqual(filters.map((f) => [f.kind, f.folder?.path, f.searches]), [
    ["trash", undefined, ["from:(b@b.example OR d@d.example OR c@c.example)"]],
    ["new", "Recipes", ["from:a@a.example"]],
  ]);
});

test("one filter files into each folder, with and without a topic", () => {
  const filters = join([rule("a@a.example", "Recipes", inUse("Home")), rule("b@b.example", "Pets", inUse("Home")), rule("c@c.example", null, inUse("Home")), rule("d@d.example", null, inUse("Work"))]);
  assert.deepEqual(filters.map((f) => [f.folder.path, emails(f)]), [["Home", ["b@b.example", "a@a.example", "c@c.example"]], ["Work", ["d@d.example"]]]);
});

test("the folder is the one in use, then one with the topic's name, then a new one", () => {
  const folders = (wanted) => join(wanted).map((f) => [f.folder.path, Boolean(f.folder.isNew), f.rules.length]).sort();
  assert.deepEqual(folders([rule("a@a.example", "Recipes"), rule("b@b.example", "Recipes")]), [["Recipes", true, 2]]);
  const named = { theme_folder: "Home > Recipes" };
  assert.deepEqual(folders([rule("a@a.example", "Recipes", named), rule("b@b.example", null, inUse("Home > Recipes"))]), [["Home > Recipes", false, 2]]);
  assert.deepEqual(folders([rule("a@a.example", "Recipes", inUse("Cooking")), rule("b@b.example", "Recipes", inUse("Cooking")), rule("c@c.example", "Recipes", inUse("Paper")), rule("d@d.example", "Recipes", named)]),
    [["Cooking", false, 3], ["Paper", false, 1]]);
});

test("what is said about a folder is true for every sender", () => {
  const reason = (...wanted) => join(wanted)[0].folder.reason;
  const [a, b] = ["a@a.example", "b@b.example"];
  assert.equal(reason(rule(a, null, inUse("Home"))), "Most of it is there.");
  assert.equal(reason(rule(a, null, inUse("Home")), rule(b, null, inUse("Home"))), "Mail from these senders already goes there.");
  assert.equal(reason(rule(a, null, inUse("Home")), rule(b, null, inUse("Home", true))), "Mail from some of these senders already goes there.");
  assert.equal(reason(rule(a, null, inUse("Home", true)), rule(b, null, inUse("Home", true))), "Suggested by AI.");
  assert.equal(reason(rule(a, "Pets", { theme_folder: "Pets" })), "You have a folder with this name.");
});

test("senders without a topic or a folder are joined only with their own company", () => {
  const shared = { website: null };
  const filters = join([rule("a@shop.example", null), rule("b@shop.example", null), rule("c@else.example", null), rule("d@gmail.example", null, shared), rule("e@gmail.example", null, shared)]);
  assert.deepEqual(filters.map((f) => [f.kind, emails(f)]), [["company", ["a@shop.example", "b@shop.example"]], ["company", ["c@else.example"]], ["company", ["d@gmail.example"]], ["company", ["e@gmail.example"]]]);
  assert.ok(filters.every((f) => f.folder === null));
});

test("a company in two filters is named in both", () => {
  const filters = join([rule("a@shop.example", null, toTrash), rule("b@shop.example", "Pets"), rule("c@c.example", "Pets")]);
  assert.deepEqual(filters.map((f) => f.elsewhere), [["shop.example"], ["shop.example"]]);
  assert.deepEqual(join([rule("a@shop.example", "Pets"), rule("b@shop.example", "Pets")])[0].elsewhere, []);
});

test("every sender is in exactly one filter", () => {
  const wanted = Array.from({ length: 120 }, (_, i) => rule(`n${i}@site-${i % 17}.example`, [null, "Pets", "Recipes"][i % 3], { ...(i % 2 ? toTrash : {}), ...(i % 10 === 4 ? inUse("Home") : {}) }));
  assert.deepEqual(join(wanted).flatMap(emails).sort(), wanted.map((r) => r.from_email).sort());
});

test("a website stands in for its addresses only if nothing else comes from it", () => {
  const terms = (wanted, more) => join(wanted, more)[0].terms;
  const [a, b] = ["a@shop.example", "b@shop.example"];
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a]) })]), ["shop.example"]);
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a, b]) }), rule(b, "Recipes", { site: site("shop.example", [a, b]) })]), ["shop.example"]);
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a, b], [b]) })]), [a], "other mail comes from there");
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a], [a]) })]), [a], "its own mail may be important");
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a, b]) }), rule(b, "Recipes", { site: site("shop.example", [a, b], [b]) })]), [a, b], "so may the other's");
  assert.deepEqual(terms([rule(a, null, { site: site("shop.example", [a]) })]), [a], "nothing says what the website sends");
  assert.deepEqual(terms([rule(a, "Recipes", { site: site("shop.example", [a]) })], { bySite: false }), [a], "iCloud");

  // What the person chose for the other address counts too.
  const mine = rule(a, "Recipes", { site: site("shop.example", [a, b]) });
  const why = (choices, more, isWanted) => {
    const other = rule(b, "Recipes", more);
    return join([mine, ...(isWanted ? [other] : [])], { all: [mine, other], choices }).find((f) => emails(f).includes(a)).sites[0].others.map((o) => o.why);
  };
  assert.deepEqual(why({ [b]: "keep" }), ["You chose Keep"]);
  assert.deepEqual(why({}), ["You haven't chosen Trash or Keep"]);
  assert.deepEqual(why({}, toTrash, true), ["Another filter deletes its mail"]);
  const elsewhere = rule(b, null, { ...inUse("Paper"), site: null });
  assert.deepEqual(join([mine, elsewhere]).find((f) => f.kind === "new").sites[0].others.map((o) => o.why), ["Another filter files its mail somewhere else"]);
});

test("the person can use a website anyway, or not at all", () => {
  const a = "a@shop.example";
  const terms = (others, chosen) => join([rule(a, "Recipes", { site: site("shop.example", [a, ...others], others) })], { useSite: (_, name) => (name === "shop.example" ? chosen : undefined) })[0].terms;
  assert.deepEqual(terms(["b@shop.example"], true), ["shop.example"]);
  assert.deepEqual(terms([], false), [a]);
});

test("a filter that deletes never names a website", () => {
  const a = "a@shop.example";
  const [filter] = join([rule(a, "Recipes", { ...toTrash, site: site("shop.example", [a]) })], { useSite: () => true });
  assert.deepEqual([filter.terms, filter.sites], [[a], []]);
});

test("a long search is split without losing or repeating a sender", () => {
  const all = Array.from({ length: 90 }, (_, i) => `newsletter-${i}@company-${i}.example`);
  const { searches } = join(all.map((email) => rule(email, i(email) % 2 ? "Recipes" : null, toTrash)))[0];
  assert.ok(searches.length > 1 && searches.every((s) => s.length <= 1000 && s.startsWith("from:")));
  assert.deepEqual(searches.flatMap((s) => s.replace(/^from:\(?|\)$/g, "").split(" OR ")).sort(), all.sort());
});
function i(email) { return Number(/-(\d+)@/.exec(email)[1]); }
