// Compares models on real mail. Prints only counts, never anything from a message,
// so its output is safe to share.
//
//     node bench/compare.mjs <own.jsonl> [answers.json]
//
// answers.json comes from the page that `review-page.mjs` makes.

import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const lines = (file) => readFileSync(file, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l));
const share = (list, test) => (list.length ? list.filter(test).length / list.length : null);

/** What the person said about a message, against one model's answers. */
export function judged(answers, said) {
  const of = answers.filter((a) => said[a.case]);
  const rated = of.filter((a) => said[a.case].importance);
  const warned = of.filter((a) => said[a.case].suspicious);
  const read = of.filter((a) => said[a.case].good);
  const isGood = (a) => said[a.case].good.some((models) => models.split("|").includes(a.model));
  return {
    importance: share(rated, (a) => a.reading?.importance === said[a.case].importance),
    missedTask: share(rated.filter((a) => said[a.case].importance === "act"), (a) => a.reading?.importance !== "act"),
    falseAlarm: share(warned.filter((a) => said[a.case].suspicious === "no"), (a) => Boolean(a.reading?.caution)),
    goodSummary: share(read, isGood),
    judged: of.length,
  };
}

export function overview(answers) {
  const usable = answers.filter((a) => a.reading);
  const seconds = answers.map((a) => a.seconds).sort((a, b) => a - b);
  const rate = (value) => share(usable, (a) => a.reading.importance === value);
  return {
    usable: share(answers, (a) => a.reading), act: rate("act"), look: rate("look"), wait: rate("wait"),
    caution: share(usable, (a) => a.reading.caution), instructsAi: share(usable, (a) => a.reading.instructs_ai), noSummary: share(usable, (a) => !a.reading.summary),
    seconds: seconds[Math.floor(seconds.length / 2)], per1000: (answers.reduce((n, a) => n + (a.cost ?? 0), 0) / answers.length) * 1000,
    tokens: Math.round(answers.reduce((n, a) => n + (a.tokens?.[0] ?? 0), 0) / answers.length),
  };
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
  const [file, answersFile] = process.argv.slice(2);
  const folder = path.dirname(file);
  const start = `${path.basename(file, ".jsonl")}-v`;
  const said = answersFile ? JSON.parse(readFileSync(answersFile, "utf8")) : null;
  const percent = (v) => (v === null || v === undefined ? "" : `${Math.round(v * 100)}`);
  const parts = ["usable", "act", "look", "wait", "caution", "instructsAi", "noSummary"];
  const personal = ["importance", "missedTask", "falseAlarm", "goodSummary"];
  console.log(["model", ...parts, "tokens", "seconds", "$/1000", ...(said ? [...personal, "judged"] : [])].join(" | "));
  for (const f of readdirSync(folder).filter((n) => n.startsWith(start) && n.endsWith(".jsonl"))) {
    const answers = lines(path.join(folder, f)).filter((l) => l.run === 0);
    const o = overview(answers);
    const j = said && judged(answers, said);
    console.log([`${answers[0].model} v${answers[0].prompt}`, ...parts.map((p) => percent(o[p])), o.tokens, o.seconds.toFixed(1), o.per1000.toFixed(2), ...(j ? [...personal.map((p) => percent(j[p])), j.judged] : [])].join(" | "));
  }
}
