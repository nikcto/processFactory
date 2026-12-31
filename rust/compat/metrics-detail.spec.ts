import { expect, test } from '@playwright/test';
import { guest, importProject, metrics, projectFixture } from './helpers';

test('@guest сравнение партий, способов передачи и НЗП сохраняет направление при смене активного листа', async ({ page }) => {
  const project = projectFixture({ stock: 4 });
  const base = project.sheets[0]!;
  base.nzpItems = [
    { id: 'part', name: 'Корпус', priceRub: 2, qtyStart: 0, qtyEnd: 5, isFastener: false },
    { id: 'bolt', name: 'Болт', priceRub: 1, qtyStart: 0, qtyEnd: 20, isFastener: true },
  ];
  const target = structuredClone(base);
  target.id = 'alternative';
  target.name = 'С тележкой';
  target.edges[1]!.method = 'Тележка';
  target.edges[1]!.batchSize = 2;
  target.nzpItems[0]!.qtyEnd = 3;
  project.sheets.push(target);
  project.compareBaselineSheetId = base.id;
  await guest(page);
  await importProject(page, project);
  await metrics(page);

  const table = page.getByRole('region', { name: 'Сравнение смен' });
  const cells = (name: string) => table.getByRole('row').filter({
    has: page.getByRole('rowheader', { name, exact: true }),
  }).getByRole('cell');
  const checkComparison = async () => {
    await expect(cells('НЗП без метизов, шт')).toHaveText(['5', '3', '-2']);
    await expect(cells('НЗП без метизов, ₽')).toHaveText(['10', '6', '-4']);
    await expect(cells('Передаточные партии, шт')).toHaveText(['1', '1, 2', '—']);
    await expect(cells('Способы передачи')).toHaveText(['Вручную', 'Вручную, Тележка', '—']);
  };
  await checkComparison();
  await page.getByRole('combobox', { name: 'Активный лист', exact: true }).selectOption({ label: target.name });
  await page.setViewportSize({ width: 320, height: 720 });
  await checkComparison();
  await expect.poll(() => table.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});

test('@guest БКИЗП показывает первичный выпуск, брак, доработку и простой рабочих мест', async ({ page }) => {
  const project = projectFixture({ stock: 4 });
  const config = project.sheets[0]!.shiftConfig;
  config.defectSequence = [false, true, false, false];
  config.reworkSequence = [false, false, true, false];
  await guest(page);
  await importProject(page, project);
  await metrics(page);

  const board = page.getByRole('region', { name: 'Стенд БКИЗП' });
  const quality = board.locator('summary').filter({ hasText: 'Качество' });
  await quality.click();
  await expect(board.getByText('Прогноз: первичный выпуск 4, брак 1, направлено на доработку 1.')).toBeVisible();
  await quality.click();
  await board.locator('summary').filter({ hasText: 'Персонал' }).click();
  // Four five-second cycles on one station over a 20-minute shift.
  await expect(board.getByText('Простой рабочих мест: 98,33 %.')).toBeVisible();
});
