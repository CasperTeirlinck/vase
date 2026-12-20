import assert from 'node:assert/strict';
import test from 'node:test';

import { buildRows, filter, Switcher } from '../switcher.js';

const windows = [
  {
    id: 1,
    focused: true,
    tabs: [
      { id: 10, groupId: -1, title: 'GitHub', url: 'https://github.com' },
      { id: 11, groupId: 5, title: 'Docs', url: 'https://developer.chrome.com' },
      { id: 12, groupId: 5, title: 'Tab groups API', url: 'https://developer.chrome.com/tabGroups' },
    ],
  },
  { id: 2, focused: false, tabs: [{ id: 20, groupId: -1, title: 'Gmail', url: 'https://mail.google.com' }] },
];
const rows = buildRows(windows, [{ id: 5, title: 'Research', color: 'blue' }], 12);
const labels = (rs) => rs.map((r) => r.label);

test('rows nest tabs under their window and group', () => {
  assert.deepEqual(labels(rows), ['Window 1', 'GitHub', 'Research', 'Docs', 'Tab groups API', 'Window 2', 'Gmail']);
  assert.deepEqual(rows.map((r) => r.depth), [0, 1, 1, 2, 2, 0, 1]);
});

test('a filter keeps the headers above each match', () => {
  assert.deepEqual(labels(filter(rows, 'groups')), ['Window 1', 'Research', 'Tab groups API']);
  assert.deepEqual(labels(filter(rows, 'MAIL')), ['Window 2', 'Gmail']);
});

test('the switcher opens on the current tab and follows the vase grammar', () => {
  const sw = new Switcher(rows);
  assert.equal(sw.visible()[sw.selected].label, 'Tab groups API');
  sw.key({ key: 'j' });
  assert.equal(sw.visible()[sw.selected].label, 'Window 2');
  sw.key({ key: 'g' });
  sw.key({ key: 'g' });
  assert.equal(sw.selected, 0);
  assert.equal(sw.key({ key: '7' }).chosen.label, 'Gmail');
  sw.key({ key: '/' });
  for (const k of 'gmail') sw.key({ key: k });
  assert.equal(sw.key({ key: 'Enter' }).chosen.label, 'Window 2');
  assert.equal(sw.key({ key: 'Escape' }), 'redraw');
  assert.equal(sw.key({ key: 'Escape' }), 'cancel');
});
