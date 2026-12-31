import { expect, test } from '@playwright/test';
import { createEmptySheet } from '../src/data/defaultConfigs';
import { chooseObject, guest, importSynthetic, nativeDocument, projectFixture, revision, waitRevision } from './helpers';

test('@guest КПСЦ blocks keyboard paste without clearing the source sheet clipboard', async ({ page }) => {
  await guest(page);
  await importSynthetic(page, projectFixture());
  await chooseObject(page, 'Рабочее место 1');
  const before = await nativeDocument(page);
  const rev = await revision(page);
  const nodes = before.sheets[0]!.nodes;
  await page.keyboard.press('ControlOrMeta+c');
  await page.getByRole('button', { name: 'КПСЦ', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Карта потока создания ценности' })).toBeVisible();
  await page.keyboard.press('ControlOrMeta+v');
  await page.getByRole('button', { name: 'Схема', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Холст процесса' })).toBeVisible();
  expect((await nativeDocument(page)).sheets).toEqual(before.sheets);
  await page.keyboard.press('ControlOrMeta+v');
  await waitRevision(page, rev + 1);
  const after = (await nativeDocument(page)).sheets[0]!;
  expect(after.nodes).toHaveLength(nodes.length + 1);
  expect(after.nodes.filter(n => !nodes.some(initial => initial.id === n.id))).toEqual([
    expect.objectContaining({ kind: 'workstation', timeValue: 5 }),
  ]);
  expect(after.edges).toEqual(before.sheets[0]!.edges);
});

test('@guest Ссылка на лист starts empty and can target the only other sheet', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  const target = createEmptySheet('second-sheet', 'Следующая смена');
  project.sheets.push(target);
  await importSynthetic(page, project);
  await page.getByRole('button', { name: 'Ссылка на лист', exact: true }).click();
  const canvas = page.locator('.process-canvas');
  const bounds = (await canvas.boundingBox())!;
  await canvas.click({ position: { x: bounds.width - 90, y: bounds.height - 100 } });
  const sheet = page.getByRole('combobox', { name: 'Лист', exact: true });
  await expect(sheet.locator('option')).toHaveText(['Выберите лист', target.name]);
  await expect(sheet).toHaveValue('');
  const open = page.getByRole('button', { name: /^Открыть лист:/ });
  await expect(open).toBeDisabled();
  await sheet.selectOption({ label: target.name });
  await expect.poll(async () => (await nativeDocument(page)).sheets[0]!.nodes.find(n => n.kind === 'ref')?.refSheetId).toBe(target.id);
  await expect(open).toHaveAccessibleName('Открыть лист: ' + target.name);
  await open.click();
  await expect(page.getByRole('tab', { name: target.name, selected: true })).toBeVisible();
  await expect.poll(async () => (await nativeDocument(page)).activeSheetId).toBe(target.id);
});

test('@guest clearing the time unit persists JSON null across reload', async ({ page }) => {
  await guest(page);
  await importSynthetic(page, projectFixture());
  await chooseObject(page, 'Рабочее место 1');
  const unit = page.getByRole('combobox', { name: 'Единица', exact: true });
  await expect(unit).toHaveValue('сек');
  await unit.selectOption({ label: 'Выберите' });
  const savedUnit = async () => (await nativeDocument(page)).sheets[0]!.nodes.find(n => n.kind === 'workstation')?.timeUnit;
  await expect.poll(savedUnit).toBeNull();
  await page.reload();
  await chooseObject(page, 'Рабочее место 1');
  await expect(unit).toHaveValue('');
  expect(await savedUnit()).toBeNull();
});
