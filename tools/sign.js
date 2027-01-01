/* Signs the package for Windows with the project's permanent key. The app installs no update without it:
 *   KEY=<the PKCS12 file in base64> KEY_PASSWORD=… node tools/sign.js <version> <package> <file to make>
 * `src/update.rs` reads it. */
'use strict';
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');
const [version, from, to] = process.argv.slice(2);
if (!process.env.KEY) throw new Error('There is no key, and without a signature the app would not install this version');
const pem = require('child_process').execFileSync('openssl', ['pkcs12', '-nocerts', '-nodes', '-passin', 'env:KEY_PASSWORD'], { input: Buffer.from(process.env.KEY, 'base64'), stdio: ['pipe', 'pipe', 'inherit'] });
const said = Buffer.from('IPanaTV for Windows ' + version + ' ' + crypto.createHash('sha256').update(fs.readFileSync(from)).digest('hex') + '\n');
const made = crypto.sign('sha256', said, crypto.createPrivateKey(pem));
const known = crypto.createPublicKey({ key: fs.readFileSync(path.join(__dirname, '../src/project.der')), format: 'der', type: 'spki' });
if (!crypto.verify('sha256', said, known, made)) throw new Error('This is not the key that the app knows');
fs.writeFileSync(to, Buffer.concat([Buffer.from(made.toString('hex') + '\n'), said]));
console.log(to + ' signs ' + said.toString().trim());
