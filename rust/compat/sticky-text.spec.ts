import { expect, test } from '@playwright/test';
import { guest, importSynthetic, menuAction, nativeDocument, projectFixture, revision, waitRevision } from './helpers';

test('@guest multiline sticky retains the full text on Escape, blur and reload', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  const header = 'Первая смена';
  const tail = 'Проверить комплектацию перед началом работы. '.repeat(6) + '\n\nКонец заметки.';
  const original = header + '\n' + tail;
  project.sheets[0]!.stickies.push({ id: 'sticky-test', x: 320, y: 365, text: original });
  await importSynthetic(page, project);
  const before = await revision(page);
  const note = page.locator('.process-canvas [data-entity-id="sticky-test"]');
  const field = page.getByRole('textbox', { name: 'Текст', exact: true });
  await note.click();
  await expect(field).toHaveValue(original);

  const insertLine = async (line: string) => {
    await field.focus();
    await field.evaluate((el: HTMLTextAreaElement, pos) => el.setSelectionRange(pos, pos), header.length);
    await field.press('Enter');
    await expect(field).toBeFocused();
    await page.keyboard.insertText(line);
    const edited = header + '\n' + line + '\n' + tail;
    await expect(field).toHaveValue(edited);
    return edited;
  };
  await insertLine('Отменённая правка');
  await field.press('Escape');
  await expect(field).toHaveValue(original);
  expect(await revision(page)).toBe(before);

  const saved = await insertLine('Проверено мастером');
  await field.blur();
  await waitRevision(page, before + 1);
  expect((await nativeDocument(page)).sheets[0]!.stickies[0]!.text).toBe(saved);
  await page.reload();
  await note.click();
  await expect(field).toHaveValue(saved);
});

test('@guest заметка: граница в 10 000 символов, сохранение с клавиатуры и исходные переводы строк', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  const original = 'Сырьё\r\nОбработка\rСборка';
  project.sheets[0]!.stickies.push({ id: 'long-note', x: 320, y: 365, text: original });
  await importSynthetic(page, project);
  const before = await revision(page);
  await page.locator('.process-canvas [data-entity-id="long-note"]').click();
  const field = page.getByRole('textbox', { name: 'Текст', exact: true });
  const saved = async () => (await nativeDocument(page)).sheets[0]!.stickies[0]!.text;
  await field.focus();
  await field.blur();
  const limit = '🛠'.repeat(9998) + '\nЯ';
  await field.fill(limit + '!');
  await field.press('Control+s');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await expect(field).toHaveValue(limit + '!');
  expect(await saved()).toBe(original);
  expect(await revision(page)).toBe(before);
  await field.fill(limit);
  await field.press('Meta+s');
  await waitRevision(page, before + 1);
  await expect(field).toHaveAttribute('aria-invalid', 'false');
  expect(await saved()).toBe(limit);
});

test('@guest Смена заметки щелчком на холсте сохраняет предыдущий текст', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  project.sheets[0]!.stickies.push(
    { id: 'sticky-a', x: 100, y: 380, text: 'Первая' },
    { id: 'sticky-b', x: 450, y: 380, text: 'Вторая' },
  );
  await importSynthetic(page, project);
  const before = await revision(page);
  const sticky = (id: string) => page.locator('.process-canvas [data-entity-id="sticky-' + id + '"]');
  const field = page.getByRole('textbox', { name: 'Текст', exact: true });
  await sticky('a').click();
  await field.fill('Проверено\nСмена 1');
  await sticky('b').click();
  await expect(field).toHaveValue('Вторая');
  await waitRevision(page, before + 1);
  expect((await nativeDocument(page)).sheets[0]!.stickies.map(item => item.text)).toEqual(['Проверено\nСмена 1', 'Вторая']);
  await page.reload();
  await sticky('a').click();
  await expect(field).toHaveValue('Проверено\nСмена 1');
});

test('@guest Отмена создания заметки удаляет недоступный невалидный черновик', async ({ page }) => {
  await guest(page);
  const project = projectFixture();
  await importSynthetic(page, project);
  const before = await revision(page);
  await page.getByRole('button', { name: 'Стикер', exact: true }).click();
  await page.locator('.process-canvas').click({ position: { x: 350, y: 450 } });
  await waitRevision(page, before + 1);
  const created = (await nativeDocument(page)).sheets[0]!.stickies[0]!;
  expect(created).toBeTruthy();
  await page.locator('.process-canvas [data-entity-id="' + created.id + '"]').click();
  const field = page.getByRole('textbox', { name: 'Текст', exact: true });
  await field.fill('Я'.repeat(10001));
  await field.press('Control+s');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  const dirty = () => page.evaluate(() => {
    const event = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  });
  await expect.poll(dirty).toBe(true);
  await menuAction(page, 'Правка', 'Отменить');
  await waitRevision(page, before + 2);
  expect((await nativeDocument(page)).sheets[0]!.stickies).toHaveLength(0);
  await expect.poll(dirty).toBe(false);
  await menuAction(page, 'Правка', 'Повторить');
  await waitRevision(page, before + 3);
  expect((await nativeDocument(page)).sheets[0]!.stickies).toEqual([created]);
  await expect.poll(dirty).toBe(false);
});
