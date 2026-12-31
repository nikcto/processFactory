/** Compare the original TypeScript engine with the Rust executable. Node >=24. */
import { registerHooks } from 'node:module';
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import path from 'node:path';

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const target = new URL(specifier, context.parentURL);
      if (!path.extname(target.pathname) && existsSync(fileURLToPath(target) + '.ts')) {
        return nextResolve(target.href + '.ts', context);
      }
    }
    return nextResolve(specifier, context);
  },
});

const root = fileURLToPath(new URL('../', import.meta.url));
const { analyzeSheet } = await import('../frontend/src/engine/analysis.ts');
const { createEmptySheet, createEmptyProject } = await import('../frontend/src/data/defaultConfigs.ts');
const { migrateProjectDocument } = await import('../frontend/src/types/domain.ts');
const cases = [];
const add = (name, sheet) => cases.push({ name, sheet });
add('default-unconfirmed', createEmptySheet('default'));
for (const filename of ['serial_and_branching', 'bottleneck_and_batch']) {
  const fixture = JSON.parse(readFileSync(path.join(root, `frontend/src/engine/__tests__/fixtures/${filename}.fixture.json`)));
  const document = { ...createEmptyProject('fixture', 'guest'), schemaVersion: fixture.inputSheet.schemaVersion, activeSheetId: fixture.inputSheet.id, sheets: [fixture.inputSheet] };
  add(filename, migrateProjectDocument(document).document.sheets[0]);
}
let seed = 20261230;
function random(max) { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed % max; }
for (let i = 0; i < 40; i++) {
  const sheet = createEmptySheet(`case-${i}`);
  sheet.shiftConfig.timeUnitConfirmed = true;
  sheet.shiftConfig.durationMin = 2;
  sheet.shiftConfig.controlMarkMinutes = [1, 2];
  sheet.nodes[0].stockQty = random(15);
  const operation = sheet.nodes[1];
  const output = sheet.nodes[2];
  const count = 1 + random(4);
  sheet.nodes = [sheet.nodes[0], ...Array.from({ length: count }, (_, j) => ({ ...operation, id: `op_${j}`, timeValue: random(30) })), output];
  const edge = sheet.edges[0];
  sheet.edges = sheet.nodes.slice(1).map((node, j) => ({ ...edge, id: `edge_${j}`, from: sheet.nodes[j].id, to: node.id, timeValue: random(3), batchSize: 1 }));
  if (i % 4 === 0 && count > 1) sheet.edges.push({ ...edge, id: 'branch', from: sheet.nodes[0].id, to: 'op_1', timeValue: 1 });
  if (i % 5 === 0) sheet.shiftConfig.qualityYieldPct = 80;
  if (i % 7 === 0) sheet.edges[1].bufferCapacity = 2;
  add(`generated-${i}`, sheet);
}
const invalid = structuredClone(cases[3].sheet);
invalid.edges.push({ ...invalid.edges[0], id: 'cycle', from: invalid.edges[0].to, to: invalid.edges[0].from });
add('invalid-cycle', invalid);
const manual = structuredClone(cases[3].sheet);
manual.shiftConfig.marksMode = 'manual';
manual.manualMarks = [{ minute: 1, plan: 2, fact: 1.5, reason: '' }, { minute: 2, plan: 4, fact: 3.5, reason: '' }];
add('manual-fractional', manual);

const { hierarchyProject } = await import('../frontend/e2e/hierarchy-fixtures.ts');
for (const name of ['fx-flat','fx-h','fx-h-c2-implicit','fx-q0','fx-q0-no-stock','fx-cascade-sole','fx-cascade-survivor','fx-limit-depth-32']) {
  for (const sheet of hierarchyProject(name).sheets) add(name+'-'+sheet.id,sheet);
}
const exportIndex = process.argv.indexOf('--export');
if (exportIndex >= 0) {
  const output = path.resolve(process.argv[exportIndex + 1]);
  mkdirSync(output, { recursive: true });
  for (const entry of cases) writeFileSync(path.join(output, entry.name + '.json'), JSON.stringify({ sheet: entry.sheet, expected: analyzeSheet(entry.sheet, '') }, null, 2));
  console.log(`Exported ${cases.length} original-engine reference cases to ${output}`);
  process.exit(0);
}
const binary = process.env.PF_ENGINE_BINARY || path.join(root, 'rust/target/debug/pf-engine');
if (!existsSync(binary)) throw new Error(`Build the Rust engine executable first: ${binary}`);
function differences(expected, actual, at = '') {
  if (Array.isArray(expected) !== Array.isArray(actual)) return [at + ': array shape mismatch'];
  if (expected === actual) return [];
  if (!expected || !actual || typeof expected !== 'object' || typeof actual !== 'object') return [`${at}: ${JSON.stringify(expected)} != ${JSON.stringify(actual)}`];
  const result = [];
  for (const key of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
    result.push(...differences(expected[key], actual[key], at ? `${at}.${key}` : key));
  }
  return result;
}
let failed = 0;
for (const { name, sheet } of cases) {
  const expected = analyzeSheet(sheet, '');
  const run = spawnSync(binary, [], { input: JSON.stringify(sheet), encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 });
  if (run.error || run.status !== 0) throw new Error(`${name}: ${run.error || run.stderr}`);
  const actual = JSON.parse(run.stdout);
  const diff = differences(expected, actual);
  if (diff.length) { failed++; console.error(`FAIL ${name} (${diff.length} differences)\n  ${diff.slice(0, 12).join('\n  ')}`); }
  else console.log(`PASS ${name}`);
}
console.log(`${cases.length - failed}/${cases.length} complete analysis results match`);
process.exitCode = failed ? 1 : 0;
