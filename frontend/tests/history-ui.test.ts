import { describe, expect, it } from 'vitest';
import {
  HistoryBoardModel,
  MAX_HISTORY_ITEMS,
  capToMax50,
  filterEntries,
  formatSourceLabel,
  formatTimestamp,
} from '../src/lib/history-model';
import {
  formatHotkeyStatusSummary,
  formatThemeModeLabel,
  getThemeModeIcon,
  isInteractiveTitlebarTarget,
} from '../src/views/HistoryView.vue';
import {
  LIGHTBOX_MAX_ZOOM,
  LIGHTBOX_MIN_ZOOM,
  clampLightboxZoom,
  normalizePreviewMode,
  parsePreviewQuery,
  parseQueryId,
  resolveAdjacentPreviewId,
  resolvePreviewIdAfterDelete,
  stepLightboxZoom,
} from '../src/views/PreviewView.vue';
import { formatFriendlyScrollError, shouldAutoHandoffScroll } from '../src/views/ScrollView.vue';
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

describe('unified preview & annotate window, theme & titlebar helpers', () => {
  it('clampLightboxZoom and stepLightboxZoom clamp within valid zoom bounds', () => {
    expect(clampLightboxZoom(1)).toBe(1);
    expect(clampLightboxZoom(0.01)).toBe(LIGHTBOX_MIN_ZOOM);
    expect(clampLightboxZoom(99)).toBe(LIGHTBOX_MAX_ZOOM);
    expect(clampLightboxZoom(Number.NaN)).toBe(1);

    expect(stepLightboxZoom(1, 'in')).toBe(1.25);
    expect(stepLightboxZoom(1, 'out')).toBe(0.8);
    expect(stepLightboxZoom(LIGHTBOX_MAX_ZOOM, 'in')).toBe(LIGHTBOX_MAX_ZOOM);
    expect(stepLightboxZoom(LIGHTBOX_MIN_ZOOM, 'out')).toBe(LIGHTBOX_MIN_ZOOM);
  });

  it('resolveAdjacentPreviewId navigates prev/next and stops at boundaries', () => {
    const list = makeEntries(3);
    expect(resolveAdjacentPreviewId(list, 'entry-3', -1)).toBeNull();
    expect(resolveAdjacentPreviewId(list, 'entry-3', 1)).toBe('entry-2');
    expect(resolveAdjacentPreviewId(list, 'entry-2', -1)).toBe('entry-3');
    expect(resolveAdjacentPreviewId(list, 'entry-2', 1)).toBe('entry-1');
    expect(resolveAdjacentPreviewId(list, 'entry-1', 1)).toBeNull();
    expect(resolveAdjacentPreviewId(list, 'missing', 1)).toBeNull();
    expect(resolveAdjacentPreviewId([], 'entry-1', 1)).toBeNull();
  });

  it('resolvePreviewIdAfterDelete advances to neighbor or closes when empty', () => {
    const list = makeEntries(3);
    expect(resolvePreviewIdAfterDelete(list, 'entry-3')).toBe('entry-2');
    expect(resolvePreviewIdAfterDelete(list, 'entry-2')).toBe('entry-1');
    expect(resolvePreviewIdAfterDelete(list, 'entry-1')).toBe('entry-2');
    expect(resolvePreviewIdAfterDelete(makeEntries(1), 'entry-1')).toBeNull();
    expect(resolvePreviewIdAfterDelete(list, 'missing')).toBeNull();
  });

  it('parseQueryId, normalizePreviewMode, and parsePreviewQuery parse URL params safely', () => {
    expect(parseQueryId('?id=abc-123')).toBe('abc-123');
    expect(parseQueryId('?foo=1&id=%20hist-42%20')).toBe('hist-42');
    expect(parseQueryId('?id=')).toBeNull();
    expect(parseQueryId('')).toBeNull();

    expect(normalizePreviewMode('annotate')).toBe('annotate');
    expect(normalizePreviewMode('preview')).toBe('preview');
    expect(normalizePreviewMode('unknown')).toBe('preview');
    expect(normalizePreviewMode(undefined)).toBe('preview');

    expect(parsePreviewQuery('?id=hist-1&mode=annotate')).toEqual({
      id: 'hist-1',
      mode: 'annotate',
    });
    expect(parsePreviewQuery('?id=hist-2&mode=ANNOTATE')).toEqual({
      id: 'hist-2',
      mode: 'annotate',
    });
    expect(parsePreviewQuery('?id=hist-3')).toEqual({
      id: 'hist-3',
      mode: 'preview',
    });
    expect(parsePreviewQuery('')).toEqual({
      id: null,
      mode: 'preview',
    });
  });

  it('isInteractiveTitlebarTarget distinguishes interactive elements from drag regions', () => {
    const buttonLike = {
      closest: (selector: string) => (selector.includes('button') ? {} : null),
    } as unknown as EventTarget;
    const headerDivLike = {
      closest: () => null,
    } as unknown as EventTarget;

    expect(isInteractiveTitlebarTarget(buttonLike)).toBe(true);
    expect(isInteractiveTitlebarTarget(headerDivLike)).toBe(false);
    expect(isInteractiveTitlebarTarget(null)).toBe(false);
  });

  it('formatThemeModeLabel and getThemeModeIcon map all ThemeMode values', () => {
    expect(formatThemeModeLabel('system')).toBe('跟随系统');
    expect(formatThemeModeLabel('light')).toBe('浅色');
    expect(formatThemeModeLabel('dark')).toBe('深色');

    expect(getThemeModeIcon('system')).toBe('monitor');
    expect(getThemeModeIcon('light')).toBe('sun');
    expect(getThemeModeIcon('dark')).toBe('moon');
  });

  it('formatHotkeyStatusSummary clearly distinguishes capture and history shortcuts', () => {
    expect(formatHotkeyStatusSummary('F1', 'F2', true, false)).toBe('F1 截图 · F2 历史');
    expect(formatHotkeyStatusSummary('F1', '', true, false)).toBe('F1 截图');
    expect(formatHotkeyStatusSummary('', 'F2', true, false)).toBe('F2 历史');
    expect(formatHotkeyStatusSummary('', '', true, false)).toBe('快捷键未绑定');
    expect(formatHotkeyStatusSummary('F1', 'F2', false, false)).toBe('F1 截图 · F2 历史 未注册');
    expect(formatHotkeyStatusSummary('F1', 'F2', true, true)).toBe('F1 截图 · F2 历史 (备选)');
  });
});

describe('scroll HUD error formatting & auto-handoff', () => {
  it('shouldAutoHandoffScroll triggers once when capture finishes without error', () => {
    expect(
      shouldAutoHandoffScroll(
        { active: false, finished: true, frames_captured: 4, error: null },
        false,
        false,
      ),
    ).toBe(true);
    expect(
      shouldAutoHandoffScroll(
        { active: true, finished: false, frames_captured: 2, error: null },
        false,
        false,
      ),
    ).toBe(false);
    expect(
      shouldAutoHandoffScroll(
        { active: false, finished: true, frames_captured: 2, error: 'stitch failed' },
        false,
        false,
      ),
    ).toBe(false);
    expect(
      shouldAutoHandoffScroll(
        { active: false, finished: true, frames_captured: 4, error: null },
        true,
        false,
      ),
    ).toBe(false);
    expect(
      shouldAutoHandoffScroll(
        { active: false, finished: true, frames_captured: 4, error: null },
        false,
        true,
      ),
    ).toBe(false);
    expect(shouldAutoHandoffScroll(null, false, false)).toBe(false);
  });

  it('formatFriendlyScrollError translates technical stitch and state errors to Chinese', () => {
    expect(
      formatFriendlyScrollError(
        'scroll stitch failed: failed to find confident overlap between frame 0 and frame 1',
      ),
    ).toContain('未找到有效的滚动重叠区域');

    expect(formatFriendlyScrollError({ code: 'not_found', message: 'no active scroll' })).toContain(
      '当前没有可导出的滚动截图',
    );

    expect(formatFriendlyScrollError({ code: 'cancelled', message: 'cancelled' })).toBe(
      '已取消操作',
    );

    expect(formatFriendlyScrollError('invalid region bounds')).toContain('截图选区无效');
    expect(formatFriendlyScrollError('错误: 权限不足')).toBe('权限不足');
    expect(formatFriendlyScrollError('unknown transport timeout')).toBe(
      '滚动截图失败：unknown transport timeout',
    );
  });
});
