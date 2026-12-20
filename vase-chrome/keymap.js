// The prefix bindings, mirroring the vase keymap one layer down: browser tabs for tabs, tab groups for stacks.

/** Whether this is macOS, where the primary modifier is ⌘ instead of Ctrl. */
export const mac = /Mac/.test(globalThis.navigator?.platform ?? '');

/** The bottom-left physical key: ⌘ on macOS (Karabiner maps it there), Ctrl on Windows. */
export function primary(e, isMac = mac) {
  return isMac ? e.metaKey && !e.ctrlKey && !e.altKey : e.ctrlKey && !e.metaKey && !e.altKey;
}

// Keys match `KeyboardEvent.key`, so a shifted key is its shifted character: `<` is ⇧, and `!` is ⇧1.
const digits = (cmd, label) => Array.from({ length: 9 }, (_, i) => [String(i + 1), cmd, label, i + 1]);

/** [key, command, help label, argument?] for the prefix. */
export const OUTER = [
  ['c', 'newTab', 'new tab'],
  ['.', 'nextTab', 'next tab'],
  [',', 'prevTab', 'previous tab'],
  ...digits('selectTab', 'jump to tab n'),
  ['l', 'lastTab', 'last-used tab'],
  ['<', 'moveTabLeft', 'move the tab left'],
  ['>', 'moveTabRight', 'move the tab right'],
  ['w', 'switcher', 'tab switcher'],
  ['!', 'breakTab', 'move the tab into its own window'],
  ['x', 'closeTab', 'close the tab'],
  ['s', 'group', 'group the tab / new tab in its group'],
  ['[', 'groupPrev', 'previous tab in the group'],
  [']', 'groupNext', 'next tab in the group'],
  ['?', 'help', 'this list'],
];

/** The outer table with the tab keys redirected at the tab group, as vase's inner prefix does at a stack. */
export const INNER = [
  ...OUTER.filter(([k]) => !['.', ',', '<', '>', ...'123456789'].includes(k)),
  ['.', 'groupNext', 'next tab in the group'],
  [',', 'groupPrev', 'previous tab in the group'],
  ...digits('selectGroupTab', 'jump to tab n of the group'),
  ['<', 'groupMoveLeft', 'move the tab left in the group'],
  ['>', 'groupMoveRight', 'move the tab right in the group'],
  ['t', 'renameGroup', 'rename the group'],
];

/** The command a key press after the prefix resolves to, `null` for an unbound key, `undefined` for a bare modifier. */
export function resolve(e, inner, isMac = mac) {
  if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) return undefined;
  // The prefix again sends it through, like tmux `send-prefix`. Chrome's own ⌘e can't be triggered from an extension.
  if (primary(e, isMac) && e.key.toLowerCase() === (inner ? 'e' : 'a')) return inner ? null : { cmd: 'selectAll' };
  if (e.ctrlKey || e.metaKey || e.altKey) return null;
  const hit = (inner ? INNER : OUTER).find(([k]) => k === e.key);
  return hit ? { cmd: hit[1], n: hit[3] } : null;
}
