import { expect, test } from '@playwright/test';
import { chooseObject, commit, createTeam, importProject, metrics, projectFixture, projectId, revision, waitRevision } from './helpers';

test.use({ trace: 'off', serviceWorkers: 'allow' });

test('offline controls: keep local editing and disable server actions across a reload', async ({ page, context, request }) => {
  test.setTimeout(90_000);
  const session = await createTeam(page);
  const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
  await importProject(page);
  const path = '/api/projects/' + projectId(page);
  const team = page.getByRole('button', { name: 'Команда', exact: true });
  const online = page.getByRole('button', { name: 'Онлайн · синхронизировано', exact: true });
  const offline = page.getByRole('button', { name: 'Офлайн · локальная копия', exact: true });
  try {
    await page.evaluate(async () => { await navigator.serviceWorker.ready; });
    await page.reload();
    await expect.poll(() => page.evaluate(() => !!navigator.serviceWorker.controller)).toBe(true);
    await expect(online).toBeVisible();
    await expect(team).toBeEnabled();
    await context.setOffline(true);
    await expect(offline).toBeVisible();
    await expect(team).toBeDisabled();
    await page.reload();
    await expect(offline).toBeVisible();
    await expect(team).toBeDisabled();
    await chooseObject(page, 'Рабочее место 1');
    const before = await revision(page);
    await commit(page, 'Время', '11');
    await waitRevision(page, before + 1);
    await metrics(page);
    await page.locator('details.mx-checks > summary').click();
    await page.getByRole('button', { name: 'Запустить прогон приёмки', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Проверка расчёта и история' });
    const submit = dialog.getByRole('button', { name: 'Сохранить прогон и проверить на сервере', exact: true });
    await expect(submit).toBeDisabled();
    await expect(dialog.getByText(/Серверная проверка невозможна офлайн/)).toBeVisible();
    await context.setOffline(false);
    await expect(submit).toBeEnabled({ timeout: 20_000 });
  } finally {
    await context.setOffline(false);
    await request.delete(path, { headers });
  }
});

test('offline controls: the project registry keeps the cache and suspends team operations', async ({ page, context, request }) => {
  test.setTimeout(90_000);
  const session = await createTeam(page);
  const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
  const name = 'Сохранённый поток';
  await importProject(page, projectFixture({ name }));
  const path = '/api/projects/' + projectId(page);
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  const create = button('Новый проект');
  const upload = page.getByLabel('Импорт JSON', { exact: true });
  const menu = page.getByLabel('Действия проекта ' + name);
  const changes: string[] = [];
  page.on('request', req => {
    if (/\/api\/projects(?:\/[^/?]+)?$/.test(req.url()) && ['POST', 'DELETE'].includes(req.method())) changes.push(req.method());
  });
  try {
    await page.evaluate(async () => { await navigator.serviceWorker.ready; });
    await button('Мои проекты').first().click();
    await expect(create).toBeEnabled();
    await create.click();
    await context.setOffline(true);
    await expect(button('Создать')).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(create).toBeDisabled();
    await expect(upload).toBeDisabled();
    await expect(page.getByText(/Для создания, импорта и удаления командных проектов подключитесь к сети/)).toBeVisible();
    await menu.click();
    await expect(button('Удалить')).toBeDisabled();
    await context.setOffline(false);
    await expect(button('Удалить')).toBeEnabled();
    await button('Удалить').click();
    await expect(button('Удалить проект')).toBeEnabled();
    await context.setOffline(true);
    await expect(button('Удалить проект')).toBeDisabled();
    await page.reload();
    await expect(create).toBeDisabled();
    await expect(upload).toBeDisabled();
    await button(name).click();
    await expect(page.locator('.editor-layout')).toBeVisible();
    await button('Мои проекты').first().click();
    await context.setOffline(false);
    await expect(create).toBeEnabled({ timeout: 20_000 });
    await expect(upload).toBeEnabled();
    expect(changes).toEqual([]);
    expect((await request.get(path, { headers })).status()).toBe(200);
  } finally {
    await context.setOffline(false);
    await request.delete(path, { headers });
  }
});
