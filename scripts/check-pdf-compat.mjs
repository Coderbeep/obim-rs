// Optional cross-project test. The Rust test feeds a small PDF through
// stdin. Edit only a disposable copy using Obim's real TypeScript service.
// No Vite port, desktop, clipboard, workspace mutation or checked-in output.
import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [repo, id, pageNumber, expectedCount] = process.argv.slice(2);
const root = resolve(repo);
const require = createRequire(join(root,'package.json'));
const { createServer } = await import(pathToFileURL(require.resolve('vite')));
const { getDocument } = await import(pathToFileURL(require.resolve('pdfjs-dist/legacy/build/pdf.mjs')));
const dir = await mkdtemp(join(tmpdir(), 'obim-reader-compat-'));
const name = 'Example.pdf';
let server;
try {
  const view = readFileSync(0);
  await writeFile(join(dir,name),view);
  server = await createServer({
    root, configFile:false, envFile:false, logLevel:'silent', appType:'custom',
    cacheDir:join(dir,'.vite'), server:{ middlewareMode:true, watch:null, hmr:false, ws:false },
    resolve:{ alias:{ '@shared':join(root,'src/shared') } },
    optimizeDeps:{noDiscovery:true,include:[]}
  });
  const { readPdfAnnotations,savePdfAnnotation } =
    await server.ssrLoadModule('/src/main/pdf-annotations.ts');
  const get = async (color, comment) => {
    const current = await readPdfAnnotations(dir,name);
    assert.ok(current.success,current.error);
    assert.equal(current.annotations.length,Number(expectedCount));
    const hits=current.annotations.filter(mark=>mark.annotationId===id && mark.page===Number(pageNumber));
    assert.equal(hits.length,1,JSON.stringify(current.annotations));
    assert.equal(hits[0].color,color);
    assert.equal(hits[0].contents,comment);
    const task = getDocument({data:current.content.slice(), verbosity:0, useSystemFonts:true});
    try {
      const pdf = await task.promise;
      const page = await pdf.getPage(Number(pageNumber));
      const annotations = (await page.getAnnotations()).filter(h=>h.id===id && h.subtype==='Highlight');
      assert.equal(annotations.length,1);
      const mark=annotations[0];
      assert.equal(mark.contentsObj.str,comment);
      assert.ok(mark.hasAppearance);
      assert.ok(mark.quadPoints && mark.quadPoints.length===hits[0].quadPoints.length);
    } finally { await task.destroy(); }
    return current;
  };
  const input = await get('purple','Native → Obim 🟣');
  const result = await savePdfAnnotation(dir,{
    path:name,expectedVersion:input.version,page:Number(pageNumber),
    annotationId:id,color:'green',contents:'Obim → Native 🍃'
  });
  assert.ok(result.success,result.error);
  assert.equal(result.annotationId,id);
  const output = await get('green','Obim → Native 🍃');
  process.stdout.write(output.content);
} finally {
  await server?.close();
  await rm(dir,{recursive:true,force:true});
}
