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

  removeByIds(ids: readonly string[]): HistoryEntry[] {
    const removeSet = new Set(ids);
    this.entries = this.entries.filter((item) => !removeSet.has(item.id));
    return this.entries;
  }

  count(): number {
    return this.entries.length;
  }
}

export interface HistorySelectionState {
  active: boolean;
  selectedIds: Set<string>;
  anchorId: string | null;
}

export function createSelectionState(): HistorySelectionState {
  return {
    active: false,
    selectedIds: new Set<string>(),
    anchorId: null,
  };
}

export function isSelectionModeActive(state: HistorySelectionState): boolean {
  return state.active || state.selectedIds.size > 0;
}

export function toggleSelectionItem(
  state: HistorySelectionState,
  entries: readonly HistoryEntry[],
  id: string,
  shiftKey = false,
): HistorySelectionState {
  const clickedIndex = entries.findIndex((entry) => entry.id === id);
  if (clickedIndex < 0) return state;

  const nextSelected = new Set(state.selectedIds);

  if (shiftKey && state.anchorId) {
    const anchorIndex = entries.findIndex((entry) => entry.id === state.anchorId);
    if (anchorIndex >= 0) {
      const start = Math.min(anchorIndex, clickedIndex);
      const end = Math.max(anchorIndex, clickedIndex);
      for (let i = start; i <= end; i++) {
        nextSelected.add(entries[i].id);
      }
      return {
        active: true,
        selectedIds: nextSelected,
        anchorId: state.anchorId,
      };
    }
  }

  if (nextSelected.has(id)) {
    nextSelected.delete(id);
  } else {
    nextSelected.add(id);
  }

  return {
    active: true,
    selectedIds: nextSelected,
    anchorId: id,
  };
}

export function toggleSelectAll(
  state: HistorySelectionState,
  entries: readonly HistoryEntry[],
): HistorySelectionState {
  if (entries.length === 0) {
    return createSelectionState();
  }
  const allSelected = entries.every((entry) => state.selectedIds.has(entry.id));
  if (allSelected) {
    return {
      active: true,
      selectedIds: new Set<string>(),
      anchorId: null,
    };
  }
  return {
    active: true,
    selectedIds: new Set(entries.map((entry) => entry.id)),
    anchorId: entries[entries.length - 1]?.id ?? null,
  };
}

export function pruneSelection(
  state: HistorySelectionState,
  entries: readonly HistoryEntry[],
): HistorySelectionState {
  if (entries.length === 0) {
    return createSelectionState();
  }
  const validIds = new Set(entries.map((entry) => entry.id));
  const nextSelected = new Set<string>();
  for (const id of state.selectedIds) {
    if (validIds.has(id)) {
      nextSelected.add(id);
    }
  }
  const nextAnchor = state.anchorId && validIds.has(state.anchorId) ? state.anchorId : null;
  return {
    active: state.active,
    selectedIds: nextSelected,
    anchorId: nextAnchor,
  };
}

export function getOrderedSelectedIds(
  entries: readonly HistoryEntry[],
  selectedIds: ReadonlySet<string>,
): string[] {
  if (selectedIds.size === 0 || entries.length === 0) return [];
  const ordered: string[] = [];
  for (const entry of entries) {
    if (selectedIds.has(entry.id)) {
      ordered.push(entry.id);
    }
  }
  return ordered;
}

export function formatBatchCopyToast(count: number): string {
  if (count <= 1) {
    return '已复制到剪贴板';
  }
  return `已复制 ${count} 张截图，可直接粘贴到微信或文件夹`;
}

export function formatBatchDeleteToast(count: number): string {
  return `已删除 ${count} 张截图`;
}
