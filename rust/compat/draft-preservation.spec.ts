import { expect, test, type Page } from '@playwright/test';
import { chooseObject, guest, importSynthetic, menuAction, nativeDocument, projectFixture, revision, syntheticFixture, waitRevision } from './helpers';

test.describe.configure({ mode: 'parallel' });

async function hasUnsavedDraft(page: Page): Promise<boolean> {
  return page.evaluate(() => {
    const event = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  });
}

const canvasEntity = (page: Page, id: string) => page.locator(`.process-canvas [data-entity-id=${JSON.stringify(id)}]`);

test('@guest Все четыре SOL поля сохраняют CRLF без правок, длинные строки и многострочный ввод', async ({ page }) => {
  await guest(page);
  const project = await syntheticFixture('fx-h');
  const fields = [
    { title: 'Действие A1', id: 'a1', label: 'Критерий качества', key: 'qualityCriterion' },
    { title: 'Действие A1', id: 'a1', label: 'Оснастка', key: 'tooling' },
    { title: 'Действие A1', id: 'a1', label: 'Навык', key: 'requiredSkill' },
    { title: 'Склад W', id: 'W', label: 'Правило хранения', key: 'storageRule' },
  ] as const;
  const original = 'Первая строка\r\nВторая строка\rТретья строка';
  const normalized = original.replaceAll('\r\n', '\n').replaceAll('\r', '\n');
  for (const spec of fields) project.sheets[0]!.nodes.find(node => node.id === spec.id)![spec.key] = original;
  await importSynthetic(page, project);
  const before = await revision(page);
  const expected = new Map<string, string>();

  for (const [index, spec] of fields.entries()) {
    await chooseObject(page, spec.title);
    const field = page.getByRole('textbox', { name: spec.label, exact: true });
    const saved = async () => (await nativeDocument(page)).sheets[0]!.nodes.find(node => node.id === spec.id)![spec.key];
    await expect(field).toHaveJSProperty('tagName', 'TEXTAREA');
    // An input event creates a real draft before the no-op commit.
    await field.fill(normalized);
    await field.blur();
    expect(await saved()).toBe(original);
    expect(await revision(page)).toBe(before + index);

    const composing = 'Незавершённый ввод\nОтменяемая строка';
    await field.fill(composing);
    // Synthetic events exercise the IME guard, not the operating system IME.
    await field.dispatchEvent('compositionstart', { data: 'ввод' });
    for (const key of [
      { key: 'Enter', code: 'Enter' },
      { key: 'Escape', code: 'Escape' },
      { key: 's', code: 'KeyS', ctrlKey: true },
      { key: 's', code: 'KeyS', metaKey: true },
    ]) {
      await field.dispatchEvent('keydown', { ...key, isComposing: true, bubbles: true, cancelable: true });
      await expect(field).toBeFocused();
      await expect(field).toHaveValue(composing);
    }
    await field.dispatchEvent('compositionend', { data: 'ввод' });
    expect(await revision(page)).toBe(before + index);
    await field.press('Escape');
    await expect(field).toHaveValue(normalized);
    await field.blur();
    expect(await saved()).toBe(original);
    expect(await revision(page)).toBe(before + index);

    const head = spec.label + ': ' + 'Я'.repeat(210);
    const tail = '🛠'.repeat(10001);
    await field.fill(head);
    await field.press('End');
    await field.press('Enter');
    await expect(field).toBeFocused();
    await page.keyboard.insertText(tail);
    await field.press('Enter');
    await page.keyboard.insertText('Последняя строка.');
    const edited = head + '\n' + tail + '\nПоследняя строка.';
    await expect(field).toHaveValue(edited);
    expect(await revision(page)).toBe(before + index);
    if (index === 2) await field.blur();
    else await field.press(index === 1 ? 'Meta+s' : 'Control+s');
    await waitRevision(page, before + index + 1);
    await expect(field).toHaveAttribute('aria-invalid', 'false');
    expect(await saved()).toBe(edited);
    expected.set(spec.key, edited);
  }

  await page.reload();
  for (const spec of fields) {
    await chooseObject(page, spec.title);
    await expect(page.getByRole('textbox', { name: spec.label, exact: true })).toHaveValue(expected.get(spec.key)!);
  }
  const storage = page.getByRole('textbox', { name: 'Правило хранения', exact: true });
  await storage.scrollIntoViewIfNeeded();
  await page.screenshot({ path: 'rust/target/sol-textarea-desktop.png', fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole('button', { name: 'Свойства', exact: true }).click();
  await expect(page.locator('dialog[data-editor-drawer="inspector"]')).toBeVisible();
  await storage.scrollIntoViewIfNeeded();
  const mobileBounds = (await storage.boundingBox())!;
  expect(mobileBounds.x).toBeGreaterThanOrEqual(0);
  expect(mobileBounds.x + mobileBounds.width).toBeLessThanOrEqual(390);
  await page.screenshot({ path: 'rust/target/sol-textarea-mobile.png', fullPage: true });
  expect(await revision(page)).toBe(before + fields.length);
});

test('@guest Невалидный числовой черновик ID со слешами и кавычками переживает Undo и Redo удаления другой сущности', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  const sheet = project.sheets[0]!;
  const warehouse = sheet.nodes.find(node => node.kind === 'warehouse')!;
  const oldId = warehouse.id;
  const id = 'draft/"quoted"/stock';
  warehouse.id = id;
  for (const edge of sheet.edges) {
    if (edge.from === oldId) edge.from = id;
    if (edge.to === oldId) edge.to = id;
  }
  const other = { id: 'draft/"quoted"', x: 320, y: 365, text: 'Удаляем только эту заметку' };
  sheet.stickies.push(other);
  await importSynthetic(page, project);
  const before = await revision(page);
  await chooseObject(page, 'Склад');
  const field = page.getByLabel('Доступно комплектов на начало смены', { exact: true });
  await field.fill('1,5');
  await field.press('Enter');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await expect.poll(() => hasUnsavedDraft(page)).toBe(true);
  await canvasEntity(page, other.id).click();
  page.once('dialog', dialog => dialog.accept());
  await page.locator('.inspector').getByRole('button', { name: 'Удалить', exact: true }).click();
  await waitRevision(page, before + 1);
  expect((await nativeDocument(page)).sheets[0]!.stickies).toEqual([]);

  for (const [offset, action, others] of [
    [2, 'Отменить', [other]],
    [3, 'Повторить', []],
  ] as const) {
    await menuAction(page, 'Правка', action);
    await waitRevision(page, before + offset);
    await chooseObject(page, 'Склад');
    await expect(field).toHaveValue('1,5');
    await expect(field).toHaveAttribute('aria-invalid', 'true');
    const persisted = (await nativeDocument(page)).sheets[0]!;
    expect(persisted.nodes.find(node => node.id === id)!.stockQty).toBe(4);
    expect(persisted.stickies).toEqual(others);
    await expect.poll(() => hasUnsavedDraft(page)).toBe(true);
  }
  await field.press('Escape');
  await expect(field).toHaveValue('4');
  await expect.poll(() => hasUnsavedDraft(page)).toBe(false);
  expect(await revision(page)).toBe(before + 3);
});

test('@guest Невалидный текстовый черновик ID со слешами и кавычками переживает Undo и Redo создания другой сущности', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  const existing = { id: 'notes/"quoted"/existing', x: 80, y: 365, text: 'Сохранённый текст\nВторая строка' };
  project.sheets[0]!.stickies.push(existing);
  await importSynthetic(page, project);
  const before = await revision(page);
  await page.getByRole('button', { name: 'Стикер', exact: true }).click();
  await page.locator('.process-canvas').click({ position: { x: 450, y: 450 } });
  await waitRevision(page, before + 1);
  const created = (await nativeDocument(page)).sheets[0]!.stickies.find(sticky => sticky.id !== existing.id)!;
  expect(created).toBeTruthy();
  await canvasEntity(page, existing.id).click();
  const field = page.getByRole('textbox', { name: 'Текст', exact: true });
  const invalid = 'Не терять этот черновик\n' + 'Я'.repeat(10001);
  await field.fill(invalid);
  await field.press('Control+s');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  expect(await revision(page)).toBe(before + 1);

  for (const [offset, action, others] of [
    [2, 'Отменить', []],
    [3, 'Повторить', [created]],
  ] as const) {
    await menuAction(page, 'Правка', action);
    await waitRevision(page, before + offset);
    await canvasEntity(page, existing.id).click();
    await expect(field).toHaveValue(invalid);
    await expect(field).toHaveAttribute('aria-invalid', 'true');
    const stickies = (await nativeDocument(page)).sheets[0]!.stickies;
    expect(stickies.find(sticky => sticky.id === existing.id)).toEqual(existing);
    expect(stickies.filter(sticky => sticky.id !== existing.id)).toEqual(others);
    await expect.poll(() => hasUnsavedDraft(page)).toBe(true);
  }
  await field.press('Escape');
  await expect(field).toHaveValue(existing.text);
  await expect.poll(() => hasUnsavedDraft(page)).toBe(false);
  expect(await revision(page)).toBe(before + 3);
});
