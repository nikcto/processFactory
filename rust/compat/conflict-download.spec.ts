import { readFile } from 'node:fs/promises';
import { expect, test } from '@playwright/test';
import { createTeam, importProject, nativeDocument, nativeOwnerSnapshot, ownerForSession, projectFixture, projectId } from './helpers';

test.use({ trace: 'off', actionTimeout: 20_000 });

test('conflict: download the complete local project without resolving the conflict', async ({ page, context, request }) => {
  const session = await createTeam(page);
  const owner = await ownerForSession(session);
  const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
  await importProject(page, projectFixture({ name: 'Цех 1' }));
  const path = '/api/projects/' + projectId(page);
  try {
    await expect(page.getByRole('button', { name: 'Онлайн · синхронизировано' })).toBeVisible();
    await context.setOffline(true);
    await page.getByRole('button', { name: '+ Новый лист', exact: true }).click();
    await expect.poll(async () => (await nativeDocument(page, owner)).sheets.length).toBe(2);

    const remote = await (await request.get(path, { headers })).json();
    expect(remote.sheets).toHaveLength(1);
    const updated = await request.put(path, { headers, data: {
      expected_version: remote.version, name: 'Изменения коллеги', schema_version: remote.schema_version,
      active_sheet_id: remote.active_sheet_id, compare_baseline_sheet_id: remote.compare_baseline_sheet_id,
      sheets: remote.sheets,
    } });
    expect(updated.status()).toBe(200);
    await context.setOffline(false);
    await page.getByRole('button', { name: 'Конфликт версий' }).click();
    const dialog = page.getByRole('dialog', { name: 'Синхронизация и сохранение' });
    await expect(dialog).toContainText('Экспортируйте локальный проект перед выбором решения.');
    const before = await nativeOwnerSnapshot(page, owner);
    const expected = await nativeDocument(page, owner);
    expect(expected.name).toBe('Цех 1');
    expect(expected.sheets).toHaveLength(2);
    delete expected.syncMetadata;

    const pending = page.waitForEvent('download');
    await dialog.getByRole('button', { name: 'Экспортировать локальную версию' }).click();
    const download = await pending;
    expect(download.suggestedFilename()).toBe('Цех_1-local.json');
    expect(JSON.parse(await readFile(await download.path(), 'utf8'))).toEqual(expected);
    await expect(dialog.getByRole('button', { name: 'Серверная версия' })).toBeVisible();
    expect(await nativeOwnerSnapshot(page, owner)).toEqual(before);
    const after = await (await request.get(path, { headers })).json();
    expect(after.version).toBe((await updated.json()).version);
    expect(after.name).toBe('Изменения коллеги');
    expect(after.sheets).toHaveLength(1);
  } finally {
    await context.setOffline(false);
    await request.delete(path, { headers });
  }
});
