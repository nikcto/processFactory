import { expect, test, type Locator, type Page } from '@playwright/test';
import { chooseObject, guest, importProject, metrics, nativeDocument, projectFixture, revision, waitRevision } from './helpers';

async function openShift(page: Page) {
  await metrics(page);
  await page.getByRole('tab', { name: 'Прогон смены и НЗП', exact: true }).click();
}

async function editAcrossReconnect(page: Page, field: Locator, value: string) {
  const before = await revision(page);
  await field.fill(value);
  for (const offline of [true, false]) {
    await page.context().setOffline(offline);
    // Wait for the app to render each transition, not just navigator.onLine.
    await expect(page.locator('.rust-save-bar')).toContainText(offline ? 'Нет соединения' : 'Соединение восстановлено');
    await expect(field).toBeFocused();
    await expect(field).toHaveValue(value);
    expect(await revision(page)).toBe(before);
  }
  await field.blur();
  await waitRevision(page, before + 1);
}

test('An inspector title survives offline and online renders and commits on blur', async ({ page }) => {
  await guest(page);
  await importProject(page);
  await chooseObject(page, 'Склад');
  const field = page.getByLabel('Название', { exact: true });
  await expect(field).toHaveValue('Склад');
  const title = 'Склад заготовок';
  await editAcrossReconnect(page, field, title);
  expect((await nativeDocument(page)).sheets[0]!.nodes.find(n => n.kind === 'warehouse')?.title).toBe(title);
  await page.reload();
  await chooseObject(page, title);
  await expect(field).toHaveValue(title);
});

test('A manual mark reason survives reconnect and persists alongside the existing fact', async ({ page }) => {
  await guest(page);
  const fixture = projectFixture();
  const sheet = fixture.sheets[0]!;
  sheet.shiftConfig.marksMode = 'manual';
  const mark = { minute: 2, plan: 3, fact: 1, reason: 'Остановка' };
  sheet.manualMarks = [mark];
  await importProject(page, fixture);
  await openShift(page);
  const field = page.getByLabel('Причина на 2 мин', { exact: true });
  await expect(field).toHaveValue(mark.reason);
  const reason = 'Остановка на переналадку';
  await editAcrossReconnect(page, field, reason);
  expect((await nativeDocument(page)).sheets[0]!.manualMarks).toContainEqual(expect.objectContaining({ ...mark, reason }));
  await page.reload();
  await expect(field).toHaveValue(reason);
});

test('An unsubmitted inventory name blocks updating even after blur until added', async ({ page }) => {
  await guest(page);
  await importProject(page);
  await openShift(page);
  await page.getByRole('button', { name: 'Запасы (НЗП)', exact: true }).click();
  const field = page.getByLabel('Новая позиция', { exact: true });
  const before = await revision(page);
  // Only inject the browser notification; update.spec.ts tests real worker delivery.
  await page.evaluate(() => window.dispatchEvent(new Event('pf-update-available')));
  const update = page.locator('.pwa-update').getByRole('button', { name: 'Обновить', exact: true });
  await expect(update).toBeEnabled();
  const name = 'Заготовка корпуса';
  await field.fill(name);
  await expect(update).toBeDisabled();
  await field.blur();
  await expect(field).toHaveValue(name);
  await expect(update).toBeDisabled();
  expect(await revision(page)).toBe(before);
  await field.press('Enter');
  await waitRevision(page, before + 1);
  await expect(field).toHaveValue('');
  await expect(page.getByLabel('Название позиции ' + name, { exact: true })).toHaveValue(name);
  await expect(update).toBeEnabled();
});
