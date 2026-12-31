import { expect, test, type Page } from '@playwright/test';
import { createTeam, guest, mainMenu, nativeOwnerSnapshot, projectId } from './helpers';

const example = (page: Page) => page.getByRole('button', { name: 'Открыть пример', exact: true });

async function checkExample(page: Page) {
  await expect(page.locator('.editor-layout')).toBeVisible();
  await expect(page.locator('.project-badge-btn')).toContainText('Сборка насосов');
  await expect(page.getByRole('tab', { name: /До улучшения/ })).toHaveAttribute('aria-selected', 'false');
  await expect(page.getByRole('tab', { name: /После улучшения/ })).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('button', { name: 'Сравнить листы', exact: true }).click();
  const output = page.getByRole('region', { name: 'Сравнение смен' }).getByRole('row', { name: /Выпуск годных/ });
  await expect(output.getByRole('cell').nth(0)).toHaveText(/^7([,.]0+)?$/);
  await expect(output.getByRole('cell').nth(1)).toHaveText(/^10([,.]0+)?$/);
  await page.getByRole('button', { name: /К схеме/ }).click();
  await expect(page.locator('.editor-layout')).toBeVisible();
}

test('@guest example starts a fresh copy without replacing the edited project', async ({ page }) => {
  await guest(page);
  await example(page).click();
  await checkExample(page);
  const id = projectId(page);
  await page.getByRole('tab', { name: /До улучшения/ }).click();
  const documents = async () => (await nativeOwnerSnapshot(page)).projects.map(item => item.document);
  await expect.poll(async () => (await documents()).some(doc => doc.id === id && doc.activeSheetId === doc.compareBaselineSheetId)).toBe(true);
  await mainMenu(page);
  const menu = page.getByRole('navigation', { name: 'Главное меню' });
  await menu.getByText('Файл', { exact: true }).click();
  await menu.getByRole('button', { name: 'Открыть шаблон' }).click();
  await example(page).click();
  await checkExample(page);
  const copy = projectId(page);
  expect(copy).not.toBe(id);
  await page.reload();
  await expect(page.locator('.editor-layout')).toBeVisible();
  expect(projectId(page)).toBe(copy);
  const saved = await documents();
  expect(saved).toHaveLength(2);
  const original = saved.find(doc => doc.id === id)!;
  expect(original.activeSheetId).toBe(original.compareBaselineSheetId);
  expect(saved.find(doc => doc.id === copy)!.compareBaselineSheetId).not.toBe(original.compareBaselineSheetId);
});

test('@live example opens for the same team in a fresh browser context', async ({ page, browser }) => {
  await createTeam(page);
  await example(page).click();
  await checkExample(page);
  const url = page.url();
  const context = await browser.newContext({ storageState: { cookies: await page.context().cookies(), origins: [] } });
  try {
    const fresh = await context.newPage();
    await fresh.goto(url);
    await checkExample(fresh);
    expect(projectId(fresh)).toBe(projectId(page));
  } finally {
    await context.close();
  }
});

test('@guest mobile selection stays visible when focusing a step and opening its properties', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await guest(page);
  await example(page).click();
  const step = page.locator('.rust-node[aria-label="Сборка насоса"]');
  await step.click();
  await expect(step).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('heading', { name: 'Выбрано: Сборка насоса' })).toBeVisible();
  await page.getByRole('button', { name: 'К выделенному' }).click();
  const canvas = page.locator('svg.process-canvas');
  await expect.poll(async () => (await step.boundingBox())?.width ?? 0).toBeGreaterThan(120);
  const box = (await step.boundingBox())!;
  const view = (await canvas.boundingBox())!;
  expect(Math.abs((box.x + box.width / 2) - (view.x + view.width / 2))).toBeLessThan(2);
  expect(Math.abs((box.y + box.height / 2) - (view.y + view.height / 2))).toBeLessThan(2);
  await page.getByRole('button', { name: 'Свойства', exact: true }).click();
  const panel = page.locator('dialog[data-editor-drawer="inspector"][open]');
  await expect(panel).toBeVisible();
  await expect(panel.getByLabel('Название', { exact: true })).toHaveValue('Сборка насоса');
  await page.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);
  await expect(step).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Вписать', exact: true }).click();
  await expect.poll(async () => (await step.boundingBox())?.width ?? Infinity).toBeLessThan(box.width);
  await expect(step).toHaveAttribute('aria-pressed', 'true');
});

for (const width of [320, 390]) {
  test('@guest phone comparison keeps all three values visible at ' + width, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 320 ? 720 : 844 });
    await guest(page);
    await example(page).click();
    await page.getByRole('button', { name: 'Сравнить листы', exact: true }).click();
    const panel = page.getByRole('region', { name: 'Сравнение смен' });
    const output = panel.getByRole('row', { name: /Выпуск годных/ });
    await expect(output).toBeVisible();
    const cells = output.getByRole('cell');
    await expect(cells).toHaveCount(3);
    await expect(cells.nth(0)).toContainText('7');
    await expect(cells.nth(1)).toContainText('10');
    await expect(cells.nth(2)).toContainText('3');
    await output.scrollIntoViewIfNeeded();
    for (const cell of await cells.all()) await expect(cell).toBeInViewport({ ratio: 0.99 });
    const finalRow = panel.getByRole('row').last();
    await finalRow.scrollIntoViewIfNeeded();
    await expect(finalRow).toBeInViewport({ ratio: 0.99 });
    expect(await page.evaluate(() => {
      const doc = document.documentElement;
      return Math.max(doc.scrollWidth - innerWidth, doc.scrollHeight - innerHeight);
    })).toBeLessThanOrEqual(1);
  });
}
