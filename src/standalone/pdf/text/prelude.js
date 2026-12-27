// JavaScriptCore has no DOM, host IO or network APIs.
globalThis.console = { warn(){}, error(){}, log(){} };
globalThis.TextDecoder = class {
  constructor(encoding = 'utf-8') { this.encoding = encoding; }
  decode(bytes) {
    if (!bytes) return "";
    const data = new Uint8Array(bytes.buffer || bytes, bytes.byteOffset || 0, bytes.byteLength);
    let s = "";
    if (/^utf-16/i.test(this.encoding)) {
      const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
      for (let i=0; i+1<data.length; i+=2) s+=String.fromCharCode(view.getUint16(i, this.encoding==="utf-16le"));
    } else {
      for(let i=0;i<data.length;i+=4096) s+=String.fromCharCode(...data.subarray(i,i+4096));
      try { s=decodeURIComponent(escape(s)); } catch {}
    }
    return s.replace(/^\uFEFF/,'');
  }
};
globalThis.TextEncoder = class {
  encode(s) {return Uint8Array.from(unescape(encodeURIComponent(s)), c=>c.charCodeAt(0));}
};
// Decode the checked, bundled font and CMap data on older JavaScriptCore.
Uint8Array.fromBase64 ??= function(input) {
  const values = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const data = input.replace(/=+$/, "");
  const bytes = new Uint8Array(Math.floor(data.length * 6 / 8));
  let word = 0, bits = 0, i = 0;
  for (const c of data) {
    const value = values.indexOf(c);
    if (value < 0) throw new Error("Invalid font or CMap");
    word = (word << 6) | value;
    bits += 6;
    if (bits >= 8) bytes[i++] = word >>> (bits -= 8);
  }
  return bytes;
};
globalThis.performance = {now: Date.now};
globalThis.setTimeout = (f) => Promise.resolve().then(f);
globalThis.clearTimeout = () => {};
for(const proto of [Map.prototype, WeakMap.prototype]){
  proto.getOrInsertComputed ??= function(key, create){
    if (!this.has(key)) this.set(key, create(key));
    return this.get(key);
  };
  proto.getOrInsert ??= function(key, value){
    if (!this.has(key)) this.set(key, value);
    return this.get(key);
  };
}
