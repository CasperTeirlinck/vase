// The service worker: runs the commands the page resolves, and tracks the last-used tab for prefix-l.

const tabsOf = (windowId) => chrome.tabs.query({ windowId });
const groupTabs = async (tab) => (tab.groupId === -1 ? [] : (await tabsOf(tab.windowId)).filter((t) => t.groupId === tab.groupId));

async function activate(tabId) {
  const tab = await chrome.tabs.update(tabId, { active: true });
  await chrome.windows.update(tab.windowId, { focused: true });
}

/** Select the tab `delta` steps from `tab` in `tabs`, wrapping. */
async function cycle(tabs, tab, delta) {
  const i = tabs.findIndex((t) => t.id === tab.id);
  if (i !== -1) await activate(tabs[(i + delta + tabs.length) % tabs.length].id);
}

/** Move `tab` one step within `tabs`, stopping at the ends. */
async function shift(tabs, tab, delta) {
  const to = tabs[tabs.findIndex((t) => t.id === tab.id) + delta];
  if (to) await chrome.tabs.move(tab.id, { index: to.index });
}

const COMMANDS = {
  newTab: (tab) => chrome.tabs.create({ windowId: tab.windowId, index: tab.index + 1 }),
  nextTab: async (tab) => cycle(await tabsOf(tab.windowId), tab, 1),
  prevTab: async (tab) => cycle(await tabsOf(tab.windowId), tab, -1),
  selectTab: async (tab, n) => {
    const t = (await tabsOf(tab.windowId))[n - 1];
    if (t) await activate(t.id);
  },
  lastTab: async () => {
    const { mru = [] } = await chrome.storage.session.get('mru');
    if (mru[1] !== undefined) await activate(mru[1]);
  },
  moveTabLeft: async (tab) => shift(await tabsOf(tab.windowId), tab, -1),
  moveTabRight: async (tab) => shift(await tabsOf(tab.windowId), tab, 1),
  breakTab: (tab) => chrome.windows.create({ tabId: tab.id }),
  closeTab: (tab) => chrome.tabs.remove(tab.id),
  group: async (tab) => {
    if (tab.groupId === -1) return chrome.tabs.group({ tabIds: tab.id });
    const t = await chrome.tabs.create({ windowId: tab.windowId, index: tab.index + 1 });
    await chrome.tabs.group({ tabIds: t.id, groupId: tab.groupId });
  },
  groupNext: async (tab) => cycle(await groupTabs(tab), tab, 1),
  groupPrev: async (tab) => cycle(await groupTabs(tab), tab, -1),
  selectGroupTab: async (tab, n) => {
    const t = (await groupTabs(tab))[n - 1];
    if (t) await activate(t.id);
  },
  groupMoveLeft: async (tab) => shift(await groupTabs(tab), tab, -1),
  groupMoveRight: async (tab) => shift(await groupTabs(tab), tab, 1),
  renameGroup: (tab, title) => tab.groupId !== -1 && chrome.tabGroups.update(tab.groupId, { title }),
  activate: (_, tabId) => activate(tabId),
  focusWindow: (_, windowId) => chrome.windows.update(windowId, { focused: true }),
  // Overlays open in the top frame, wherever the prefix was pressed.
  view: (tab, view) => chrome.tabs.sendMessage(tab.id, { view }, { frameId: 0 }),
  tabs: async (tab) => ({
    windows: await chrome.windows.getAll({ populate: true, windowTypes: ['normal'] }),
    groups: await chrome.tabGroups.query({}),
    tabId: tab.id,
  }),
  groupTitle: async (tab) => (tab.groupId === -1 ? null : (await chrome.tabGroups.get(tab.groupId)).title),
};

// The tab the key was pressed in is the sender, so a command acts there rather than on a guess at the active tab.
chrome.runtime.onMessage.addListener(({ cmd, n }, { tab }, reply) => {
  Promise.resolve(COMMANDS[cmd](tab, n)).then(reply, () => reply());
  return true;
});

chrome.commands.onCommand.addListener(async (command, tab) => {
  if (command === 'inner-prefix' && tab) await chrome.tabs.sendMessage(tab.id, { arm: 'inner' });
});

/** Update the most-recently-used tab ids, kept in session storage because the service worker is stopped when idle. */
async function remember(update) {
  const { mru = [] } = await chrome.storage.session.get('mru');
  await chrome.storage.session.set({ mru: update(mru) });
}
const touch = (tabId) => remember((mru) => [tabId, ...mru.filter((id) => id !== tabId)].slice(0, 3)); // one spare for a closed tab

chrome.tabs.onActivated.addListener(({ tabId }) => touch(tabId));
chrome.tabs.onRemoved.addListener((tabId) => remember((mru) => mru.filter((id) => id !== tabId)));
chrome.windows.onFocusChanged.addListener(async (windowId) => {
  if (windowId === chrome.windows.WINDOW_ID_NONE) return;
  const [tab] = await chrome.tabs.query({ active: true, windowId });
  if (tab) await touch(tab.id);
});
