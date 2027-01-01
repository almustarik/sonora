// Writes THIRD-PARTY-NOTICES.txt for everything compiled into the app. Run: node scripts/make-notices.mjs
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"], { maxBuffer: 1 << 28 }));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const shipped = new Set();
const visit = (id) => {
  if (shipped.has(id)) return;
  shipped.add(id);
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) visit(d.pkg);
};
visit(meta.packages.find((p) => p.name === "sonora").id);
const texts = (dir) =>
  existsSync(dir)
    ? readdirSync(dir, { withFileTypes: true })
        .filter((f) => f.isFile() && /^(licen[cs]e|copying|notice|unlicense|ofl)/i.test(f.name))
        .map((f) => readFileSync(join(dir, f.name), "utf8").replaceAll("\r\n", "\n").trim())
    : [];
const packages = meta.packages
  .filter((p) => shipped.has(p.id) && p.source)
  .map((p) => ({
    name: p.name, version: p.version, license: p.license ?? "see text",
    url: p.repository ?? `https://crates.io/crates/${p.name}`, texts: texts(dirname(p.manifest_path)),
  }));
const npm = JSON.parse(execFileSync("pnpm licenses list --prod --json", { shell: true, maxBuffer: 1 << 26 }));
for (const [license, list] of Object.entries(npm))
  for (const p of list)
    packages.push({ name: p.name, version: p.versions.join(", "), license, url: p.homepage ?? `https://www.npmjs.com/package/${p.name}`, texts: texts(p.paths[0]) });
packages.sort((a, b) => a.name.localeCompare(b.name));

// Many packages carry the same text, so each text is printed once with everyone it covers.
const groups = new Map();
for (const p of packages) for (const t of p.texts) groups.set(t, [...(groups.get(t) ?? []), `${p.name} ${p.version}`]);
const rule = "=".repeat(78);
writeFileSync("THIRD-PARTY-NOTICES.txt", [
  "Sonora is built with the open-source software below. Source code for each package,",
  "including those under the Mozilla Public License 2.0, is at the address beside it.",
  "", ...packages.map((p) => `${p.name} ${p.version}\n    ${p.license}\n    ${p.url}`),
  ...[...groups].map(([text, who]) => `\n${rule}\n${who.join(", ")}\n${rule}\n\n${text}`), "",
].join("\n"));
const bare = packages.filter((p) => !p.texts.length);
console.log(`${packages.length} packages, ${groups.size} texts. Without a licence file of their own: ${bare.map((p) => `${p.name} (${p.license})`).join(", ") || "none"}`);
