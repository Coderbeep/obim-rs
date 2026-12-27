// Compare the visible source ranges produced by the actual editor extensions.
// This runs in Node, with no window, network access, clipboard or webview.
const {createRequire} = require("node:module");
const {resolve} = require("node:path");
if (!process.argv[2]) throw Error("Provide the built obim-editor checkout");
const ref = createRequire(resolve(process.argv[2], "package.json"));
const {EditorState} = ref("@codemirror/state");
const {ensureSyntaxTree} = ref("@codemirror/language");
const {obimMarkdown} = ref("./dist/language.cjs");
const extension = name => ref("./dist/extensions/"+name+"Extension.cjs")["build"+name+"Decorations"];
const markers = ["Heading","Emphasis","BlockQuote"].map(extension);
const links = extension("Link"), images = extension("Image");
const {getLinkOverlayState} = ref("./dist/extensions/LinkExtension.cjs");
const {computeImageOverlayFromSelection} = ref("./dist/extensions/ImageExtension.cjs");
const {buildMathDecorations} = ref("./dist/extensions/MathExpression.cjs");
const {MermaidDiagramExtension} = ref("./dist/extensions/MermaidDiagramExtension.cjs");
const fixtures = [];

function capture(kind, text) {
  const source = "x\n\n" + text + "\n\nz";
  const base = EditorState.create({doc:source, extensions:[obimMarkdown(),kind==="objects"?MermaidDiagramExtension:[]]});
  if (!ensureSyntaxTree(base,source.length,1000)) throw Error("Incomplete parse");
  const byte = position => Buffer.byteLength(source.slice(0,position));
  const points = [0];
  for (const glyph of source) points.push(points.at(-1)+glyph.length);
  const pairs = points.map(n=>[n,n]);
  for(let i=1;i<points.length;i++){
    const a=points[i-1], b=points[i];
    if (/[*_!\[\]#$>=()\-]/.test(source[a])) pairs.push([0,a],[b,source.length]);
  }
  pairs.push([0,source.length],[source.length,0]);
  const variants = new Map();
  for(const [anchor,head] of pairs) {
    const state=base.update({selection:{anchor,head}}).state;
    const view={state,visibleRanges:[{from:0,to:source.length}]};
    const values=[];
    const decorations = kind==="objects" ? [buildMathDecorations(state).decorations, state.field(MermaidDiagramExtension).decorations] : kind==="marks" ? markers.map(fn=>fn(view)) : [links(view),images(state)];
    for(const set of decorations) set.between(0,source.length,(from,to,value)=>{
      const widget=value.spec.widget;
      const cls=value.spec.class ?? "";
      if (kind==="objects") {
        if(cls==="cm-formatting-math-mark") values.push(["mark",byte(from),byte(to),""]);
        if(!widget) return;
        if(widget.sourceOffset!==undefined) {
          const at=byte(from+widget.sourceOffset);
          values.push(["diagram",byte(from),byte(to),widget.source],["pick",at,at,String(widget.quoteDepth)]);
        } else if (widget.selectFromOffset!==undefined) {
          const kind = widget.tag==="div"?"block":widget.displayMode?"display":"inline";
          values.push([kind,byte(from),byte(to),widget.mathContent],
            ["pick",byte(from+widget.selectFromOffset),byte(from+widget.selectToOffset),""]);
        } else values.push(["live",byte(from),byte(to),widget.mathContent]);
        return;
      }
      if ((value.isReplace || cls==="cm-mark-hidden") && from!==to) {
        const name = widget?.src !== undefined ? "image" : widget?.dest !== undefined ? "link" : "hide";
        values.push([name,byte(from),byte(to),widget?.src ?? widget?.dest ?? ""]);
        if (name==="link") values.push(["label",byte(from),byte(to),widget.text || widget.dest.split("/").pop() || widget.dest]);
      }
      if (/cm-formatting-(image|link)-target\b/.test(cls)) values.push(["target",byte(from),byte(to),""]);
      const level=cls.match(/\bcm-formatting-heading-([1-6])\b/);
      if (level) values.push(["heading",byte(from),byte(to),level[1]]);
    });
    // The paint ranges alone do not describe empty targets, completion or
    // literal wiki filenames. Capture the target the picker can edit, too.
    let edit;
    if (kind==="resources") {
      const link = getLinkOverlayState(state,state.selection.main);
      const image = computeImageOverlayFromSelection(view);
      const target = image.caretInside ? image : link.caretInside ? link : null;
      if (target) edit = {
        range: target.activePos.map(byte), destination: target.src ?? target.currentSrc,
        image: target===image, wiki: Boolean(target.insertion), close: Boolean(target.completionSuffix),
      };
    }
    const key=JSON.stringify({values:values.sort(),edit});
    if(!variants.has(key)) variants.set(key,[]);
    variants.get(key).push([byte(anchor),byte(head)]);
  }
  fixtures.push({kind,source,variants:Array.from(variants,([key,selections])=>({...JSON.parse(key),selections}))});
}

for(const sample of [
  "# Summary", "##    Several    ###  ", "##\tTabbed", "# Trail   ", "###", "# #", "   ## Indented",
  "A lone bullet\n-", "A lone bullet\n- ", "A title\n--", "A title\n---  ", "A title\n===",
  "αβ 🫐\n  ===   ", "one\ntwo\n===", "> Title\n> ---", "> # Summary", "> > ## Heading ###",
  "x **bold** y", "x _italic_ y", "a *a* **b** _c_ d", "***three***", "x **a *b* c** y",
  "one *two\nthree* four", "_日本語_  **👩‍🔬**", "__first__ and _second_", "a_b_c",
  "# With **weight**", "A *small* title\n===", " > depth", ">  two", "> > level", ">\tTabbed",
  "> A\n> B\n> C", "###No", "####### Seven", "Plain text",
  "   #   Alpha    ###", "## **two** ###", "#   ", "#\tTabbed", "# Title#",
  "Leading space\n -","Leading space\n  -  ","Leading space\n   -\t", "> Short\n> -",
  "first\nsecond\n-", "one\n---\ntext", "école\n =  ", "> Title  \n>   =====  ",
  "x **bold**_italic_ end","*a* and _b_ and **c**","_abc\n\ndef_", "> **x**\n> *y*",
  "👨‍👩‍👧‍👦   **bold**", "⟪**β** and _σ_⟫", "__foo *bar*__",
  "Plain\n# Title\n> Content", "> ## Header  ##  ", "👀\n # One 🦉 ###",
  "*incomplete", "**act", "text ***bold and italic***", "#", "### ### ",
]) capture("marks",sample);
for(const sample of [
  "[Text](Notes/file.md)", "[Text](Notes/My File.md)", "[名前](<Notes/春 の雲.md>)",
  "[a](reference to (chapter 2).md)", "[a](Draft \\(old\\) (copy).md)",
  "[a](guide file.md \"Open me\")", "[a](guide file.md 'Title')", "[a](new file.md (Title))",
  "A [here](#More information) and [there](#Conclusion).", "[One](one.md) and [Two](folder/two words.md)",
  "[a [b] c](A B.txt)", "[a\\]b](A B.txt)", "x [A](https://site.test/a b?x=3) z",
  "[a](<a b> \"Title\")", "[A](#top)[B](#end)", "[x]()", "[x](note", "[x](my note",
  "a \\[escaped](my file)", "\x60[x](my file)\x60", "~~~\n[x](my file)\n~~~",
  "[x][ref]\n\n[ref]: other.md", "<https://example.test>", "a [[Note Name]]", "[[#Part One|Read]]",
  "[[ Foo | bar ]]", "![Star](star.png)", "![Star](Night sky.png)", "![a](folder/My map (1).png)",
  "![Alt](My Map.jpg \"East\")", "![a](A\\(old\\) version.jpg)", "![a](<A b.jpg>)",
  "![星](night\n sky.png)", "![Photo](folder/\nimage.png)", "> ![Photo](the\n> night sky.png)",
  "before ![a](nested\n  folder/a.png) after", "![a](first\nmiddle\nlast.png)\nafter",
  "![a](not\n\ncontinued.png)", "x ![A](A B.png) ![C](D.png) y", "![a](x.png)![b](b.png)",
  "![a]()", "![a](Photo", "![[stars.png]]", "![[Stars at dawn.png|240]]", "![[Sketch.md]]",
  "![a](x.png) [link](Note One.md)", "a \x60![a](x y.png)\x60 b", "~~~\n![a](x y.png)\n~~~",
  "![a](https://test.example/p i c.jpg)", "[multiline\nlabel](note.md)", "[a](first\n second.md)",
  "[a](foo\\) title.md) elsewhere", "![a](foo\\) title.png) elsewhere",
  "[a](foo &amp; bar.md)", "![a](x #y.jpg 'caption')","![a](<a b.png>  \"Title (north)\")",
  "[a](<draft.md>) [b](<final.md>)", "[a](a b.md) and [b](c d.md)",
  "[a](guide.md#Chapter 2 \"Read me\")", "[a](./foo bar/baz.md)", "[a](a.md?x=3&y=4)",
  "![Night](folder/\\(20\\) night.jpg)", "![x](assets/夏 (2).png \"East\")",
  "![x](garden (old)\\(1\\).png)", "![x](assets/\n  night sky.png \"Sky view\")",
  "![x](<assets/\n  sky.png>)", "![Moon](  sky.png  )", "![a](a\nb\nc\nd\ne\nf\ng\nh.png)",
  "![a](a\nb\nc\nd\ne\nf\ng\nh\ni.png)", "![a](pic.png) and ![b](pic.png)",
  "[[two words|alias with spaces]]", "[[Note#Heading text]]", "![[folder/image.jpeg|320x240]]",
  "![[folder/image.png|Caption]]", "![[notes/draft.pdf]]", "[a](#Détails du jour)",
  "![alt](path with spaces", "[text](<path with spaces", "[a](foo(bar", "[a](  foo  ",
  "![a](dir/\n> x.png)", "> > ![a](folder/\n> > Image 2.png)", "![a](x.png \"A \\\"quote\\\"\")",
  "[a](about.html \"A ) mark\")", "[no](path.md\\))", "![a](%E5%A4%9C%20sky.png)",
  "*[word](two words.md)*", "**![sky](night sky.jpg)**", "![a](file\n name.png)\n\n[b](other file.md)",
  "\\![alt](not a picture.jpg)", "$[foo](bar.jpg)$", "<!-- [hidden](file.md) -->",
  "[a](<nested (x).md>)","[a](a\\ b.md)", "[😀](spaces and é.md)",
  "[broken](a [valid](x.md)", "![broken](a ![valid](x.png)",
  "[x](note.md  )", "[x]( file path.md  )", "![a](  blue sky.jpg  )", "[a](  <foo>  )",
  "[a](folder/file name.md \"title\")","[a](foo \"unfinished", "![a](file.jpg 'unfinished",
  "[a](<foo> \"caption\")", "![a](folder/\n  file name.png    )",
]) capture("resources",sample);
// Resource boundaries in ordinary notes, active edits and adjacent literals.
for (const sample of [
  "[[", "[[no", "[[note with space  ", "[[Idea|renam", "x [[#About", "x [[Name]] [[next",
  "[[A|]]", "[[  A  |   ]]", "[[  Alpha  | β  ]]", "[[   ]]", "[[ |hidden]]", "[[A|one|two]]",
  "[[A\\|B|a\\|b]]", "[[Québec|**label**]]", "[[\\folder\\child]]", "[[/docs/sky.md|Heading]]",
  "[[晴れ 🌙#星|☄️]]", "[[A%20B]]", "[[x]][[y]]", "[[x]]![[y.jpg]]", "\\[[literal]] and [[real]]",
  "\\![[a.png]]", "\\![[b.png|label]]", "\\\\![[c.png]]", "\\\\[[a\\|b]]",
  "[[One\nTwo]]", "[[A|B\nC]]", "[[A|B] more", "[[broken [[next]]", "[[a ] and text ]]", "[[#Alpha%20Beta]]",
  "[[notes/daily log.pdf#page=12|Read]]", "[[Notes 1.pdf#page=2]]", "[[Map.pdf#page=0|bad]]",
  "[[Books/Book #1.pdf#page=4|Shown]]", "[[./old.pdf]]", "[[poster.pdf]] and ![[poster.pdf]]",
  "![[", "![[ima", "Text ![[img | 2", "![[a.png|220", "![[photo.png]", "![[#Untitled]]",
  "![[a.png|]]", "![[img.png|200x100]]", "![[media/map.PNG| 320 ]]", "![[ /space here.jpg | 200x80 ]]",
  "![[archive\\img.JPG]]", "![[collection/a\\|b.png|90]]", "![[example.ico]]", "![[pic.svg]]",
  "![[small.avif]]", "![[test.tiff]]", "![[file.png?rev=3]]", "![[file.svg#part]]", "![[notes.md|draft]]",
  "![[x.jpg]] ![[map.svg]] ![[todo]]", "![[archive/\nmap.png]]", "![a](foo ![[inside.png]] bar)",
  "![outer ![[inner.png]] alt](a.png)", "![outer ![inner](i.png)](a.png)", "![outer [label]](image.png)",
  "before ![A](one.png) and ![B](two.png) after", "[![Cat](cat.png)](note.md)", "[![Alt](plot.png)](https://example.test)",
  "![*cover*](<album/cover art.png>)", "![one](a.png)![two](b.png) [more](#rest)",
  "![alt](img/a.png 'an ) escaped mark')", "![](output.png)", "![Title|256](photo.png)", "![Title](<foo.png> \"Title\")",
  "![alt](first\n  part (2).png) followed by [a](x)", "![alt](one\n two.png) ![[also.png]]",
  "> > ![alt](folder/  \n> >  page.png) and prose", "![photo](a/b\n\n c.png)", "![a](image\n  1.png)\n![b](image\n  2.png)",
  "![alt](photo\\[1\\].png", "[a](foo\\[1\\] rest", "![a](img\n1\n2\n3\n4\n5\n6\n7.png) ![b](b.png)",
  "[a](  /path with spaces.md  )", "[x](  <path to.txt> 'title'  )", "[](dir/fallback.md)", "[](https://example.org/)",
  "[text](#)", "[a](#résumé)", "[a](www.example.com)", "[x](file:///tmp/My%20Note.md)",
  "[a](docs/100%25%20📝.md)", "[[folder%20name/Å]]", "[a](<url\\>suffix>)", "[a](<> )",
  "[a](a&amp;b.pdf#page=7)", "[a](<A &amp; B.pdf#page=3>)", "[a](file.md?foo=1&amp;bar=2)",
  "[x](strange ) rest (label)", "[x](a.md (note)) and [y](dir/one (1).md)", "[x](folder/\\(dir\\)/file (2).md \"Caption\")",
  "[a](a (b c) d)", "[a](<a\\<b.md> 'angle')", "[a](my folder/doc (final).md 'read')",
  "[a](a b.md)![alt](c d.jpg)[z](end)", "[x](a\\)b\\(c)![y](x\\)y)", "[[literal * text|A * B]]",
  "[foo [bar](test)](outer)", "![A](image.png)\\![B](b.png)", "\\![adjacent](a.png)[next](b)",
  "a \\[escaped](first.md) [good](real.md)", "[a\\\\](one file.md)", "[[A]](url)", "[name](<one\ntwo.md>)",
  "<!-- [[test]] ![[map.png]] -->", "<div>[[note]] ![img](x.png)</div>", "<span>[[Note]]</span>",
  "\x60[[test]] ![[img.png]]\x60 then [[ok]]", "~~~markdown\n[[A]] ![a](b.png)\n~~~",
  "$[[not-active]]$ $![[photo.png]]$", "$$\n[[blocked]] ![[blocked.png]]\n$$",
  "   - [ ] ![[task.png]] and [[notebook]]", "> ![[quoted.png|120]]", "# [[Chapter|Heading]]",
  "[label][id]\n\n[id]: <file name.md>", "![alt][id]\n\n[id]: img.png", "![alt](\n  image.png\n)",
]) capture("resources",sample);
// Widget content and click targets include offsets that syntax-tree checks
// alone cannot observe. Include partial fences and ordinary/conflicting text.
for(const prefix of ["","> ","> > ",">>","> > > > > "]) {
  const block = s=>s.split("\n").map(line=>prefix+line).join("\n");
  for (const sample of [
    "$$x+1$$", "$$  x  $$  ", "$$\nx=1\n$$", "$$\n  x + 1\n    y\n  $$   ", "$$\n$$", "$$\n\n$$",
    "$$  \n  y\n$$", "$$\nx\n\n y\n$$","$$a\nb\n$$","$$\nx>\u03b1\n$$","$$\n> y\n$$",
    "$$x$$ with **text** and $y$","$$x$$ then $$y$$", "Price $5 and $10", "$\\{x\\}$", "\\$x$ and $y$",
    "~~~MeRmAiD extra\nflowchart LR\nA --> B\n~~~",
    "\x60\x60\x60mermaid\nsequenceDiagram\nAlice->>Bob: Hello\nBob-->>Alice: Hello!\n\x60\x60\x60",
    "~~~mermaid\n\nflowchart TD\n  A[one] --> B[Two]\n~~~",
    "~~~mermaid\n~~~", "~~~mermaid\ngraph LR\nA --> B", "~~~text\n$x$ and $$y$$\n~~~",
  ]) capture("objects", block(sample));
}
for(const text of [
  "$x$","a $x$ and $y$","ab $ x $ cd","💫 $β+1$ · α","**$x$**","$\\frac{a}{b}$","$x\\$y$","$a + b$2",
  "A $a\nb$ equation", "a $$x\ny$$ text", "An $a$ before\n$x$", "$x$$y$", "$$$x$$$", "a $$$x$$$ b",
  "before $\\$5$ after $y$", "before $x$ after $$x$$ then $y$", "  $$a$$  ", "$$\nx + y\n  $$",
  "$$\na\n\n# b\n- c\n$$","$$\n\\begin{aligned}\nx &= a \\\\\ny &= b\n\\end{aligned}\n$$",
  "a $x$ and $unclosed", "not closed $$x", "~~~rust\nlet dollars = \"$x$\";\n~~~",
  "\x60$x$\x60 outside $y$", "[$x$](note.md)", "a [see](note/$x$.md)","- $$\n  x\n  $$", "1. $$x$$", "- $x$ and $y$",
  "~~~mermaid\nflowchart TD\n  A-->B\n~~~~", "~~~mermaid\n  \n~~~", "~~~~mermaid\na\n~~~", "~~~mermaidx\nx\n~~~",
  "  ~~~mermaid\n    graph LR\n    A-->B\n  ~~~  ", "- ~~~mermaid\n  graph TD\n  A-->B\n  ~~~",
  "~~~mermaid\n  graph TD\n  A[🪐]-->B\n~~~\n\n~~~mermaid\npie\n\"One\":1\n~~~",
  "~~~mermaid\nflowchart LR\n A[\"$$x$$\"] --> B[\"ok\"]\n~~~\n\n$x$",
  "$$\nx\n~~~\n$$\n~~~", "> $$\nno quote\n> $$", "> $$\n>\n> x\n> $$", "$$x$$ **and** $y$ then $$z$$",
]) capture("objects",text);
process.stdout.write("[\n"+fixtures.map(entry=>JSON.stringify(entry)).join(",\n")+"\n]\n");
