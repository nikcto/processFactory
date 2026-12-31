import { expect, test, type Locator, type Page } from '@playwright/test';
import { guest } from './helpers';

test.use({ viewport: { width: 1440, height: 900 } });

const canvas = (page: Page) => page.locator('svg.process-canvas');
const assembly = (page: Page) => canvas(page).locator('.rust-node[aria-label="Сборка насоса"]');
const machineCard = (page: Page) => page.locator('.palette-cards').getByRole('button', { name: 'Станок', exact: true });

test.beforeEach(async ({ page }) => {
  await guest(page);
  await page.getByRole('button', { name: 'Открыть пример', exact: true }).click();
  await expect(assembly(page)).toBeInViewport();
  await expect(canvas(page)).toHaveAttribute('tabindex', '0');
});

function position(node: Locator) {
  return node.evaluate(el => {
    const matrix = (el as SVGGElement).transform.baseVal.getItem(0).matrix;
    return { x: matrix.e, y: matrix.f };
  });
}

// Resolve the intended point before placement: opening Properties can resize the canvas.
function scenePoint(svg: Locator, fractionX: number, fractionY: number) {
  return svg.evaluate((el, [fx, fy]) => {
    const rect = el.getBoundingClientRect();
    const matrix = el.querySelector<SVGGElement>(':scope > g[transform]')!.getScreenCTM()!;
    const offset = { x: Math.round(rect.width * fx), y: Math.round(rect.height * fy) };
    const client = new DOMPoint(rect.left + offset.x, rect.top + offset.y);
    const world = client.matrixTransform(matrix.inverse());
    return { offset, clientX: client.x, clientY: client.y, x: world.x, y: world.y, scale: matrix.a };
  }, [fractionX, fractionY]);
}

async function expectMachine(svg: Locator, point: { x: number; y: number }) {
  const machine = svg.locator('.rust-node.machine');
  await expect(machine).toHaveCount(1);
  const actual = await position(machine);
  // Half a 20-unit grid cell, plus rounding of browser pointer coordinates.
  expect(Math.abs(actual.x - point.x)).toBeLessThanOrEqual(12);
  expect(Math.abs(actual.y - point.y)).toBeLessThanOrEqual(12);
}

test('@guest arrow keys move selection by one or five cells, respect text input and undo one move', async ({ page }) => {
  const svg = canvas(page);
  const node = assembly(page);
  await node.click();
  await expect(node).toHaveAttribute('aria-pressed', 'true');
  const start = await position(node);
  await node.press('ArrowRight');
  const first = { x: start.x + 20, y: start.y };
  await expect.poll(() => position(node)).toEqual(first);
  await svg.press('Shift+ArrowUp');
  const second = { x: first.x, y: first.y - 100 };
  await expect.poll(() => position(node)).toEqual(second);

  const title = page.locator('.inspector-wrap').getByLabel('Название', { exact: true });
  await expect(title).toHaveValue('Сборка насоса');
  await title.focus();
  // End scrolls the document on macOS. Set the same caret position on every platform.
  await title.evaluate((input: HTMLInputElement) => input.setSelectionRange(input.value.length, input.value.length));
  await title.press('ArrowLeft');
  await expect(title).toBeFocused();
  expect(await title.evaluate(el => (el as HTMLInputElement).selectionStart)).toBe('Сборка насоса'.length - 1);
  expect(await position(node)).toEqual(second);
  await svg.press('Control+z');
  await expect.poll(() => position(node)).toEqual(first);
  await svg.press('Control+z');
  await expect.poll(() => position(node)).toEqual(start);
});

test('@guest Z, Enter and V zoom and select; Enter places a palette item at the canvas centre', async ({ page }) => {
  const svg = canvas(page);
  const centre = () => scenePoint(svg, 0.5, 0.5);
  const before = await centre();
  await svg.press('z');
  await expect(svg).toHaveAttribute('data-tool', 'zoom');
  await svg.press('Enter');
  await expect.poll(async () => (await centre()).scale).toBeGreaterThan(before.scale);
  await svg.press('v');
  await expect(svg).toHaveAttribute('data-tool', 'select');
  await machineCard(page).click();
  await expect(svg).toHaveAttribute('data-tool', 'add:machine');
  await expect(svg.locator('.rust-node.machine')).toHaveCount(0);
  const target = await centre();
  await svg.press('Enter');
  await expectMachine(svg, target);
  await expect(svg).toHaveAttribute('data-tool', 'select');
});

test('@guest wheel keeps the pointer anchored and dragging a palette item follows the zoomed coordinates', async ({ page }) => {
  const svg = canvas(page);
  const card = machineCard(page);
  await expect(card).toHaveAttribute('draggable', 'true');
  await page.getByTitle('Вернуть масштаб 100%', { exact: true }).click();
  const anchor = () => scenePoint(svg, 0.23, 0.32);
  const before = await anchor();
  await page.mouse.move(before.clientX, before.clientY);
  await page.mouse.wheel(0, -120);
  await expect.poll(async () => (await anchor()).scale).toBeGreaterThan(before.scale);
  const after = await anchor();
  expect(Math.abs(after.x - before.x)).toBeLessThan(2);
  expect(Math.abs(after.y - before.y)).toBeLessThan(2);

  const target = await scenePoint(svg, 0.69, 0.72);
  await card.dragTo(svg, { targetPosition: target.offset });
  await expectMachine(svg, target);
  await svg.press('Control+z');
  await expect(svg.locator('.rust-node.machine')).toHaveCount(0);
  await expect(assembly(page)).toBeVisible();
});
