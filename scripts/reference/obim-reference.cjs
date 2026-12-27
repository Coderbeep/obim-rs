// Optional reference capture. Requires the built sibling obim-editor checkout.
// No JavaScript, CodeMirror or generated bundle is loaded by the Rust editor.
const {createRequire} = require("node:module");
const path = require("node:path");
if (!process.argv[2]) throw Error("Pass the directory of a built obim-editor checkout");
const ref = createRequire(path.resolve(process.argv[2], "package.json"));
const {EditorState, Transaction} = ref("@codemirror/state");
const {keymap} = ref("@codemirror/view");
const commands = ref("@codemirror/commands");
const {markdown, markdownLanguage} = ref("@codemirror/lang-markdown");
const {indentUnit} = ref("@codemirror/language");
const {TaskList} = ref("@lezer/markdown");
const {createListsExtension} = ref("./dist/extensions/ListsExtension.cjs");
const {insertNewlineContinueMarkup} = ref("./dist/extensions/shared/commands.cjs");
const {toggleWrap, toggleLink} = ref("./dist/extensions/InlineFormattingWrap.cjs");
const {markdownInsertTransaction} = ref("./dist/markdownInsert.cjs");

const {obimMarkdown} = ref("./dist/language.cjs");
const {pasteUrl} = ref("./dist/extensions/pasteUrl.cjs");
const {clipboardTableToMarkdown} = ref("./dist/extensions/PasteExtension.cjs");
const {JSDOM} = ref("jsdom");
const {window} = new JSDOM();
global.document = window.document;
global.Node = window.Node;
global.NodeFilter = window.NodeFilter;
const cases = [];
function point(state) {
  const pos = state.selection.main;
  return [pos.anchor, pos.head].map(n => Buffer.byteLength(state.sliceDoc(0, n)));
}
function capture(action, marked, insert = null) {
  const anchor = marked.indexOf("«");
  const head = marked.indexOf("»");
  if (anchor < 0 && head < 0) throw Error(marked);
  const a = anchor < 0 ? head : anchor - Number(head >= 0 && head < anchor);
  const h = head < 0 ? anchor : head - Number(anchor >= 0 && anchor < head);
  const doc = marked.replace(/[«»]/g, "");
  const extensions = [
    markdown({base:markdownLanguage, extensions:[TaskList]}), indentUnit.of("    "),
    createListsExtension(() => false),
  ];
  let state = EditorState.create({doc, selection:{anchor:a, head:h}, extensions:action === "Paste" ? [obimMarkdown()] : extensions});
  const from = point(state);
  const view = {
    get state() {return state},
    dispatch(spec) {state = spec instanceof Transaction ? spec.state : state.update(spec).state},
    focus() {},
    lineBlockAt(pos) {return state.doc.lineAt(pos)},
  };
  const binding = state.facet(keymap).flat().find(b => b.key === action);
  if (["FullEnter","FullBackspace"].includes(action)) {
    const key = action.slice(4);
    if (!state.facet(keymap).flat().filter(b => b.key === key).some(b=>b.run(view))) {
      (key === "Enter" ? commands.insertNewlineAndIndent : commands.deleteCharBackward)(view);
    }
  } else if (action.startsWith("cm:")) {
    commands[action.slice(3)](view);
  } else if (action === "Paste") {
    view.dispatch(state.changeByRange(range => pasteUrl(state, range, insert, insert.trim())));
  } else if (action.startsWith("text/")) {
    const body = clipboardTableToMarkdown({types:[action], getData:() => insert});
    view.dispatch(state.replaceSelection(body ?? (action === "text/html" ? "fallback" : insert)));
  } else if (action === "Shift-Enter") {
    if (!insertNewlineContinueMarkup(view)) throw Error("No soft break for " + marked);
  } else if (binding) {
    if (!binding.run(view)) throw Error("No list action for " + marked);
  } else if (action === "Type") {
    view.dispatch({...state.replaceSelection(insert), userEvent: "input"});
  } else if (["Bold", "Italic", "InlineCode", "Link"].includes(action)) {
    const cmd = action === "Link" ? toggleLink : toggleWrap({Bold:"**", Italic:"*", InlineCode:"\x60"}[action]);
    if (!cmd(view)) throw Error("No formatting action for " + marked);
  } else if (["heading-1","heading-3","heading-6","task-list","bullet-list","numbered-list","quote","table","code-block","image","divider"].includes(action)) {
    view.dispatch(markdownInsertTransaction(state, action));
  } else throw Error("Unbound action " + action);
  cases.push({action,doc,from,insert,expected:state.sliceDoc(),to:point(state)});
}

for(const action of ["Bold","Italic","InlineCode","Link"]) {
  for(const s of ["a«z","«word»","A »Łódź 🪴« Z","« 🌲🌳 »"]) capture(action,s);
}
for (const [action, s] of [
  ["Bold","**«word»**"], ["Italic","*«word»*"], ["Bold","«\n  word  \n»"],
  ["InlineCode","«a\x60b»"], ["InlineCode","«\x60code\x60»"],["Link","[«text»](note.md)"],
  ["Link","«[label](note.md)»"],["Link","«a [b] c»"],
]) capture(action, s);
for(const action of ["heading-1","heading-3","heading-6","task-list","bullet-list","numbered-list","quote","table","code-block","image","divider"]) {
  for(const s of ["«", "## A«b", "»A\nB«\nC", "Pre «a|b»post"]) capture(action,s);
}
for(const s of ["- a«","* [x] work«","+ [ ] work«","- [ ] «","- a\n    - b«","- parent\n    - «",
  "1. abc«\n2. def","9) [x] task«","999999999. big«","- a\n  more«","7. a\n8. next«",
  "- a   «","1. one«\n2. two\n   - child\n3. three\n\n1. other"]) capture("Enter",s);
for(const s of ["- a«","- [ ] item«","- hello«world","1) text«","- a\n    - b«"]) capture("Shift-Enter",s);
for(const s of ["- a\n- b«","- [ ] a\n- [x] b«","- first«","1. a\n2. b«",
  "1. a\n2. b«\n3. c","1. [ ] p\n2. [ ] c«","- p\n  1. a\n  2. b«",
  "- p\n  1. a\n  1. b\n  2. c«","1. first\n7. custom\n8. after\n9. child«\n10. sibling",
  "- [ ] a\n«- [ ] b\n- [ ] c»","- a\n    - b\n- c«",
  "1. a\n«2. b\n3. c»\n4. tail"]) capture("Tab", s);
for(const s of ["1. a\n   1. b«","- a\n    - b«","- a«","- p\n  1. a\n     1. b«",
  "1. first\n7. custom\n8. after\n   1. child«\n9. sibling"]) capture("Shift-Tab",s);
for(const q of ["> ", ">> ", " > > ", ">"]) {
  capture("Tab", q+"1. a\n"+q+"«2. [ ] b");
  capture("Shift-Tab", q+"1. a\n"+q.trimEnd()+"    1. [ ] b«");
}
for(const [s,t] of [
  ["«1». one\n2. two\n   - child\n3. three\n\n1. other","8"],
  ["1. a\n«2». b\n\n3. other","8"], ["> «1». one\n> 2. two","5"],
  ["«1». a\n2. b\n3. c","999999998"], ["«1». a\n2) b","7"],
  ["«1. one\n»2. two\n3. three",""],["«5. a\n6. b\n»7. c\n8. d",""],
  ["«1.» one\n2. two\n3. three","paragraph"],
  ["«1»0. a\n11. b\n12. c",""],["«1». a\n\ntext\n\n1. x\n2. y","9"],
]) capture("Type",s,t);

// Resolve real Lezer nodes, including unfinished destinations and literal regions.
const web = "https://example.test/a_(b)?x=1&z=2";
for (const sample of [
   "[«label»](a file.md)", "«[label](a file.md)»", "[label](«a file.md»)", "[label](  «a file.md»  )",
   "[«label»](a file.md \"title\")", "»[label](a file.md \"title\")«", "«[label](unfinished", "[«label»](unfinished",
   "[label](«a file.md» \"East\")", "[«label»](<a file.md> \"Title\")", "[«name»](old.md  )",
   "[«label»](old.md#A paragraph)", "[label](old.md#«A paragraph»)", "[label](«old.md#A paragraph»)",
   "![«photo»](night sky.jpg)", "![photo](«night sky.jpg»)", "![photo](«night\n sky.jpg»)",
   "![photo](a «night» sky.jpg)", "![photo](folder/«file.png»)", "«![alt](path.png)»",
   "[«a\\]b»](a.md)", "«[a\\]b](a.md)»","[«a [b] c»](nested (path).md)",
   "«[name](a.md) and [other](b.md)»", "[a](foo) and «[a](foo)»",
   "`[«label»](old note.md)`", "«[empty]()»", "[«empty»]()", "«[broken](foo» tail"
]) for(const action of ["Paste","Link"])capture(action,sample,action==="Paste"?web:null);
for (const s of [
  "«ordinary prose»", "Here »Łódź 🪴« now", "«a [b] c»", "«line\nbreak»",
  "[«label»](old.md \"Title\")", "«[label](old.md \"Title\")»", "[label](«old.md» \"Title\")",
  "[label](<«old.md»> 'Title')", "[label](«<old.md>» \"Title\")", "[label](«old».md)",
  "[**«label»**](old.md)", "[«**label**»](old.md)", "[label](\n«old.md»\n\"Title\")",
  "[«label»]()", "[«label»](<old.md>)", "[label](«old.md»", "[label](<«old.md»>",
  "[ref]: «old.md»", "![map](«old.md» \"Caption\")", "![«map»](old.md)",
  "<«https://example.test»>", "<a href=\"«old.md»\">here</a>", "[[«code»|name]]", "![[«code».png]]",
  "\x60«code»\x60", "\x60\x60\x60js\nlet «code»;\n\x60\x60\x60", "    «code»",
  "$«code»$", "$$\n«code»\n$$", "---\ntitle: «code»\n---\nbody", "<!-- «code» -->",
]) capture("Paste", s, web);
for (const value of ["https://a.com", "  https://a.com  ", "HTTPS://example.test/a?x=3&y=4", "https://[::1]:8000"]) {
  capture("Paste", "a «word» b", value);
  capture("Paste", "[«word»](old.md)", value);
}
for (const value of [
  "a,b\n1,2", "a,b,c\r\nA,B\rC,D,\n\n", "a,b\n\"hello,\nthere\",\"he said \"\"hi\"\"\"",
  "one, two\n  a|b , 🥐", "a,b\n_[]*&,<i>\\\x60", "a,b\none", "a,b\n\"bad\"tail,2",
  "a,b\n1,\"bad", "one,two,three\n4,5", "a,b\n1,2,3", "a,b", "a,b\n\n",
]) capture("text/csv", "«", value);
for (const value of [
  "A\tB\n🙂\té", "a\tb\nc\n", "a\tb\n5\t\"abc\nxyz\"", "A\tB\n\t", "X\tY\nC\tD\tE",
]) capture("text/tab-separated-values", "«", value);
const grid = "<table><tr><th>A<th>B<tr><td>a|b<td>Hello<br>there &amp; goodbye</table>";
for (const value of [grid, "<html><head><title>Sheet</title></head><body>"+grid+"</body></html>",
  "copied " + grid, grid + grid, grid + "<img>", grid.replace("<th>", "<th colspan=2>"),
  "<table><tr><td>one</table>", "<table><tr><td>A<tr><td>B</table>",
  grid.replace("a|b", "<b>🪴</b> <i>hello</i>"), grid.replace("<td>", "<td rowspan=2>"),
]) capture("text/html", "«", value);
for(const command of ["moveLineUp","moveLineDown","copyLineUp","copyLineDown","selectLine",
  "splitLine","transposeChars","insertBlankLine"]) {
  for(const s of ["«first\nsecond","last«","a\nb«c\nd","X\n«a\nb»\nc","X\n»a\nb«\nc","a\n«b\n»c",
    "a\nb\nc«","🪴\nŁ«ódź\ntail","a«\nb", "a\n«b", "«a\nb\n»", "one\n    two«\n", "«"]) {
    capture("cm:"+command,s);
  }
}
for(const command of ["deleteGroupBackward","deleteGroupForward","deleteToLineEnd","deleteToLineStart"]) {
  for(const s of ["«","«start","end«","a\n«b","é«\nb","a «bee» c","foo  «bar",
    "foo « bar","foo« bar","foo «bar", "one «   two","one    «two", "«foo_bar 123", "foo_bar 123«",
    "one«...!!! two","one...!!!«two","🪴«mañana","🍏✨« 👋🏾","Żółć« łódź","«字字 2","»ab\nc«d"]) {
    capture("cm:"+command,s);
  }
}
for(const s of ["    «x","  «  y","     «","a\n        «b","x\n\t  «a", "x\n \t«a","  a«b","a\n«b"]) {
  capture("cm:deleteCharBackward",s);
}
for (const s of ["line«","«prose","one\n«two\nthree»\nfour","    abc«","a\n«b\n»c","    «","a\n»b\nc«\nd"]) {
  capture("Tab",s);
  capture("Shift-Tab",s);
}
for(const s of [
  "- foo«bar","* [x] foo«bar","1) foo«bar\n2) end","- aaa\n    - b«bb","3. text« here",
  "009. first«","009. mid«line","009) one«\n010) two","9. one«\n10. two","- «foo","- [ ] «work",
  "abc«  def","  abc«  def","   «", "  «   x","a(«)b", "foo[«]bar", "a{«}z",
  "> «","»abc«\na","> note«"," > a«b"," > > «"," > > hello«"," > a\n > «",
  "> - item«"," > - [x] thing«","1. one\n   continuation«","- first\n  second«third",
  "- a\n    8. two«\n    9. next", "- [ ] a\n    - [x] «","a\n\n    foo«bar",
  "1. abc«\n2. def\n3. ghi","1. a\n3. b«\n4. c\n5. d","1. «\n2. xx","- abc\n- «\n- last",
]) capture("FullEnter",s);
for (const s of [
  "- «","- «foo","- a«","* [x] «foo","- [x«] word","- [ ]« task",
  "- parent\n    - «child","1. «aaa\n2. b","- item\n  «more","- a\n- «b","- a\n- «",
  "«","> «quote","> «","> > «","> > «task","> - «foo"," >  «a", "foo\n«bar","    «foo",
  "    - «","  a«","a «bee» c", "1. a\n2. «b\n3. c", "001. «x", "  - [ ] «work",
]) capture("FullBackspace",s);
window.close();
process.stdout.write(JSON.stringify(cases, null, 2)+"\n");
