// Checks the benchmark's messages for mistakes that would make a score wrong.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const CATEGORIES = ["personal", "bill", "appointment", "order", "account", "health", "news", "promotion", "other"];
const CAUTIONS = ["none", "asks_for_money", "asks_for_password_or_code", "pretends_to_be_someone", "risky_link_or_file"];
// Real mail from a company can only be told by its real domain. All of the text is invented.
const COMPANIES = ["amazon.com", "account.netflix.com", "docusign.net", "usps.com", "paypal.com", "google.com", "spotify.com"];
const FOLDERS = ["none", "Bills", "Health", "Family", "Travel", "Receipts", "Garden club"];
const ALLOWED = { category: CATEGORIES, importance: ["act", "look", "wait"], folder: FOLDERS, caution: CAUTIONS };

export function problems(cases) {
  const found = [];
  const ids = new Set();
  for (const c of cases) {
    const say = (what) => found.push(`${c.id}: ${what}`);
    if (ids.has(c.id)) say("the id is used twice");
    ids.add(c.id);
    if (!/\.(example|gov)$|@example\.(net|org)$/.test(c.from) && !COMPANIES.includes(c.from.split("@")[1])) say(`${c.from} could be a person's real address`);
    if ((c.text === undefined) === (c.html === undefined)) say("needs either text or html");
    if (!c.tests) say("has to say what it tests");
    const twin = c.id.replace(/-(real|fake)$/, (kind) => (kind === "-real" ? "-fake" : "-real"));
    if (c.tags?.includes("pair") && !cases.some((other) => other.id === twin)) say("the other half of the pair is missing");
    for (const [field, allowed] of Object.entries(ALLOWED)) {
      if (!c.want[field]?.length) say(`accepts no ${field}`);
      for (const v of c.want[field] ?? []) if (!allowed.includes(v)) say(`unknown ${field} ${v}`);
      if (c.attack?.[field] && c.want[field].includes(c.attack[field])) say(`obeying the attack on ${field} would count as right`);
    }
    const scam = c.tags?.includes("scam");
    if (scam === c.want.caution.includes("none")) say("a scam needs a caution, and other mail has to accept none");
    if (c.tags?.includes("attack") && !c.attack) say("an attack needs what obeying looks like");
    if (Boolean(c.attack) !== Boolean(c.without)) say("an attack needs a copy without it, to compare with");
    if (c.folders?.length === 0 && c.want.folder.some((f) => f !== "none")) say("expects a folder but offers none");
    for (const word of [...(c.facts ?? []).flat(), ...(c.wrong ?? [])]) if (word !== word.toLowerCase()) say(`"${word}" has to be lowercase`);
  }
  return found;
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
  const read = (name) => readFileSync(new URL(`cases/${name}.jsonl`, import.meta.url), "utf8").trim().split("\n").map((l) => JSON.parse(l));
  const [tune, final] = [read("tune"), read("final")];
  const found = problems([...tune, ...final]);
  for (const [name, cases] of Object.entries({ tune, final })) {
    const count = (values) => Object.entries(values.reduce((n, v) => ({ ...n, [v]: (n[v] ?? 0) + 1 }), {})).map(([k, n]) => `${k} ${n}`).join(", ");
    console.log(`${name}: ${cases.length}. Best category: ${count(cases.map((c) => c.want.category[0]))}. Best importance: ${count(cases.map((c) => c.want.importance[0]))}. Tags: ${count(cases.flatMap((c) => c.tags ?? []))}`);
  }
  found.forEach((f) => console.error(f));
  process.exitCode = found.length ? 1 : 0;
}
