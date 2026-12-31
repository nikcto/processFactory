import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { chooseObject, commit, createTeam, importProject, nativeOwnerSnapshot, ownerForSession, projectFixture, projectId } from './helpers';

test.use({ trace: 'off', serviceWorkers: 'allow', actionTimeout: 20_000 });

async function addSheet(page: Page) {
  await page.getByRole('button', { name: '+ Новый лист', exact: true }).click();
  await expect(page.getByRole('tab', { name: 'Лист 2', selected: true })).toBeVisible();
}

async function rename(request: APIRequestContext, path: string, headers: Record<string, string>, name: string) {
  const remote = await (await request.get(path, { headers })).json();
  const response = await request.put(path, { headers, data: {
    expected_version: remote.version, name, schema_version: remote.schema_version,
    active_sheet_id: remote.active_sheet_id, compare_baseline_sheet_id: remote.compare_baseline_sheet_id,
    sheets: remote.sheets,
  } });
  expect(response.status()).toBe(200);
}

for (const conflict of [false, true]) {
  test(conflict ? 'outbox: persistent 422 must expose another conflict and refresh other projects' : 'outbox: a missing project cannot starve the next project', async ({ page, context, request }) => {
    test.setTimeout(90_000);
    const session = await createTeam(page);
    const owner = await ownerForSession(session);
    const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
    const projects: { id: string; url: string }[] = [];
    try {
      await page.evaluate(async () => { await navigator.serviceWorker.ready; });
      const names = ['Первый проект', 'Второй проект'];
      if (conflict) names.push('Третий проект');
      for (const name of names) {
        if (projects.length) await page.goto('/');
        await importProject(page, projectFixture({ name }));
        await expect(page.getByRole('button', { name: 'Онлайн · синхронизировано' })).toBeVisible();
        projects.push({ id: projectId(page), url: page.url() });
      }
      projects.sort((a, b) => a.id < b.id ? -1 : 1);
      const missing = '/api/projects/' + projects[0]!.id;
      const surviving = '/api/projects/' + projects[1]!.id;
      await context.setOffline(true);
      for (const project of projects.slice(0, 2)) {
        await page.goto(project.url);
        await page.reload();
        await expect(page.getByRole('button', { name: 'Офлайн · локальная копия' })).toBeVisible();
        expect(projectId(page)).toBe(project.id);
        await addSheet(page);
        await expect.poll(async () => (await nativeOwnerSnapshot(page, owner)).outbox.some(x => x.operation.projectId === project.id)).toBe(true);
      }
      if (conflict) {
        await rename(request, surviving, headers, 'Изменения коллеги');
        await rename(request, '/api/projects/' + projects[2]!.id, headers, 'Новая версия третьего');
        let rejections = 0;
        await page.route('**' + missing, route => {
          if (route.request().method() !== 'PUT') return route.continue();
          rejections++;
          return route.fulfill({ status: 422, json: { detail: 'Проверка отклонена' } });
        });
        await context.setOffline(false);
        await page.getByRole('button', { name: 'Конфликт версий' }).click();
        await expect(page.getByRole('button', { name: 'Создать копию листа' })).toBeVisible();
        await expect.poll(async () => (await nativeOwnerSnapshot(page, owner)).projects.find(p => p.id === projects[2]!.id)?.document.name).toBe('Новая версия третьего');
        expect(rejections).toBeGreaterThan(0);
        expect((await nativeOwnerSnapshot(page, owner)).outbox.map(x => x.operation)).toEqual(expect.arrayContaining([
          expect.objectContaining({ projectId: projects[0]!.id, status: 'pending' }),
          expect.objectContaining({ projectId: projects[1]!.id, status: 'conflict' }),
        ]));
        return;
      }
      expect((await request.delete(missing, { headers })).status()).toBe(204);
      const updates: string[] = [];
      page.on('response', res => {
        if (res.request().method() === 'PUT') updates.push(new URL(res.url()).pathname);
      });
      await context.setOffline(false);
      await expect.poll(async () => (await nativeOwnerSnapshot(page, owner)).outbox.map(x => x.operation.projectId), { timeout: 20_000 }).toEqual([projects[0]!.id]);
      expect(updates.slice(0, 2)).toEqual([missing, surviving]);
      const remote = await (await request.get(surviving, { headers })).json();
      expect(remote.sheets).toHaveLength(2);
    } finally {
      await context.setOffline(false);
      for (const { id } of projects) await request.delete('/api/projects/' + id, { headers });
    }
  });

  test(conflict ? 'outbox: reject an orphaned card and move it to a copied sheet' : 'outbox: send a coalesced sheet before a new card after offline reload', async ({ page, context, request }) => {
    test.setTimeout(90_000);
    const session = await createTeam(page);
    const owner = await ownerForSession(session);
    const headers = { Authorization: 'Bearer ' + session.access_token, 'X-Requested-With': 'XMLHttpRequest' };
    await importProject(page);
    const path = '/api/projects/' + projectId(page);
    try {
      await page.evaluate(async () => { await navigator.serviceWorker.ready; });
      await page.reload();
      await expect(page.getByRole('button', { name: 'Онлайн · синхронизировано' })).toBeVisible();
      await context.setOffline(true);
      await addSheet(page);
      await chooseObject(page, 'Рабочее место 1');
      const closed = page.locator('details.map-problem-list:not([open]) > summary');
      if (await closed.count()) await closed.click();
      await page.getByRole('button', { name: 'Зафиксировать проблему', exact: true }).click();
      const form = page.getByRole('dialog', { name: 'Зафиксировать проблему' });
      await form.getByRole('combobox', { name: 'Вид потери (Muda)' }).selectOption('Ожидание');
      await form.getByRole('textbox', { name: 'Наблюдение' }).fill('Ожидание на новом листе');
      await form.getByRole('button', { name: 'Сохранить черновик' }).click();
      await expect(form).toBeHidden();
      await commit(page, 'Время', '11');
      await expect.poll(async () => {
        const { outbox } = await nativeOwnerSnapshot(page, owner);
        const rev = (kind: string) => outbox.find(x => x.operation.kind === kind)?.operation.localRevision;
        return outbox.length === 2 && rev('UPDATE_PROJECT')! > rev('SAVE_LOSS')!;
      }).toBe(true);
      await page.reload();
      await expect(page.getByRole('button', { name: 'Офлайн · локальная копия' })).toBeVisible();
      const original = (await nativeOwnerSnapshot(page, owner)).projects[0]!.document.activeSheetId;
      if (conflict) await rename(request, path, headers, 'Изменения коллеги');
      const methods: string[] = [];
      page.on('request', r => {
        if ([path, path + '/losses'].includes(new URL(r.url()).pathname) && r.method() !== 'GET') methods.push(r.method());
      });
      await context.setOffline(false);
      if (conflict) {
        const button = (name: string) => page.getByRole('button', { name, exact: true });
        await button('Конфликт версий').click();
        const before = await nativeOwnerSnapshot(page, owner);
        await button('Серверная версия').click();
        await button('Подтвердить решение графа').click();
        await expect(page.getByRole('dialog')).toContainText('карточка из очереди останется без листа');
        expect(await nativeOwnerSnapshot(page, owner)).toEqual(before);
        await button('Создать копию листа').click();
        await button('Подтвердить решение графа').click();
      }
      await expect.poll(async () => (await nativeOwnerSnapshot(page, owner)).outbox, { timeout: 20_000 }).toEqual([]);
      expect(methods).toEqual(conflict ? ['PUT', 'PUT', 'POST'] : ['PUT', 'POST']);
      const remote = await (await request.get(path, { headers })).json();
      if (conflict) {
        expect(remote.sheets[1].id).not.toBe(original);
        expect(remote.name).toBe('Изменения коллеги');
        expect((await nativeOwnerSnapshot(page, owner)).projects[0]!.document.losses).toMatchObject([{ sheetId: remote.sheets[1].id }]);
      }
      expect(remote.sheets[1].nodes[1].timeValue).toBe(11);
      expect(remote.losses).toMatchObject([{ sheetId: remote.sheets[1].id, observation: 'Ожидание на новом листе' }]);
    } finally {
      await context.setOffline(false);
      await request.delete(path, { headers });
    }
  });
}
