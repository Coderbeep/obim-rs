// Run with a Node build that supplies node:sqlite and the FTS5 trigram tokenizer.
// Reproduce the indexed part of src/main/workspace-index.ts in Obim. The Rust
// cases in src/standalone/explorer/search/index/tests.rs also merge name hits.
const assert = require("node:assert/strict");
const { DatabaseSync } = require("node:sqlite");

const db = new DatabaseSync(":memory:");
db.exec(`CREATE VIRTUAL TABLE documents_fts USING fts5(
  filename, source, relative_path UNINDEXED, tokenize='trigram'
)`);
const insert = db.prepare("INSERT INTO documents_fts VALUES (?, ?, ?)");
const search = db.prepare(`
  SELECT filename FROM documents_fts
  WHERE documents_fts MATCH ?
  ORDER BY bm25(documents_fts, 8.0, 1.0), relative_path COLLATE NOCASE
  LIMIT 30
`);

function check(phrase, rows, expected) {
  db.exec("DELETE FROM documents_fts; BEGIN");
  for (const [path, body] of rows) {
    insert.run(path.split("/").at(-1), body, path + ".md");
  }
  db.exec("COMMIT");
  const literal = '"' + phrase.replaceAll('"', '""') + '"';
  const names = search.all(literal).map((row) => row.filename);
  assert.deepEqual(names, expected);
}

function numbered(prefix, count, width = 3) {
  return Array.from({ length: count }, (_, i) => prefix + String(i).padStart(width, "0"));
}

check("needle", [
  ["Needle", "unrelated"],
  ["Needle/Readme", "unrelated"],
  ["N e e d l e", "unrelated"],
  ["Z", "needle!"],
  ["a", "needles"],
  ["Y", "needle NEEDLE"],
  ["B", "mention a single needle in a much longer sentence"],
], ["Needle", "Y", "a", "Z", "B"]);

// Changing the number of trigrams in a nonmatching note reverses the order.
check("sky", [["A", "sky"], ["B", "sky sky"], ["C", "雪".repeat(15)]], ["A", "B"]);
check("sky", [["A", "sky"], ["B", "sky sky"], ["C", "x".repeat(30)]], ["B", "A"]);
check("aaa", [["A", "a".repeat(2048)], ["B", "a".repeat(4096)]], ["B", "A"]);

const title = "A much longer title about sky night";
check("sky night", [
  ...numbered("Night Sky ", 30, 2).map((name) => [name, "agenda"]),
  [title, "agenda"],
  ["B", "sky night"],
], [title, "B"]);

check("sky", [
  ...numbered("Entry ", 575).map((name) => [name, "a sky chart"]),
  ...numbered("Other ", 8).map((name) => [name, "unrelated"]),
  ["Z", "sky sky sky"],
], ["Z", ...numbered("Entry ", 29)]);
// The two occurrence-to-length ratios reduce to the same fraction.
// SQLite's score distinguishes them for a common and a rare phrase.
// Changing the document count can also produce a real score tie.
for (const [documents, expected] of [[3, ["B", "A"]], [5, ["B", "A"]], [35, ["A", "B"]]]) {
  check("sky", [
    ["A", "sky"],
    ["B", "sky.sky..."],
    ["C", "x".repeat(18 * documents - 7)],
    ...numbered("Folder ", documents - 3).map((name) => [name + "/D", "x"]),
  ], expected);
}
db.close();
console.log("Passed nine SQLite FTS5 ranking comparisons.");
