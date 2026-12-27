// Regenerate from the exact published worker used by Obim. Normal builds
// and app launches need neither Node nor another checkout.
// node scripts/vendor-pdf-text.mjs /path/to/obim/node_modules/pdfjs-dist
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';

const root = process.argv[2];
const read = file => readFileSync(join(root, file));
const version = JSON.parse(read('package.json')).version;
const worker = read('build/pdf.worker.mjs');
if (version !== '6.3.289' || createHash('sha256').update(worker).digest('hex') !==
    'f2870db902eaff8397442c912b69459980ac91f6f4b5ed827167b12cf7057930') {
  throw Error('Review the text extraction hooks before updating PDF.js');
}

let source = worker.toString().split('class WorkerMessageHandler {')[0]
  .replaceAll('import.meta.url', '""')
  .replace(/const mod = await import\([^;]+\);/, 'throw new Error("No modules");');
function patch(before, after) {
  if (source.split(before).length !== 2) throw Error('Missing PDF.js hook ' + before);
  source = source.replace(before, () => after);
}

// Track the source glyph for every UTF-16 unit. Never change PDF.js's
// text aggregation, empty items, normalization, marked content or ordering.
patch('textContentItem.initialized = true;',
      'textContentItem.boxes = []; textContentItem.initialized = true;');
patch('const textChunk = ensureTextContentItem();',
      'const textChunk = ensureTextContentItem(); const beforeGlyph = getCurrentTextTransform();');
patch('textChunk.str.push(glyphUnicode);',
      'textChunk.str.push(glyphUnicode); obimGlyph(textChunk, beforeGlyph, getCurrentTextTransform(), font, normalizeUnicode(glyphUnicode).length);');
for (const name of ['textChunk', 'textContentItem']) {
  const whitespace = name + '.str.push(" ");';
  patch(whitespace, whitespace + ' ' + name + '.boxes.push(null);');
}
patch('function bidi(str, startLevel = -1, vertical = false)',
      'function bidi(str, startLevel = -1, vertical = false, boxes)');
for (const end of ['i', 'levels.length']) {
  const flip = 'reverseValues(chars, start, ' + end + ');';
  patch(flip, flip + ' if (boxes) reverseValues(boxes, start, ' + end + ');');
}
patch('chars[i] = "";', 'chars[i] = ""; if (boxes) boxes[i] = false;');
patch('bidi(text, -1, textChunk.vertical);', 'bidi(text, -1, textChunk.vertical, textChunk.boxes);');
patch('str: bidiResult.str,', 'str: bidiResult.str, boxes: textChunk.boxes.filter(box => box !== false),');
if (/\bimport\s*\(|\bexport\s*\{|\beval\s*\(|new Function\(/.test(source)) {
  throw Error('Unexpected script or module execution');
}

// Only exact packaged names can resolve. No filesystem or remote lookup.
const assets = {};
const licenses = ['PDF.js ' + version + ' (Mozilla Foundation, Apache-2.0, see LICENSE-APACHE).'];
for (const dir of ['cmaps', 'standard_fonts']) {
  for (const file of readdirSync(join(root, dir)).sort()) {
    const data = read(join(dir, file));
    if (file.startsWith('LICENSE')) {
      licenses.push(dir + '/' + file + '\n' + data.toString().replace(/[ \t]+$/gm, '').trimEnd());
    } else if (/\.(bcmap|pfb|ttf)$/.test(file)) {
      assets[file] = data.toString('base64');
    }
  }
}
source += '\nconst obimAssets = ' + JSON.stringify(assets) + ';\n';
writeFileSync(new URL('../src/standalone/pdf/text/pdfjs.gz', import.meta.url), gzipSync(source, {level:9}));
writeFileSync(new URL('../licenses/pdf-text.txt', import.meta.url), licenses.join('\n\n') + '\n');
