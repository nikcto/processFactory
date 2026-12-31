import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { realpathSync } from 'node:fs';
import { readFile, realpath } from 'node:fs/promises';
import { extname, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium, expect } = createRequire(import.meta.url)('playwright/test');
const rust = realpathSync(fileURLToPath(new URL('../dist/', import.meta.url)));
let root = realpathSync(process.env.PF_LEGACY_DIST ?? fileURLToPath(new URL('../target/frontend-baseline/dist/', import.meta.url)));
const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css',
  '.svg': 'image/svg+xml', '.wasm': 'application/wasm', '.webmanifest': 'application/manifest+json' };
const server = createServer(async (req, res) => {
  const base = root;
  const { pathname } = new URL(req.url, 'http://127.0.0.1');
  if (pathname.startsWith('/api/')) return res.writeHead(503).end();
  try {
    const file = await realpath(resolve(base, pathname === '/' ? 'index.html' : pathname.slice(1)));
    if (!file.startsWith(base + sep)) return res.writeHead(404).end();
    const data = await readFile(file);
    res.writeHead(200, { 'Content-Type': types[extname(file)] ?? 'application/octet-stream', 'Cache-Control': 'no-store' }).end(data);
  } catch { res.writeHead(404).end(); }
});

function project(page) {
  return page.evaluate(async () => {
    const read = request => new Promise((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    const db = await read(indexedDB.open('process_factory_db'));
    try {
      const id = new URLSearchParams(location.hash.slice(1)).get('project');
      return await read(db.transaction('projects').objectStore('projects').get(['guest', id]));
    } finally { db.close(); }
  });
}
const button = (page, name) => page.getByRole('button', { name, exact: true });
async function addSheet(page, n) {
  await button(page, '+ Новый лист').click();
  await page.getByRole('tab', { name: 'Лист ' + n, selected: true }).waitFor();
  await expect.poll(async () => (await project(page))?.document.sheets.length).toBe(n);
}

const browser = await chromium.launch();
try {
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
  const context = await browser.newContext({ serviceWorkers: 'allow', viewport: { width: 1500, height: 940 } });
  context.setDefaultTimeout(12000);
  const old = await context.newPage();
  await old.goto('http://127.0.0.1:' + server.address().port + '/');
  await old.waitForFunction(async () => (await caches.keys()).some(k => k.startsWith('workbox-precache')));
  await old.evaluate(async () => { await navigator.serviceWorker.ready; });
  assert((await old.reload()).fromServiceWorker());
  await button(old, 'Демо-режим без сервера (Гость)').click();
  await button(old, 'Создать проект').click();
  await old.getByLabel('Название проекта', { exact: true }).fill('Переход PWA');
  await button(old, 'Создать').click();
  await addSheet(old, 2);
  const before = await project(old);
  const url = old.url();
  assert.equal(before.document.name, 'Переход PWA');
  console.log('Workbox controls React; guest project saved.');
  root = rust;
  const next = context.waitForEvent('serviceworker');
  await old.evaluate(async () => { await (await navigator.serviceWorker.ready).update(); });
  const worker = await next;
  await old.waitForFunction(async () => (await navigator.serviceWorker.ready).waiting?.state === 'installed');
  console.log('Rust worker installed; closing all React tabs.');
  await old.close();
  assert.equal(context.pages().length, 0);
  await expect.poll(() => worker.evaluate(() => self.serviceWorker.state)).toBe('activated');
  server.close();
  server.closeAllConnections();
  const page = await context.newPage();
  await context.setOffline(true);
  const shell = await page.goto(url);
  assert(shell.fromServiceWorker());
  assert.match(await shell.text(), /bootstrap.js/);
  // Chromium can report navigator.onLine on loopback even with the server down.
  assert(await page.evaluate(() => fetch('/api/health').then(() => false, () => true)));
  await page.getByRole('tab', { name: 'Лист 2', selected: true }).waitFor();
  assert.deepEqual(await project(page), before);
  console.log('Offline Rust launch; guest record unchanged.');
  await addSheet(page, 3);
  const after = await project(page);
  assert.deepEqual(after.document.sheets.slice(0, 2), before.document.sheets);
  assert((await page.reload()).fromServiceWorker());
  await page.getByRole('tab', { name: 'Лист 3', selected: true }).waitFor();
  assert.deepEqual(await project(page), after);
  console.log('Offline Rust edit and reload: 3 sheets preserved.');
} finally {
  if (server.listening) {
    server.close();
    server.closeAllConnections();
  }
  await browser.close();
}
