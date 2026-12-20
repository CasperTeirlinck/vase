import assert from 'node:assert/strict';
import test from 'node:test';

import { resolve } from '../keymap.js';

const key = (k, mods = {}) => ({ key: k, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods });

test('prefix keys resolve to tab commands', () => {
  assert.deepEqual(resolve(key('c'), false, true), { cmd: 'newTab', n: undefined });
  assert.deepEqual(resolve(key('3'), false, true), { cmd: 'selectTab', n: 3 });
  assert.deepEqual(resolve(key('<', { shiftKey: true }), false, true), { cmd: 'moveTabLeft', n: undefined });
  assert.equal(resolve(key('t'), false, true), null);
});

test('inner prefix redirects the tab keys at the group and keeps the rest', () => {
  assert.equal(resolve(key('.'), true, true).cmd, 'groupNext');
  assert.deepEqual(resolve(key('2'), true, true), { cmd: 'selectGroupTab', n: 2 });
  assert.equal(resolve(key('t'), true, true).cmd, 'renameGroup');
  assert.equal(resolve(key('w'), true, true).cmd, 'switcher');
});

test('the prefix twice sends select all on the primary modifier of each platform', () => {
  assert.equal(resolve(key('a', { metaKey: true }), false, true).cmd, 'selectAll');
  assert.equal(resolve(key('a', { ctrlKey: true }), false, false).cmd, 'selectAll');
  assert.equal(resolve(key('a', { ctrlKey: true }), false, true), null);
});

test('a bare modifier keeps the prefix armed', () => {
  assert.equal(resolve(key('Shift', { shiftKey: true }), false, true), undefined);
});
