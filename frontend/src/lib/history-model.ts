import type { HistoryEntry, HistorySource } from '../types/sniplet';

export const MAX_HISTORY_ITEMS = 50;

export function capToMax50(entries: HistoryEntry[] | null | undefined): HistoryEntry[] {
  if (!Array.isArray(entries)) return [];
  return entries.slice(0, MAX_HISTORY_ITEMS);
}

export function filterEntries(
  entries: HistoryEntry[] | null | undefined,
  source: HistorySource = 'all',
): HistoryEntry[] {
  const list = capToMax50(entries);
  if (!source || source === 'all') {
    return list;
  }
  return list.filter((item) => item.source === source);
}

export function formatSourceLabel(source: HistorySource): string {
  switch (source) {
    case 'region':
      return '区域';
    case 'window':
      return '窗口';
    case 'fullscreen':
      return '全屏';
    case 'scroll':
      return '滚动';
    default:
      return String(source || '未知');
  }
}

export function formatTimestamp(ms: number): string {
  if (!ms) return '';
  const d = new Date(Number(ms));
  if (Number.isNaN(d.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export class HistoryBoardModel {
  entries: HistoryEntry[] = [];
  sourceFilter: HistorySource = 'all';

  constructor(initialEntries: HistoryEntry[] = []) {
    this.setEntries(initialEntries);
  }

  setEntries(entries: HistoryEntry[] | null | undefined): HistoryEntry[] {
    this.entries = capToMax50(entries);
    return this.entries;
  }

  filterBySource(source: HistorySource): HistoryEntry[] {
    this.sourceFilter = source || 'all';
    return this.filteredEntries();
  }

  filteredEntries(): HistoryEntry[] {
    return filterEntries(this.entries, this.sourceFilter);
  }

  removeById(id: string): HistoryEntry[] {
    this.entries = this.entries.filter((item) => item.id !== id);
    return this.entries;
  }

  count(): number {
    return this.entries.length;
  }
}
