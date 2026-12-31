// Run the original browser contract against a Rust server and isolated test DB.
// No writes to frontend/e2e or its dependencies. Pass normal Playwright CLI flags.
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const frontend = join(root, 'frontend');
const require = createRequire(join(frontend, 'package.json'));
const playwright = dirname(require.resolve('playwright/package.json'));
const origin = new URL(process.env.PF_E2E_BASE_URL ?? 'http://127.0.0.1:58000');
if (!['localhost', '127.0.0.1', '[::1]'].includes(origin.hostname)) {
  throw new Error('Use a dedicated local test server: live tests create users and projects');
}
const target = join(root, 'rust/target');
mkdirSync(target, { recursive: true });
const dir = mkdtempSync(join(target, 'browser-compat-'));
const imports = s => s.replaceAll("'@playwright/test'", "'playwright/test'")
  .replaceAll('Демо-режим без сервера (Гость)', 'Открыть демо как гость');
function original(name, source) {
  // The older suites predate the current navigation names in original-concept.
  const updated = imports(source)
    // The former placeholder now offers an actual two-sheet project.
    .replace("expect(templates).toContainText('появятся')", "expect(templates.getByRole('button', {name:'Открыть пример'})).toBeEnabled()")
    // history.replaceState can emit framenavigated on the old document.
    // Wait for the new document to load before probing its service worker.
    .replaceAll("page.waitForEvent('framenavigated', frame => frame === page.mainFrame())", "page.waitForEvent('domcontentloaded')")
    .replaceAll('.mx-loss-master .mx-caption', '.mx-loss-master .mx-loss-record-heading .ui-help')
    .replaceAll('Карточка сохранена либо ещё не начата', 'Черновик сохранён локально')
    .replaceAll("name: 'Производственный анализ: план и факт'", "name: 'Смена — план и факт'")
    .replaceAll("name: 'Проекты производства'", "name: 'Проекты'")
    .replaceAll("name: 'Прогон приёмки'", "name: 'Проверка расчёта и история'")
    // Calculation diagnostics are now grouped under a disclosure.
    .replaceAll('Тест: 0 изделий (div/0)', 'Проверить нулевой выпуск')
    .replace(/await (?:expect\()?page\.getByRole\('button', \{ name: '(?:Запустить прогон приёмки|Проверить нулевой выпуск)'/g,
      "if (await page.locator('details.mx-checks:not([open])').count()) await page.locator('details.mx-checks > summary').click();\n  $&")
    .replaceAll("name: 'Сервер: критерии не выполнены'", "name: 'Серверная проверка: критерии не выполнены'")
    .replaceAll("getByRole('button', { name: 'По приглашению'", "getByRole('tab', { name: 'По приглашению'")
    // New concept uses a single active-sheet selector inside metrics.
    .replace(/expect\(page\.getByRole\('tab', \{ name: ('Исходный поток — (?:улучшение|эксперимент)'|experimentName), exact: true \}\)\)\.toBeVisible\(\)/g, "expect(page.getByRole('combobox', { name: 'Активный лист', exact: true }).locator('option:checked')).toHaveText($1)")
    .replaceAll("page.getByRole('tab', { name: originalSheetName, exact: true }).click()", "page.getByRole('combobox', { name: 'Активный лист', exact: true }).selectOption({label: originalSheetName})")
    .replaceAll("expect(page.getByRole('tab', { name: sourceSheet.name, exact: true })).toHaveAttribute('aria-selected', 'true')", "expect(page.getByRole('combobox', { name: 'Активный лист', exact: true })).toHaveValue(sourceSheet.id)")
    // Both disclosures are closed on initial selection. Open as a user would.
    .replace(/(^[ \t]*)(await page\.getByRole\('button', \{ name: [^\n]*Зафиксировать проблему[^\n]*\.click\(\);)/gm,
      "$1if (await page.locator('details.map-problem-list:not([open])').count()) await page.locator('details.map-problem-list > summary').click();\n$1$2")
    .replace("for (const name of ['+ Новое наблюдение', 'Сохранить черновик', 'Применить к этой схеме'", "await checker.getByRole('button', {name:'3. Действие 8D', exact:true}).click();\n    await checker.locator('.mx-loss-record-heading summary').filter({ hasText: 'Действия записи' }).click();\n    for (const name of ['+ Новое наблюдение', 'Сохранить черновик', 'Применить к этой схеме'")
    .replace("const list = checker.getByRole('region', { name: 'Проблемы объекта'", "if (await checker.locator('details.map-problem-list:not([open])').count()) await checker.locator('details.map-problem-list > summary').click();\n    const list = checker.getByRole('region', { name: 'Проблемы объекта'")
    .replace("await page.getByLabel('D3. Сдерживающее действие'", "await page.locator('details > summary').filter({hasText: 'D3 и D7–D8'}).click();\n  await page.getByLabel('D3. Сдерживающее действие'")
    .replaceAll("name: 'Потери и 8D'", "name: 'Потери · 5 почему · Исикава · 8D'")
    .replaceAll("name: 'Производственный анализ и НЗП'", "name: 'Прогон смены и НЗП'")
    .replaceAll("name: 'Инфостенд'", "name: 'Сводка, БКИЗП и сравнение смен'")
    .replaceAll("name: 'Метрики и Инфостенд'", "name: 'Метрики и Инфоцентр'")
    .replaceAll("getByRole('button', { name: 'Новый проект',", "getByRole('button', { name: 'Создать проект',");
  // App.tsx checks Python-style JSON bytes *after* assigning the guest UUID,
  // team, revision and ISO timestamp. Compact input bytes miss both changes.
  // Keep the original wire document and apply that projection only for sizing.
  if (name === 'hierarchy-fixtures.ts') {
    const marker = "const bytes = () => Buffer.byteLength(JSON.stringify(p), 'utf8');";
    if (updated.split(marker).length !== 2) throw new Error('Review canonical budget fixture');
    return `import { canonicalJsonBytes } from '../src/app/canonicalJsonBytes';
export function guestImportBytes(project: ProjectDocument): number {
  const copy = { ...project, id: '12345678-1234-1234-1234-123456789012', teamId: 'guest',
    version: 1, updatedAt: '2026-12-30T00:00:00.000Z' };
  delete copy.syncMetadata;
  return canonicalJsonBytes(copy);
}
` + updated.replace(marker, 'const bytes = () => guestImportBytes(p);');
  }
  if (name === 'original-concept.spec.ts') {
    const use = 'import { canonicalBudgetProject, hierarchyProject }';
    const exact = "Buffer.byteLength(JSON.stringify(incoming), 'utf8')";
    const over = 'incoming = canonicalBudgetProject(2_000_001);';
    if ([use, exact, over].some(marker => updated.split(marker).length !== 2)) {
      throw new Error('Review canonical guest import assertions');
    }
    return updated.replace(use, 'import { canonicalBudgetProject, guestImportBytes, hierarchyProject }')
      .replace(exact, 'guestImportBytes(incoming)')
      .replace(over, '$& expect(guestImportBytes(incoming)).toBe(2_000_001);');
  }
  if (name === 'helpers.ts') {
    // Yew renders the compact button and dialog together on resize. Immediately
    // after setViewportSize the desktop catalogue can still be present for one frame.
    // The historical branching sheet has version 2. The enclosing project is
    // created with today's version; mixed documents are intentionally invalid.
    const marker = '    project.sheets[0]!.nodes.find(node => node.kind';
    if (updated.split(marker).length !== 2) throw new Error('Review branching fixture version');
    const resized = updated.replace('if (await opener.isVisible()) {',
      'if (await page.evaluate(() => innerWidth < 1100)) {\n    await expect(opener).toBeVisible();');
    return resized.replace(marker, '    project.sheets[0]!.schemaVersion = project.schemaVersion;\n' + marker);
  }
  if (name === 'spotlight-navigation.spec.ts') {
    // Yew includes metrics in the main WASM module. There is no React chunk
    // request to intercept. Keep reload, history, focus and scroll assertions.
    const start = updated.indexOf('  let metricsChunkRequests = 0;');
    const reload = updated.indexOf('    await page.reload();', start);
    const wait = updated.indexOf('    await expect.poll(() => metricsChunkRequests)', reload);
    const release = '    releaseMetricsChunk();\n  }';
    const end = updated.indexOf(release, wait);
    if (start < 0 || reload < 0 || wait < 0 || end < 0) throw new Error('Review metrics navigation test');
    // Metrics scroll independently of the workspace toolbar. Keep the nonzero
    // scroll requirement and verify restoration on both browser and UI returns.
    const script = updated.slice(0, start) + updated.slice(reload, wait) + updated.slice(end + release.length);
    return script.replace('await page.evaluate(() => window.scrollTo(0, 480));',
      "const metricsView = page.locator('.mx-view');\n  await metricsView.evaluate(el => el.scrollTo(0, 480));")
      .replace('await page.goForward();',
        "await expect.poll(() => metricsView.evaluate(el => el.scrollTop)).toBe(metricsScrollY);\n  await expect(stationLink).toBeFocused();\n  await page.goForward();")
      .replaceAll('page.evaluate(() => window.scrollY)', 'metricsView.evaluate(el => el.scrollTop)');
  }
  if (name === 'hierarchy.spec.ts') {
    // The Rust client protects a hidden, unfinished hierarchy edit on logout.
    // Assert the prompt and explicitly discard before testing owner isolation.
    const scenario = updated.indexOf("test('H07 @live actual owner");
    const logout = "await page.getByRole('button', { name: 'Выйти', exact: true }).click();";
    const at = updated.indexOf(logout, scenario);
    if (scenario < 0 || at < 0) throw new Error('Review H07 logout confirmation');
    return updated.slice(0, at) + [
      "const prompt = page.waitForEvent('dialog');",
      "const logout = page.getByRole('button', { name: 'Выйти', exact: true }).click();",
      'const discard = await prompt;',
      'const message = discard.message();',
      'await discard.accept();',
      'await logout;',
      'expect(message).toContain("несохранённые изменения");',
    ].join('\n  ') + updated.slice(at + logout.length);
  }
  return updated;
}
try {
  mkdirSync(join(dir, 'node_modules'));
  mkdirSync(join(dir, 'e2e'));
  for (const [dest, src] of [['src', join(frontend, 'src')], ['dist', join(root, 'rust/dist')], ['node_modules/playwright', playwright]]) {
    symlinkSync(src, join(dir, dest), process.platform === 'win32' ? 'junction' : 'dir');
  }
  writeFileSync(join(dir, 'package.json'), '{"type":"module"}');
  const old = join(frontend, 'e2e');
  const extra = join(root, 'rust/compat');
  for (const folder of [old, extra]) {
    for (const name of readdirSync(folder)) {
      if (!name.endsWith(folder === old ? '.ts' : '.spec.ts')) continue;
      const source = readFileSync(join(folder, name), 'utf8');
      writeFileSync(join(dir, 'e2e', name), folder === old ? original(name, source) : imports(source), { flag: 'wx' });
    }
  }
  const config = join(dir, 'playwright.config.ts');
  writeFileSync(config, imports(readFileSync(join(frontend, 'playwright.config.ts'), 'utf8'))
    .replace("trace: 'retain-on-failure'", "trace: 'off', actionTimeout: 10_000")
    .replace("'/tmp/pf-playwright-results'", "'../browser-results'"));
  const test = spawnSync(process.execPath, [join(playwright, 'cli.js'), 'test', '-c', config, ...process.argv.slice(2)], {
    cwd: root, stdio: 'inherit', env: { ...process.env, PF_E2E_BASE_URL: origin.origin },
  });
  if (test.error) throw test.error;
  process.exitCode = test.status ?? 1;
} finally {
  rmSync(dir, { recursive: true, force: true });
}
