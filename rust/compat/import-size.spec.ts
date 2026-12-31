import { expect, test } from '@playwright/test';
import { canonicalJsonBytes } from '../src/app/canonicalJsonBytes';
import { guest, nativeDocument, nativeOwnerSnapshot, projectFixture } from './helpers';

for (const bytes of [2_000_000, 2_000_001]) {
  test('@guest Canonical byte limit after guest import normalization: ' + bytes, async ({ page }) => {
    test.setTimeout(120_000);
    await guest(page);
    const doc = projectFixture();
    doc.id = '12345678-1234-1234-1234-123456789012';
    doc.updatedAt = '2026-12-30T00:00:00.000Z';
    doc.version = 1;
    delete doc.syncMetadata;
    const notes = doc.sheets[0]!.stickies = Array.from({ length: 201 }, (_, i) => ({
      id: 'note-' + i, x: 1e-7, y: 0.000001, text: '',
    }));
    let remaining = bytes - canonicalJsonBytes(doc);
    for (const note of notes) {
      const count = Math.min(4999, Math.floor(remaining / 2));
      note.text = 'я'.repeat(count);
      remaining -= count * 2;
      if (remaining === 1) { note.text += 'x'; remaining--; }
    }
    expect(canonicalJsonBytes(doc)).toBe(bytes);
    doc.id = 'p';
    doc.teamId = 'source-team';
    doc.version = 123;
    doc.updatedAt = '2026-12-30T00:00:00Z';
    doc.syncMetadata = { localRevision: 123, serverVersion: 123, syncState: 'synced', lastSyncedAt: null };
    const buffer = Buffer.from(JSON.stringify(doc, null, 2));
    expect(buffer.length).toBeGreaterThan(2_000_000);
    await page.getByLabel('Импорт JSON', { exact: true }).setInputFiles({ name: 'size.json', mimeType: 'application/json', buffer });
    if (bytes > 2_000_000) {
      await expect(page.getByRole('alert').filter({ hasText: '2 000 000' })).toBeVisible();
      expect((await nativeOwnerSnapshot(page)).projects).toEqual([]);
    } else {
      await expect(page.locator('.editor-layout')).toBeVisible();
      const saved = await nativeDocument(page);
      expect(saved.teamId).toBe('guest');
      expect(saved.sheets[0]!.stickies).toEqual(notes);
    }
  });
}
