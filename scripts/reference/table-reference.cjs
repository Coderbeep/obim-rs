// Optional, read-only capture of the sibling editor's *actual* table model.
// Its public API is a CodeMirror extension. Expose only its model and layout
// functions in this Node process to run operations without a desktop/browser.
const { readFileSync } = require("node:fs");
const { createRequire } = require("node:module");
const { resolve } = require("node:path");
const { compileFunction } = require("node:vm");
if (!process.argv[2]) throw Error("Pass the directory of a built obim-editor checkout");
const ref = createRequire(resolve(process.argv[2], "package.json"));
const { Text } = ref("@codemirror/state");
const { readTableSource } = ref("./dist/extensions/tableSource.cjs");
const filename = ref.resolve("./dist/vendor/codemirror-markdown-tables.cjs");
const makeModel = compileFunction(
  readFileSync(filename, "utf8") + "\nreturn {Table: $e, layout: Ar, compare: mr, Section: z};",
  ["require", "exports", "globalThis"], {filename}
);
// The widget reads navigator.language once on module initialization.
// Provide an isolated value without changing the process-wide locale.
const forLanguage = language => makeModel(createRequire(filename), {},
  Object.create(globalThis, {navigator: {value: {language}}}));
const model = forLanguage("en-US");
const cases = [];
for (const source of [
  "|A|B|\n|-|-|\n|Cat|Dog|\n|Sun|Moon|\n|Bee|Wolf|",
  "Product | Count | Notes\n:--|:-:|--:\nBlock 10|12|indigo\nBlock 2|3|a\\|b\nApple|40|**ink**",
  "| Name   | Flag | Value |\n| :----- | ---: | :---: |\n| Łódź   | 🪴   | 日本語 |\n| Verde  | 9    | Delta |\n| Seán   | 2    | #2 |",
]) {
  const text = Text.of(source.split("\n"));
  const grid = readTableSource(text, 0, text.length);
  if (!grid) throw Error(source);
  const capture = (action, row, col, run, value = null) => {
    const table = new model.Table(model.layout(grid.matrix, grid.alignments, true));
    run(table);
    const start = grid.rows[row][col].from;
    cases.push({
      source, action, at:Buffer.byteLength(source.slice(0,start)), value, expected:table.text.toString()
    });
  };
  const position=(row,col)=>Buffer.byteLength(source.slice(0,grid.rows[row][col].from));
  // The outside grips reorder the header too. Generate every destination,
  // including non-adjacent drops in both directions.
  for (const row of [true, false]) {
    const count = row ? grid.matrix.length : grid.alignments.length;
    for (let fromIndex=0; fromIndex<count; fromIndex++) {
      for (let toIndex=0; toIndex<count; toIndex++) {
        if (toIndex===fromIndex) continue;
        const table = new model.Table(model.layout(grid.matrix,grid.alignments,true));
        if (row) table.moveRowAt({fromIndex,toIndex});
        else table.moveColAt({fromIndex,toIndex});
        const at = i => row ? position(i,0) : position(0,i);
        cases.push({source, action:row?"MoveTableRow":"MoveTableColumn",
          at:at(fromIndex), to:at(toIndex), expected:table.text.toString()});
      }
    }
  }
  for (const [r1,c1,r2,c2] of [[0,0,1,1],[1,1,3,1],[2,0,3,1],[0,0,3,0]]) {
    const section=model.Section.of({row:{start:r1,endExclusive:r2+1},col:{start:c1,endExclusive:c2+1}});
    for (const action of ["CopyCells","ClearCells","PasteCells"]) {
      const table=new model.Table(model.layout(grid.matrix,grid.alignments,true));
      const value=action==="PasteCells"?"Yes":null;
      let expected;
      if(action==="CopyCells") expected=table.sliceSectionAt(section).text.toString();
      if(action==="ClearCells") table.clearSection(section);
      if(action==="PasteCells"){
        const insertion=new model.Table(model.layout([[value]],["none"],true));
        insertion.tile({rowRepeat:r2-r1, colRepeat:c2-c1});
        table.merge(insertion,{row:r1,col:c1});
      }
      cases.push({source,action,at:position(r1,c1),to:position(r2,c2),value,expected:expected??table.text.toString()});
    }
  }
  for (const [action,run] of Object.entries({
    AddRow: t => t.addEmptyRowsAt({row:2,count:1}),
    AddRowAbove: t => t.addEmptyRowsAt({row:1,count:1}),
    DuplicateRow: t => t.duplicateRowAt(1),
    ClearRow: t => t.clearRow(1),
    DeleteRow: t => t.removeRowsAt({row:1,count:1}),
    MoveRowUp: t => t.moveRowAt({fromIndex:1,toIndex:0}),
    MoveRowDown: t => t.moveRowAt({fromIndex:1,toIndex:2}),
    AddColumn: t => t.addEmptyColsAt({col:2,count:1}),
    AddColumnBefore: t => t.addEmptyColsAt({col:1,count:1}),
    DuplicateColumn: t => t.duplicateColAt(1),
    ClearColumn: t => t.clearCol(1),
    DeleteColumn: t => t.removeColsAt({col:1,count:1}),
    MoveColumnLeft: t => t.moveColAt({fromIndex:1,toIndex:0}),
    AlignNone: t => t.setAlignmentAt(1,"none"),
    AlignLeft: t => t.setAlignmentAt(1,"left"),
    AlignCenter: t => t.setAlignmentAt(1,"center"),
    AlignRight: t => t.setAlignmentAt(1,"right"),
  })) capture(action,1,1,run);
  capture("MoveColumnRight",1,0,t=>t.moveColAt({fromIndex:0,toIndex:1}));
  for (const [row,col] of [[0,0],[1,1],[3,1]]) {
    const value="|X|Y|\n|:-|-:|\n|1|42|";
    const note=Text.of(value.split("\n"));
    const from=readTableSource(note,0,note.length);
    capture("Paste",row,col,t=>t.merge(new model.Table(model.layout(from.matrix,from.alignments,true)),{row,col}),value);
  }
  for (const col of [0,1]) {
    capture("SortAscending",0,col,t=>t.sortByColAt(col,(a,b)=>model.compare(a.toString(),b.toString())));
    capture("SortDescending",0,col,t=>t.sortByColAt(col,(a,b)=>model.compare(b.toString(),a.toString())));
    for (const v of ["q","new 🐈 tail","XYZ123456789"]) {
      capture("Type",1,col,t=>t.setCellAt({row:1,col},Text.of([v+grid.matrix[1][col]])),v);
    }
  }
}
for (const language of ["en-US", "sv-SE", "pl-PL", "es-ES", "da-DK", "de-DE", "tr-TR", "cs-CZ"]) {
  const {Table, layout, compare} = forLanguage(language);
  const names = ["Zoë", "Åke", "Ana 10", "Östen", "Ana 2", "Änne", "zoo", "Zoé",
    "Aalborg", "Lena", "Łukasz", "Lola", "Luz", "Nora", "Nueve", "Niño", "Ñora", "Ida", "İda", "Iva", "Chata", "Hana"];
  const source = ["|Name|ID|", "|---|---:|", ...names.map((name,i)=>"|"+name+"|"+i+"|")].join("\n");
  const text = Text.of(source.split("\n"));
  const grid = readTableSource(text, 0, text.length);
  for (const action of ["SortAscending", "SortDescending"]) {
    const table = new Table(layout(grid.matrix, grid.alignments, true));
    table.sortByColAt(0,(a,b) => action === "SortAscending"
      ? compare(a.toString(), b.toString()) : compare(b.toString(), a.toString()));
    cases.push({source, action, at:1, value:language, expected:table.text.toString()});
  }
}
process.stdout.write(JSON.stringify(cases,null,2)+"\n");
