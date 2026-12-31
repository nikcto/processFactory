import { expect, test } from '@playwright/test';
import { guest, importSynthetic, menuAction, nativeOwnerSnapshot, projectFixture, projectId } from './helpers';

test('@guest Legacy undefined on a node does not block projects or local snapshots', async ({ page }) => {
  await guest(page);
  const regular = projectFixture({ name: 'Основная линия' });
  const legacy = projectFixture({ name: 'Линия с копией узла' });
  const regularId = await importSynthetic(page, regular);
  const legacyId = await importSynthetic(page, legacy);
  await menuAction(page, 'Файл', 'Сохранить снимок локально');
  await expect.poll(async () => (await nativeOwnerSnapshot(page)).draftRuns.length).toBe(1);
  await page.goto('/');
  await expect(page.getByRole('button', { name: regular.name, exact: true })).toBeVisible();

  // JSON cannot represent this legacy structured-clone shape. Write it in the browser.
  await page.evaluate(async id => {
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open('process_factory_db');
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    try {
      await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(['projects', 'draftRuns'], 'readwrite');
        tx.oncomplete = () => resolve();
        tx.onabort = () => reject(tx.error);
        const projects = tx.objectStore('projects');
        const get = projects.get(['guest', id]);
        get.onsuccess = () => {
          get.result.document.sheets[0].nodes[1].dependsOnStepIds = undefined;
          projects.put(get.result);
        };
        const runs = tx.objectStore('draftRuns');
        const all = runs.getAll();
        all.onsuccess = () => {
          const record = all.result[0];
          if (record.ownerKey !== 'guest' || record.run.projectId !== id) return tx.abort();
          record.run.inputSnapshot.nodes[1].dependsOnStepIds = undefined;
          record.run.inputSnapshot.name = 'Снимок до обновления';
          runs.put(record);
        };
      });
    } finally { db.close(); }
  }, legacyId);
  await page.reload();
  for (const [name, id] of [[regular.name, regularId], [legacy.name, legacyId]] as const) {
    await page.getByRole('button', { name, exact: true }).click();
    await expect(page.locator('.editor-layout')).toBeVisible();
    expect(projectId(page)).toBe(id);
    if (id === regularId) await menuAction(page, 'Файл', 'Мои проекты');
  }
  await menuAction(page, 'Файл', 'Локальные снимки');
  await expect(page.getByRole('dialog').locator('summary').filter({ hasText: 'Снимок до обновления' })).toBeVisible();
});
