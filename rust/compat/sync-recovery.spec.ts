import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { chooseObject, createTeam, importProject, nativeOwnerSnapshot, ownerForSession, projectId } from './helpers';

test.use({ trace: 'off', serviceWorkers: 'allow' });

async function workspace(page: Page, request: APIRequestContext) {
  const session = await createTeam(page);
  const owner = await ownerForSession(session);
  const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
  await importProject(page);
  const id = projectId(page);
  const path = '/api/projects/' + id;
  await expect(page.getByRole('button', { name: 'Онлайн · синхронизировано' })).toBeVisible();
  const remote = async () => {
    const response = await request.get(path, { headers });
    expect(response.status()).toBe(200);
    return response.json();
  };
  return {
    id, path, remote, login: session.user.login,
    local: () => nativeOwnerSnapshot(page, owner),
    cleanup: () => request.delete(path, { headers }),
  };
}

test('@live outbox: replay a committed loss after losing the POST response without a duplicate', async ({ page, request }) => {
  const { id, path, remote, local, cleanup } = await workspace(page, request);
  const losses = path + '/losses';
  const observation = 'Ожидание выдачи инструмента';
  try {
    expect((await remote()).losses).toEqual([]);
    await chooseObject(page, 'Рабочее место 1');
    const closed = page.locator('details.map-problem-list:not([open]) > summary');
    if (await closed.count()) await closed.click();
    await page.getByRole('button', { name: 'Зафиксировать проблему', exact: true }).click();
    const form = page.getByRole('dialog', { name: 'Зафиксировать проблему' });
    await form.getByRole('combobox', { name: 'Вид потери (Muda)' }).selectOption('Ожидание');
    await form.getByRole('textbox', { name: 'Наблюдение' }).fill(observation);

    // Commit the real request; only the browser loses its acknowledgement.
    await page.route(losses, async route => {
      expect(route.request().method()).toBe('POST');
      const result = await route.fetch();
      expect(result.status()).toBe(201);
      await route.abort('connectionreset');
    }, { times: 1 });
    const failed = page.waitForEvent('requestfailed', r => r.method() === 'POST' && new URL(r.url()).pathname === losses);
    await form.getByRole('button', { name: 'Сохранить черновик' }).click();
    const first = await failed;
    await expect(page.getByText(/Нет связи с сервером/)).toBeVisible();
    const committed = (await remote()).losses;
    expect(committed).toMatchObject([{ observation, version: 1 }]);
    const lossId = committed[0].id;
    const key = first.headers()['idempotency-key'];
    expect(key).toBeTruthy();
    expect((await local()).outbox).toMatchObject([{ operation: {
      projectId: id, kind: 'SAVE_LOSS', lossId, submitted: true, status: 'pending', idempotencyKey: key,
    } }]);

    const replay = page.waitForResponse(r => r.request().method() === 'POST' && new URL(r.url()).pathname === losses);
    await page.reload();
    const result = await replay;
    // As in the original client, a duplicate UUID requires an explicit choice.
    expect(result.status()).toBe(409);
    expect((await result.json()).code).toBe('RESOURCE_ALREADY_EXISTS');
    expect(result.request().headers()['idempotency-key']).toBe(key);
    expect(result.request().postDataJSON()).toEqual(first.postDataJSON());
    const button = (name: string) => page.getByRole('button', { name, exact: true });
    await button('Конфликт версий').click();
    await button('Загрузить серверную карточку').click();
    for (const name of ['Версия на устройстве', 'Версия на сервере']) {
      await expect(page.getByRole('region', { name, exact: true })).toContainText(observation);
    }
    await button('Принять серверную карточку').click();
    expect((await local()).outbox).toMatchObject([{ operation: { lossId, status: 'conflict' } }]);
    await button('Подтвердить выбор').click();
    await expect.poll(async () => (await local()).outbox).toEqual([]);
    await expect(page.getByRole('button', { name: 'Онлайн · синхронизировано' })).toBeVisible();
    expect((await local()).projects[0]!.document.losses).toMatchObject([{ id: lossId, observation, version: 1 }]);
    expect((await remote()).losses).toEqual(committed);
  } finally {
    await cleanup();
  }
});

test('@live outbox: a rejected session preserves the edit until the same owner logs back in', async ({ page, context, request }) => {
  const { id, path, login, remote, local, cleanup } = await workspace(page, request);
  const update = () => page.waitForResponse(r => r.request().method() === 'PUT' && new URL(r.url()).pathname === path);
  try {
    const initial = await remote();
    expect(initial.sheets).toHaveLength(1);
    await context.setOffline(true);
    await page.getByRole('button', { name: '+ Новый лист', exact: true }).click();
    await expect(page.getByRole('tab', { name: 'Лист 2', selected: true })).toBeVisible();
    await expect.poll(async () => (await local()).outbox).toMatchObject([{ operation: {
      kind: 'UPDATE_PROJECT', projectId: id, status: 'pending', expectedServerVersion: initial.version,
    } }]);
    const queued = await local();
    const sheetId = queued.projects[0]!.document.activeSheetId;
    expect(sheetId).not.toBe(initial.sheets[0].id);

    // Simulate unavailable credentials without waiting for the JWT lifetime.
    // Both 401s come from the real API; no success response is stubbed.
    await context.clearCookies();
    await page.route(path, async route => {
      const headers = route.request().headers();
      delete headers.authorization;
      await route.continue({ headers });
    }, { times: 1 });
    const rejected = update();
    const refresh = page.waitForResponse('**/api/auth/refresh');
    await context.setOffline(false);
    expect((await rejected).status()).toBe(401);
    expect((await refresh).status()).toBe(401);
    await expect(page.getByText(/Сеанс завершён/)).toBeVisible();
    expect((await remote()).sheets).toEqual(initial.sheets);
    await page.reload();
    await expect(page.getByRole('heading', { name: 'Вход в команду' })).toBeVisible();
    expect((await local()).outbox).toEqual(queued.outbox);
    expect((await local()).projects[0]!.document.sheets).toEqual(queued.projects[0]!.document.sheets);

    await page.getByLabel('Логин команды', { exact: true }).fill(login);
    await page.getByLabel('Пароль', { exact: true }).fill('E2e-test-password-5729');
    const resumed = update();
    await page.getByRole('button', { name: 'Войти', exact: true }).click();
    const accepted = await resumed;
    expect(accepted.status()).toBe(200);
    expect(accepted.request().headers()['idempotency-key']).toBe(queued.outbox[0]!.operation.idempotencyKey);
    await expect.poll(async () => (await local()).outbox).toEqual([]);
    const saved = await remote();
    expect(saved.version).toBe(initial.version + 1);
    expect(saved.sheets).toMatchObject([{ id: initial.sheets[0].id }, { id: sheetId, name: 'Лист 2' }]);
    expect(saved.active_sheet_id).toBe(sheetId);
    expect((await local()).projects[0]!.document.sheets).toEqual(saved.sheets);
  } finally {
    await context.setOffline(false);
    await cleanup();
  }
});
