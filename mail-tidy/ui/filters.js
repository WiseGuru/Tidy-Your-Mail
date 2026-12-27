"use strict";

/* Joins the filters for single senders that would do the same. Nothing here touches the
   page, so that scripts/filters.test.mjs can try it. */

/* Gmail is said to stop at about 1,500 characters, counted after some are written longer. */
const LONGEST_SEARCH = 1000;

/* Searches for all of these addresses and websites: more than one if they don't fit. */
function searchesFor(terms) {
  const parts = [];
  let part = [];
  const written = (some) => (some.length === 1 ? `from:${some[0]}` : `from:(${some.join(" OR ")})`);
  for (const term of terms) {
    if (part.length && written([...part, term]).length > LONGEST_SEARCH) {
      parts.push(part);
      part = [];
    }
    part.push(term);
  }
  if (part.length) parts.push(part);
  return parts.map(written);
}

/* The folder that most of these senders' mail already goes to, or null. */
function commonFolder(rules) {
  const counts = new Map();
  for (const { folder } of rules) if (folder) counts.set(folder.path, (counts.get(folder.path) || 0) + 1);
  const [most] = [...counts].sort((a, b) => b[1] - a[1]);
  return most ? most[0] : null;
}

/* What else a filter for the whole website would file, with the person's own choices counted. */
function alsoFiled(site, rules, { wanted, all, choices }) {
  const here = new Set(rules.map((r) => r.from_email));
  const others = new Map(site.others.filter((o) => !here.has(o.from_email)).map((o) => [o.from_email, o]));
  for (const address of site.addresses.filter((a) => !here.has(a))) {
    const rule = all.find((r) => r.from_email === address);
    const why = choices[address] === "keep" ? "You chose Keep" : rule?.action === "trash" ? "Another filter deletes its mail"
      : wanted.includes(rule) ? "Another filter files its mail somewhere else" : rule ? "You haven't chosen Trash or Keep" : null;
    if (why) others.set(address, { from_name: rule?.from_name || address, from_email: address, why });
  }
  return [...others.values()];
}

/* Where a filter files, and why there. `path` is a folder the person has. */
function folderFor(path, rules) {
  const known = rules.filter((r) => r.folder);
  const used = known.filter((r) => !r.folder.by_ai);
  const reason = rules.length === 1 && known.length ? known[0].folder.reason
    : used.length === rules.length ? "Mail from these senders already goes there."
    : used.length ? "Mail from some of these senders already goes there."
    : known.length ? "Suggested by AI." : "You have a folder with this name.";
  return { path, reason };
}

/* Senders of one topic together, then those at one website. Those without a topic are last. */
function inOrder(rules) {
  const topic = (r) => r.theme?.name ?? "";
  const site = (r) => r.website || r.from_email;
  return [...rules].sort((a, b) => !topic(a) - !topic(b) || topic(a).localeCompare(topic(b)) || site(a).localeCompare(site(b)) || b.recent_count - a.recent_count);
}

/* One filter for each thing that filters can do: delete, or file into one folder. Senders
   without a folder or a topic share one only with their own company. The one that deletes
   comes first, then those for most mail. `wanted` are the account's filters that the
   person's choices leave, `all` every one it has. `useSite` says whether they chose to use
   a whole website: true, false or undefined. `bySite`: the mail service can make a filter
   for one. */
function joinFilters({ wanted, all, choices, bySite, useSite }) {
  const groups = new Map();
  const add = (kind, name, rule) => {
    const key = JSON.stringify([kind, name]);
    if (!groups.has(key)) groups.set(key, { key, kind, name, rules: [] });
    groups.get(key).rules.push(rule);
  };
  const filed = wanted.filter((r) => r.action === "folder");
  const byTopic = new Map();
  for (const rule of filed) {
    const topic = rule.theme?.name;
    if (topic && !byTopic.has(topic)) byTopic.set(topic, commonFolder(filed.filter((r) => r.theme?.name === topic)));
    const path = rule.folder?.path ?? (topic ? byTopic.get(topic) ?? rule.theme_folder : null);
    if (path) add("folder", path, rule);
    else if (topic) add("new", topic, rule);
    else add("company", rule.website || rule.from_email, rule);
  }
  for (const rule of wanted) if (rule.action === "trash") add("trash", "", rule);

  return [...groups.values()].map(({ key, kind, name, rules: unordered }) => {
    const rules = inOrder(unordered);
    const folder = kind === "folder" ? folderFor(name, rules)
      : kind === "new" ? { path: name, isNew: true, reason: "You don't have this folder yet, so make it first." } : null;
    const sites = new Map();
    if (bySite && kind !== "trash") {
      for (const { site } of rules) {
        if (!site || sites.has(site.site)) continue;
        const there = rules.filter((r) => r.site?.site === site.site);
        const others = alsoFiled(site, rules, { wanted, all, choices });
        // Its own mail counts here too: a sender of orders shows that the website sends them.
        // Without a topic, nothing says what else the website may send.
        const isSafe = !others.length && there.every((r) => r.theme && !r.site.others.length);
        sites.set(site.site, { site: site.site, others, isSafe, used: useSite(key, site.site) ?? isSafe });
      }
    }
    const terms = new Set(rules.map((r) => (r.site && sites.get(r.site.site)?.used ? r.site.site : r.from_email)));
    // The same company's other mail, which another filter handles.
    const websites = new Set(rules.map((r) => r.website).filter(Boolean));
    const elsewhere = new Set(wanted.filter((r) => websites.has(r.website) && !rules.includes(r)).map((r) => r.website));
    return {
      key, kind, name, folder, rules, sites: [...sites.values()], terms: [...terms], searches: searchesFor(terms),
      elsewhere: [...elsewhere], recent: rules.reduce((n, r) => n + r.recent_count, 0),
    };
  }).sort((a, b) => (b.kind === "trash") - (a.kind === "trash") || b.recent - a.recent);
}
