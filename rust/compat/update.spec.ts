import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { chooseObject, guest, importProject, revision, waitRevision } from './helpers';

// Serve two releases on a private origin, with distinct precache names and
// HTML markers. No interception of worker requests or simulated update events.
async function releases() {
  const root = fileURLToPath(new URL('../dist/', import.meta.url));
  let version = 1;
  const types: Record<string, string> = {
    '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css',
    '.wasm': 'application/wasm', '.woff2': 'font/woff2', '.svg': 'image/svg+xml',
    '.webmanifest': 'application/manifest+json',
  };
  const server = createServer(async (req, res) => {
    try {
      const path = new URL(req.url ?? '/', 'http://localhost').pathname;
      const file = resolve(root, decodeURIComponent(path.slice(1)) || 'index.html');
      if (!file.startsWith(resolve(root) + sep)) return res.writeHead(403).end();
      const content = await readFile(file);
      const body = path === '/sw.js'
        ? content.toString().replace('"pf-rust-', '"pf-rust-release-' + version + '-')
        : file.endsWith('index.html')
          ? content.toString().replace('<html ', '<html data-release="' + version + '" ')
          : content;
      res.writeHead(200, { 'Content-Type': types[extname(file)] ?? 'application/octet-stream', 'Cache-Control': 'no-store' }).end(body);
    } catch { res.writeHead(404).end(); }
  });
  await new Promise<void>((ok, fail) => server.once('error', fail).listen(0, '127.0.0.1', ok));
  const address = server.address();
  if (!address || typeof address === 'string') throw new Error('No local test port');
  return {
    baseURL: 'http://127.0.0.1:' + address.port,
    publish() { version++; },
    close() { return new Promise<void>((ok, fail) => server.close(err => err ? fail(err) : ok())); },
  };
}

const update = (page: Page) => page.locator('.pwa-update').getByRole('button', { name: 'Обновить', exact: true });
async function reloadWithUpdate(page: Page) {
  await Promise.all([page.waitForEvent('domcontentloaded'), update(page).click()]);
  await expect(page.locator('html')).toHaveAttribute('data-release', '2');
  await expect(page.locator('.editor-layout')).toBeVisible();
  await expect(page.locator('.pwa-update')).toBeHidden();
}

test('Reconnect discovers a release and the other tab can reload only after saving its draft', async ({ browser }) => {
  const server = await releases();
  const context = await browser.newContext({ baseURL: server.baseURL, serviceWorkers: 'allow' });
  try {
    const first = await context.newPage();
    await guest(first);
    await importProject(first);
    await expect.poll(() => first.evaluate(() => !!navigator.serviceWorker.controller)).toBe(true);
    await expect(first.locator('.pwa-update')).toBeHidden();
    const other = await context.newPage();
    await other.goto(first.url());
    await chooseObject(other, 'Склад');
    const stock = other.getByLabel('Доступно комплектов на начало смены', { exact: true });
    await expect(stock).toHaveValue('4');
    const before = await revision(other);
    await stock.fill('1,5');
    await stock.blur();
    await expect(stock).toHaveAttribute('aria-invalid', 'true');

    await context.setOffline(true);
    await expect.poll(() => first.evaluate(() => navigator.onLine)).toBe(false);
    // Chromium may independently check after a navigation. Observe the app's
    // own reconnect check as well, without replacing the native network call.
    for (const page of [first, other]) {
      await page.evaluate(() => {
        const nativeUpdate = ServiceWorkerRegistration.prototype.update;
        ServiceWorkerRegistration.prototype.update = function () {
          document.documentElement.dataset.updateRequested = 'yes';
          return nativeUpdate.call(this);
        };
      });
    }
    server.publish();
    await context.setOffline(false);
    await expect.poll(async () => (await Promise.all([first, other].map(page =>
      page.locator('html').getAttribute('data-update-requested')))).includes('yes')).toBe(true);
    await expect(update(first)).toBeEnabled();
    await expect(update(other)).toBeDisabled();
    await reloadWithUpdate(first);
    await expect(other.locator('html')).toHaveAttribute('data-release', '1');
    await expect(stock).toHaveValue('1,5');
    await expect(update(other)).toBeDisabled();

    await stock.fill('7');
    await stock.press('Enter');
    await waitRevision(other, before + 1);
    await expect(update(other)).toBeEnabled();
    await context.setOffline(true);
    await reloadWithUpdate(other);
    await chooseObject(other, 'Склад');
    await expect(stock).toHaveValue('7');
  } finally {
    await context.close();
    await server.close();
  }
});
