import { expect, test, type Page } from '@playwright/test';
import { chooseObject, commit, guest, importProject, nativeDocument, projectFixture } from './helpers';

async function sheets(page: Page) {
  await guest(page);
  const project = projectFixture();
  for (const id of ['prep-1', 'prep-2']) {
    project.sheets.push({ ...structuredClone(project.sheets[0]!), id, name: 'Сборка' });
  }
  await importProject(page, project);
  const trigger = page.getByRole('button', {name: 'Найти лист', exact: true});
  const dialog = page.getByRole('dialog', {name: 'Найти лист'});
  const search = dialog.getByRole('searchbox', {name:'Название листа'});
  const tabs = page.getByRole('tablist', {name:'Листы проекта'}).getByRole('tab');
  return { trigger, dialog, search, tabs };
}

test('Sheet search keeps selection until confirmed, supports duplicate names and keyboard return', async ({page}) => {
  const { trigger, dialog, search, tabs } = await sheets(page);
  await trigger.click();
  await expect(search).toBeFocused();
  await expect(dialog.getByRole('button', {name:'1. Исходный поток'})).toHaveAttribute('aria-current','true');
  await search.fill('не существует');
  await expect(dialog.getByRole('status')).toHaveText('Листы не найдены');
  await search.press('Enter');
  await expect(dialog).toBeVisible();
  await search.press('Escape');
  await expect(trigger).toBeFocused();
  await expect(tabs.nth(0)).toHaveAttribute('aria-selected','true');
  await trigger.click();
  await expect(search).toHaveValue('');
  await search.fill('  СБО  ');
  await expect(dialog.getByRole('list', {name:'Результаты поиска'}).getByRole('button')).toHaveCount(2);
  await dialog.getByRole('button', {name:'3. Сборка'}).click();
  await expect(tabs.nth(2)).toHaveAttribute('aria-selected','true');
  await expect(tabs.nth(2)).toBeFocused();
  await trigger.click();
  await search.fill('сборка');
  await search.press('Enter');
  await expect(tabs.nth(1)).toHaveAttribute('aria-selected','true');
  await expect(tabs.nth(1)).toBeFocused();
  await expect.poll(async () => {
    const document = await nativeDocument(page);
    return document.activeSheetId === document.sheets[1]?.id;
  }).toBe(true);
});

test('Sheet search protects an invalid edit when the destination is confirmed by Enter', async ({page}) => {
  const { trigger, dialog, search, tabs } = await sheets(page);
  await chooseObject(page, 'Склад');
  const label = 'Доступно комплектов на начало смены';
  await commit(page, label, '1,5');
  await trigger.click();
  await search.fill('сборка');
  await search.press('Enter');
  await expect(dialog.getByRole('alert')).toContainText('Завершите числовой ввод');
  await expect(dialog.getByRole('button', {name:'2. Сборка'})).toBeDisabled();
  await search.press('Escape');
  await expect(tabs.nth(0)).toHaveAttribute('aria-selected','true');
  await expect(page.getByLabel(label, { exact:true })).toHaveValue('1,5');
});
