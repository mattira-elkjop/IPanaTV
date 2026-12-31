/* The browsers that the tests run in: the one that comes with Playwright, and Chromium 69 as in TVs of 2020. */
'use strict';
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');

async function modern() {
  const { chromium } = require('playwright');
  const browser = await chromium.launch(process.env.CHANNEL ? { channel: process.env.CHANNEL } : {});
  return {
    name: 'Chromium ' + browser.version(),
    page: async () => {
      const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
      // TELL=1 shows what goes wrong inside the page.
      if (process.env.TELL) { page.on('pageerror', (e) => console.log('page: ' + e.stack)); page.on('console', (m) => console.log('page: ' + m.text())); }
      return { go: (url) => page.goto(url, { waitUntil: 'commit' }), run: (code) => page.evaluate(code), shot: (to) => page.screenshot({ path: to }), close: () => page.close() };
    },
    end: () => browser.close()
  };
}

async function old(exe) {
  const port = 9300 + process.pid % 600;
  const home = fs.mkdtempSync(path.join(require('os').tmpdir(), 'old-chrome-'));
  const child = spawn(exe, ['--headless', '--no-sandbox', '--disable-gpu', '--hide-scrollbars', '--remote-debugging-port=' + port, '--user-data-dir=' + home, 'about:blank'], { stdio: 'ignore' });
  let version;
  for (let i = 0; i < 100 && !version; i++) {
    await new Promise((done) => setTimeout(done, 100));
    version = await fetch('http://127.0.0.1:' + port + '/json/version').then((r) => r.json()).catch(() => null);
  }
  if (!version) throw new Error('The old browser did not start');
  return {
    name: version.Browser,
    page: async () => {
      const target = await fetch('http://127.0.0.1:' + port + '/json/new?about:blank').then((r) => r.json());
      const socket = new WebSocket(target.webSocketDebuggerUrl);
      await new Promise((done, bad) => { socket.onopen = done; socket.onerror = bad; });
      let id = 0;
      const open = {};
      socket.onmessage = (m) => { const d = JSON.parse(m.data); if (open[d.id]) { open[d.id](d); delete open[d.id]; } };
      const send = (method, params) => new Promise((done) => { open[++id] = done; socket.send(JSON.stringify({ id, method, params: params || {} })); });
      await send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
      const run = async (code) => {
        const r = await send('Runtime.evaluate', { expression: code, awaitPromise: true, returnByValue: true });
        const e = r.error || r.result.exceptionDetails;
        if (e) throw new Error(e.message || e.exception && e.exception.description || e.text);
        return r.result.result.value;
      };
      return {
        run,
        // Until the new page is there: what is asked before that would be asked of the one before it.
        go: async (url) => {
          await run('window.before = true; 0').catch(() => 0);
          await send('Page.navigate', { url });
          while (!await run('!window.before && document.readyState === "complete"').catch(() => false)) await new Promise((done) => setTimeout(done, 50));
        },
        shot: async (to) => fs.writeFileSync(to, Buffer.from((await send('Page.captureScreenshot', {})).result.data, 'base64')),
        close: async () => { socket.close(); await fetch('http://127.0.0.1:' + port + '/json/close/' + target.id); }
      };
    },
    end: async () => { child.kill(); await new Promise((done) => child.on('exit', done)); fs.rmSync(home, { recursive: true, force: true }); }
  };
}

module.exports = { modern, old };
