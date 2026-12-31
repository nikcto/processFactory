import { expect, test, type Page } from '@playwright/test';
import {
  chooseObject, commit, fillLoss, guest, importProject, installNativeIdbFault, metrics, nativeDocument,
  projectFixture, releaseNativeIdbFault, revision, waitRevision,
} from './helpers';

const stock = 'Доступно комплектов на начало смены';
async function warehouse(page: Page) {
  await guest(page);
  await importProject(page);
  await chooseObject(page, 'Склад');
  const field = page.getByLabel(stock, { exact: true });
  await expect(field).toHaveValue('4');
  return { field, before: await revision(page) };
}
async function savedStock(page: Page) {
  return (await nativeDocument(page)).sheets[0]!.nodes.find(n => n.kind === 'warehouse')!.stockQty;
}

test('Missing losses: a plan and a reason stay local until an explicit zero fact is saved', async ({ page }) => {
  await guest(page);
  const fixture = projectFixture();
  Reflect.deleteProperty(fixture, 'losses');
  await importProject(page, fixture);
  await metrics(page);
  await page.getByRole('tab', { name: 'Прогон смены и НЗП', exact: true }).click();
  await page.getByLabel('Источник отметок').selectOption('manual');
  const before = await revision(page);
  await commit(page, 'План на 2 мин', '17,5');
  const reason = page.getByLabel('Причина на 2 мин', { exact: true });
  await reason.fill('Проверка');
  await reason.blur();
  await expect(page.getByLabel('Факт на 2 мин', { exact: true })).toHaveValue('');
  expect((await nativeDocument(page)).sheets[0]!.manualMarks ?? []).toEqual([]);
  expect(await revision(page)).toBe(before);
  await commit(page, 'Факт на 2 мин', '0');
  await waitRevision(page, before + 1);
  await page.reload();
  const saved = await nativeDocument(page);
  expect(saved.losses).toEqual([]);
  expect(saved.sheets[0]!.manualMarks).toContainEqual(expect.objectContaining({
    minute: 2, plan: 17.5, fact: 0, reason: 'Проверка',
  }));
});

test('An invalid stock can be discarded and a failed save retried without retyping', async ({ page }) => {
  const { field, before } = await warehouse(page);
  await commit(page, stock, '1,5');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await field.press('Escape');
  await expect(field).toHaveValue('4');
  expect(await revision(page)).toBe(before);
  await installNativeIdbFault(page, 'quota');
  try {
    await commit(page, stock, '7');
    await expect(field).toHaveAttribute('aria-invalid', 'true');
    await expect(field).toHaveValue('7');
  } finally { await releaseNativeIdbFault(page); }
  expect(await savedStock(page)).toBe(4);
  await field.press('Enter');
  await waitRevision(page, before + 1);
  await expect(field).not.toHaveAttribute('aria-invalid', 'true');
  expect(await savedStock(page)).toBe(7);
});

test('A delayed save preserves newer uncommitted input in the same field', async ({ page }) => {
  const { field, before } = await warehouse(page);
  await installNativeIdbFault(page, 'held');
  try {
    await commit(page, stock, '5');
    await field.fill('8');
  } finally { await releaseNativeIdbFault(page); }
  await waitRevision(page, before + 1);
  expect(await savedStock(page)).toBe(5);
  await expect(field).toHaveValue('8');
  await field.press('Enter');
  await waitRevision(page, before + 2);
  expect(await savedStock(page)).toBe(8);
});


test('A stale tab cannot skip over a rejected revision by editing again', async ({ page }) => {
  const { before } = await warehouse(page);
  const other = await page.context().newPage();
  await other.goto(page.url());
  await chooseObject(other, 'Склад');
  const stale = other.getByLabel(stock, { exact: true });
  await expect(stale).toHaveValue('4');
  await commit(page, stock, '7');
  await waitRevision(page, before + 1);
  for (const next of ['6', '8']) {
    await commit(other, stock, next);
    await expect(stale).toHaveAttribute('aria-invalid', 'true');
    await expect(stale).toHaveValue(next);
    expect(await savedStock(page)).toBe(7);
    expect(await revision(page)).toBe(before + 1);
  }
  await other.close();
});

test('A loss draft survives declining to leave the project', async ({ page }) => {
  await guest(page);
  await importProject(page);
  await metrics(page);
  await fillLoss(page);
  const action = page.getByLabel('D5–D6. Одно действие на смену', { exact: true });
  const leave = page.locator('.brand-home');
  page.once('dialog', d => d.dismiss());
  await leave.click();
  await expect(action).toHaveValue('Проверить передачу единичного комплекта.');
  page.once('dialog', d => d.accept());
  await leave.click();
  await expect(page.getByRole('heading', { name: 'Проекты', exact: true })).toBeVisible();
});

test('Whole-project retry acknowledges the submitted 8D draft after a quota error', async ({ page }) => {
  await guest(page);
  await importProject(page);
  await metrics(page);
  await fillLoss(page);
  const before = await revision(page);
  await installNativeIdbFault(page, 'quota');
  const retry = page.getByRole('button', { name: 'Повторить сохранение', exact: true });
  try {
    await page.getByRole('button', { name: 'Сохранить черновик', exact: true }).click();
    await expect(retry).toBeVisible();
  } finally {
    await releaseNativeIdbFault(page);
  }
  expect(await revision(page)).toBe(before);
  await retry.click();
  await waitRevision(page, before + 1);
  await expect(page.getByText('Черновик потери сохранён.', { exact: true })).toBeVisible();
  expect((await nativeDocument(page)).losses?.some(loss => loss.d5Action === 'Проверить передачу единичного комплекта.')).toBe(true);
  await page.locator('.brand-home').click();
  await expect(page.getByRole('heading', { name: 'Проекты', exact: true })).toBeVisible();
});
