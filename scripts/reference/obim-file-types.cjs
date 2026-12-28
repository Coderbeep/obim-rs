// Compare the native file associations with the installed Obim checkout.
// Run with --write to refresh after a change to the editor or mime-types.
const { readFileSync, writeFileSync } = require("node:fs");
const { createRequire } = require("node:module");
const { join, resolve } = require("node:path");
const { execFileSync } = require("node:child_process");
const assert = require("node:assert/strict");

if (!process.argv[2]) throw Error("Pass the root of an installed Obim checkout.");
const fromObim = createRequire(resolve(process.argv[2], "package.json"));
const { lookup, types } = fromObim("mime-types");
const { getFileHandlingMode } = fromObim("@obim/editor/shared/mime-types");
// The editor explicitly opts these in even without a text MIME association.
const explicit = "md markdown pdf json jsonc json5 xml xsd xsl xslt toml ts tsx cts mts py pyw go rs sh bash zsh fish sql graphql gql";
const extensions = new Set([...Object.keys(types), ...explicit.split(" ")]);
const modes = { markdown: "Markdown", image: "Image", pdf: "Pdf", json: "Json", text: "Text" };
const categories = {};
for (const extension of [...extensions].sort()) {
  const name = "Item." + extension;
  const mode = getFileHandlingMode(lookup(name) || "application/octet-stream", name);
  if (mode === "external") continue;
  assert.ok(modes[mode], "Unknown editor mode " + mode);
  (categories[mode] ??= []).push(extension);
}
const arms = Object.entries(modes).map(([mode, variant]) =>
  categories[mode].map(ext => JSON.stringify(ext)).join(" | ") + " => FileType::" + variant + ","
);
const source = [
  "// Generated from Obim's MIME lookup and editor handling modes.",
  "// Check with node scripts/reference/obim-file-types.cjs /path/to/obim",
  "use super::FileType;",
  "pub(super) fn classify(extension: &str) -> FileType {",
  "match extension {",
  ...arms, "_ => FileType::External,", "}", "}", "",
].join("\n");
const canonical = execFileSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {input: source, encoding: "utf8"});
const file = join(__dirname, "../../crates/obim-core/src/file_type/extensions.rs");
if (process.argv[3] === "--write") writeFileSync(file, canonical);
assert.equal(readFileSync(file, "utf8"), canonical, "File associations differ. Review changes and regenerate with --write.");
console.log("Verified " + extensions.size + " extensions against Obim", Object.fromEntries(
  Object.entries(categories).map(([mode, items]) => [mode, items.length])
));
