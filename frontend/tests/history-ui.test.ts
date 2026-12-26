import { describe, expect, it } from 'vitest';
import {
  HistoryBoardModel,
  MAX_HISTORY_ITEMS,
  capToMax50,
  filterEntries,
  formatSourceLabel,
  formatTimestamp,
} from '../src/lib/history-model';
import type { HistoryEntry } from '../src/types/sniplet';

function makeEntries(total: number): HistoryEntry[] {
  const sources = ['region', 'window', 'fullscreen', 'scroll'];
  const list: HistoryEntry[] = [];
  for (let i = total; i >= 1; i--) {
    list.push({
      id: `entry-${i}`,
      created_at_ms: 1_700_000_000_000 + i * 1000,
      width: 320 + i,
      height: 240 + i,
      source: sources[(i - 1) % sources.length],
      file_path: `C:\\Users\\Test\\AppData\\Local\\Sniplet\\history\\entry-${i}.png`,
    });
  }
  return list;
}

describe('history-model', () => {
  it('HistoryBoardModel enforces 50-item cap on 55 input entries', () => {
    expect(MAX_HISTORY_ITEMS).toBe(50);

    const entries55 = makeEntries(55);
    expect(capToMax50(entries55).length).toBe(50);
    expect(capToMax50(null)).toEqual([]);

    const model = new HistoryBoardModel(entries55);
    expect(model.count()).toBe(50);
    expect(model.filteredEntries()[0].id).toBe('entry-55');
    expect(model.filteredEntries()[49].id).toBe('entry-6');
  });

  it('HistoryBoardModel filters by source kind and supports deletion and reuse lookup', () => {
    const model = new HistoryBoardModel(makeEntries(20));
    expect(model.count()).toBe(20);

    const regions = model.filterBySource('region');
    expect(regions.length).toBeGreaterThan(0);
    expect(regions.every((e) => e.source === 'region')).toBe(true);

    const scrolls = model.filterBySource('scroll');
    expect(scrolls.length).toBeGreaterThan(0);
    expect(scrolls.every((e) => e.source === 'scroll')).toBe(true);

    const all = model.filterBySource('all');
    expect(all.length).toBe(20);
    expect(filterEntries(makeEntries(55), 'window').every((e) => e.source === 'window')).toBe(true);

    const target = model.filteredEntries().find((e) => e.id === 'entry-18');
    expect(target).toBeDefined();
    expect(target?.width).toBe(338);

    model.removeById('entry-18');
    expect(model.count()).toBe(19);
    expect(model.filteredEntries().some((e) => e.id === 'entry-18')).toBe(false);
  });

  it('formatSourceLabel and formatTimestamp format UI metadata cleanly', () => {
    expect(formatSourceLabel('region')).toBe('区域');
    expect(formatSourceLabel('window')).toBe('窗口');
    expect(formatSourceLabel('fullscreen')).toBe('全屏');
    expect(formatSourceLabel('scroll')).toBe('滚动');
    expect(formatSourceLabel('custom')).toBe('custom');

    const formatted = formatTimestamp(1_700_000_000_000);
    expect(formatted).toMatch(/^\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    expect(formatTimestamp(0)).toBe('');
  });
});
