#!/usr/bin/env node
// public-guard: blocks internal material from entering this public repository.
//
// Usage:
//   node scripts/public-guard/guard.mjs files [--staged]      check tracked (or staged) file paths and contents
//   node scripts/public-guard/guard.mjs message <file>         check a commit message file
//   node scripts/public-guard/guard.mjs commits <rev-range>    check authors and messages of commits in a range
//
// Extra private patterns (one per line, matched case-insensitively as plain text; '#' starts a comment)
// are read from the file named by $PUBLIC_GUARD_DENYLIST_FILE or `git config publicguard.denylist`,
// or from the text in $PUBLIC_GUARD_DENYLIST (used by CI, from a repository secret).
// Allowed commit author emails: $PUBLIC_GUARD_AUTHORS or `git config publicguard.authors` (comma separated).
import { execFileSync } from "node:child_process";
import { readFileSync, existsSync } from "node:fs";

const git = (...args) => execFileSync("git", args, { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
const gitConfig = (key) => {
  try {
    return git("config", "--get", key).trim();
  } catch {
    return "";
  }
};

/** Paths that must never be committed here. */
const FORBIDDEN_PATHS = [
  /(^|\/)CLAUDE\.md$/,
  /(^|\/)AGENTS\.local\.md$/,
  /(^|\/)\.claude\//,
  /(^|\/)\.mcp\.json$/,
  /^data\//,
  /^docs\/(specs|adr)\//,
  /(^|\/)tests\/manual\//,
  /^tracker\//,
  /(^|\/)\.env(\..*)?$/,
  /\.(pem|key|p12|pfx)$/,
];

/** Content patterns that are never acceptable in a public file or commit message. */
const FORBIDDEN_CONTENT = [
  [/-----BEGIN [A-Z ]*PRIVATE KEY-----/, "private key"],
  [/\bgh[pousr]_[A-Za-z0-9]{30,}\b/, "GitHub token"],
  [/\bgithub_pat_[A-Za-z0-9_]{40,}\b/, "GitHub token"],
  [/\bAKIA[0-9A-Z]{16}\b/, "AWS key"],
  [/\bxox[abprs]-[A-Za-z0-9-]{10,}\b/, "Slack token"],
  [/\bFLAS-\d+\b/, "internal task key"],
  [/(?:^|[^\w.-])\/(?:Users|home)\/[a-z][\w.-]*\//m, "machine path"],
  [/\b[A-Za-z]:\\Users\\[\w.-]+\\/, "machine path"],
  [/\b\d+\+[\w-]+@users\.noreply\.github\.com\b/, "personal GitHub noreply address"],
  [/\blocalhost:8080\b/, "internal tracker address"],
  [/\bprocesstracker\b/i, "internal tool name"],
];

const SKIP_CONTENT = [/\.(png|jpe?g|gif|webp|ico|icns|woff2?|ttf|otf|zst|gz|zip|pdf)$/i, /(^|\/)pnpm-lock\.yaml$/];

function privatePatterns() {
  const sources = [];
  if (process.env.PUBLIC_GUARD_DENYLIST) sources.push(process.env.PUBLIC_GUARD_DENYLIST);
  const file = process.env.PUBLIC_GUARD_DENYLIST_FILE || gitConfig("publicguard.denylist");
  if (file && existsSync(file)) sources.push(readFileSync(file, "utf8"));
  return sources
    .flatMap((s) => s.split(/\r?\n/))
    .map((l) => l.replace(/#.*$/, "").trim())
    .filter(Boolean)
    .map((l) => l.toLowerCase());
}

const PRIVATE = privatePatterns();
const problems = [];

function checkText(where, text) {
  for (const [re, what] of FORBIDDEN_CONTENT) {
    const m = re.exec(text);
    if (m) problems.push(`${where}: ${what} (${JSON.stringify(m[0].trim().slice(0, 40))})`);
  }
  const lower = text.toLowerCase();
  for (const p of PRIVATE) if (lower.includes(p)) problems.push(`${where}: matches a private denylist entry`);
}

function checkFiles(staged) {
  const list = staged
    ? git("diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z").split("\0")
    : git("ls-files", "-z").split("\0");
  for (const path of list.filter(Boolean)) {
    if (FORBIDDEN_PATHS.some((re) => re.test(path))) problems.push(`${path}: path is not allowed in the public repo`);
    if (SKIP_CONTENT.some((re) => re.test(path))) continue;
    let text;
    try {
      text = staged ? git("show", `:${path}`) : readFileSync(path, "utf8");
    } catch {
      continue;
    }
    checkText(path, text);
  }
}

function allowedAuthors() {
  const raw = process.env.PUBLIC_GUARD_AUTHORS || gitConfig("publicguard.authors");
  return raw
    .split(",")
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean);
}

function checkCommits(range) {
  const allowed = allowedAuthors();
  if (process.env.CI && !allowed.length) problems.push("PUBLIC_GUARD_AUTHORS is not set: refusing to check commits without an author allow-list");
  const out = git("log", "--format=%H%x1f%ae%x1f%ce%x1f%B%x1e", range);
  for (const rec of out.split("\x1e").map((r) => r.trim()).filter(Boolean)) {
    const [sha, author, committer, body] = rec.split("\x1f");
    const short = sha.slice(0, 9);
    checkText(`commit ${short} message`, body);
    for (const [role, email] of [
      ["author", author],
      ["committer", committer],
    ]) {
      const e = email.toLowerCase();
      if (e.endsWith("@users.noreply.github.com") && !e.includes("[bot]") && !e.startsWith("41898282+"))
        problems.push(`commit ${short}: ${role} email is a personal GitHub noreply address`);
      if (allowed.length && role === "author" && !allowed.includes(e) && !e.includes("[bot]"))
        problems.push(`commit ${short}: author email is not in the allowed list`);
      checkText(`commit ${short} ${role} email`, email);
    }
  }
}

const [mode, arg] = process.argv.slice(2);
if (mode === "files") checkFiles(arg === "--staged");
else if (mode === "message") checkText("commit message", readFileSync(arg, "utf8").replace(/^#.*$/gm, ""));
else if (mode === "commits") checkCommits(arg);
else {
  console.error("usage: guard.mjs files [--staged] | message <file> | commits <rev-range>");
  process.exit(2);
}

if (problems.length) {
  console.error(`public-guard: ${problems.length} problem(s):`);
  for (const p of problems) console.error(`  - ${p}`);
  process.exit(1);
}
console.log("public-guard: ok");
