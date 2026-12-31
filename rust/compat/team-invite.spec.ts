import { randomUUID } from 'node:crypto';
import { expect, test, type Page } from '@playwright/test';
import { createTeam } from './helpers';

test.use({ trace: 'off', serviceWorkers: 'block' });

async function team(page: Page) {
  await page.getByRole('button', { name: 'Команда', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Команда', exact: true });
  await expect(dialog).toBeVisible();
  return dialog;
}

test('leader retries invites, copies a single-use code, checker joins by UI', async ({ page, browser }) => {
  const session = await createTeam(page);
  const path = '/api/teams/' + session.user.team_id + '/invites';
  await page.route(path, route => route.fulfill({ status: 503, json: { detail: 'Сервис недоступен' } }), { times: 1 });
  const dialog = await team(page);
  await dialog.getByRole('button', { name: 'Повторить загрузку' }).click();
  await expect(dialog.getByText('Приглашений пока нет')).toBeVisible();
  await dialog.getByLabel('Роль нового участника').selectOption('checker');
  await dialog.getByRole('button', { name: 'Создать приглашение' }).click();
  const code = dialog.getByLabel('Одноразовый код');
  await expect(code).toHaveJSProperty('readOnly', true);
  const invite = await code.inputValue();
  expect(invite.length).toBeGreaterThanOrEqual(8);
  const selected = () => code.evaluate((input: HTMLInputElement) => document.activeElement === input
    && input.selectionStart === 0 && input.selectionEnd === input.value.length);
  await code.focus();
  await expect.poll(selected).toBe(true);
  // Keep real invitation codes off the system clipboard, even on permission-granted profiles.
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', { configurable: true,
      value: { writeText: async () => { throw new DOMException('Denied', 'NotAllowedError'); } },
    });
  });
  const copy = dialog.getByRole('button', { name: 'Копировать' });
  await copy.click();
  await expect(dialog.getByRole('status')).toContainText('Выделите и скопируйте код из поля.');
  await expect.poll(selected).toBe(true);
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
      writeText: async (value: string) => {
        if (value !== document.querySelector<HTMLInputElement>('dialog input[readonly]')?.value) throw new Error('Wrong code');
      },
    } });
  });
  await copy.click();
  await expect(dialog.getByRole('status')).toHaveText('Код скопирован.');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);

  const context = await browser.newContext({ serviceWorkers: 'block' });
  try {
    const member = await context.newPage();
    await member.goto(new URL('/', page.url()).href);
    await member.getByRole('tab', { name: 'По приглашению' }).click();
    await member.getByLabel('Код приглашения', { exact: true }).fill(invite);
    await member.getByLabel('Логин команды', { exact: true }).fill('checker_' + Date.now().toString(36));
    await member.getByLabel('Пароль', { exact: true }).fill('Ck9-' + randomUUID());
    await member.getByRole('button', { name: 'Присоединиться', exact: true }).click();
    await expect(member.getByText(/Проверяющий · Только просмотр/)).toBeVisible();
    const info = await team(member);
    await expect(info.getByRole('button', { name: 'Создать приглашение' })).toHaveCount(0);
  } finally {
    await context.close();
  }
  await team(page);
  await expect(dialog.getByText('Использовано 1/1')).toBeVisible();
  await expect(code).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Создать приглашение' }).click();
  await expect(code).toBeVisible();
  const revoke = dialog.getByRole('button', { name: /^Отозвать приглашение: Аналитик/ });
  await revoke.click();
  await expect(revoke).toHaveText('Отозвано');
  await expect(revoke).toBeDisabled();
  await expect(code).toHaveCount(0);
});

test('late invite creation cannot reveal the code in a reopened team dialog', async ({ page }) => {
  const session = await createTeam(page);
  const dialog = await team(page);
  await expect(dialog.getByText('Приглашений пока нет')).toBeVisible();
  const path = '/api/teams/' + session.user.team_id + '/invites';
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let created!: () => void;
  const issued = new Promise<void>(resolve => { created = resolve; });
  await page.route(path, async route => {
    const response = await route.fetch();
    created();
    await gate;
    await route.fulfill({ response });
  }, { times: 1 });
  try {
    await dialog.getByRole('button', { name: 'Создать приглашение' }).click();
    await issued;
    await dialog.getByRole('button', { name: 'Закрыть', exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await team(page);
    await expect(dialog.getByText('Использовано 0/1')).toBeVisible();
    const late = page.waitForResponse(r => new URL(r.url()).pathname === path && r.request().method() === 'POST');
    release();
    const response = await late;
    expect(response.status()).toBe(201);
    await response.finished();
    await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
    await expect(dialog.getByLabel('Одноразовый код')).toHaveCount(0);
  } finally {
    release();
  }
});
