import { expect, test, type Page } from '@playwright/test';
import { createTeam, guest, nativeOwnerSnapshot, projectFixture, projectId } from './helpers';

const incoming = () => ({ name: 'slow.json', mimeType: 'application/json',
  buffer: Buffer.from(JSON.stringify(projectFixture({ name: 'Медленный импорт' }))) });

async function example(page: Page, team: boolean) {
  if (team) await createTeam(page); else await guest(page);
  await page.getByRole('button', { name: 'Открыть пример', exact: true }).click();
  await expect(page.locator('.editor-layout')).toBeVisible();
  const id = projectId(page);
  await expect.poll(async () => (await nativeOwnerSnapshot(page, '*')).projects.length).toBe(1);
  return id;
}

for (const team of [false, true]) {
  test((team ? '@live' : '@guest') + ' import context: opening another project cancels a pending file read', async ({ page }) => {
    const id = await example(page, team);
    await page.locator('.brand-home').click();
    const resume = page.locator('.projects-resume button');
    await expect(resume).toBeEnabled();
    let posts = 0;
    page.on('request', req => { if (req.method() === 'POST' && req.url().endsWith('/api/projects')) posts++; });
    await page.evaluate(() => {
      const original = File.prototype.text;
      File.prototype.text = async function () {
        const result = await original.call(this);
        await new Promise<void>(resolve => { (window as any).releaseRead = resolve; });
        return result;
      };
    });
    await page.getByLabel('Импорт JSON', { exact: true }).setInputFiles(incoming());
    await page.waitForFunction(() => typeof (window as any).releaseRead === 'function');
    await resume.click();
    await expect(page.locator('.editor-layout')).toBeVisible();
    await page.evaluate(async () => {
      (window as any).releaseRead();
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    expect(projectId(page)).toBe(id);
    expect((await nativeOwnerSnapshot(page, '*')).projects).toHaveLength(1);
    expect(posts).toBe(0);
  });
}

test('@live import context: a delayed create response cannot reopen a project after exiting', async ({ page }) => {
  await example(page, true);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let ready!: () => void;
  const created = new Promise<void>(resolve => { ready = resolve; });
  await page.route('**/api/projects', async route => {
    if (route.request().method() !== 'POST') return route.continue();
    const response = await route.fetch();
    expect(response.ok()).toBe(true);
    ready();
    await gate;
    await route.fulfill({ response });
  });
  await page.locator('#import-project').setInputFiles(incoming());
  await created;
  const target = page.getByRole('heading', { name: 'Проекты', exact: true });
  try {
    await page.locator('.brand-home').click();
    await expect(target).toBeVisible();
  } finally { release(); }
  await expect(page.getByRole('button', { name: 'Новый проект', exact: true })).toBeEnabled();
  await expect(page.getByText('Медленный импорт', { exact: true }).first()).toBeVisible();
  await expect(target).toBeVisible();
  expect(new URL(page.url()).hash).toBe('');
});
