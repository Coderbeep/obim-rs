// Compare the native writer and board format with an installed Obim checkout.
// Run from the native project. No server, desktop window or user vault required.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");

if (!process.argv[2]) throw Error("Pass the root of an installed Obim checkout.");
const obim = resolve(process.argv[2]);
const requireObim = createRequire(join(obim, "package.json"));
const esbuild = createRequire(requireObim.resolve("vite"))("esbuild");
const directory = fs.mkdtempSync(join(tmpdir(), "obim-task-check-"));
const output = join(directory, "parser.cjs");
let files;
try {
  esbuild.buildSync({
    stdin: {
      contents: [
        'export * from "@renderer/features/task-board/taskBoardFiles"',
        'export {parseTaskBoardConfigSource} from "@renderer/shared/taskBoard"',
      ].join("\n"),
      resolveDir: obim,
    },
    platform: "node",
    bundle: true,
    format: "cjs",
    alias: { "@renderer": join(obim, "src/renderer/src"), "@shared": join(obim, "src/shared") },
    outfile: output,
  });
  files = require(output);
} finally {
  if (fs.existsSync(output)) fs.unlinkSync(output);
  fs.rmdirSync(directory);
}

function parse(source, path = "Fallback.md") {
  const task = files.parseTaskMarkdown(source, {
    filename: path.split("/").pop().replace(/\.md$/, ""),
    id: path, path, relativePath: path, mimeType: "text/markdown", isDirectory: false,
  });
  assert.ok(task, path);
  assert.deepEqual(task.metadataIssues, [], path);
  return task;
}

const data = JSON.parse(fs.readFileSync("crates/obim-tasks/tests/data/task-interchange.json", "utf8"));
const source = files.createTaskMarkdown(data.input, data.today);
assert.equal(data.obim, source);
assert.equal(data.done, files.setTaskLifecycle(source, "done", data.tomorrow));
const expected = parse(source);
const actual = parse(data.native);
for (const key of ["title", "project", "status", "stage", "createdDate", "dueDate", "priority", "tags", "preview"]) {
  assert.deepEqual(actual[key], expected[key], key);
}
const checks = task => task.subtasks.map(({text, checked, depth}) => ({text, checked, depth}));
assert.deepEqual(checks(actual), checks(expected));
const closed = files.setTaskLifecycle(data.native, "done", data.tomorrow);
assert.equal(parse(closed).closedDate, data.tomorrow);
assert.equal(files.setTaskLifecycle(closed, "open", data.tomorrow), data.native);

const taskOrder = ["Tasks/Task.md"];
const config = files.parseTaskBoardConfigSource(JSON.stringify({
  projects: [{name: "Inbox", colorId: "teal"}, {name: data.input.project, colorId: "indigo"}],
  taskOrder,
  pinnedTasks: taskOrder,
}));
assert.equal(config.status, "valid");
assert.deepEqual(config.config.taskOrder, taskOrder);
assert.deepEqual(config.config.pinnedTasks, taskOrder);
assert.equal(parse(data.native, taskOrder[0]).project, data.input.project);
console.log("Passed Obim writer and parser interchange, completion, reopening and board settings.");
