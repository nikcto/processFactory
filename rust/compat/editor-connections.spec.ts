import { expect, test } from '@playwright/test';
import { chooseObject, guest, importProject, menuAction, nativeDocument, projectFixture } from './helpers';

for (const width of [1440, 390]) {
  test('@guest Связи: создать и открыть в инспекторе, ' + width, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    const project = projectFixture();
    const sheet = project.sheets[0]!;
    const from = sheet.nodes[0]!.id;
    const to = sheet.nodes[2]!.id;
    sheet.nodes.push({ ...sheet.nodes[1]!, kind: 'ref', title: 'Внешний лист', id: 'ref' });
    await guest(page);
    await importProject(page, project);
    await chooseObject(page, 'Склад');
    const inspector = page.locator('.inspector');
    await inspector.getByText('Связи', { exact: true }).click();
    const target = inspector.getByRole('combobox', { name: 'Соединить с' });
    const add = inspector.getByRole('button', { name: 'Добавить связь' });
    await expect(add).toBeDisabled();
    await expect(target.locator('option[value="ref"]')).toHaveCount(0);
    await expect(target.locator('option', { hasText: 'Склад' })).toHaveCount(0);
    await expect(target.locator('option', { hasText: 'Рабочее место 1' })).toHaveJSProperty('disabled', true);
    await target.selectOption(to);
    await add.click();
    await expect(add).toBeDisabled();
    await expect(target).toHaveValue('');
    await inspector.getByRole('button', { name: 'Куда: Выпуск' }).click();
    await expect(inspector.getByRole('combobox', { name: 'Откуда', exact: true })).toHaveValue(from);
    await expect(inspector.getByRole('combobox', { name: 'Куда', exact: true })).toHaveValue(to);
    await expect.poll(async () => (await nativeDocument(page)).sheets[0]!.edges.filter(e => e.from === from && e.to === to)).toHaveLength(1);
  });
}

test('@guest Переназначение концов сохраняет НЗП, транспорт и историю', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const project = projectFixture({ batch: 2 });
  const sheet = project.sheets[0]!;
  const edge = sheet.edges[0]!;
  edge.costRub = 137;
  edge.bufferCapacity = 8;
  edge.method = 'Тележка';
  sheet.shiftConfig.initialWipByEdge = { [edge.id]: 3 };
  sheet.nodes.push({ ...sheet.nodes[1]!, id: 'extra', title: 'Дополнительная операция' });
  await guest(page);
  await importProject(page, project);
  await chooseObject(page, 'Рабочее место 1');
  const inspector = page.locator('.inspector');
  await inspector.getByText('Связи', { exact: true }).click();
  await inspector.getByRole('button', { name: 'Откуда: Склад' }).click();
  const from = inspector.getByRole('combobox', { name: 'Откуда', exact: true });
  const to = inspector.getByRole('combobox', { name: 'Куда', exact: true });
  await expect(to.locator('option', { hasText: 'Склад' })).toHaveJSProperty('disabled', true);
  await to.selectOption(sheet.nodes[2]!.id);
  await expect(from.locator('option', { hasText: 'Рабочее место 1' })).toHaveJSProperty('disabled', true);
  await from.selectOption('extra');
  const verify = async (expectedFrom: string, expectedTo: string) => {
    await expect.poll(async () => {
      const saved = (await nativeDocument(page)).sheets[0]!;
      return [saved.edges, saved.shiftConfig.initialWipByEdge];
    }).toEqual([[{ ...edge, from: expectedFrom, to: expectedTo }, sheet.edges[1]], { [edge.id]: 3 }]);
  };
  await verify('extra', sheet.nodes[2]!.id);
  await menuAction(page, 'Правка', 'Отменить');
  await verify(edge.from, sheet.nodes[2]!.id);
  await menuAction(page, 'Правка', 'Отменить');
  await verify(edge.from, edge.to);
  await menuAction(page, 'Правка', 'Повторить');
  await verify(edge.from, sheet.nodes[2]!.id);
});

test('@guest Оба потерянных конца связи восстанавливаются за одно изменение', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const project = projectFixture();
  const sheet = project.sheets[0]!;
  const edge = sheet.edges[0]!;
  const { from, to } = edge;
  Object.assign(edge, { id: 'orphan', from: 'lost-source', to: 'lost-target', costRub: 75 });
  await guest(page);
  await importProject(page, project);
  await chooseObject(page, 'Связь orphan');
  const inspector = page.locator('.inspector');
  const source = inspector.getByRole('combobox', { name: 'Откуда', exact: true });
  const target = inspector.getByRole('combobox', { name: 'Куда', exact: true });
  const saved = async () => (await nativeDocument(page)).sheets[0]!.edges[0];
  await target.selectOption(to);
  await expect(target).toHaveValue(to);
  await expect(source.locator('option:checked')).toHaveText('Недоступен: lost-source');
  expect(await saved()).toEqual(edge);
  await inspector.getByRole('button', { name: 'Сбросить выбор' }).click();
  await expect(target).toHaveValue(edge.to);
  await source.selectOption(from);
  await expect(target.locator('option[value="' + from + '"]')).toHaveJSProperty('disabled', true);
  await target.selectOption(to);
  await expect.poll(saved).toEqual({ ...edge, from, to });
  await menuAction(page, 'Правка', 'Отменить');
  await expect.poll(saved).toEqual(edge);
});

test('@guest Очистка существующей ссылки удаляет refSheetId, отмена восстанавливает переход', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const project = projectFixture();
  const sheet = project.sheets[0]!;
  project.sheets.push({ ...structuredClone(sheet), id: 'other', name: 'Второй лист' });
  sheet.nodes.push({ ...sheet.nodes[1]!, kind: 'ref', title: 'Переход', id: 'ref', refSheetId: 'other' });
  await guest(page);
  await importProject(page, project);
  await chooseObject(page, 'Переход');
  const target = page.locator('.inspector').getByRole('combobox', { name: 'Лист', exact: true });
  const ref = async () => (await nativeDocument(page)).sheets[0]!.nodes.find(n => n.id === 'ref')!;
  await expect(target).toHaveValue('other');
  await target.selectOption('');
  await expect.poll(ref).not.toHaveProperty('refSheetId');
  await menuAction(page, 'Правка', 'Отменить');
  await expect.poll(ref).toHaveProperty('refSheetId', 'other');
});
