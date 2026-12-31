import { randomUUID } from 'node:crypto';
import { expect, test, type Page } from '@playwright/test';
import { createTeam, importProject, metrics, projectFixture, projectId } from './helpers';

test.use({ trace: 'off' });

async function openAcceptance(page: Page) {
  await metrics(page);
  if (await page.locator('details.mx-checks:not([open])').count()) {
    await page.locator('details.mx-checks > summary').click();
  }
  await page.getByRole('button', { name: 'Запустить прогон приёмки', exact: true }).click();
  return page.getByRole('dialog', { name: 'Проверка расчёта и история' });
}

test('checker can audit the current sheet after 100 newer runs on another sheet', async ({ page, browser, request }) => {
  const session = await createTeam(page);
  const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
  const name = 'Проверка старого прогона';
  await importProject(page, projectFixture({ name }));
  const path = '/api/projects/' + projectId(page);
  const context = await browser.newContext({ serviceWorkers: 'block' });
  try {
    const leader = await openAcceptance(page);
    await leader.getByRole('button', { name: 'Сохранить прогон и проверить на сервере' }).click();
    await expect(leader.locator('.mx-server-result')).toBeVisible();
    const { items: [run] } = await (await request.get(path + '/runs', { headers })).json();
    const invite = await request.post('/api/teams/' + session.user.team_id + '/invites', { headers, data: { role: 'checker' } });
    expect(invite.status()).toBe(201);
    const checker = await context.newPage();
    await checker.goto(new URL('/', page.url()).href);
    await checker.getByRole('tab', { name: 'По приглашению' }).click();
    await checker.getByLabel('Код приглашения', { exact: true }).fill((await invite.json()).invite_code);
    await checker.getByLabel('Логин команды', { exact: true }).fill('checker_' + Date.now().toString(36));
    await checker.getByLabel('Пароль', { exact: true }).fill('Ck9-' + randomUUID());
    await checker.getByRole('button', { name: 'Присоединиться', exact: true }).click();
    await checker.getByRole('button', { name, exact: true }).click();
    await expect(checker.locator('.editor-layout')).toBeVisible();

    // Only the unfiltered page is synthetic. Both filtered reads and the audit use the server.
    const newer = Array.from({ length: 100 }, () => ({ ...run, id: randomUUID(), sheet_key: 'another-sheet' }));
    await checker.route(url => url.pathname === path + '/runs' && !url.searchParams.has('sheet_key'), route =>
      route.request().method() === 'GET'
        ? route.fulfill({ json: { items: newer, total: 101, limit: 100, offset: 0 } })
        : route.continue());
    const filtered = (resource: string, limit: number) => checker.waitForRequest(req => {
      const url = new URL(req.url());
      return url.pathname === path + resource && url.searchParams.get('sheet_key') === run.sheet_key
        && url.searchParams.get('limit') === String(limit);
    });
    const historyRequest = filtered('/acceptance-checks', 10);
    const dialog = await openAcceptance(checker);
    await historyRequest;
    const history = dialog.getByRole('region', { name: 'История приёмки' });
    await expect(history.locator('summary')).toHaveCount(1);
    await history.locator('summary').click();
    await expect(history).toContainText(run.id);
    await expect(dialog.getByRole('button', { name: /^another-sheet ·/ })).toHaveCount(100);
    const latest = filtered('/runs', 1);
    const audit = checker.waitForRequest(req => new URL(req.url()).pathname === path + '/acceptance-check' && req.method() === 'POST');
    await dialog.getByRole('button', { name: 'Проверить последний сохранённый прогон' }).click();
    await latest;
    expect((await audit).postDataJSON()).toEqual({ run_id: run.id, sheet_key: run.sheet_key });
    await expect(dialog.locator('.mx-server-result')).toContainText(run.id);
    await expect(history.locator('summary')).toHaveCount(2);
  } finally {
    await context.close();
    await request.delete(path, { headers });
  }
});
