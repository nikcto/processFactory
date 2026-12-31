// Real production clients on one loopback origin. Serve static assets from disk;
// block API traffic during the swap, even across Chromium renderer changes.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { realpathSync } from 'node:fs';
import { resolve, sep } from 'node:path';

const { chromium, expect } = createRequire(import.meta.url)('playwright/test');
const origin = new URL(process.env.PF_E2E_BASE_URL ?? 'http://127.0.0.1:58000').origin;
assert(['localhost', '127.0.0.1', '[::1]'].includes(new URL(origin).hostname), 'Use an isolated loopback server');
const rust = realpathSync(fileURLToPath(new URL('../dist/', import.meta.url)));
const legacy = realpathSync(process.env.PF_LEGACY_DIST ?? fileURLToPath(new URL('../target/frontend-baseline/dist/', import.meta.url)));
let root = rust;
let offline = false;

async function snapshot(page) {
  return page.evaluate(async () => {
    const read = request => new Promise((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    const db = await read(indexedDB.open('process_factory_db'));
    const identity = await read(indexedDB.open('process-factory-offline-identity'));
    try {
      const tx = db.transaction(['projects', 'outbox']);
      const [projects, outbox, profile] = await Promise.all([
        read(tx.objectStore('projects').getAll()), read(tx.objectStore('outbox').getAll()),
        read(identity.transaction('identity').objectStore('identity').get('current')),
      ]);
      return { projects, outbox, profile, versions: [db.version, identity.version] };
    } finally { db.close(); identity.close(); }
  });
}

const browser = await chromium.launch();
try {
  const context = await browser.newContext({ baseURL: origin, serviceWorkers: 'block', viewport: { width: 1500, height: 940 } });
  await context.route('**/*', route => {
    const url = new URL(route.request().url());
    if (url.origin !== origin) return route.abort();
    if (url.pathname.startsWith('/api/')) return offline ? route.abort('internetdisconnected') : route.continue();
    try {
      const path = realpathSync(resolve(root, url.pathname === '/' ? 'index.html' : url.pathname.slice(1)));
      if (path.startsWith(root + sep)) return route.fulfill({ path, headers: { 'Cache-Control': 'no-store' } });
    } catch { /* Missing static file. */ }
    return route.fulfill({ status: 404 });
  });
  const page = await context.newPage();
  page.setDefaultTimeout(12_000);
  const button = name => page.getByRole('button', { name, exact: true });
  const selected = name => page.getByRole('tab', { name, selected: true, exact: true }).waitFor();
  async function switchClient(dir, sheet) {
    root = dir;
    const projectUrl = page.url();
    await page.goto('about:blank');
    await page.goto(projectUrl);
    assert.equal(await page.locator('script[src$="bootstrap.js"]').count(), dir === rust ? 1 : 0);
    if (dir === rust) await button('Офлайн · локальная копия').waitFor();
    await selected(sheet);
  }
  const name = 'pf' + randomUUID().replaceAll('-', '').slice(0, 14);
  await page.goto('/');
  await page.getByRole('tab', { name: 'Создать команду' }).click();
  for (const field of ['Код команды', 'Название команды', 'Логин команды']) await page.getByLabel(field).fill(name);
  await page.getByLabel('Пароль').fill(randomUUID());
  const auth = page.waitForResponse('**/api/teams');
  await page.locator('form').getByRole('button').click();
  const headers = { Authorization: 'Bearer ' + (await (await auth).json()).access_token, 'X-Requested-With': 'XMLHttpRequest' };
  await page.getByText('Синхронизировано', { exact: true }).waitFor();
  await button('Создать проект').click();
  await page.getByLabel('Название проекта').fill(name);
  const created = page.waitForResponse('**/api/projects');
  await button('Создать').click();
  const project = await (await created).json();
  assert(project.id);
  const path = '/api/projects/' + project.id;
  try {
    await button('Онлайн · синхронизировано').waitFor();
    offline = true;
    await context.setOffline(true);
    await button('+ Новый лист').click();
    await selected('Лист 2');
    const list = page.getByRole('complementary', { name: 'Каталог элементов' }).locator('details');
    if (await list.getAttribute('open') === null) await list.locator('summary').click();
    await list.getByRole('button', { name: 'Рабочее место 1', exact: true }).click();
    const closed = page.locator('details.map-problem-list:not([open]) > summary');
    if (await closed.count()) await closed.click();
    await button('Зафиксировать проблему').click();
    const form = page.getByRole('dialog', { name: 'Зафиксировать проблему' });
    await form.getByRole('combobox', { name: 'Вид потери (Muda)' }).selectOption('Ожидание');
    await form.getByRole('textbox', { name: 'Наблюдение' }).fill('Проверка отката');
    await form.getByRole('button', { name: 'Сохранить черновик' }).click();
    await expect.poll(async () => (await snapshot(page)).outbox.length).toBe(2);
    const before = await snapshot(page);
    const [record] = before.projects;
    const { team_id, id } = before.profile.profile;
    assert.deepEqual(before.versions, [1, 1]);
    assert.equal(record.ownerKey, 'user:' + team_id + ':' + id);
    assert.equal(record.id, project.id);
    assert.deepEqual(before.outbox.map(r => r.operation.kind).sort(), ['SAVE_LOSS', 'UPDATE_PROJECT']);
    console.log('Rust offline: 2 sheets, pending project and card');
    await switchClient(legacy, 'Лист 2');
    assert.deepEqual(await snapshot(page), before);
    await button('+ Новый лист').click();
    await selected('Лист 3');
    const after = await snapshot(page);
    const [edited] = after.projects;
    assert.deepEqual(edited.document.sheets.slice(0, 2), record.document.sheets);
    assert.deepEqual(edited.document.losses, record.document.losses);
    assert.deepEqual(edited.lossGenerations, record.lossGenerations);
    assert.deepEqual(after.profile, before.profile);
    const op = (state, kind) => state.outbox.find(r => r.operation.kind === kind).operation;
    assert.equal(after.outbox.length, 2);
    assert.deepEqual(op(after, 'SAVE_LOSS'), op(before, 'SAVE_LOSS'));
    assert.equal(op(after, 'UPDATE_PROJECT').expectedServerVersion, project.version);
    assert(op(after, 'UPDATE_PROJECT').localRevision > op(before, 'UPDATE_PROJECT').localRevision);
    console.log('Legacy offline: read Rust data, added sheet 3, preserved pending card');
    await switchClient(rust, 'Лист 3');
    assert.deepEqual(await snapshot(page), after);
    const writes = [];
    page.on('request', request => {
      if ([path, path + '/losses'].includes(new URL(request.url()).pathname) && request.method() !== 'GET') writes.push(request.method());
    });
    offline = false;
    await context.setOffline(false);
    await expect.poll(async () => (await snapshot(page)).outbox, { timeout: 20_000 }).toEqual([]);
    assert.deepEqual(writes, ['PUT', 'POST']);
    const remote = await (await context.request.get(path, { headers })).json();
    assert.deepEqual(remote.sheets.map(s => s.id), edited.document.sheets.map(s => s.id));
    assert.equal(remote.losses.length, 1);
    assert.equal(remote.losses[0].sheetId, remote.sheets[1].id);
    assert.equal(remote.losses[0].observation, 'Проверка отката');
    console.log('Rust restored: 3 sheets and 1 card on server; PUT → POST; outbox empty');
  } finally {
    await context.setOffline(false);
    await context.request.delete(path, { headers });
  }
} finally { await browser.close(); }
