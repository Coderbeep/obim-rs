// Compare the actual Obim grammar with the native block and inline index.
// Use logical line numbers for blocks, exact original byte ranges for math.
const {createRequire} = require("node:module");
const {resolve} = require("node:path");
if (!process.argv[2]) throw Error("Pass the directory of a built obim-editor checkout");
const ref = createRequire(resolve(process.argv[2], "package.json"));
const {obimMarkdownParser: parser} = ref("./dist/language.cjs");
const cases = [];
function capture(source) {
  const tree = parser.parse(source);
  const bytes = n => Buffer.byteLength(source.slice(0,n));
  const line = n => source.slice(0,n).split("\n").length-1;
  const facts=[];
  tree.iterate({enter({name,from,to}){
    if(name.startsWith("MathExpression") && !name.endsWith("Mark")){
      const kind=name==="MathExpressionBlock"?"block":name==="MathExpressionInlineBlock"?"display":"inline";
      facts.push(kind+"@"+bytes(from)+".."+bytes(to));
    } else {
      const kind=({FencedCode:"code",CodeBlock:"code",Frontmatter:"yaml",HorizontalRule:"rule",TaskMarker:"task",Table:"grid"})[name]
          ?? (/^(ATX|Setext)Heading[1-6]$/.test(name)?"h"+name.slice(-1):null);
      if(kind) facts.push(kind+":"+line(from)+"-"+line(Math.max(from,to-1)));
    }
  }});
  cases.push({source,facts:facts.sort()});
}
for(const front of ["---\n","---  \n","---\t\n"," ---\n"]){
  for(const end of ["","---","--- ","...","----"]){
    capture(front+"key: value\n"+end+"\n\n## After\n\n- [x] ok\n");
  }
}
for(const s of ["---\n---\n# Title","---\n\n# First\n\n- [ ] task","Before\n\n---\n\n# Title","$$\nnot closed\n\n## Notes\n\n$$x$$",
  "a $x$ b $$y$$ **words**", "$x$ and $y$", "Price $5.00 and $6.00 each", "Before $$ after", "\\$literal\\$", "a $x\\$y$ b",
  "a $ x $ b","a $$$x$$$ b","a $x$2", "$x\ny$", "\x60$x$\x60 outside $y$", "[name](https://a.com/$x$) $f$",
  "~~~math\n$x$\n~~~\n\n# Title","    $x$\n\n## Tail", "before\n$$\n# x\n---\n$$\nafter", "$$\nx\n\n y\n$$\n\n- [ ] check",
  "$$\nx\n~~~\n$$\n~~~\n\n## Next","$$\nx\n> $$\n\n## Next","> $$\nno quote\n> $$\n\n**after**", "x\n===\n\n## Title\n\n---",
  "Before\n\nA|B\n-|-\n$x$|**a**\n\nAfter", "1. [ ] plan\n2. [x] done\n\n- [ ] open\n", "a\n\n$$x$$ text **strong** and $y$",
  "a\n\n  $$x$$  \n\nb","A\n\n$$\n$$\n\nB","x\n\n$$y$$ and $$z$$", "Top\n\n$$ a\nb\n$$\n\nBottom",
  "Top\n\n$$\nnot closed\n\n# Section\n\n- [x] Keep", "###Title\n\n### Title ###\n\n# 1\n\n# 2",
  "~~~md\n\n# Title\n\n- [x] Thing\n\n$$x$$\n\n~~~", "a\n\n> - [ ] cat\n> - [x] dog", "#Title\n\nTitle\n---",
  "a\n\n~~~\nvalue\n", "~~not a block~~\n\n> ## Header\n> **note**", "one $x$ two\n\n* * *\n\n# Last",
  "a\n\n> Quote\n>\n> ~~~go\n> fmt.Println(1)\n> ~~~\n\n## More"]) capture(s);
for (const q of ["","> ","> > ",">>","> > > > > "]) {
  for(const math of ["$$x+1$$","$$\nx+1\n$$", "$$\n  a+b\n  c+d\n$$", "$$\nx\n\n y\n$$","$$x$$ followed by $y$", "$$\n  x\n  $$  ", "$$\nopen"]) {
    capture("α🪐\n\n"+math.split("\n").map(line=>q+line).join("\n")+"\n\n## After\n\n- [ ] keep");
  }
}
// Rebuild the grammar at each partial edit. Match complete and incomplete
// delimiters, including the boundary between two otherwise valid blocks.
for(const input of [
  "---\ntitle: a $b$\n---\n\n# First\n\n~~~md\n$$\n~~~",
  "A $x$ and $y$ with $$P(t)$$, then $$Q(t)$$",
  "Before\n\n> $$\n> \\frac{a}{b}\n> $$\n\n## Next\n\n- [x] ok",
  "a\n\n$$\n\nfirst\n\nsecond\n\n$$\n\n---",
  "## Sky 🪐\n\n1. [ ] look\n2. [x] write\n\n* * *",
  "a\n\n\x60\x60\x60tex\n$x$ and $$y$$\n\x60\x60\x60\n\n## After",
  "---\nname: text\n...\n# Heading\n---\n\n$x$",
  "$$\na+b\n\n> $$\n> x\n> $$\n\n## title",
  "A\n\n$$x$$ words $y$\n\n$$x$$\n\n# Last",
  "> > $\n> > $$\n> > α\n> > $$\n\n## Test",
]) {
  const chars=Array.from(input);
  for(let n=1;n<=chars.length;n++) capture(chars.slice(0,n).join(""));
}
for(const text of [
  "a $x$ at $y$","Cost: $5 and $7", "a $x + y$ end", "x $ x $ y", "a $x\n y$ z",
  "# Title $x$", "Top\n\n$x$ **$y$** \x60$z$\x60", "a $$x$$ $$y$$", "Top\n\n- $$\n  x\n  $$",
  "$$$$", "a $$$x$$$ b", "$$a$$b$$c$$","$$a\nb\n$$", "a $x$2", "a $x\\$y$ b",
  "a\n\n> $$\n> x\n> > y\n> $$", "> $$\n> x\nplain\n> $$"," # A\n\n***\n\n_ _ _",
  "\x60not a task - [ ]\x60", "x\n\n- [ ]\n- [X] y", "### Heading ###\n\n> ## Quote",
  "---\n...\n\n# Y\n\n- [x] t\n", "a\n\n> y\n> ---\n\nend", "abc\n\n---\n\n---",
  "a\n\n| A | B |\n| :- | -: |\n| a\\|b | $c$ |", "~~not strike~~ and $x$\n\n# Next",
]) capture(text);
process.stdout.write(JSON.stringify(cases,null,2)+"\n");
