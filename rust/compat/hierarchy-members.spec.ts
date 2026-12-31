import { expect, test } from '@playwright/test';
import { guest, hierarchyOpen, importSynthetic, nativeDocument, structureAction, syntheticFixture } from './helpers';

test('Путь родителя, поиск участников и сохранение выбора вне фильтра @guest', async ({ page }) => {
  await guest(page);
  const input = await syntheticFixture('fx-h');
  const sheet = input.sheets[0]!;
  sheet.groups.find(g => g.id === 'B')!.title = 'Сборка';
  sheet.hierarchy!.containers.forEach(c => { c.title = 'Участок'; });
  await importSynthetic(page, input);
  await hierarchyOpen(page, 'P');

  const parent = await structureAction(page, 'Изменить родителя');
  const options = parent.getByLabel('Родительский контейнер');
  await expect(options.locator('option[value="P"]')).toHaveText(sheet.name + ' / Участок · P');
  await expect(options.locator('option[value="D"]')).toHaveText(sheet.name + ' / Участок / Участок · D');
  // Check the native option itself: toBeDisabled can retarget the enclosing labelled select.
  await expect(options).toBeEnabled();
  await expect(options.locator('option[value=""]')).toHaveJSProperty('disabled', false);
  await expect(options.locator('option[value="P"]')).toHaveJSProperty('disabled', true);
  await expect(options.locator('option[value="D"]')).toHaveJSProperty('disabled', true);
  await parent.getByRole('button', { name: 'Сбросить ввод' }).click();

  const dialog = await structureAction(page, 'Изменить состав');
  const search = dialog.getByLabel('Поиск участников');
  const members = dialog.getByRole('group', { name: 'Участники' });
  await expect(members.getByRole('checkbox')).toHaveCount(3);
  await expect(members.getByRole('checkbox', { name: /Группа A · A/ })).toBeChecked();
  await search.fill('сБоРкА');
  await expect(members.getByRole('checkbox')).toHaveCount(1);
  await members.getByRole('checkbox', { name: /Сборка · B/ }).check();
  await search.fill('нет совпадений');
  await expect(members).toContainText('Участники не найдены');
  await expect(dialog.getByRole('status')).toContainText('Выбрано всего: 2');
  const composition = dialog.locator('details').filter({ hasText: 'Вложенные контейнеры' });
  await composition.locator('summary').press('Enter');
  await expect(composition.getByText('Группа C · C')).toBeVisible();
  await expect(composition.getByRole('checkbox')).toHaveCount(0);
  await search.fill('b'); // Latin ID only, absent from the Cyrillic title.
  await expect(members.getByRole('checkbox')).toBeChecked();
  await dialog.getByRole('button', { name: 'Применить' }).click();
  await expect(dialog).toBeHidden();
  const saved = (await nativeDocument(page)).sheets[0]!.hierarchy!.containers;
  expect(saved.find(c => c.id === 'P')!.memberEntityIds).toEqual(['A', 'B']);
  expect(saved.find(c => c.id === 'D')!.memberEntityIds).toEqual(['C']);
});
