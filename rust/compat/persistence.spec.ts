import { randomUUID } from 'node:crypto';
import { expect, test } from '@playwright/test';

test.use({ trace: 'off', serviceWorkers: 'allow', actionTimeout: 20_000 });

for (const conflict of [false, true]) {
  test(conflict ? 'offline reload: resolve a 409 with a local copy' : 'offline reload: automatically flush the edited project', async ({ page, context, request }) => {
    test.setTimeout(90_000);
    const name = 'pf' + randomUUID().replaceAll('-', '').slice(0, 14);
    const button = (name: string) => page.getByRole('button', { name, exact: true });
    const online = button('Онлайн · синхронизировано');
    const offline = button('Офлайн · локальная копия');
    const selected = page.getByRole('tablist', { name: 'Листы проекта' }).getByRole('tab', { selected: true });
    await page.goto('/');
    await page.getByRole('tab', { name: 'Создать команду' }).click();
    for (const field of ['Код команды', 'Название команды', 'Логин команды']) {
      await page.getByLabel(field).fill(name);
    }
    await page.getByLabel('Пароль').fill(randomUUID());
    const auth = page.waitForResponse('**/api/teams');
    await page.locator('form').getByRole('button').click();
    const session = await auth;
    expect(session.status()).toBe(201);
    const headers = { Authorization: 'Bearer ' + (await session.json()).access_token, 'X-Requested-With': 'XMLHttpRequest' };
    await expect(page.getByText('Синхронизировано', { exact: true })).toBeVisible({ timeout: 20_000 });
    await button('Создать проект').click();
    await page.getByLabel('Название проекта').fill(name);
    const created = page.waitForResponse('**/api/projects');
    await button('Создать').click();
    const remote = await (await created).json();
    const path = '/api/projects/' + remote.id;
    try {
      await expect(online).toBeVisible();
      await page.evaluate(async () => { await navigator.serviceWorker.ready; });
      await page.reload();
      await expect(online).toBeVisible();
      await context.setOffline(true);
      await page.reload();
      await expect(offline).toBeVisible();
      await button('+ Новый лист').click();
      await expect(selected).toHaveText('Лист 2');
      await offline.click();
      await expect(page.getByRole('dialog')).toContainText('Операций в очереди этого проекта: 1.');
      const hash = new URL(page.url()).hash;
      await page.reload();
      await expect(offline).toBeVisible();
      await expect(selected).toHaveText('Лист 2');
      expect(new URL(page.url()).hash).toBe(hash);
      if (conflict) {
        const updated = await request.put(path, { headers, data: {
          expected_version: remote.version, name: 'Серверная версия', schema_version: remote.schema_version,
          active_sheet_id: remote.active_sheet_id, compare_baseline_sheet_id: remote.compare_baseline_sheet_id,
          sheets: remote.sheets,
        } });
        expect(updated.status()).toBe(200);
      }
      // A missed online event must not postpone sending edits until the server retry timeout.
      const update = () => page.waitForResponse(
        r => new URL(r.url()).pathname === path && r.request().method() === 'PUT', { timeout: 8_000 },
      );
      const auto = update();
      await context.setOffline(false);
      expect((await auto).status()).toBe(conflict ? 409 : 200);
      if (conflict) {
        await button('Конфликт версий').click();
        await button('Создать копию листа').click();
        const applied = update();
        await button('Подтвердить решение графа').click();
        expect((await applied).status()).toBe(200);
      }
      await expect(online).toBeVisible();
      const saved = await (await request.get(path, { headers })).json();
      expect(saved.sheets).toHaveLength(2);
      expect(saved.sheets[0].id).toBe(remote.sheets[0].id);
      expect(saved.sheets[1].name).toBe(conflict ? 'Лист 2 (локальная копия)' : 'Лист 2');
      expect(saved.name).toBe(conflict ? 'Серверная версия' : name);
    } finally {
      await context.setOffline(false);
      await request.delete(path, { headers });
    }
  });
}
