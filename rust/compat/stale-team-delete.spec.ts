import { expect, test, type Page } from '@playwright/test';
import { createTeam, importProject, nativeDocument, projectFixture, projectId } from './helpers';

test.use({ trace: 'off' });

async function openConfirmation(page: Page, name: string) {
  await expect(page.getByRole('button', { name: 'Новый проект', exact: true })).toBeEnabled();
  await page.getByLabel('Действия проекта ' + name, { exact: true }).click();
  await page.getByRole('button', { name: 'Удалить', exact: true }).click();
  const confirm = page.getByRole('dialog').getByRole('button', { name: 'Удалить проект', exact: true });
  await expect(confirm).toBeEnabled();
  return confirm;
}

for (const local of [true, false]) {
  test('@live stale team deletion: ' + (local ? 'another tab prevents HTTP' : 'server rejects the old version'), async ({ page, context, request }) => {
    test.setTimeout(90_000);
    const session = await createTeam(page);
    const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
    const name = 'Сборка в двух вкладках';
    await importProject(page, projectFixture({ name }));
    const path = '/api/projects/' + projectId(page);
    const read = async () => {
      const response = await request.get(path, { headers });
      expect(response.status()).toBe(200);
      return response.json();
    };
    const registry = await context.newPage();
    const deletes: URL[] = [];
    registry.on('request', req => {
      if (req.method() === 'DELETE') deletes.push(new URL(req.url()));
    });
    const deletion = () => registry.waitForResponse(res =>
      res.request().method() === 'DELETE' && new URL(res.url()).pathname === path);
    let deleted = false;
    try {
      await registry.goto('/');
      const stale = await openConfirmation(registry, name);
      const old = await read();
      if (local) {
        const saved = page.waitForResponse(res => res.request().method() === 'PUT' && new URL(res.url()).pathname === path);
        await page.getByRole('button', { name: '+ Новый лист', exact: true }).click();
        expect((await saved).status()).toBe(200);
        await expect.poll(async () => (await nativeDocument(page)).syncMetadata?.serverVersion).toBe(old.version + 1);
      } else {
        const update = await request.put(path, { headers, data: {
          expected_version: old.version, name: 'Новая версия коллеги', schema_version: old.schema_version,
          active_sheet_id: old.active_sheet_id, compare_baseline_sheet_id: old.compare_baseline_sheet_id,
          sheets: old.sheets,
        } });
        expect(update.status()).toBe(200);
      }
      const newer = await read();
      expect(newer.version).toBe(old.version + 1);
      if (local) expect(newer.sheets).toHaveLength(2);
      else expect(newer.name).toBe('Новая версия коллеги');

      const conflict = local ? null : deletion();
      await stale.click();
      if (conflict) {
        const response = await conflict;
        await test.info().attach('stale-delete-wire', {
          body: JSON.stringify({ oldVersion: old.version, newVersion: newer.version,
            deletes: deletes.map(url => url.pathname + url.search),
            responseStatus: response.status(),
            responseBody: response.status() === 204 ? '' : await response.text() }, null, 2),
          contentType: 'application/json',
        });
        expect(response.status()).toBe(409);
        expect(deletes[0]!.searchParams.get('expected_version')).toBe(String(old.version));
      }
      await expect(registry.getByRole('alert').filter({ hasText: 'Проект изменился' })).toBeVisible();
      expect(deletes).toHaveLength(local ? 0 : 1);
      expect(await read()).toEqual(newer);

      await registry.reload();
      const fresh = await openConfirmation(registry, newer.name);
      const removed = deletion();
      await fresh.click();
      expect((await removed).status()).toBe(204);
      deleted = true;
      expect(deletes).toHaveLength(local ? 1 : 2);
      expect(deletes.at(-1)!.searchParams.get('expected_version')).toBe(String(newer.version));
      expect((await request.get(path, { headers })).status()).toBe(404);
      await expect(registry.getByRole('heading', { name: 'Создайте первую модель процесса' })).toBeVisible();
    } finally {
      await registry.close();
      if (!deleted) await request.delete(path, { headers });
    }
  });
}
