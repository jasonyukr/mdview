'use strict';
const $ = i => document.getElementById(i), E = encodeURIComponent;
const ipc = (cmd, arg, value) => window.ipc.postMessage(JSON.stringify({cmd, arg, value, space: tab?.space.id}));
const get = async u => { const r = await fetch(u); if (!r.ok) throw r.status; return r.json(); };
const el = (t, c, s) => { const e = document.createElement(t); if (c) e.className = c; if (s != null) e.textContent = s; return e; };
const nfc = s => s.normalize('NFC'), root = document.documentElement;
const doc = $('doc'), sc = $('scroll'), tree = $('tree'), hits = $('hits'), q = $('q');
const sorter = new Intl.Collator(undefined, {numeric: true, sensitivity: 'base'});
const title = p => nfc(p.slice(p.lastIndexOf('/') + 1).replace(/\.md$/i, ''));
const folder = p => nfc(p.slice(0, Math.max(0, p.lastIndexOf('/'))));

// A space is an open vault (or a loose note with its neighbours); each tab shows one note of a space.
const spaces = new Map();
let tabs = [], tab = null; // tab: {space, hist: [{path, anchor, y}], at, side}
let vaults = [], cur = null, seq = 0, toc = [], loading = Promise.resolve();
const api = (name, args = '') => `/api/${name}?v=${tab.space.id}${args}`;
let ui = {theme: null, fs: null, side: true, aside: true, props: false, last: {}, open: {}};

let ob = {}; // appearance chosen in Obsidian
// A single file opened from outside a vault starts without the sidebar; showing it there is not saved.
const sideOn = () => tab?.space.loose ? tab.side : ui.side;
let saveT;
const save = () => { clearTimeout(saveT); saveT = setTimeout(() => ipc('ui', '', ui), 300); };
const dark = matchMedia('(prefers-color-scheme: dark)');
// Defaults here and in style.css are what a note gets when Obsidian was never used.
const size = () => ui.fs || Math.min(30, Math.max(10, +ob.baseFontSize || 16));
/** The classes Obsidian gives a note for the settings that affect reading. */
const reading = () => {
  const v = ob.view || {};
  return [v.readableLineLength && 'is-readable-line-width', v.rightToLeft && 'rtl', v.showIndentGuide && 'show-indentation-guide', v.showProperties && 'show-properties',
    v.foldHeading && 'allow-fold-headings', v.foldIndent && 'allow-fold-lists'].filter(Boolean);
};
const obBase = () => ({obsidian: 'dark', moonstone: 'light'})[ob.theme] || (dark.matches ? 'dark' : 'light');
const base = () => ui.theme || obBase();
// Snippets come after the app's own styles; one element each, so a broken file cannot spoil the next.
function restyle(o) {
  ob = o || {}; look();
  document.querySelectorAll('style.snippet').forEach(e => e.remove());
  for (const css of ob.css || []) document.head.append(el('style', 'snippet', css));
  drawIcons(true);
}
function toHsl(hex) {
  const m = /^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i.exec(hex || ''); if (!m) return null;
  const [r, g, b] = m.slice(1).map(x => parseInt(x, 16) / 255), hi = Math.max(r, g, b), lo = Math.min(r, g, b), d = hi - lo, l = (hi + lo) / 2;
  const h = !d ? 0 : hi === r ? ((g - b) / d + 6) % 6 : hi === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [(h * 60).toFixed(1), (d ? d / (1 - Math.abs(2 * l - 1)) * 100 : 0).toFixed(1) + '%', (l * 100).toFixed(1) + '%'];
}
function look() {
  const isDark = base() === 'dark', quote = f => f && f.split(',').map(x => JSON.stringify(x.trim())).join(',');
  root.classList.toggle('dark', isDark);
  document.body.classList.toggle('theme-dark', isDark); document.body.classList.toggle('theme-light', !isDark);
  const set = (k, v) => v ? root.style.setProperty(k, v) : root.style.removeProperty(k);
  const hsl = toHsl(ob.accentColor); ['h', 's', 'l'].forEach((k, i) => set('--accent-' + k, hsl && hsl[i]));
  document.body.classList.add(root.classList.contains('mac') ? 'mod-macos' : 'mod-linux');
  set('--mv-tab', ob.view?.tabSize); document.body.classList.toggle('readable', !!ob.view?.readableLineLength);
  set('--fs', size() + 'px'); set('--accent', ob.accentColor);
  set('--text-font', quote(ob.textFontFamily)); set('--mono-font', quote(ob.monospaceFontFamily)); set('--ui-font', quote(ob.interfaceFontFamily));
  document.body.classList.toggle('themed', !!ob.themed);
  document.body.classList.toggle('noside', !sideOn());
  document.body.classList.toggle('noaside', !ui.aside);
}
dark.addEventListener('change', () => { look(); recolour(); });

// ---------- vault & tree
let top_, byOrder;
/** The order chosen in Obsidian's file explorer. Folders always go by name. */
function order(s) {
  const o = s.look.view?.sortOrder || '', name = (a, b) => sorter.compare(title(a), title(b));
  if (o === 'alphabeticalReverse') return (a, b) => name(b, a);
  if (!s.times.length) return name;
  const t = new Map(listed(s).map((p, i) => [p, s.times[i]])), way = o.endsWith('Reverse') ? -1 : 1;
  return (a, b) => way * (t.get(b) - t.get(a)) || name(a, b);
}
const listed = s => [...s.notes, ...Object.keys(s.media), ...s.others];
function buildTree() {
  byOrder = order(tab.space);
  top_ = {dirs: new Map(), files: []};
  for (const p of listed(tab.space)) {
    const parts = p.split('/'); let n = top_;
    for (let i = 0; i < parts.length - 1; i++) {
      if (!n.dirs.has(parts[i])) n.dirs.set(parts[i], {dirs: new Map(), files: []});
      n = n.dirs.get(parts[i]);
    }
    n.files.push(p);
  }
  const y = tree.scrollTop;
  tree.replaceChildren(level(top_, '', 0));
  tree.scrollTop = y;
}
const opened = () => ui.open[tab.space.root] ||= [];
// Folder contents are only built when the folder is opened.
function level(node, prefix, d) {
  const f = document.createDocumentFragment();
  for (const [name, n] of [...node.dirs].sort((a, b) => sorter.compare(a[0], b[0]))) {
    const path = prefix + name, b = el('button', 'mv-row dir', nfc(name)), box = el('div');
    b.style.setProperty('--d', d); b.dataset.dir = path; b._toggle = on => {
      b.classList.toggle('open', on); b.setAttribute('aria-expanded', on);
      box.replaceChildren(...(on ? [level(n, path + '/', d + 1)] : []));
    };
    b._toggle(opened().includes(path));
    f.append(b, box);
  }
  for (const p of node.files.sort(byOrder)) {
    const b = el('button', 'mv-row' + (cur && p === cur.path ? ' on' : ''), title(p));
    b.style.setProperty('--d', d); b.dataset.n = p; if (!has(tab.space, p)) b.classList.add('mv-other'); f.append(b);
  }
  return f;
}
function reveal(path) {
  const parts = path.split('/').slice(0, -1); let p = '';
  for (const s of parts) {
    p += (p ? '/' : '') + s;
    if (!opened().includes(p)) { opened().push(p); tree.querySelector(`[data-dir="${CSS.escape(p)}"]`)?._toggle(true); }
  }
  tree.querySelector('.on')?.classList.remove('on');
  const r = tree.querySelector(`[data-n="${CSS.escape(path)}"]`);
  r?.classList.add('on'); r?.scrollIntoView({block: 'nearest'});
}
tree.onclick = e => {
  const b = e.target.closest('.mv-row'); if (!b) return;
  if (b.dataset.n) return follow(e, b.dataset.n);
  const p = b.dataset.dir, o = opened(), i = o.indexOf(p);
  i < 0 ? o.push(p) : o.splice(i, 1);
  b._toggle(i < 0); save();
};

// ---------- notes
const has = (s, p) => s.notes.includes(p) || p in s.media;
async function show(path, {anchor, y = 0, keep} = {}) {
  const n = ++seq;
  if (tab.space.media[path]) return view(path, keep);
  let d;
  try { d = await get(api('note', '&p=' + E(path))); } catch { if (n === seq) blank('This note is no longer in the vault'); return; }
  if (n !== seq) return;
  if (keep) y = sc.scrollTop;
  cur = d; toc = d.toc;
  doc.className = 'markdown-preview-view markdown-rendered ' + d.classes.join(' ');
  doc.classList.add(...reading());
  const sizer = el('div', 'markdown-preview-sizer markdown-preview-section');
  sizer.innerHTML = d.html; doc.replaceChildren(sizer);
  prepare(doc, d); folded = foldsOf(); hiding = false; fold(); drawIcons();
  $('words').textContent = d.words.toLocaleString() + ' words';
  ui.last[tab.space.root] = d.path;
  frame(keep);
  const back = y > 0 && !keep;
  sc.style.overflowAnchor = back ? 'none' : '';
  sc.scrollTop = y;
  loading = rest(d, n);
  if (anchor || y) { await jump(anchor, y, n); }
  if (back && n === seq) settle(y, n);
  if (!$('findbar').hidden) find(false);
}
/** Everything around the content: title, tab, outline, backlinks, sidebar. */
function frame(keep) {
  const p = cur.path;
  $('crumb').replaceChildren(folder(p) ? folder(p).replaceAll('/', ' / ') + ' / ' : '', el('b', '', title(p)));
  ipc('title', title(p)); save(); drawTabs();
  outline(); links(); if (!keep) reveal(p);
}
/** Shows an attachment instead of a note. */
function view(path, keep) {
  const kind = tab.space.media[path], e = el({image: 'img', pdf: 'iframe'}[kind] || kind);
  cur = {path, embeds: []}; toc = [];
  // The number makes an edited file load again.
  e.src = `/file/${tab.space.id}/${path.split('/').map(E).join('/')}?${seq}`;
  if (kind === 'pdf') e.title = title(path); else if (kind === 'image') e.alt = title(path); else e.controls = true;
  doc.className = 'mv-file mv-' + kind; doc.replaceChildren(e);
  $('words').textContent = ''; closeFind(); sc.scrollTop = 0; frame(keep);
}
// Images of unknown size grow after a saved position is set. The browser would move the page along
// with them, although the position was measured with the images in place. So scroll anchoring
// stays off until those above the position have loaded.
async function settle(y, n) {
  const end = sc.getBoundingClientRect().bottom, from = sc.scrollTop;
  const late = [...doc.querySelectorAll('img:not([width])')].filter(i => !i.complete && i.getBoundingClientRect().top < end);
  const done = Promise.all(late.map(i => new Promise(r => {
    i.addEventListener('load', r); i.addEventListener('error', r); i.loading = 'eager';
  })));
  await Promise.race([done, new Promise(r => setTimeout(r, 2000))]);
  if (n !== seq) return;
  if (sc.scrollTop === from && from < y) sc.scrollTop = y;
  requestAnimationFrame(() => { if (n === seq) sc.style.overflowAnchor = ''; });
}
// ---------- folding headings and lists
const folds = new Map(); // note -> ids of its folded headings, while the app runs
let folded = new Set(), hiding = false;
const foldsOf = () => { const k = tab.space.root + '/' + cur.path; if (!folds.has(k)) folds.set(k, new Set()); return folds.get(k); };
const headOf = w => /^el-h[1-6]$/.test(w.classList[0]) && /^H[1-6]$/.test(w.firstElementChild?.tagName) ? w.firstElementChild : null;
/** Hides everything below each folded heading, up to the next one of its level. */
function fold() {
  if (!folded.size && !hiding) return;
  const on = ob.view?.foldHeading; let level = 0; hiding = false;
  for (const w of doc.firstChild.children) {
    const h = headOf(w), n = h ? +h.tagName[1] : 0;
    if ((n && n <= level) || w.querySelector(':scope>.footnotes')) level = 0;
    w.classList.toggle('mv-folded', level > 0); hiding ||= level > 0;
    if (!n) continue;
    const c = !!on && folded.has(h.id); h.classList.toggle('is-collapsed', c);
    if (c && !level) level = n;
  }
}
/** Opens whatever hides `e`. */
function unfold(e) {
  for (let l = e?.closest('li.is-collapsed'); l; l = l.parentElement.closest('li.is-collapsed')) l.classList.remove('is-collapsed');
  const w = e?.closest('.mv-folded'); if (!w) return;
  let level = +headOf(w)?.tagName[1] || 7;
  for (let p = w.previousElementSibling; p && level > 1; p = p.previousElementSibling) {
    const h = headOf(p); if (h && +h.tagName[1] < level) { level = +h.tagName[1]; folded.delete(h.id); }
  }
  fold();
}
const arrow = kind => {
  const e = el('span', kind + '-collapse-indicator collapse-indicator collapse-icon');
  e.innerHTML = '<svg class="svg-icon right-triangle" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8L12 17L21 8"/></svg>';
  return e;
};
// ---------- callout icons
const icons = new Map();
const icon = n => { if (!icons.has(n)) icons.set(n, fetch('/api/icon?n=' + E(n)).then(r => r.ok ? r.text() : '')); return icons.get(n); };
/** Draws the icon each callout's `--callout-icon` names: a Lucide name, or an SVG as in Obsidian. */
async function drawIcons(again) {
  const all = [...doc.querySelectorAll(again ? '.callout' : '.callout:not([data-iconed])')];
  const want = all.map(c => { c.dataset.iconed = ''; return getComputedStyle(c).getPropertyValue('--callout-icon').trim().replace(/^(["'])([^]*)\1$/, '$2'); });
  const svg = (n, s) => `<svg class="svg-icon ${n}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${s}</svg>`;
  await Promise.all(all.map(async (c, i) => {
    const w = want[i], [box, fold] = [':scope>.callout-title>.callout-icon', ':scope>.callout-title>.callout-fold'].map(s => c.querySelector(s));
    if (box) {
      const s = /^<svg/i.test(w) ? w.replace(/\\(["'])/g, '$1') : /^[\w-]+$/.test(w) ? await icon(w).then(s => s && svg(w, s)) : '';
      box.innerHTML = s; box.querySelector('svg')?.classList.add('svg-icon');
    }
    if (fold && !fold.firstChild) fold.innerHTML = svg('lucide-chevron-down', await icon('chevron-down'));
  }));
}
doc.addEventListener('toggle', e => { if (e.target.matches('details.callout')) e.target.classList.toggle('is-collapsed', !e.target.open); }, true);
async function rest(d, n) {
  for (let i = 1; i < d.chunks; i++) {
    const html = await (await fetch(`/api/chunk?doc=${d.doc}&i=${i}`)).text();
    if (n !== seq) return;
    const t = document.createElement('template'); t.innerHTML = html;
    prepare(t.content, d); doc.firstChild.append(t.content); fold(); drawIcons();
    await new Promise(r => setTimeout(r));
  }
  spy();
  if (d.chunks > 1 && !$('findbar').hidden) find(!ranges.length);
}
async function jump(anchor, y, n) {
  if (anchor) {
    let e = document.getElementById(anchor);
    if (!e) { await loading; if (n !== seq) return; e = document.getElementById(anchor); }
    for (let p = e; p; p = p.parentElement) if (p.tagName === 'DETAILS') p.open = true;
    unfold(e); e?.scrollIntoView({block: 'start'});
  } else if (sc.scrollTop < y - 1) { await loading; if (n === seq) sc.scrollTop = y; }
}
const seen = new IntersectionObserver(es => {
  for (const e of es) if (e.isIntersecting) { seen.unobserve(e.target); paint(e.target); }
}, {root: sc, rootMargin: '600px'});
// Mermaid is large, so it is only loaded for a note that has a diagram.
const nonce = document.currentScript.nonce;
let mermaid_, diagrams = 0;
const loadMermaid = () => mermaid_ ||= new Promise((ok, no) => {
  const s = el('script'); s.nonce = nonce; s.src = '/mermaid.js'; s.onload = () => ok(window.mermaid); s.onerror = no; document.head.append(s);
});
async function diagram(pre) {
  const code = pre.firstChild.textContent, id = 'mv-diagram-' + ++diagrams;
  try {
    const m = await loadMermaid();
    m.initialize({startOnLoad: false, securityLevel: 'strict', theme: base() === 'dark' ? 'dark' : 'default', fontFamily: getComputedStyle(doc).fontFamily});
    const {svg} = await m.render(id, code), box = el('div', 'mermaid');
    if (pre.isConnected) { box.innerHTML = svg; pre.replaceWith(box); }
  } catch (e) {
    document.getElementById('d' + id)?.remove();
    if (pre.isConnected) pre.before(el('div', 'mv-lost', 'This diagram has an error: ' + String(e?.message || e).split('\n')[0]));
  }
}
/** Diagrams have their colours built in, so a switch between light and dark draws them again. */
const recolour = () => { if (cur && doc.querySelector('.mermaid')) show(cur.path, {keep: true}); };
async function paint(pre) {
  if (pre.dataset.l?.toLowerCase() === 'mermaid') return diagram(pre);
  const html = await (await fetch(`/api/code?doc=${pre._doc}&i=${pre.dataset.c}`)).text();
  if (html && pre.isConnected) { pre.firstChild.innerHTML = html; if (!$('findbar').hidden) find(false); }
}
function prepare(scope, d) {
  for (const p of scope.querySelectorAll('pre')) {
    if (p.dataset.c) { p._doc = d.doc; seen.observe(p); }
    p.append(el('button', 'mv-copy copy-code-button', 'Copy'));
  }
  for (const l of scope.querySelectorAll('.task-list-item')) l.parentElement.classList.add('contains-task-list');
  for (const h of scope.querySelectorAll('[data-heading]')) h.prepend(arrow('heading'));
  for (const l of new Set([...scope.querySelectorAll('li>ul,li>ol')].map(x => x.parentElement))) l.prepend(arrow('list'));
  for (const c of scope.querySelectorAll('details.callout:not([open])')) c.classList.add('is-collapsed');
  const props = scope.querySelector('details.mv-props');
  if (props) { props.open = ui.props; props.addEventListener('toggle', () => { ui.props = props.open; save(); }); }
}
doc.addEventListener('error', e => {
  if (e.target.tagName === 'IMG') e.target.replaceWith(el('span', 'mv-lost', 'Image could not be loaded: ' + (e.target.alt || decodeURIComponent(e.target.src.split('/').pop()))));
}, true);

function go(path, anchor) {
  const t = tab, same = cur && cur.path === path;
  if (same && !anchor) return;
  leave();
  t.hist = t.hist.slice(0, ++t.at); t.hist.push({path, anchor}); nav();
  return same ? jump(anchor, 0, seq) : show(path, {anchor});
}
function leave() { const h = tab?.hist[tab.at]; if (h && cur) h.y = sc.scrollTop; }
function step(n) {
  const h = tab?.hist[tab.at + n]; if (!h) return;
  leave(); tab.at += n; nav();
  if (cur && cur.path === h.path) sc.scrollTop = h.y || 0;
  else revisit(h);
}
const revisit = h => show(h.path, {y: h.y || 0, anchor: h.y == null ? h.anchor : null});
function nav() { $('back').disabled = !tab || tab.at <= 0; $('fwd').disabled = !tab || tab.at >= tab.hist.length - 1; }

// ---------- tabs
const newTabKey = e => e.button === 1 || (root.classList.contains('mac') ? e.metaKey : e.ctrlKey);
const follow = (e, path, anchor) => tab.space.others.includes(path) ? ipc('file', path) : newTabKey(e) ? newTab(tab.space, path, anchor) : go(path, anchor);
async function loadSpace(id) {
  if (!spaces.has(id)) { const s = await get('/api/space?v=' + id); spaces.set(id, Object.assign(s, s.files)); }
  return spaces.get(id);
}
async function newTab(space, path, anchor) {
  const t = {space, hist: [], at: -1, side: false};
  tabs.splice(tab ? tabs.indexOf(tab) + 1 : tabs.length, 0, t);
  activate(t);
  if (path) await go(path, anchor);
}
/** Switch to a tab. Its note is drawn again, so it is always up to date. */
function activate(t) {
  if (t === tab) return;
  leave();
  const from = tab?.space; tab = t; cur = null; ++seq;
  if (t.space !== from) useSpace();
  look(); nav(); drawTabs();
  const h = t.hist[t.at];
  if (h) return revisit(h);
  const o = el('button', '', 'Go to note'); o.onclick = () => cmd('quick');
  blank('New tab', [o]);
}
function useSpace() {
  const s = tab.space;
  $('vault').textContent = nfc(s.name);
  q.value = ''; search(); restyle(s.look); setNotes(s); buildTree(); drawTags();
}
function closeTab(t) {
  const i = tabs.indexOf(t); if (i < 0) return;
  if (tabs.length === 1) return ipc('quit');
  tabs.splice(i, 1);
  if (t === tab) { tab = null; activate(tabs[Math.min(i, tabs.length - 1)]); } else drawTabs();
  release(t.space);
}
/** Lets the app stop indexing and watching a space no tab shows any more. */
function release(s) {
  if (tabs.some(t => t.space === s)) return;
  spaces.delete(s.id);
  window.ipc.postMessage(JSON.stringify({cmd: 'close', space: s.id}));
}
let restored = false; // until then the saved list is still being read back
let tabsT;
function saveTabs() {
  if (!restored) return;
  clearTimeout(tabsT);
  tabsT = setTimeout(() => {
    const open = tabs.filter(t => t.hist[t.at]);
    ipc('tabs', '', {active: Math.max(0, open.indexOf(tab)), list: open.map(t => {
      const h = t.hist[t.at];
      return {path: t.space.root + '/' + h.path, y: t === tab && cur ? sc.scrollTop : h.y || 0};
    })});
  }, 250);
}
/** Bring back saved tab `i`, at its old place among the others. */
async function restoreTab(i, front) {
  const r = await get('/api/restore?i=' + i).catch(() => null); if (!r) return;
  const space = await loadSpace(r.space).catch(() => null); if (!space) return;
  // Already open because that very note was opened at launch.
  if (!front && tabs.some(t => t.saved == null && t.space === space && t.hist[t.at]?.path === r.note)) return;
  const t = {space, hist: [{path: r.note, y: r.y || 0}], at: 0, side: false, saved: i};
  tabs.splice(tabs.findLastIndex(x => x.saved < i) + 1, 0, t);
  return front ? activate(t) : drawTabs();
}
async function restoreRest() {
  for (let i = 0; i < savedTabs; i++) if (i !== frontTab) await restoreTab(i);
  if (!tab && tabs.length) activate(tabs[0]);
  restored = true; saveTabs();
}
function drawTabs() {
  saveTabs();
  const box = $('tabs'), many = tabs.length > 1;
  box.hidden = !many; document.body.classList.toggle('tabbed', many);
  if (!many) return box.replaceChildren();
  box.replaceChildren(...tabs.map(t => {
    const p = t.hist[t.at]?.path, b = el('div', 'mv-tab' + (t === tab ? ' on' : '')), x = el('button');
    b.role = 'tab'; b.tabIndex = 0; b.ariaSelected = t === tab; b.title = nfc(t.space.name + (p ? ' / ' + p : ''));
    x.title = 'Close tab'; x.innerHTML = '<svg viewBox="0 0 16 16"><path d="m4 4 8 8M12 4l-8 8"/></svg>';
    b.append(el('span', '', p ? title(p) : 'New tab'), x);
    b.onclick = e => x.contains(e.target) ? closeTab(t) : activate(t);
    b.onauxclick = e => { if (e.button === 1) closeTab(t); };
    b.onkeydown = e => { if (e.target === b && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); activate(t); } };
    return b;
  }));
  box.querySelector('.on')?.scrollIntoView({block: 'nearest', inline: 'nearest'});
}

function outline() {
  const min = Math.min(...toc.map(h => h.level));
  $('toc').replaceChildren(...(toc.length ? [el('div', 'mv-cap', 'Outline')] : []), ...toc.map((h, i) => {
    const b = el('button', 'mv-row', nfc(h.text)); b.style.setProperty('--d', h.level - min); b.dataset.i = i; return b;
  }));
  spy();
}
$('toc').onclick = e => { const b = e.target.closest('.mv-row'); if (b) jump(toc[b.dataset.i].id, 0, seq); };
let spying;
function spy() {
  spying = 0;
  if (!toc.length || !ui.aside) return;
  // Binary search: headings are in document order.
  // Those inside a folded part have no position.
  const all = toc.map((h, i) => i), seen = hiding ? all.filter(i => !document.getElementById(toc[i].id)?.closest('.mv-folded')) : all;
  let lo = 0, hi = seen.length - 1, best = 0; const line = sc.getBoundingClientRect().top + 60;
  while (lo <= hi) {
    const m = (lo + hi) >> 1, e = document.getElementById(toc[seen[m]].id);
    if (e && e.getBoundingClientRect().top <= line) { best = seen[m]; lo = m + 1; } else hi = m - 1;
  }
  const rows = $('toc').children, b = rows[best + 1];
  if (!b || b.classList.contains('on')) return;
  $('toc').querySelector('.on')?.classList.remove('on');
  b.classList.add('on'); b.scrollIntoView({block: 'nearest'});
}
sc.addEventListener('scroll', () => { spying ||= requestAnimationFrame(spy); saveTabs(); }, {passive: true});
async function links() {
  const p = cur.path, t = tab, l = await get(api('backlinks', '&p=' + E(p))).catch(() => []);
  if (t !== tab || !cur || cur.path !== p) return;
  $('back-links').replaceChildren(...(l.length ? [el('div', 'mv-cap', `Linked from ${l.length} ${l.length === 1 ? 'note' : 'notes'}`)] : []),
    ...l.map(n => { const b = el('button', 'mv-row', title(n)); b.dataset.n = n; b.title = nfc(n); return b; }));
}
$('back-links').onclick = e => { const b = e.target.closest('.mv-row'); if (b) follow(e, b.dataset.n); };

// Middle click opens a new tab wherever a click would open a note.
document.addEventListener('auxclick', e => {
  const a = e.button === 1 && e.target.closest('[data-n]');
  if (a) { e.preventDefault(); if (!$('palette').hidden) closePalette(); follow(e, a.dataset.n, a.dataset.a); }
});
doc.addEventListener('click', e => {
  const c = e.target.closest('.mv-copy');
  if (c) {
    const s = getSelection(), r = document.createRange(); r.selectNodeContents(c.previousSibling);
    s.removeAllRanges(); s.addRange(r); document.execCommand('copy'); s.removeAllRanges();
    c.textContent = 'Copied'; setTimeout(() => c.textContent = 'Copy', 1200); return;
  }
  const f = e.target.closest('.collapse-indicator');
  if (f) {
    const h = f.parentElement;
    if (h.tagName === 'LI') h.classList.toggle('is-collapsed');
    else { if (!folded.delete(h.id)) folded.add(h.id); hiding = true; fold(); }
    return spy();
  }
  const a = e.target.closest('a');
  if (a) {
    e.preventDefault(); const d = a.dataset;
    if (d.n) follow(e, d.n, d.a); else if (d.a) jump(d.a, 0, seq);
    else if (d.ext) ipc('url', d.ext); else if (d.f) ipc('file', d.f);
    else if (a.classList.contains('tag')) byTag(a.textContent.slice(1));
    else if (/^(https?|mailto):/i.test(a.getAttribute('href') || '')) ipc('url', a.getAttribute('href'));
    return;
  }
  if (e.target.tagName === 'IMG') { const i = new Image(); i.src = e.target.src; $('zoom').className = ''; $('zoom').replaceChildren(i); $('zoom').hidden = false; }
});
$('zoom').onclick = e => { if (e.target.tagName === 'IMG' && !$('zoom').classList.contains('full')) $('zoom').classList.add('full'); else $('zoom').hidden = true; };

// ---------- tags
const byTag = t => { q.value = 'tag:' + t; search(); };
async function drawTags() {
  const s = tab.space, l = await get(api('tags')).catch(() => []);
  if (tab?.space !== s) return;
  $('tags').hidden = !l.length; $('tags').firstChild.textContent = `Tags (${l.length})`;
  $('tags').lastChild.replaceChildren(...l.map(([t, n]) => { const b = el('button', 'mv-row', nfc(t)); b.dataset.t = t; b.append(el('i', '', n)); return b; }));
}
$('tags').addEventListener('toggle', () => { ui.tags = $('tags').open; save(); });
$('tags').onclick = e => { const b = e.target.closest('.mv-row'); if (b) byTag(b.dataset.t); };

// ---------- hover preview
const peek = $('peek'); let peekT, peekOn = null;
const unpeek = () => { clearTimeout(peekT); peek.hidden = true; peekOn = null; };
document.addEventListener('mouseover', e => {
  const a = e.target.closest('#doc a[data-n],#peek a[data-n]');
  if (a === peekOn && a) return;
  clearTimeout(peekT);
  if (e.target.closest('#peek')) return;
  // A moment to move from the link into the preview.
  if (!a) { if (!peek.hidden) peekT = setTimeout(unpeek, 250); peekOn = null; return; }
  peekOn = a; peekT = setTimeout(() => showPeek(a), peek.hidden ? 450 : 150);
});
async function showPeek(a) {
  const t = tab, d = a.dataset; if (t.space.media[d.n]) return unpeek();
  const r = await fetch(api('preview', '&p=' + E(d.n) + (d.a ? '&a=' + E(d.a) : ''))); if (!r.ok || peekOn !== a || t !== tab) return;
  const box = el('div', ['markdown-preview-view markdown-rendered', ...reading()].join(' ')); box.innerHTML = await r.text();
  if (peekOn !== a) return;
  // Ids stay unique to the note itself.
  box.querySelectorAll('[id]').forEach(x => x.removeAttribute('id'));
  peek.replaceChildren(...(d.a ? [] : [el('h3', '', title(d.n))]), box); peek.hidden = false; peek.scrollTop = 0;
  const at = a.getClientRects()[0], h = peek.offsetHeight, w = peek.offsetWidth;
  peek.style.left = Math.max(8, Math.min(at.left, innerWidth - w - 8)) + 'px';
  peek.style.top = (at.bottom + h + 8 < innerHeight ? at.bottom + 4 : Math.max(8, at.top - h - 4)) + 'px';
}
sc.addEventListener('scroll', unpeek, {passive: true}); document.addEventListener('click', e => { const a = e.target.closest('#peek a[data-n]'); if (a) { e.preventDefault(); follow(e, a.dataset.n, a.dataset.a); } if (a || !e.target.closest('#peek')) unpeek(); }, true);

// ---------- vault search
let st, sn = 0;
q.oninput = () => { clearTimeout(st); st = setTimeout(search, 60); };
function mark(node, words) {
  if (!words.length) return node;
  const re = new RegExp(words.map(w => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|'), 'gi'), s = node.textContent, out = []; let l = 0;
  for (const m of s.matchAll(re)) { out.push(s.slice(l, m.index), el('mark', '', m[0])); l = m.index + m[0].length; }
  node.replaceChildren(...out, s.slice(l)); return node;
}
/** The words and phrases to highlight, without operators such as `path:` and `-not`. */
const plainWords = s => [...s.matchAll(/(-?)(?:(path|file|tag):)?(?:"([^"]*)"?|(\S+))/gi)].filter(m => !m[1] && !m[2] && !/^(path|file|tag):$/i.test(m[4])).map(m => m[3] ?? m[4]).filter(Boolean);
async function search() {
  const s = nfc(q.value.trim()), n = ++sn;
  if (!s) { hits.hidden = true; tree.hidden = false; return; }
  const words = plainWords(s);
  if (!sideOn()) cmd('side');
  const r = await get(api('search', '&q=' + E(s))).catch(() => []);
  if (n !== sn) return;
  tree.hidden = true; hits.hidden = false; hits.scrollTop = 0;
  hits.replaceChildren(...(r.length ? r.map(h => {
    const b = el('button', 'mv-hit'), t = el('b'); b.dataset.n = h.path;
    t.append(mark(el('span', '', title(h.path)), words), el('i', '', h.count || '')); b.append(t);
    if (folder(h.path)) b.append(el('small', '', folder(h.path)));
    for (const l of h.lines) b.append(mark(el('p', '', l), words));
    return b;
  }) : [el('div', 'mv-none', words.length ? `No notes contain “${s}”` : 'No notes match')]));
}
async function pick(b, e) {
  if (!b) return;
  hits.querySelector('.on')?.classList.remove('on'); b.classList.add('on');
  await follow(e, b.dataset.n);
  // Take the reader to the first match.
  $('f').value = plainWords(nfc(q.value))[0] || ''; await loading; find(true);
}
hits.onclick = e => pick(e.target.closest('.mv-hit'), e);
q.onkeydown = e => {
  if (e.isComposing) return;
  if (e.key === 'Escape') { q.value = ''; search(); sc.focus(); }
  if (e.key === 'Enter') pick(hits.querySelector('.mv-hit'), e);
};

// ---------- find in note
let ranges = [], fi = 0;
// Older WebKitGTK lacks the highlight API; the current match is selected instead.
const canPaint = !!(window.Highlight && CSS.highlights), unpaint = () => { if (canPaint) CSS.highlights.clear(); };
function find(scroll) {
  const s = nfc($('f').value).toLowerCase(); ranges = [];
  unpaint();
  if (s) {
    const w = document.createTreeWalker(doc, NodeFilter.SHOW_TEXT);
    // Matches may span elements (highlighted code splits words), so search each block's joined text.
    let block = null, nodes = [], text = '';
    const flush = () => {
      const low = text.toLowerCase(); if (low.length !== text.length) { nodes = []; text = ''; return; }
      let i = -s.length, k = 0;
      while (ranges.length < 5000 && (i = low.indexOf(s, i + s.length)) >= 0) {
        const r = document.createRange();
        while (k < nodes.length - 1 && nodes[k + 1][1] <= i) k++;
        r.setStart(nodes[k][0], i - nodes[k][1]);
        let j = k; while (j < nodes.length - 1 && nodes[j + 1][1] < i + s.length) j++;
        r.setEnd(nodes[j][0], i + s.length - nodes[j][1]); ranges.push(r);
      }
      nodes = []; text = '';
    };
    for (let n; (n = w.nextNode());) {
      const p = n.parentElement.closest('p,li,pre,td,th,h1,h2,h3,h4,h5,h6,dd,dt,div,summary,button');
      if (p.tagName === 'BUTTON') continue;
      if (p !== block) { flush(); block = p; }
      nodes.push([n, text.length]); text += n.data;
    }
    flush();
  }
  if (fi >= ranges.length || scroll) fi = 0;
  if (ranges.length && canPaint) CSS.highlights.set('find', new Highlight(...ranges));
  focusHit(scroll);
}
function focusHit(scroll) {
  $('fn').textContent = $('f').value ? (ranges.length ? `${fi + 1} of ${ranges.length}${ranges.length === 5000 ? '+' : ''}` : 'No matches') : '';
  const r = ranges[fi]; if (!r) return;
  if (canPaint) { const h = new Highlight(r); h.priority = 1; CSS.highlights.set('cur', h); }
  else if (scroll) { getSelection().removeAllRanges(); getSelection().addRange(r); }
  if (!scroll) return;
  unfold(r.startContainer.parentElement);
  for (let p = r.startContainer.parentElement; p && p !== doc; p = p.parentElement) if (p.tagName === 'DETAILS') p.open = true;
  const box = sc.getBoundingClientRect(); let b = r.getBoundingClientRect();
  if (!b.height) { r.startContainer.parentElement.scrollIntoView({block: 'center'}); b = r.getBoundingClientRect(); }
  if (b.height && (b.top < box.top + 60 || b.bottom > box.bottom - 60)) sc.scrollTop += b.top - box.top - box.height / 3;
}
const nextHit = n => { if (ranges.length) { fi = (fi + n + ranges.length) % ranges.length; focusHit(true); } };
function closeFind() { $('findbar').hidden = true; unpaint(); ranges = []; sc.focus(); }
let ft; $('f').oninput = () => { clearTimeout(ft); ft = setTimeout(() => find(true), 80); };
$('f').onkeydown = e => { if (e.isComposing) return; if (e.key === 'Enter') { e.preventDefault(); nextHit(e.shiftKey ? -1 : 1); } if (e.key === 'Escape') closeFind(); };
$('findbar').onclick = e => { const b = e.target.closest('[data-find]'); if (b) +b.dataset.find ? nextHit(+b.dataset.find) : closeFind(); };

// ---------- go to note
let index = [], pi = 0;
function score(n, words) {
  let t = 0;
  for (const w of words) {
    let i = n.t.indexOf(w);
    if (i >= 0) { t += 100 - Math.min(i, 40) + (i === 0 || /[\s\-_/(\[]/.test(n.t[i - 1]) ? 40 : 0) - Math.min(n.t.length / 8, 20); continue; }
    if (n.p.includes(w)) { t += 30; continue; }
    let k = 0, gaps = 0, last = -1;
    for (let j = 0; j < n.t.length && k < w.length; j++) if (n.t[j] === w[k]) { if (last >= 0) gaps += j - last - 1; last = j; k++; }
    if (k < w.length || gaps > w.length * 3) return -1;
    t += 20 - gaps;
  }
  return t;
}
function suggest() {
  const words = nfc($('p').value).toLowerCase().split(/\s+/).filter(Boolean);
  const recent = [...new Set(tab.hist.map(h => h.path).reverse())].slice(1);
  const r = words.length ? index.map(n => [score(n, words), n.path, n.low]).filter(x => x[0] >= 0).sort((a, b) => a[2] - b[2] || b[0] - a[0]).slice(0, 40).map(x => x[1])
    : [...recent, ...tab.space.notes.filter(n => !recent.includes(n))].slice(0, 40);
  pi = 0;
  $('plist').replaceChildren(...(r.length ? r.map((p, i) => {
    const b = el('button', 'mv-hit' + (i ? '' : ' on')), t = el('b'); t.append(el('span', '', title(p))); b.append(t); b.dataset.n = p;
    if (folder(p)) b.append(el('small', '', folder(p))); return b;
  }) : [el('div', 'mv-none', 'No note has that name')]));
}
function closePalette() { $('palette').hidden = true; sc.focus(); }
$('p').oninput = suggest;
$('p').onkeydown = e => {
  if (e.isComposing) return;
  const l = $('plist').querySelectorAll('.mv-hit');
  if (e.key === 'Escape') closePalette();
  else if (e.key === 'Enter' && l[pi]) { closePalette(); follow(e, l[pi].dataset.n); }
  else if (/^Arrow(Up|Down)$/.test(e.key) && l.length) {
    e.preventDefault(); l[pi].classList.remove('on'); pi = (pi + (e.key === 'ArrowDown' ? 1 : -1) + l.length) % l.length;
    l[pi].classList.add('on'); l[pi].scrollIntoView({block: 'nearest'});
  }
};
$('palette').onclick = e => { const b = e.target.closest('.mv-hit'); if (b) { closePalette(); follow(e, b.dataset.n); } else if (e.target === $('palette')) closePalette(); };

// ---------- vault switcher
$('vault').onclick = e => {
  e.stopPropagation(); const m = $('menu'); if (!m.hidden) return m.hidden = true;
  m.replaceChildren(...vaults.map(v => {
    const b = el('button', 'mv-row' + (v === tab?.space.root ? ' on' : ''), nfc(v.split('/').pop())); b.append(el('small', '', nfc(v.split('/').slice(0, -1).join('/'))));
    b.onclick = () => ipc('vault', v); return b;
  }));
  const o = el('button', 'mv-row', 'Open folder…'); o.onclick = () => ipc('pick'); m.append(o); m.hidden = false;
};
document.addEventListener('click', () => { $('menu').hidden = true; });

// ---------- messages
let coverT;
/** A message over the window: until it is replaced, or for `ms`. */
function cover(text, ms) {
  clearTimeout(coverT); $('cover').hidden = !text; $('cover').textContent = text || '';
  $('cover').classList.toggle('brief', !!ms);
  if (ms) coverT = setTimeout(cover, ms);
}
// ---------- commands
function cmd(c) {
  if (!tab && !['pick', 'quit', 'closetab', 'theme', 'bigger', 'smaller', 'actual', 'aside', 'side'].includes(c)) return;
  if (/^tab\d$/.test(c)) { const t = c === 'tab9' ? tabs.at(-1) : tabs[c[3] - 1]; return t && activate(t); }
  switch (c) {
    case 'quick': $('palette').hidden = false; $('p').value = ''; suggest(); $('p').focus(); break;
    case 'search': if (!sideOn()) cmd('side'); q.focus(); q.select(); break;
    case 'find': if (doc.classList.contains('mv-file')) break; $('findbar').hidden = false; { const s = String(getSelection()).trim(); if (s && !s.includes('\n')) $('f').value = s; } $('f').focus(); $('f').select(); find(true); break;
    case 'pick': case 'quit': ipc(c); break;
    case 'newtab': newTab(tab.space); cmd('quick'); break;
    case 'closetab': tab ? closeTab(tab) : ipc('quit'); break;
    case 'nexttab': case 'prevtab': activate(tabs[(tabs.indexOf(tab) + (c === 'nexttab' ? 1 : -1) + tabs.length) % tabs.length]); break;
    case 'back': step(-1); break;
    case 'forward': step(1); break;
    case 'side': if (tab?.space.loose) tab.side = !tab.side; else { ui.side = !ui.side; save(); } look(); break;
    case 'aside': ui.aside = !ui.aside; look(); save(); spy(); break;
    case 'theme': ui.theme = root.classList.contains('dark') ? 'light' : 'dark'; if (ui.theme === obBase()) ui.theme = null; look(); recolour(); save(); break;
    case 'bigger': case 'smaller': ui.fs = Math.min(26, Math.max(11, size() + (c === 'bigger' ? 1 : -1))); look(); save(); break;
    case 'actual': ui.fs = null; look(); save(); break;
    case 'obsidian': case 'reveal': if (cur) ipc(c, cur.path); break;
  }
}
$('top').addEventListener('click', e => { const b = e.target.closest('[data-cmd]'); if (b) cmd(b.dataset.cmd); });
for (const d of document.querySelectorAll('.drag')) d.addEventListener('mousedown', e => {
  if (e.button || e.target.closest('button,.mv-tab')) return;
  e.preventDefault(); ipc(e.detail === 2 ? 'zoom' : 'drag');
});
document.addEventListener('keydown', e => {
  if (e.key !== 'Escape' || e.isComposing) return;
  unpeek();
  if (!$('zoom').hidden) $('zoom').hidden = true; else if (!$('menu').hidden) $('menu').hidden = true;
  else if (!$('findbar').hidden) closeFind(); else unpaint();
});

document.addEventListener('keydown', e => {
  if (e.key === 'Tab' && e.ctrlKey) { e.preventDefault(); cmd(e.shiftKey ? 'prevtab' : 'nexttab'); }
});
// macOS handles these through its menu bar.
if (!root.classList.contains('mac')) {
  const keys = {KeyO: 'quick', KeyE: 'obsidian', KeyF: 'find', BracketLeft: 'back', BracketRight: 'forward', Backslash: 'side', Equal: 'bigger', Minus: 'smaller', Digit0: 'actual', KeyQ: 'quit', KeyW: 'closetab', KeyT: 'newtab', PageDown: 'nexttab', PageUp: 'prevtab'};
  for (let n = 1; n <= 9; n++) keys['Digit' + n] = 'tab' + n;
  const shifted = {KeyO: 'pick', KeyR: 'reveal', KeyF: 'search', Backslash: 'aside', KeyD: 'theme', Equal: 'bigger'};
  document.addEventListener('keydown', e => {
    const c = e.altKey && !e.ctrlKey ? {ArrowLeft: 'back', ArrowRight: 'forward'}[e.code] : e.ctrlKey && !e.altKey && (e.shiftKey ? shifted : keys)[e.code];
    if (c) { e.preventDefault(); cmd(c); }
  });
  for (const b of document.querySelectorAll('[title]')) b.title = b.title.replace('⇧⌘', 'Ctrl+Shift+').replace('⌘', 'Ctrl+').replace('⇧↩', 'Shift+Enter').replace('↩', 'Enter');
}

function blank(msg, body) {
  cur = null; toc = []; const d = el('div', 'mv-empty'); d.append(el('h2', '', msg), ...(body || []));
  doc.replaceChildren(d); $('toc').replaceChildren(); $('back-links').replaceChildren(); $('crumb').textContent = ''; $('words').textContent = '';
}
// Excluded files come last, as in Obsidian.
function setNotes(s) { const low = new Set(s.excluded); index = [...s.notes, ...Object.keys(s.media).filter(p => s.media[p] === 'pdf')].map(path => ({path, t: title(path).toLowerCase(), p: nfc(path).toLowerCase(), low: low.has(path)})); }

window.app = {
  cmd,
  /** What is being dragged over the window, or was left over after a drop. */
  dragging(d) {
    if (!d) return cover();
    const names = l => l.length === 1 ? `“${nfc(l[0])}”` : l.length + ' items';
    if (d.dropped || !d.open.length) return cover('mdview cannot open ' + names(d.refuse), d.dropped ? 3000 : 0);
    cover('Drop to open ' + names(d.open));
  },
  async restyle() {
    // A loose note borrows another vault's look, so every open space may be affected.
    const other = new Set();
    for (const s of spaces.values()) {
      const old = JSON.stringify(s.look.view);
      s.look = await get('/api/look?v=' + s.id).catch(() => s.look);
      if (JSON.stringify(s.look.view) === old) continue;
      other.add(s); Object.assign(s, await get('/api/files?v=' + s.id).catch(() => ({})));
    }
    if (!tab) return;
    restyle(tab.space.look);
    if (!other.has(tab.space)) return;
    setNotes(tab.space); buildTree(); drawTags(); if (q.value.trim()) search();
    if (cur && !doc.classList.contains('mv-file')) show(cur.path, {keep: true});
  },
  linksReady(id) { if (tab?.space.id !== id) return; drawTags(); if (cur) links(); },
  async changed(id, files, list) {
    const s = spaces.get(id); if (!s) return;
    if (list) Object.assign(s, await get('/api/files?v=' + id).catch(() => ({})));
    // Tabs in the background are drawn again when they are shown.
    if (tab?.space !== s) return;
    if (list) { setNotes(s); buildTree(); }
    if (cur && !has(s, cur.path)) { ++seq; blank('This file was moved or deleted'); }
    // Redraw for the note itself, a note it embeds, or a missing target that may exist now.
    else if (cur && (files.some(f => f === cur.path || cur.embeds.includes(f)) || (list && doc.querySelector('.is-unresolved,.mv-lost')))) show(cur.path, {keep: true});
    if (q.value.trim()) search();
  },
  // One at a time, in the order the requests were made.
  opens() { return opening = opening.then(opens).catch(report); }
};
let savedTabs = 0, frontTab = -1;
let opening = (async () => {
  const b = await get('/api/boot');
  ui = {...ui, ...b.ui}; vaults = b.vaults; $('tags').open = !!ui.tags; savedTabs = b.tabs; look();
})();
async function opens() {
  for (const o of await get('/api/opens')) {
    if (o.restore != null) { frontTab = o.restore; await restoreTab(o.restore, true); continue; }
    const s = await loadSpace(o.space).catch(() => null); if (!s) continue;
    const shown = o.note && tabs.find(t => t.space === s && t.hist[t.at]?.path === o.note);
    if (shown) { await activate(shown); continue; }
    if (tab && (o.here || tab.at < 0)) {
      // Reuse this tab: chosen from the vault menu, or still empty.
      const old = tab.space;
      if (old !== s || o.note) { Object.assign(tab, {space: s, hist: [], at: -1, side: false}); cur = null; ++seq; useSpace(); look(); nav(); release(old); }
    } else await newTab(s);
    const last = ui.last[s.root], p = o.note || (has(s, last) ? last : s.notes[0]);
    if (p && (o.note || !cur)) await go(p); else if (!cur) blank('No Markdown notes in this folder');
  }
  if (!tab) {
    $('vault').textContent = 'No vault';
    const o = el('button', '', 'Open folder…'); o.onclick = () => ipc('pick');
    blank('Open a folder of Markdown notes', [o]);
  }
  ipc('ready');
}
app.opens();
// The other tabs follow once the first note is on screen.
opening = opening.then(restoreRest).catch(report);
