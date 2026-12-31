import { expect, test, type Page } from '@playwright/test';
import {
  chooseObject, commit, guest, importSynthetic, nativeDocument, nativeOwnerSnapshot,
  projectFixture, projectId, revision, waitRevision,
} from './helpers';

const name = 'Сборка в двух вкладках';
const stock = 'Доступно комплектов на начало смены';
const project = (page: Page) => page.getByRole('button', { name, exact: true });

async function openTabs(editor: Page) {
  await guest(editor);
  const id = await importSynthetic(editor, projectFixture({ name }));
  await chooseObject(editor, 'Склад');
  await expect(editor.getByLabel(stock, { exact: true })).toHaveValue('4');
  const registry = await editor.context().newPage();
  await registry.goto('/');
  await expect(project(registry)).toBeVisible();
  return { registry, id };
}

async function deleteProject(registry: Page) {
  await registry.getByLabel('Действия проекта ' + name).click();
  await registry.getByRole('button', { name: 'Удалить', exact: true }).click();
  await registry.getByRole('button', { name: 'Удалить проект', exact: true }).click();
}

test('@guest A stale editor cannot recreate a project deleted in another tab', async ({ page }) => {
  const { registry } = await openTabs(page);
  await deleteProject(registry);
  const empty = registry.getByRole('heading', { name: 'Создайте первую модель процесса' });
  await expect(empty).toBeVisible();
  expect((await nativeOwnerSnapshot(registry)).projects).toEqual([]);

  await commit(page, stock, '17');
  const field = page.getByLabel(stock, { exact: true });
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await expect(field).toHaveValue('17');
  await registry.reload();
  await expect(empty).toBeVisible();
  await expect(registry.getByRole('button', { name: 'Продолжить', exact: true })).toHaveCount(0);
  expect((await nativeOwnerSnapshot(registry)).projects).toEqual([]);
});

test('@guest A stale project list cannot delete a newer revision saved in another tab', async ({ page }) => {
  const { registry, id } = await openTabs(page);
  const before = await revision(page);
  await commit(page, stock, '17');
  await waitRevision(page, before + 1);
  const updated = await nativeDocument(page);
  expect(updated.sheets[0]!.nodes.find(n => n.kind === 'warehouse')!.stockQty).toBe(17);

  await deleteProject(registry);
  await expect(registry.getByRole('dialog').getByRole('alert')).toContainText('Проект изменился');
  await registry.reload();
  await project(registry).click();
  await chooseObject(registry, 'Склад');
  await expect(registry.getByLabel(stock, { exact: true })).toHaveValue('17');
  expect(projectId(registry)).toBe(id);
  expect(await nativeDocument(registry)).toEqual(updated);
});
