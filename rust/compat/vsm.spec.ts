import { expect, test } from '@playwright/test';
import { guest, importProject, projectFixture } from './helpers';

for (const width of [1440, 390]) {
  test('@guest КПСЦ: временная лестница одной детали, ' + width, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await guest(page);
    await importProject(page, projectFixture({ stock: 1 }));
    const ladder = page.getByRole('group', { name: 'Временная лестница' });
    await expect(ladder).toHaveCount(0);
    await page.getByRole('button', { name: 'КПСЦ', exact: true }).click();
    await expect(ladder).toContainText('Обработка: 5 компонент·с');
    await expect(ladder).toContainText('Ожидание и транспорт: 4 компонент·с');
    await expect(page.getByRole('status', { name: 'КПСЦ показан частично' })).toHaveCount(0);
    expect(await ladder.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.getByRole('button', { name: 'Схема', exact: true }).click();
    await expect(ladder).toHaveCount(0);
  });
}

test('@guest КПСЦ: разрыв, цикл, зависимая и отдельная операции ведут к источникам', async ({ page }) => {
  const project = projectFixture();
  const sheet = project.sheets[0]!;
  const first = sheet.edges[0]!;
  const output = sheet.nodes[2]!;
  sheet.nodes.push({ ...sheet.nodes[1]!, id: 'isolated', title: 'Отдельный стол' });
  sheet.edges.push(
    { ...first, id: 'return-path', from: first.to, to: first.from },
    { ...first, id: 'dangling', from: 'missing', to: output.id },
  );
  await guest(page);
  await importProject(page, project);
  await page.getByRole('button', { name: 'КПСЦ', exact: true }).click();
  await expect(page.getByRole('group', { name: 'Временная лестница' })).toContainText('Обработка: — компонент·с');
  const status = page.getByRole('status', { name: 'КПСЦ показан частично' });
  await status.getByText('Найти источник · 7').click();
  for (const [reason, id, attr] of [
    ['Связь в циклическом компоненте', 'return-path', 'edge'],
    ['Операция внутри цикла', first.to, 'entity'],
    ['Операция зависит от циклического участка', output.id, 'entity'],
    ['Отдельный компонент потока', 'isolated', 'entity'],
  ] as const) {
    const source = status.getByRole('button').filter({ hasText: reason }).filter({ hasText: '· ' + id });
    await source.click();
    await expect(page.locator('[data-' + attr + '-id="' + id + '"].selected')).toBeVisible();
    await expect(source).toHaveAttribute('aria-pressed', 'true');
  }
  const dangling = status.getByRole('button', { name: /Связь с отсутствующим объектом.*dangling/ });
  await dangling.click();
  await expect(dangling).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('[data-edge-id="dangling"]')).toHaveCount(0);
});
