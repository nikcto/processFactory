// Run from the project root after cargo build --manifest-path rust/Cargo.toml -p pf-engine.
// node --experimental-transform-types --disable-warning=ExperimentalWarning rust/crates/engine/tests/parity.mjs
import { registerHooks } from 'node:module';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { isDeepStrictEqual } from 'node:util';

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const target = new URL(specifier + '.ts', context.parentURL);
      if (existsSync(fileURLToPath(target))) return nextResolve(target.href, context);
    }
    return nextResolve(specifier, context);
  },
});
const { analyzeSheet } = await import('../../../../frontend/src/engine/analysis.ts');
const { createEmptySheet } = await import('../../../../frontend/src/data/defaultConfigs.ts');
const binary = process.env.PF_ENGINE_BINARY || fileURLToPath(new URL('../../../target/debug/pf-engine', import.meta.url));
// Pass --wasm to also compare the identical native input with the Rust example
// built by cargo build -p pf-engine --example parity_wasm --target wasm32-unknown-unknown.
const wasm = process.argv.includes('--wasm')
  ? (await WebAssembly.instantiate(readFileSync(new URL('../../../target/wasm32-unknown-unknown/debug/examples/parity_wasm.wasm', import.meta.url)))).instance.exports
  : null;
function analyzeWasm(sheet) {
  const bytes = new TextEncoder().encode(JSON.stringify(sheet));
  const input = wasm.reserve_input(bytes.length);
  new Uint8Array(wasm.memory.buffer, input, bytes.length).set(bytes);
  const result = wasm.analyze();
  return JSON.parse(new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, result, wasm.result_size())));
}
let failures = 0, passed = 0;
function check(sheet, label) {
  const expected = analyzeSheet(sheet);
  const run = spawnSync(binary, [], { input: JSON.stringify(sheet), encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 });
  if (run.error || run.status !== 0) throw new Error(label + ': ' + (run.error || run.stderr));
  const actual = JSON.parse(run.stdout);
  if (wasm && !isDeepStrictEqual(actual, analyzeWasm(sheet))) {
    throw new Error('Native/WASM mismatch for ' + label);
  }
  if (isDeepStrictEqual(expected, actual)) {
    passed++;
    return;
  }
  failures++;
  const keys = new Set([...Object.keys(expected), ...Object.keys(actual)]);
  console.error(label, [...keys].filter(k => !isDeepStrictEqual(expected[k], actual[k])));
}

// Deterministic combinations of fractional durations, finite supply, AND joins,
// logistics, capacity, personnel, explicit quality, manual marks and money.
for (let i = 0; i < 130; i++) {
  const sheet = createEmptySheet('s' + i);
  const [warehouse, operation] = sheet.nodes;
  warehouse.stockQty = i % 16;
  const config = sheet.shiftConfig;
  Object.assign(config, { durationMin: 2, controlMarkMinutes: [.5, 1, 1.5, 2],
    qualityYieldPct: 33.3333, timeUnitConfirmed: i % 4 !== 1 });
  operation.timeValue = (i % 7) * .33;
  operation.staff = 1 + i % 3;
  operation.executionMode = ['serial', 'parallel_independent', 'parallel_split'][i % 3];
  if (i % 3 === 2) {
    operation.elapsedCycleSec = 1.7;
    operation.cycleTimeSource = 'parallel_split_confirmed';
  }
  sheet.edges.forEach((edge, j) => {
    edge.method = i % 4 ? 'Тележка' : 'Вручную';
    edge.timeValue = ((i + j) % 11) * .17;
    edge.batchSize = 1 + (i + 2 * j) % 4;
    edge.bufferCapacity = i % 2 ? 1 + (i + j) % 5 : null;
  });
  if (i % 5 === 0) sheet.edges.push({ ...sheet.edges[0], id: 'branch', batchSize: 1 });
  config.initialWipByEdge = { [sheet.edges[0].id]: i % 3, [sheet.edges[1].id]: i % 2 };
  if (i % 11 === 0) config.defectSequence = [true, false];
  if (i % 7 === 0) config.reworkSequence = [false, true];
  Object.assign(sheet.finance, { logistCount: i % 3, shiftCountPerPeriod: i % 7 + 1,
    totalAreaSqm: i * .022, depreciationPeriodShifts: 1 + i * .1, revenuePerUnitRub: 1.005 });
  sheet.nzpItems = [{ id: 'abc', name: 'а', qtyStart: .12, qtyEnd: i * .042, isFastener: false, priceRub: .035 }];
  if (i % 9 === 0) {
    config.marksMode = 'manual';
    sheet.manualMarks = [{ minute: 2, fact: i * .133, plan: 3.3, reason: '' }];
  }
  check(sheet, 'mixed-' + i);
}
const mutations = {
  duplicate: s => s.nodes.push({ ...s.nodes[0] }),
  zeroTakt: s => s.shiftConfig.taktSec = 0,
  largeDuration: s => s.nodes[1].timeValue = 1e308,
  tinyTakt: s => s.shiftConfig.taktSec = 5e-324,
  largeCost: s => s.finance.tableCostRub = 1e16,
  allocation: s => s.finance.fixedOverheadAllocationFactor = 1.1,
  negative: s => s.finance.revenuePerUnitRub = -1,
  capacity: s => s.edges[0].bufferCapacity = 0,
  custom: s => s.shiftConfig.planProfile = 'custom',
  duration: s => s.nodes[1].timeValue = null,
  unit: s => s.edges[0].timeUnit = null,
  orphan: s => s.nodes[1].kind = 'step',
  staff: s => s.nodes[1].staff = 0,
  manual: s => s.shiftConfig.marksMode = 'manual',
  link: s => s.edges[0].to = 'broken',
  cycle: s => s.edges[1].to = s.edges[1].from,
  ref: s => s.nodes[1].kind = 'ref',
  zero: s => s.testDivZeroMode = true,
  quality: s => s.shiftConfig.defectSequence = s.shiftConfig.reworkSequence = [true],
  parallel: s => s.nodes[1].executionMode = 'parallel_split',
  empty: s => { s.nodes = []; s.edges = []; },
};
for (const [label, mutate] of Object.entries(mutations)) {
  const sheet = createEmptySheet('bad');
  sheet.nodes[0].stockQty = 2;
  mutate(sheet);
  check(sheet, label);
}
console.log(passed + '/' + (passed + failures) + ' extra complete analysis results match exactly');
if (wasm) console.log('Verified native/WASM equality for ' + (passed + failures) + ' cases');
if (failures) process.exitCode = 1;

