/* Makes the copying and filling of memory fast in a core for old engines: node copies.js TOOLS CORE.wasm
   `wasm-opt --llvm-memory-copy-fill-lowering` puts functions in place of what those engines lack, which go byte
   by byte. These take eight bytes at a time. */
'use strict';
const fs = require('fs');
const path = require('path');
(async () => {
  const [tools, file] = process.argv.slice(2);
  const binaryen = (await import(path.resolve(tools, 'node_modules/binaryen/index.js'))).default;
  const m = binaryen.readBinary(new Uint8Array(fs.readFileSync(file)));
  const { i32, i64, none } = binaryen.Type;
  const get = (n) => m.local.get(n, i32), num = (n) => m.i32.const(n);
  const DST = 0, SRC = 1, SIZE = 2, AT = 3;
  const add = (n, by) => m.local.set(n, m.i32.add(get(n), num(by)));
  // Loops for as long as there are at least `size` bytes left, and takes those off.
  const each = (name, size, work) => m.loop(name, m.if(m.i32.ge_u(get(SIZE), num(size)), m.block(null, [...work, add(SIZE, -size), m.br(name)])));
  const move = (size, at) => size === 8 ? m.i64.store(at, 1, get(DST), m.i64.load(at, 1, get(SRC))) : m.i32.store8(at, 1, get(DST), m.i32.load8_u(at, 1, get(SRC)));
  const front = (size, times) => each('f' + size * times, size * times, [...Array(times).keys()].map((n) => move(size, n * size)).concat(add(DST, size * times), add(SRC, size * times)));
  // From the end: both places move back first.
  const back = (size) => each('b' + size, size, [add(DST, -size), add(SRC, -size), move(size, 0)]);
  const copy = m.if(
    // Whether the target begins inside of what is copied.
    m.i32.lt_u(m.i32.sub(get(DST), get(SRC)), get(SIZE)),
    m.block(null, [m.local.set(DST, m.i32.add(get(DST), get(SIZE))), m.local.set(SRC, m.i32.add(get(SRC), get(SIZE))), back(8), back(1)]),
    // Each piece of 32 bytes is read and written in eights, so the source may begin inside of the target.
    m.block(null, [front(8, 4), front(8, 1), front(1, 1)]));
  const all = m.i64.mul(m.i64.extend_u(m.i32.and(get(SRC), num(255))), m.i64.const(0x0101010101010101n));
  const put = (size) => size === 8 ? m.i64.store(0, 1, get(DST), m.local.get(AT, i64)) : m.i32.store8(0, 1, get(DST), get(SRC));
  const fill = m.block(null, [m.local.set(AT, all), ...[8, 1].map((size) => each('s' + size, size, [put(size), add(DST, size)]))]);
  // The tool gives them no name, but their parameters have one.
  const three = binaryen.createType([i32, i32, i32]), found = {};
  for (let n = 0; n < m.getNumFunctions(); n++) {
    const f = m.getFunctionByIndex(n);
    if (binaryen.getFunctionInfo(f).params !== three) continue;
    const names = [0, 1, 2].map((l) => binaryen.Function.hasLocalName(f, l) && binaryen.Function.getLocalName(f, l)).join(' ');
    (found[names] = found[names] || []).push(binaryen.getFunctionInfo(f).name);
  }
  for (const [params, body, vars] of [['dst src size', copy, []], ['dst val size', fill, [i64]]]) {
    if (!found[params] || found[params].length !== 1) throw new Error('What copies memory was not found: ' + params);
    const name = found[params][0];
    m.removeFunction(name);
    m.addFunction(name, three, none, vars, body);
  }
  if (!m.validate()) throw new Error('The core is not valid');
  binaryen.setDebugInfo(true);
  fs.writeFileSync(file, m.emitBinary());
})().catch((e) => { console.error(e); process.exit(1); });
