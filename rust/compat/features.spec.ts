import { readFile } from 'node:fs/promises';
import { expect, test, type Page } from '@playwright/test';
import { createEmptySheet } from '../src/data/defaultConfigs';
import {
  chooseObject, createTeam, guest, importSynthetic, metrics, metricsTabNames, projectFixture, projectId,
} from './helpers';

const projectRows = (page: Page) => page.getByRole('table', { name: 'Доступные проекты' }).locator('tbody tr');
const resume = (page: Page) => page.getByRole('button', { name: 'Продолжить', exact: true });

async function addProject(page: Page, name: string, sheets = 1) {
  const project = projectFixture({ name });
  for (let i = 2; i <= sheets; i++) project.sheets.push(createEmptySheet('sheet-' + i, 'Лист ' + i));
  const id = await importSynthetic(page, project);
  await page.locator('.brand-home').click();
  await expect(page.locator('.projects-resume strong')).toHaveText(name);
  return id;
}

test('Projects sort sheet counts numerically and filter as the user types, retaining sort on reset', async ({ page }) => {
  await guest(page);
  await addProject(page, 'Цех А', 10);
  await addProject(page, 'Линия Б', 2);
  const rows = projectRows(page);
  const sort = page.getByRole('combobox', { name: 'Сортировка проектов' });
  await sort.selectOption({ label: 'Сначала меньше листов' });
  await expect(rows.locator('.projects-count')).toHaveText(['2', '10'], { useInnerText: true });
  await sort.selectOption({ label: 'Сначала больше листов' });
  await expect(rows.locator('.projects-count')).toHaveText(['10', '2'], { useInnerText: true });

  const search = page.getByRole('searchbox', { name: 'Поиск в загруженных проектах' });
  await search.fill('  ЦЕХ  ');
  await expect(rows.locator('.projects-name')).toHaveText(['Цех А']);
  await expect(search).toBeFocused();
  await expect(resume(page)).toHaveCount(0);
  await search.fill('нет совпадений');
  await expect(rows).toHaveCount(0);
  await expect(page.getByText('По этому запросу проектов нет.')).toBeVisible();
  await page.getByRole('button', { name: 'Сбросить поиск' }).click();
  await expect(search).toHaveValue('');
  await expect(rows.locator('.projects-name')).toHaveText(['Цех А', 'Линия Б']);
  await expect(resume(page)).toBeVisible();
});

test('Continue remembers a visit without editing, independently of modification order', async ({ page }) => {
  await guest(page);
  const older = await addProject(page, 'Первый проект');
  await addProject(page, 'Новый проект цеха');
  const names = projectRows(page).locator('.projects-name');
  await expect(names).toHaveText(['Новый проект цеха', 'Первый проект']);
  await projectRows(page).getByRole('button', { name: 'Первый проект', exact: true }).click();
  await expect(page.locator('.editor-layout')).toBeVisible();
  expect(projectId(page)).toBe(older);
  await page.locator('.brand-home').click();
  await expect(page.locator('.projects-resume strong')).toHaveText('Первый проект');
  await page.reload();
  await expect(names).toHaveText(['Новый проект цеха', 'Первый проект']);
  await expect(page.locator('.projects-resume strong')).toHaveText('Первый проект');
  await resume(page).click();
  await expect(page.locator('.editor-layout')).toBeVisible();
  expect(projectId(page)).toBe(older);
});

test('@live Continue is scoped to the owner when switching between guest and team', async ({ page }) => {
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await guest(page);
  const guestId = await addProject(page, 'Гостевая сборка');
  await button('Выйти').click();
  await createTeam(page);
  await expect(page.getByText('Синхронизировано', { exact: true })).toBeVisible();
  await expect(resume(page)).toHaveCount(0);
  await button('Создать проект').click();
  await page.getByLabel('Название проекта', { exact: true }).fill('Командная сборка');
  await button('Создать').click();
  await expect(button('Онлайн · синхронизировано')).toBeVisible();
  await page.locator('.brand-home').click();
  await expect(page.locator('.projects-resume strong')).toHaveText('Командная сборка');
  await expect(projectRows(page).locator('.projects-name')).toHaveText(['Командная сборка']);
  await page.getByLabel('Действия проекта Командная сборка').click();
  await button('Удалить').click();
  await button('Удалить проект').click();
  await expect(button('Создать проект')).toBeVisible();
  await expect(resume(page)).toHaveCount(0);
  const logout = page.waitForResponse('**/api/auth/logout');
  await button('Выйти').click();
  await logout;
  await button('Открыть демо как гость').click();
  await expect(page.locator('.projects-resume strong')).toHaveText('Гостевая сборка');
  await resume(page).click();
  await expect(page.locator('.editor-layout')).toBeVisible();
  expect(projectId(page)).toBe(guestId);
});

test('Focus selection centers the selected warehouse at 150% on the actual canvas', async ({ page }) => {
  await guest(page);
  await importSynthetic(page, projectFixture());
  const focus = page.getByRole('button', { name: 'К выделенному', exact: true });
  await expect(focus).toBeDisabled();
  await chooseObject(page, 'Склад');
  const warehouse = page.locator('svg.process-canvas').getByRole('button', { name: 'Склад', exact: true });
  await expect(warehouse).toHaveAttribute('aria-pressed', 'true');
  await focus.click();
  await expect(page.getByRole('button', { name: '150%', exact: true })).toBeVisible();
  const geometry = await warehouse.locator('rect').evaluate(rect => {
    const box = rect.getBoundingClientRect();
    const canvas = rect.closest('svg')!.getBoundingClientRect();
    return {
      scale: box.width / Number(rect.getAttribute('width')),
      dx: Math.abs(box.x + box.width / 2 - canvas.x - canvas.width / 2),
      dy: Math.abs(box.y + box.height / 2 - canvas.y - canvas.height / 2),
    };
  });
  expect(geometry.scale).toBeCloseTo(1.5, 2);
  expect(geometry.dx).toBeLessThan(1);
  expect(geometry.dy).toBeLessThan(1);
});

test('Shift CSV downloads the active sheet with quoted text, zero fact and missing totals', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  const second = createEmptySheet('second', 'Вторая смена');
  second.shiftConfig.timeUnitConfirmed = true;
  second.shiftConfig.marksMode = 'manual';
  second.shiftConfig.controlMarkMinutes = [2, 7, 20];
  second.nodes[0]!.stockQty = 1;
  second.nodes[1]!.timeValue = 5;
  second.manualMarks = [{ minute: 2, plan: 1, fact: 0, reason: 'Пауза; "А"' }];
  project.sheets.push(second);
  await importSynthetic(page, project);
  await metrics(page);
  await page.getByRole('combobox', { name: 'Активный лист' }).selectOption({ label: second.name });
  await page.getByRole('tab', { name: metricsTabNames.shift, exact: true }).click();
  await expect(page.getByLabel('Источник отметок')).toHaveValue('manual');
  const csv = page.getByRole('button', { name: 'Смена → CSV', exact: true });
  const fact = page.getByLabel('Факт на 2 мин', { exact: true });
  await fact.fill('-');
  await expect(csv).toBeDisabled();
  await fact.press('Escape');
  await expect(fact).toHaveValue('0');
  await expect(csv).toBeEnabled();
  const plan = page.getByLabel('План на 7 мин', { exact: true });
  await expect(page.getByLabel('Факт на 7 мин', { exact: true })).toHaveValue('');
  await expect(plan).toHaveValue(/^\d+$/);
  const expectedPlan = (await plan.inputValue()).replace('.', ',');

  const downloading = page.waitForEvent('download');
  await csv.click();
  const download = await downloading;
  expect(download.suggestedFilename()).toMatch(/^Смена-Вторая смена-факт-.+\.csv$/);
  const bytes = await readFile((await download.path())!);
  expect(bytes.subarray(0, 3)).toEqual(Buffer.from([0xef, 0xbb, 0xbf]));
  const rows = bytes.subarray(3).toString('utf8').split('\r\n');
  expect(rows.pop()).toBe('');
  expect(rows.shift()).toBe('Лист;Источник;Минута;План, шт;Прогноз годных, шт;Ручной факт, шт;Отклонение, шт;Причина;Выпуск годных, шт;ВПП модели, с;Себестоимость, ₽/шт;Прибыль, ₽;Статус выпуска');
  expect(rows.map(row => row.split(';').slice(0, 3))).toEqual(
    [2, 7, 20].map(minute => [second.name, 'Ручной факт', String(minute)]),
  );
  expect(rows[0]).toBe('Вторая смена;Ручной факт;2;1;1;0;-1;"Пауза; ""А""";;;;;');
  const middle = rows[1]!.split(';');
  expect(middle[3]).toBe(expectedPlan);
  expect(middle[5]).toBe('');
  const last = rows.at(-1)!.split(';');
  expect(last.slice(4, 9)).toEqual(['1', '', '', '', '']);
  expect(last.slice(10)).toEqual(['', '', 'Нет итогового ручного факта']);
});
