import { expect, test } from '@playwright/test';
import { chooseObject, commit, guest, importSynthetic, menuAction, nativeDocument, revision, syntheticFixture, waitRevision } from './helpers';

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await guest(page);
  await importSynthetic(page, await syntheticFixture('fx-h'));
});

test('@guest Точные координаты группы сохраняют смещения обоих шагов и историю', async ({ page }) => {
  await chooseObject(page, 'Группа A');
  const inspector = page.locator('.inspector');
  await inspector.getByText('Размещение', { exact: true }).click();
  const coordinates = async () => {
    const sheet = (await nativeDocument(page)).sheets[0]!;
    const members = [...sheet.groups, ...sheet.nodes];
    return ['A', 'a1', 'a2'].map(id => {
      const { x, y } = members.find(obj => obj.id === id)!;
      return [x, y];
    });
  };
  await commit(page, 'X', '-10000,01');
  await expect(inspector.getByLabel('X', { exact: true })).toHaveAttribute('aria-invalid', 'true');
  expect(await coordinates()).toEqual([[280, 80], [300, 100], [300, 170]]);
  await commit(page, 'X', '-3,125');
  await commit(page, 'Y', '81.0625');
  await expect.poll(coordinates).toEqual([[-3.125, 81.0625], [16.875, 101.0625], [16.875, 171.0625]]);
  await menuAction(page, 'Правка', 'Отменить');
  await expect.poll(coordinates).toEqual([[-3.125, 80], [16.875, 100], [16.875, 170]]);
});

test('@guest Ресурсы шага: только целый персонал, режим и необязательный замер', async ({ page }) => {
  await chooseObject(page, 'Действие A1');
  const inspector = page.locator('.inspector');
  const step = async () => (await nativeDocument(page)).sheets[0]!.nodes.find(node => node.id === 'a1')!;
  await commit(page, 'Персонал', '1,5');
  await expect(inspector.getByLabel('Персонал', { exact: true })).toHaveAttribute('aria-invalid', 'true');
  expect((await step()).staff).toBe(1);
  await commit(page, 'Персонал', '3');
  await inspector.getByText('Ресурсы и режим', { exact: true }).click();
  await inspector.getByLabel('Режим выполнения').selectOption('parallel_split');
  await commit(page, 'Измеренный цикл, с', '7,0625');
  await expect.poll(step).toMatchObject({ staff: 3, executionMode: 'parallel_split', elapsedCycleSec: 7.0625, stationGroupId: 'A' });
  await commit(page, 'Измеренный цикл, с', '');
  await expect.poll(async () => (await step()).elapsedCycleSec).toBeNull();
});

test('@guest Длинная инструкция по контролю качества и код группы сохраняются полностью', async ({ page }) => {
  const code = 'A'.repeat(215);
  const quality = 'Проверить допуски по карте. '.repeat(20) + 'ОТК';
  await chooseObject(page, 'Группа A');
  await commit(page, 'Код', code);
  await chooseObject(page, 'Действие A1');
  const field = page.getByLabel('Критерий качества', { exact: true });
  await field.fill(quality);
  await field.press('Control+s');
  const sheet = async () => (await nativeDocument(page)).sheets[0]!;
  await expect.poll(async () => (await sheet()).nodes.find(node => node.id === 'a1')!.qualityCriterion).toBe(quality);
  await page.reload();
  await chooseObject(page, 'Действие A1');
  await expect(page.locator('.inspector').getByLabel('Критерий качества')).toHaveValue(quality);
  expect((await sheet()).groups.find(group => group.id === 'A')!.code).toBe(code);
});

test('@guest Многострочная инструкция сохраняет CRLF без правок и все строки при редактировании', async ({ page }) => {
  const project = await syntheticFixture('fx-h');
  const original = 'Первая\r\nВторая';
  project.sheets[0]!.nodes.find(node => node.id === 'a1')!.qualityCriterion = original;
  await importSynthetic(page, project);
  await chooseObject(page, 'Действие A1');
  const field = page.getByRole('textbox', { name: 'Критерий качества', exact: true });
  await expect(field).toHaveJSProperty('tagName', 'TEXTAREA');
  const before = await revision(page);
  const saved = async () => (await nativeDocument(page)).sheets[0]!.nodes.find(node => node.id === 'a1')!.qualityCriterion;
  await field.focus();
  await field.fill('Первая\nВторая');
  await field.blur();
  expect(await saved()).toBe(original);
  expect(await revision(page)).toBe(before);
  await field.fill('Отменить\nЭту правку');
  await field.press('Escape');
  await expect(field).toHaveValue('Первая\nВторая');
  expect(await revision(page)).toBe(before);
  await field.focus();
  await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(el.value.length, el.value.length));
  await field.press('End');
  await field.press('Enter');
  await expect(field).toBeFocused();
  await page.keyboard.insertText('Третья.');
  const edited = 'Первая\nВторая\nТретья.';
  await field.press('Control+s');
  await waitRevision(page, before + 1);
  expect(await saved()).toBe(edited);
  await page.reload();
  await chooseObject(page, 'Действие A1');
  await expect(field).toHaveValue(edited);
});
