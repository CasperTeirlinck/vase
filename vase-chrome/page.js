// Everything that runs in the page: the prefix, the scroll keys, and the switcher, help and rename overlays.

import { INNER, OUTER, mac, primary, resolve } from './keymap.js';
import { buildRows, Switcher } from './switcher.js';

// ponytail: three ~20px lines per press, like tmux `scroll-up -N 3`. The knob for a different feel.
const STEP = 60;

const send = (cmd, n) => chrome.runtime.sendMessage({ cmd, n });
const styles = fetch(chrome.runtime.getURL('overlay.css')).then((r) => r.text());

/** The armed prefix: its mode, `'outer'` or `'inner'`, and `end()` to disarm. */
let armed = null;
/** The open overlay: routes keys while it is up. */
let view = null;

addEventListener('keydown', onKey, true);
chrome.runtime.onMessage.addListener((msg) => {
  // Chrome takes ⌘E before the page, so the inner prefix arrives as a command. Every frame hears it, the focused one arms.
  if (msg.arm && document.hasFocus()) arm(msg.arm);
  // Views open in the top frame only, so a prefix pressed inside an iframe still gets a full-size overlay.
  if (msg.view && window === top) openView(msg.view);
});

function swallow(e) {
  e.preventDefault();
  e.stopImmediatePropagation();
}

function onKey(e) {
  // A reload of the extension leaves this copy behind in open tabs, unable to reach the service worker. Step aside.
  if (!chrome.runtime?.id) return removeEventListener('keydown', onKey, true);
  if (view) {
    // Keep keys from the page, but let typing reach the rename input: stopping propagation leaves the default action.
    e.stopImmediatePropagation();
    if (view.typing && e.key !== 'Enter' && e.key !== 'Escape') return;
    e.preventDefault();
    return view.key(e);
  }
  if (armed) {
    const inner = armed.mode === 'inner';
    const hit = resolve(e, inner);
    if (hit === undefined) return;
    swallow(e);
    // Give focus back first, so select all lands in the field the prefix was pressed in.
    armed.end();
    if (hit) dispatch(hit, inner);
    return;
  }
  if (primary(e) && e.key.toLowerCase() === 'a') {
    swallow(e);
    return arm('outer');
  }
  if (scrollChord(e)) {
    swallow(e);
    scroller().scrollBy({ top: e.key === 'ArrowUp' ? -STEP : STEP, behavior: 'instant' });
  }
}

function dispatch({ cmd, n }, inner) {
  if (cmd === 'selectAll') document.execCommand('selectAll');
  else if (['switcher', 'help', 'renameGroup'].includes(cmd)) send('view', { name: cmd, inner });
  else send(cmd, n);
}

/** Physical Ctrl + ↑/↓ outside a text field: ⌘ on macOS, or ⌥ after the Karabiner arrow exchange. Ctrl on Windows. */
function scrollChord(e) {
  if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return false;
  if (e.shiftKey || !(mac ? (e.metaKey || e.altKey) && !e.ctrlKey : primary(e))) return false;
  const t = e.composedPath()[0];
  return !(t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
}

/** The innermost element under the viewport centre that scrolls vertically, so web apps with an inner pane scroll too. */
function scroller() {
  for (let n = document.elementFromPoint(innerWidth / 2, innerHeight / 2); n && n !== document.body; n = n.parentElement) {
    if (n.scrollHeight > n.clientHeight && /auto|scroll|overlay/.test(getComputedStyle(n).overflowY)) return n;
  }
  return document.scrollingElement ?? document.documentElement;
}

function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

/** Mount a shadow-rooted host, so neither the page's styles nor ours leak across. */
function mount(className) {
  const host = el('vase-overlay');
  // Open, so Vimium and similar key handlers find the focused sink inside and pass keys through, as in a text field.
  const shadow = host.attachShadow({ mode: 'open' });
  const style = el('style');
  styles.then((css) => (style.textContent = css));
  const box = el('div', { className });
  const sink = el('input', { className: 'sink', tabIndex: -1 });
  shadow.append(style, box, sink);
  document.documentElement.append(host);
  return { host, shadow, box, sink };
}

/** The focused element, looking inside open shadow roots. */
function focused() {
  let n = document.activeElement;
  while (n?.shadowRoot?.activeElement) n = n.shadowRoot.activeElement;
  return n;
}

/** Take focus into `mounted` until `release`, calling `onLeave` if it goes elsewhere first (Vimium blurs it on Esc). */
function capture({ shadow, sink }, onLeave) {
  const prev = focused();
  const leave = (e) => !shadow.contains(e.relatedTarget) && onLeave();
  shadow.addEventListener('focusout', leave);
  sink.focus({ preventScroll: true });
  return () => {
    shadow.removeEventListener('focusout', leave);
    prev?.focus?.({ preventScroll: true });
  };
}

function arm(mode) {
  armed?.end();
  const mounted = mount('armed');
  mounted.box.textContent = mode === 'inner' ? (mac ? '⌘e' : 'Ctrl+E') : mac ? '⌘a' : 'Ctrl+A';
  const current = { mode };
  const release = capture(mounted, () => current.end());
  current.end = () => {
    if (armed !== current) return;
    armed = null;
    release();
    mounted.host.remove();
  };
  armed = current;
}

function openView({ name, inner }) {
  view?.close();
  const mounted = mount('box');
  // Drop keys until the view is drawn.
  const current = { key: () => {} };
  const release = capture(mounted, () => current.close());
  current.close = () => {
    if (view !== current) return;
    view = null;
    release();
    mounted.host.remove();
  };
  view = current;
  if (name === 'switcher') switcher(mounted.box, current);
  else if (name === 'help') help(mounted.box, current, inner);
  else rename(mounted.box, current);
}

async function switcher(box, current) {
  const { windows, groups, tabId } = await send('tabs');
  const sw = new Switcher(buildRows(windows, groups, tabId));
  const query = el('div', { className: 'query' });
  const list = el('ol', { className: 'switcher' });
  box.replaceChildren(query, list);

  const draw = () => {
    query.textContent = sw.searching || sw.query ? `/${sw.query}` : '';
    list.replaceChildren(
      ...sw.visible().map((r, i) => {
        const icon = r.kind === 'tab' ? el('img', { src: favicon(r.url) }) : el('span', { className: 'dot', style: `background:${r.color ?? 'transparent'}` });
        const row = el('li', { className: `${r.kind}${r.current ? ' current' : ''}${i === sw.selected ? ' selected' : ''}` }, el('span', { className: 'num', textContent: i < 9 ? i + 1 : '' }), icon, el('span', { className: 'label', textContent: r.label }));
        row.style.paddingLeft = `${r.depth * 16 + 8}px`;
        return row;
      }),
    );
    list.querySelector('.selected')?.scrollIntoView({ block: 'nearest' });
  };
  current.key = (e) => {
    const out = sw.key(e);
    if (out === 'cancel') current.close();
    else if (out === 'redraw') draw();
    else if (out.chosen) {
      current.close();
      out.chosen.kind === 'window' ? send('focusWindow', out.chosen.windowId) : send('activate', out.chosen.tabId);
    }
  };
  draw();
}

function favicon(pageUrl) {
  const url = new URL(chrome.runtime.getURL('/_favicon/'));
  url.searchParams.set('pageUrl', pageUrl ?? '');
  url.searchParams.set('size', '16');
  return url.href;
}

function help(box, current, inner) {
  const rows = (inner ? INNER : OUTER).filter(([k]) => !'23456789'.includes(k));
  box.append(el('dl', { className: 'help' }, ...rows.flatMap(([k, , label]) => [el('dt', { textContent: k === '1' ? '1–9' : k }), el('dd', { textContent: label })])));
  current.key = () => current.close();
}

async function rename(box, current) {
  const title = await send('groupTitle');
  if (title === null) return current.close();
  const input = el('input', { value: title, placeholder: 'group name' });
  box.append(input);
  input.focus();
  input.select();
  current.typing = true;
  current.key = (e) => {
    current.close();
    if (e.key === 'Enter') send('renameGroup', input.value);
  };
}
