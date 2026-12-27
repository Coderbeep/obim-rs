const fs = require('node:fs');
const {createRequire} = require('node:module');
const ref = process.argv[2];
if (!ref) throw Error('usage: node scripts/reference/find-oracle.cjs REFERENCE OUTPUT');
const req = createRequire(require('node:path').resolve(ref, 'package.json'));
const {EditorState} = req('@codemirror/state');
const {SearchQuery} = req('@codemirror/search');
const pairs = [
 ['accent','Café CAFÉ cafe\u0301','café'], ['accent-partial','é e\u0301','e'],
 ['compatibility','ﬃ ffi ＦＦＩ ① 1','ffi'], ['compatibility-partial','ﬃ','f'],
 ['turkish','I İ ı i i\u0307','i'], ['turkish-dot','İ i\u0307','i\u0307'],
 ['ligature','Æ æ Œ œ ß SS','ss'], ['greek','Σ σ ς ΟΣ οσ ος','σ'],
 ['emoji','a😀😀b 👩‍👩‍👧‍👦','😀'], ['overlap','aaaaa','aa'],
 ['multiline','a\nb\na\nb','a\nb'], ['empty','abc',''],
 ['expansion','Å Å A\u030a','a\u030a'], ['marks','é e\u0301','\u0301'],
 ['literal','a.* [x] a.*','a.*']
];
const cases = pairs.map(([id,source,query]) => {
 const cursor = new SearchQuery({search:query,literal:true,caseSensitive:false}).getCursor(EditorState.create({doc:source}).doc);
 const ranges=[];
 while (!cursor.next().done) {
  const {from,to,precise} = cursor.value;
  ranges.push({from:Buffer.byteLength(source.slice(0,from)),to:Buffer.byteLength(source.slice(0,to)),precise});
 }
 return {id,source,query,ranges};
});
fs.writeFileSync(process.argv[3],JSON.stringify({engine:'CodeMirror SearchQuery literal caseSensitive=false',versions:{state:JSON.parse(fs.readFileSync(require('node:path').resolve(req.resolve('@codemirror/state'),'../../package.json'))).version},offsetUnit:'utf8-bytes',cases},null,2)+'\n');
