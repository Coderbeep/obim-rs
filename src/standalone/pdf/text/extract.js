// Called from the pinned PDF.js evaluator immediately after glyph advance.
// The text matrix is already in PDF user space, including form transforms.
function obimGlyph(chunk, start, end, font, length) {
  const axis = font.vertical ? 0 : 2;
  const top = font.ascent > 0 && font.ascent < 2 ? font.ascent : 0.8;
  const bottom = font.descent < 0 && font.descent > -1 ? font.descent : -0.2;
  const p = (t, h) => [t[4] + t[axis] * h, t[5] + t[axis+1] * h];
  const quad = [...p(start, top), ...p(end, top), ...p(start, bottom), ...p(end, bottom)];
  for (let i=0; i<length; i++) chunk.boxes.push(quad);
}

// Never load annotations, actions, JavaScript from the file or PDF.js's
// browser worker. Only run the text operation on the requested page. The
// document stays open for later pages in the same session.
// PDFDocument retains every page promise in a private map with no cleanup
// hook. Drop and reparse the document after a bounded number of distinct page
// requests, keeping the VM and snapshot while bounding parsed page growth.
globalThis.obimDocumentOpens = 0;
const obimDocumentPageLimit = 64;
let obimDocument = null;
let obimDocumentPages = null;

async function readObimPage(index) {
  const handler = {
    send() {},
    async sendWithPromise(name, request) {
      if (name === 'FetchBinaryData' && Object.hasOwn(obimAssets, request.filename)) {
        return Uint8Array.fromBase64(obimAssets[request.filename]);
      }
      throw new Error('No external resources');
    }
  };
  if (!obimDocument) {
    const doc = new LocalPdfManager({
      source: obimInput, docId: 'obim', handler, enableXfa: false,
      evaluatorOptions: {
        ignoreErrors: true, useWasm: false, cMapPacked: true, useWorkerFetch: false,
        useSystemFonts: false, disableFontFace: true, isEvalSupported: false,
        isOffscreenCanvasSupported: false, maxImageSize: 0,
      }
    });
    await doc.initDocument(false);
    obimDocument = doc;
    obimDocumentPages = new Set();
    globalThis.obimDocumentOpens++;
  }
  const document = obimDocument;
  try {
    const page = await document.getPage(index);
    const items = [];
    let units = 0;
    let invalid = false;
    const sink = {
      desiredSize: 100, ready: Promise.resolve(),
      enqueue(chunk) {
        for (const item of chunk.items) {
          if (typeof item.str !== 'string') continue;
          units += item.str.length;
          if (units > 150000 || items.length >= 50000) {
            invalid = true;
            throw new Error('PDF text limit');
          }
          // Keep empty items and synthetic whitespace in the coordinate space.
          const boxes = item.boxes || [];
          if (boxes.length && boxes.length !== item.str.length) invalid = true;
          const glyphs = [];
          for (let i=0; i<boxes.length;) {
            let end = i+1;
            while (end < boxes.length && boxes[end] === boxes[i]) end++;
            if (boxes[i]) glyphs.push([i, end, boxes[i]]);
            i=end;
          }
          items.push([item.str, glyphs, !!item.hasEOL]);
        }
      },
    };
    await page.extractTextContent({handler, task: new WorkerTask('Passage'), sink,
      includeMarkedContent:true, disableNormalization:false});
    if (invalid) throw new Error('Invalid text coordinates');
    return items;
  } finally {
    if (document === obimDocument && obimDocumentPages) {
      obimDocumentPages.add(index);
      if (obimDocumentPages.size >= obimDocumentPageLimit) {
        obimDocument = null;
        obimDocumentPages = null;
      }
    }
  }
}

globalThis.obimCall = function(index) {
  globalThis.obimResult = null;
  globalThis.obimError = null;
  readObimPage(index).then(
    items => { globalThis.obimResult = JSON.stringify(items); },
    error => { globalThis.obimError = String(error && error.message || error); }
  );
};
