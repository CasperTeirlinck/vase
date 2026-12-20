// The prefix-w tab switcher: a tree of windows, tab groups and browser tabs, driven by the vase switcher grammar.

/** Flatten every window into rows: a window header, then its tabs, with a group header over each tab group. */
export function buildRows(windows, groups, currentTabId) {
  const byId = new Map(groups.map((g) => [g.id, g]));
  const rows = [];
  windows.forEach((w, i) => {
    rows.push({ kind: 'window', depth: 0, label: `Window ${i + 1}`, windowId: w.id, current: w.focused });
    let group = -1;
    for (const t of w.tabs) {
      if (t.groupId !== -1 && t.groupId !== group) {
        const g = byId.get(t.groupId);
        // A group row picks its first tab.
        rows.push({ kind: 'group', depth: 1, label: g?.title || 'Group', color: g?.color, windowId: w.id, tabId: t.id });
      }
      group = t.groupId;
      const depth = t.groupId === -1 ? 1 : 2;
      rows.push({ kind: 'tab', depth, label: t.title || t.url, url: t.url, windowId: w.id, tabId: t.id, current: t.id === currentTabId });
    }
  });
  return rows;
}

/** Keep the rows whose label or URL contains `query`, with the headers above each kept row. */
export function filter(rows, query) {
  const q = query.toLowerCase();
  if (!q) return rows;
  const keep = new Set();
  rows.forEach((r, i) => {
    if (!`${r.label} ${r.url ?? ''}`.toLowerCase().includes(q)) return;
    keep.add(i);
    for (let j = i, d = r.depth; d > 0 && j > 0; ) {
      j--;
      if (rows[j].depth < d) {
        keep.add(j);
        d = rows[j].depth;
      }
    }
  });
  return rows.filter((_, i) => keep.has(i));
}

/** The vase switcher grammar: `j`/`k` move, `gg`/`G` jump, `/` searches, a digit picks, `⏎` chooses, `esc` backs out. */
export class Switcher {
  constructor(rows) {
    this.rows = rows;
    this.query = '';
    this.searching = false;
    this.gPending = false;
    this.selected = Math.max(0, rows.findIndex((r) => r.kind === 'tab' && r.current));
  }

  visible() {
    return filter(this.rows, this.query);
  }

  /** Route a key press: `{ chosen: row }`, or `'cancel'`, `'redraw'` or `'ignored'`. */
  key(e) {
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
    const rows = this.visible();
    if (!this.searching && plain && /^[1-9]$/.test(e.key)) {
      const row = rows[Number(e.key) - 1];
      return row ? { chosen: row } : 'ignored';
    }
    if (e.key === 'Enter') return rows[this.selected] ? { chosen: rows[this.selected] } : 'cancel';
    if (e.key === 'Escape') {
      if (!this.searching) return 'cancel';
      this.searching = false;
      this.query = '';
      this.selected = 0;
      return 'redraw';
    }

    const g = e.key === 'g' && !this.searching;
    if (g && !this.gPending) {
      this.gPending = true;
      return 'redraw';
    }
    this.gPending = false;

    if (e.key === 'ArrowUp') this.step(-1, rows.length);
    else if (e.key === 'ArrowDown') this.step(1, rows.length);
    else if (g) this.selected = 0;
    else if (e.key === 'G' && !this.searching) this.selected = rows.length - 1;
    else if (this.searching) {
      if (e.key === 'Backspace') this.query = this.query.slice(0, -1);
      else if (plain && e.key.length === 1) this.query += e.key;
      else return 'ignored';
      this.selected = Math.min(this.selected, Math.max(0, this.visible().length - 1));
    } else if (!plain) return 'ignored';
    // w/s mirror k/j and space chooses, so the list is fully one-handed.
    else if (e.key === 'j' || e.key === 's') this.step(1, rows.length);
    else if (e.key === 'k' || e.key === 'w') this.step(-1, rows.length);
    else if (e.key === ' ') return rows[this.selected] ? { chosen: rows[this.selected] } : 'cancel';
    else if (e.key === '/') {
      this.searching = true;
      this.query = '';
    } else return 'ignored';
    return 'redraw';
  }

  step(delta, n) {
    if (n) this.selected = (this.selected + delta + n) % n;
  }
}
