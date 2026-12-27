// obim-editor's host installs a single-selection guard. Exercise the
// underlying commands the way its multi-range extension tests do.
const {createRequire} = require("node:module");
const {resolve} = require("node:path");
if(!process.argv[2]) throw Error("Provide the built obim-editor checkout");
const ref=createRequire(resolve(process.argv[2],"package.json"));
const {EditorState,EditorSelection,Transaction}=ref("@codemirror/state");
const commands=ref("@codemirror/commands");
const search=ref("@codemirror/search");
const {indentUnit}=ref("@codemirror/language");
const {obimMarkdown}=ref("./dist/language.cjs");
const {toggleWrap,toggleLink}=ref("./dist/extensions/InlineFormattingWrap.cjs");
const {pasteUrl}=ref("./dist/extensions/pasteUrl.cjs");
const {insertNewlineContinueMarkup}=ref("./dist/extensions/shared/commands.cjs");
const {createListsExtension}=ref("./dist/extensions/ListsExtension.cjs");
const {keymap}=ref("@codemirror/view");
const cases=[];
function marked(sample) {
  let doc="", start=-1, reverse=false, ranges=[];
  for(const ch of sample){
    if(ch==="«" || ch==="»"){
      if(start<0){start=doc.length;reverse=ch==="»"}
      else {
        ranges.push(reverse?EditorSelection.range(doc.length,start):EditorSelection.range(start,doc.length));
        start=-1;
      }
    } else if(ch==="¦")ranges.push(EditorSelection.cursor(doc.length));
    else doc+=ch;
  }
  if(start>=0 || !ranges.length) throw Error(sample);
  return {doc,ranges};
}
function run(action,sample,main,insert=null) {
  const {doc,ranges}=marked(sample);
  const extensions=[obimMarkdown(),EditorState.allowMultipleSelections.of(true),indentUnit.of("    "),createListsExtension(()=>false)];
  let state=EditorState.create({doc,selection:EditorSelection.create(ranges,main),extensions});
  const capture=()=> {
    const byte=n=>Buffer.byteLength(state.sliceDoc(0,n));
    return {main:state.selection.mainIndex,ranges:state.selection.ranges.map(r=>[byte(r.anchor),byte(r.head)])};
  };
  const before=capture();
  const view={
    get state(){return state;},
    dispatch(...spec){state=spec[0] instanceof Transaction?spec[0].state:state.update(...spec).state;},
    focus(){},
    lineBlockAt(n){return state.doc.lineAt(n)}
  };
  if(action==="link") toggleLink(view);
  else if(action==="pasteUrl") view.dispatch(state.changeByRange(s=>pasteUrl(state,s,insert,insert.trim())));
  else if(action==="type") view.dispatch(state.replaceSelection(insert));
  else if(action==="softBreak") {
    if(!insertNewlineContinueMarkup(view)) commands.insertNewlineAndIndent(view);
  } else if(["bold","italic","code"].includes(action)) toggleWrap({bold:"**",italic:"*",code:"\x60"}[action])(view);
  else if(action==="enter" || action==="backspace"){
    const key=action==="enter"?"Enter":"Backspace";
    if(!state.facet(keymap).flat().filter(b=>b.key===key).some(b=>b.run(view))){
      (action==="enter"?commands.insertNewlineAndIndent:commands.deleteCharBackward)(view);
    }
  } else if(action==="indentMore" || action==="indentLess"){
    const key=action==="indentMore"?"Tab":"Shift-Tab";
    if(!state.facet(keymap).flat().filter(b=>b.key===key).some(b=>b.run(view)))commands[action](view);
  } else (commands[action]??search[action])(view);
  cases.push({action,doc,before,insert,expected:state.sliceDoc(),after:capture()});
}
for(const text of [
  "«red» and »blue«", "«α » »🪴« «ø»", "¦hello ¦there", "¦one «two» three¦",
  " «  sky » and »星  « ", "a »b\nc« d\n«text»", "«red»«blue»",
  "**«one»** and **»two«**", "x _a_ ¦ **two**¦", "»a\x60b« and «c»",
  "«[one](old link.md)» and [»two«](other.md)", "«ab]» »[rb«", "«  » no ¦text",
  "x👨‍👩‍👧‍👦¦ é¦ last", "«a»\n\n  »b«\n\n«c»"
]) for(const action of ["bold","italic","code","link","type","pasteUrl"])
  for(const primary of [0,1]) run(action,text,primary,action==="type"?"Ω🪴":action==="pasteUrl"?"https://example.test/a_(b)?x=1&z=2":null);
run("pasteUrl","«prose»\n\n\x60»code«\x60\n\n[link](«old.md» \"Title\")",1,"https://a.test/p?q=1&z=2");
for(const sample of [
  "[«label»](«old.md»)", "«[one](old.md)» [«two»](other.md)", "[«one»](old link.md) [«two»](<other file.md>)",
  "[one](«old link.md») [two](«<other file.md>»)", "[«first»](unfinished and «second»",
  "«[first](unfinished» and «second»", "«word» «word»", "[label](«part»ial.md) «other»",
]) run("pasteUrl",sample,1,"https://example.test/a_(b)?x=1&z=2");
for(const sample of [
 "a\nb¦c\nde¦f\nxyz","abc\n«d»ef\n»gh«i\njkl","z\nα¦b¦c\nx\n»🪴«\nend",
 "«abc»\ndef\n»ghi«","one¦\ntwo¦\nthree¦","a¦b¦c¦","aa\nb¦b\ncc\nd¦d\nee"
])for (const action of ["moveLineUp","moveLineDown","copyLineUp","copyLineDown","insertBlankLine",
  "splitLine","transposeChars","deleteGroupBackward","deleteGroupForward","selectLine"])run(action,sample,1);
for(const text of ["- a¦\n- b¦","- [x] read¦\n- [ ] write¦","one¦ two thre¦e","a¦b\n  c¦d",
  "> - one¦\n> - two¦", "1. abc¦\n2. def¦", "«abc»\n»def«", "a¦\nb¦\nc¦", "    ¦foo\n    ¦bar",
  "¦one\n¦two","🌙¦ 🎈¦", "α¦🙂¦x", "x¦y¦z¦",
  "one¦\n\n- first\n- second¦","- left¦\n\nright¦","- a¦\n- b¦\n- c¦",
  "1. a\n2. b¦\n3. c¦\n4. d", "1. a¦\n2. b¦\n3. c¦\n4. d",
  "1. a\n   1. b¦\n   2. c¦\n2. d", "1. a\n2. b¦\n3. c\n4. d¦\n5. e",
  "- a\n    - b¦\n    - c¦\n- d","> one¦\n> two¦", "  - abc¦\n  - def¦",
  "- ¦a\n- ¦b", "- [ ] ¦a\n- [x] ¦b", "1. ¦one\n2. ¦two", "- ¦\n- ¦",
  "    a¦\n  b¦\nno", "  »first«\n    «second»","- «apple»\n- »pear«",
  "- «one»\n- two¦", "¦first   second¦", "»abc«\ndef\n«ghi»",
  "a¦\n¦b\n¦c", "> - first¦\n> - second¦\n> - third¦", "α¦👩‍🔬\n🌱ß¦",
  "- a¦\n    notes¦","- ab¦c¦\n- d", "first¦\n  ¦second", "  ¦one\n  ¦two"]) {
  for(const action of ["enter","softBreak","backspace","deleteCharForward","indentMore","indentLess","selectLine"])
    run(action,text,1);
}
for (const text of [
  "g¦reen green green","red «red» red", "«abc» abcd abc", "abc abc «abc»", "abc abc «abc» xxx",
  "«alpha» beta «alpha» alpha", "hat that «hat» hat", "co¦lor Co¦lor color", "abc »abc« abc",
  "«pot» pourri «hot» hot","Été «Été» été","alpha «alpha» catalog", "«ab»aba", "«🌱» x 🌱",
  "«a\nb»\na\nb", "foo_¦bar foobar foo_bar","é «é» É", "星¦星 星星", "a «a» A a",
  "«ab»ababa","a«ba»baba","abc«abc»abc","«a»Aa","one «two» three ¦word",
  "é¦ é é","foo¦:bar foo:bar","«alpha» alpha2 αalpha alpha","«🪴»🪴🪴", "a **«bold»** bold",
  "«é» é é","fi «ﬁ» fi","«e»́e e","«e»é ê", "a¦-b a-b","«x y»x yx y"
]) {
  run("selectNextOccurrence",text,0);
  if(text.includes("«")&&marked(text).ranges.length===1) run("selectSelectionMatches",text,0);
}
process.stdout.write("[\n"+cases.map(c=>JSON.stringify(c)).join(",\n")+"\n]\n");
