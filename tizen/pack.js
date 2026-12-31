/* Makes the file with which the app updates itself, from the built one, and signs it:
 *   KEY=<the PKCS12 file in base64> KEY_PASSWORD=… node pack.js <folder of the app> <file to make>
 * `app/starter.js` reads it. */
'use strict';
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');
// The least NUMBER of `starter.js` that can start this version. A TV with an older one is told to use the phone.
const NEEDS = 1;

function pack(version, run, files, key, needs) {
  const names = Object.keys(files);
  const head = JSON.stringify({ app: 'IPanaTV for Samsung TVs', version, needs: needs || NEEDS, run, files: names.map((name) => ({ name, size: files[name].length })) });
  const all = Buffer.concat([Buffer.from(head + '\n'), ...names.map((name) => files[name])]);
  return Buffer.concat([Buffer.from(crypto.sign('sha256', all, key).toString('base64') + '\n'), all]);
}
// The version of a built app, what it runs in which order, and its files.
function read(folder) {
  const page = fs.readFileSync(path.join(folder, 'index.html'), 'utf8'), of = (name) => page.match(new RegExp('data-' + name + '="(.*?)"'))[1];
  const run = of('run').split(' '), files = {};
  for (const name of [...run, 'core.wasm', 'licences.txt']) files[name] = fs.readFileSync(path.join(folder, name));
  return { version: of('version'), run, files };
}
module.exports = { pack, read, NEEDS };

if (require.main === module) {
  const [folder, to] = process.argv.slice(2);
  const pem = require('child_process').execFileSync('openssl', ['pkcs12', '-nocerts', '-nodes', '-passin', 'env:KEY_PASSWORD'], { input: Buffer.from(process.env.KEY, 'base64'), stdio: ['pipe', 'pipe', 'inherit'] });
  const key = crypto.createPrivateKey(pem), { version, run, files } = read(folder), made = pack(version, run, files, key);
  // Another key than the one in the starter would make a file that no TV takes.
  const known = crypto.createPublicKey({ key: Buffer.from(fs.readFileSync(path.join(folder, 'starter.js'), 'utf8').match(/KEY = '(.*?)'/)[1], 'base64'), format: 'der', type: 'spki' });
  const end = made.indexOf(10);
  if (!crypto.verify('sha256', made.subarray(end + 1), known, Buffer.from(made.subarray(0, end).toString(), 'base64'))) throw new Error('This is not the key that app/starter.js knows');
  fs.writeFileSync(to, made);
  console.log(to + '  ' + made.length + '  needs ' + NEEDS);
}
