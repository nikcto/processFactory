// Run with Node after preparing the browser harness. Keep its original mixed-version
// suite intact, but exercise geometry independently on a valid v3 document.
import { mkdir, readFile, writeFile } from 'node:fs/promises';
const dir = new URL('../target/browser/playback-v3/', import.meta.url);
const source = await readFile(new URL('../e2e/buffer-playback.spec.ts', dir), 'utf8');
const fixture = '  sheet.shiftConfig.initialWipByEdge = { [sheet.edges[0]!.id]: 0,';
if (source.split(fixture).length !== 2) throw Error('Review Q0 geometry fixture before running');
await mkdir(dir, { recursive: true });
await writeFile(new URL('valid-document.spec.ts', dir), source
  .replace("'./helpers'", "'../e2e/helpers'")
  .replace(fixture, '  sheet.schemaVersion = project.schemaVersion;\n' + fixture));
await writeFile(new URL('playwright.config.ts', dir),
  "import base from '../playwright.config'; export default { ...base, testDir: '.' };\n");
