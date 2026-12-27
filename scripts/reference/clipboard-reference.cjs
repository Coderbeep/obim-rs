// Compare the actual DOM paste handlers, CodeMirror defaults and Obim
// extensions. No system clipboard or window. Regenerate with a built checkout.
const {createRequire} = require("node:module");
const {resolve} = require("node:path");
if (!process.argv[2]) throw Error("Provide the built obim-editor checkout");
const ref = createRequire(resolve(process.argv[2], "package.json"));
const {JSDOM} = ref("jsdom");
const {window} = new JSDOM("<!doctype html><body></body>", {pretendToBeVisual:true});
global.window = window;
for (const name of ["Node", "NodeFilter", "document", "MutationObserver", "HTMLElement", "DOMRect",
                     "getComputedStyle", "KeyboardEvent", "Event", "Window"]) global[name] = window[name];
const {EditorState,EditorSelection} = ref("@codemirror/state");
const {EditorView} = ref("@codemirror/view");
const {obimMarkdown} = ref("./dist/language.cjs");
const {createPasteExtension} = ref("./dist/extensions/PasteExtension.cjs");
const {normalizeTabsOnPaste} = ref("./dist/editorInput.cjs");

const cases = [];
const types = {text:"text/plain", html:"text/html", csv:"text/csv", tsv:"text/tab-separated-values"};
function capture(marked, data, plain=false) {
  let doc = "", ranges = [], start = -1;
  for (const ch of marked) {
    if (ch === "«") start = doc.length;
    else if (ch === "»") ranges.push(EditorSelection.range(doc.length, start));
    else if (ch === "¦") ranges.push(EditorSelection.cursor(doc.length));
    else doc += ch;
  }
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc, selection: EditorSelection.create(ranges, ranges.length - 1),
      extensions: [
        EditorState.allowMultipleSelections.of(true),
        obimMarkdown(), createPasteExtension(), normalizeTabsOnPaste(),
      ],
    }),
  });
  const point = () => {
    const byte = i => Buffer.byteLength(view.state.sliceDoc(0,i));
    const {ranges,mainIndex} = view.state.selection;
    return {main:mainIndex, ranges:ranges.map(r => [byte(r.anchor),byte(r.head)])};
  };
  const before = point();
  if (plain) view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", {
    key:"v", shiftKey:true, ctrlKey:true, bubbles:true,
  }));
  const items = Object.fromEntries(Object.entries(data).map(([k,v])=>[types[k],v]));
  const event = new Event("paste", {bubbles:true, cancelable:true});
  Object.defineProperty(event,"clipboardData",{
    value:{types:Object.keys(items), getData:type=>items[type] ?? "", files:[], items:[]},
  });
  view.contentDOM.dispatchEvent(event);
  if (!event.defaultPrevented) throw Error("unhandled paste " + marked + JSON.stringify(data));
  cases.push({doc, before, plain, data, expected:view.state.doc.toString(), after:point()});
  view.destroy();
}
const web = "https://example.test/a_(b)?x=1&z=2";
const html = "<table><tr><th>A</th><th>B</th></tr><tr><td>cat</td><td>dog</td></tr></table>";
const csv = "A,B\r\ncat,dog";
const tsv = "A\tB\ncat\tdog";
const code = "\x60\x60\x60rust\n«old»\n\x60\x60\x60";
const samples = [
  "«old»","Start ¦ end", "α «old» 🌎", "«old\nand new»", "«**old**»", "**«old»**",
  "\x60«old»\x60", code, "    «old»", "$«old»$", "$$\n«old»\n$$", "---\ntitle: «old»\n---\ntext",
  "<!-- «old» -->", "text <!-- «old» -->", "<aside>\n«old»\n</aside>",
  "text <a href=\"«old»\">go</a>", "text <i>«old»</i>", "before [[«old»|name]] after", "![[«old».png]]",
  "«[old](file.md)»", "«![old](file.png)»", "[«old»](file.md)", "![«old»](file.png)", "[«old»]()",
  "[«old»](<> )", "[«old»](file.md \"caption\")", "[**«old»**](file.md)", "[«**old**»](file.md)",
  "[name](«old.md»)", "[name](«old».md)", "[name](<«old.md»>)", "[name](«<old.md>»)",
  "[name](\n«old.md»\n\"title\")", "![a](«old name.png»)", "![a](«old name.png» \"title\")",
  "[name](«old.md»", "[name](«old.md» \"title\"", "[name](«old (copy).md»)",
  "[«old»][ref]\n\n[ref]: target", "[ref]: «old.md»", "[ref]: <«old.md»> \"title\"",
  "«https://example.test/old»", "<«https://example.test/old»>", "«www.example.test»",
  "«left» and «right»", "«left» and ¦", "«left» and \x60«right»\x60", "«left»\n\n" + code,
  "[«label»](«old.md»)", "[«one»](a) [«two»](b)", "«one»\n\n\x60«two»\x60\n\n[label](«old.md»)",
];
for (const s of samples) {
  capture(s,{text:web});
  capture(s,{text:tsv,html});
  capture(s,{text:web,html:"<b>link</b>"},true);
}
for (const s of ["«a»", "«a» and «b»", "«a» and «b» and «c»", "\x60«a»\x60 and «b»", code]) {
  for (const value of [
    {text:"a\tb\nc\td"}, {text:"x\ny"}, {text:"x\n"}, {text:"a,b\nc,d"}, {text:"🙂\nα\n青"},
    {text:"\tend"}, {text:" " + web + " "}, {text:"\n" + web + "\n"}, {text:"https://"},
    {text:"a\nb",csv}, {text:"plain",tsv}, {csv}, {tsv}, {html}, {html:"<p>prose</p>"},
    {html:"<p>prose</p>", csv}, {tsv:"a\tb\n\"broken"}, {csv:"a,b\n\"broken"}, {text:"plain",tsv,html},
  ]) capture(s,value);
}
for (const field of ["<br>line<br/>two", "&#x1F31C; &amp; &lt;x&gt;", "<b>x</b> <i>y</i>",
  "a | b \\ * _ [ ] \x60", "<p>before</p><p>after</p>", "\ufeff padded \ufeff", "<span>नमस्ते</span>"]) {
  capture("«old»",{text:"fallback",html:html.replace("cat",field)});
}
for (const attr of ["rowspan=2", "rowspan=0", "colspan=0", "colspan=2", "colspan=1",
                    "rowspan=invalid", "rowspan=-1", "colspan=01", "colspan=1px", "rowspan=''"]) {
  capture("«old»",{text:"fallback",html:html.replace("<td>cat","<td "+attr+">cat")});
}
for (const value of [html, html + html, "<section>"+html+"</section>", "<div>text</div>"+html,
  "<img>"+html, html+"<hr>", "<!-- comment -->"+html+"<title>file</title>",
  "<style>.table{color: red}</style>"+html, "<table><tr><td>one</td></tr><tr><td>two</td></tr></table>",
  "<table><tfoot><tr><td>foot</td></tr></tfoot><tr><td>row</td></tr><thead><tr><td>head</td></tr></thead></table>",
  "<table><tr><td>outer"+html+"</td></tr></table>", html.replace("<td>cat</td>","")]) {
  capture("«old»",{text:"fallback",html:value,tsv,csv});
}
for (const value of ["A,B\n\"one, two\",\"he said \"\"Hi!\"\"\"", "A,B\r1,2\r\r",
  "A,B\n1,2,3", "A,B\n1", "A,B\n", "α,🌙\n\"x\r\ny\",\\|", "\ufeffName,Kind\nx,y",
  " A , B \n\u00a0C , D", "A,B\n\"x\"bad,y", "one,two\n3,4\n5,6\n"]) {
  capture("«old»",{text:"fallback",csv:value});
  capture("«old»",{text:"fallback",tsv:value.replaceAll(",","\t")});
}
window.close();
console.log(JSON.stringify(cases,null,2));
