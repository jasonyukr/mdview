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
let ui = {theme: null, fs: null, side: true, aside: true, props: false, look: true, css: true, nums: null, outline: true, small: false, snippets: {html: true, pdf: false}, exportLook: {html: true, pdf: true}, last: {}, open: {}};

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
/** Whether code has line numbers: as chosen here, or else as the Codeblock Customizer plugin has it. */
const numbered = () => ui.nums ?? !!ob.view?.lineNumbers;
const obBase = () => ({obsidian: 'dark', moonstone: 'light'})[ob.theme] || (dark.matches ? 'dark' : 'light');
let exporting = null; // {light, use, y, open} while a note is being exported
const base = () => exporting?.light ? 'light' : ui.theme || obBase();
// Snippets come after the app's own styles; one element each, so a broken file cannot spoil the next.
function restyle(o) {
  ob = wanted(o || {}); look();
  document.querySelectorAll('style.snippet').forEach(e => e.remove());
  if (ob.view?.callouts) document.head.append(el('style', 'snippet', ob.view.callouts));
  for (const css of ob.css || []) document.head.append(el('style', 'snippet', css));
  drawIcons(true);
  // Which blocks may be left out depends on the styles, and so does the height of each.
  if (cur && !exporting && !settling) { whole(); grow(); }
}
/** What to use of Obsidian's appearance, on screen or for an export. Settings about reading, such as the line width, always apply. */
function wanted(o) {
  const css = o.css || [], n = o.themed ? 1 : 0, {view} = o, use = exporting?.use || ui; // the theme comes first
  return {...(use.look ? o : {view}), css: [...(use.look ? css.slice(0, n) : []), ...(use.css ? css.slice(n) : [])]};
}
function showLooks(on) {
  $('looks').hidden = !on; $('looks-button').ariaExpanded = on;
  $('use-look').checked = ui.look; $('use-css').checked = ui.css; $('use-nums').checked = numbered();
}
$('looks').onchange = e => {
  if (e.target.id === 'use-nums') { ui.nums = e.target.checked; save(); return look(); }
  const was = base(); ui.look = $('use-look').checked; ui.css = $('use-css').checked; save();
  if (tab) restyle(tab.space.look);
  if (base() !== was) recolour();
};
document.addEventListener('click', e => { if (!e.target.closest('#looks,#looks-button')) showLooks(false); });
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
  document.body.classList.toggle('themed', !!ob.themed); root.classList.toggle('stock', !!ob.stock);
  document.body.classList.toggle('mv-nums', numbered());
  document.body.classList.toggle('noside', !sideOn());
  document.body.classList.toggle('noaside', !ui.aside);
  regrowSoon();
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
/** Puts the icon that the Iconize plugin has for a file or folder before its name. */
function iconed(b, path) {
  const [s, color] = !tab.space.loose && tab.space.look.view?.icons?.[nfc(path)] || []; if (!s) return;
  const i = el('span', 'mv-icon'); if (s.startsWith('<svg')) i.innerHTML = s; else i.textContent = s;
  i.querySelectorAll('title').forEach(t => t.remove()); i.style.color = color || ''; b.prepend(i);
}
// Folder contents are only built when the folder is opened.
function level(node, prefix, d) {
  const f = document.createDocumentFragment();
  for (const [name, n] of [...node.dirs].sort((a, b) => sorter.compare(a[0], b[0]))) {
    const path = prefix + name, b = el('button', 'mv-row dir', nfc(name)), box = el('div');
    b.style.setProperty('--d', d); b.dataset.dir = path; b._toggle = on => {
      b.classList.toggle('open', on); b.setAttribute('aria-expanded', on);
      box.replaceChildren(...(on ? [level(n, path + '/', d + 1)] : []));
    };
    b._toggle(opened().includes(path)); iconed(b, path);
    f.append(b, box);
  }
  for (const p of node.files.sort(byOrder)) {
    const b = el('button', 'mv-row' + (cur && p === cur.path ? ' on' : ''), title(p));
    b.style.setProperty('--d', d); b.dataset.n = p; if (!has(tab.space, p)) b.classList.add('mv-other'); iconed(b, p); f.append(b);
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
  near();
  $('words').textContent = d.words.toLocaleString() + ' words';
  ui.last[tab.space.root] = d.path;
  frame(keep);
  const back = y > 0 && !keep;
  sc.style.overflowAnchor = back ? 'none' : '';
  sc.scrollTop = y;
  // A position measured with all pictures in place needs them above it first; `settle` sees to that.
  settling = back && d.chunks > 1 && !!sizer.querySelector('img:not([width])');
  if (!settling) grow();
  loading = rest(d, n);
  if (anchor || y) { await jump(anchor, y, n); }
  if (back && n === seq) settle(y, n).then(() => { if (n === seq && settling) { settling = false; grow(); } });
  if (!$('findbar').hidden) find(false);
}
/** Everything around the content: title, tab, outline, backlinks, sidebar. */
function frame(keep) {
  dropBlobs();
  const p = cur.path;
  $('crumb').replaceChildren(folder(p) ? folder(p).replaceAll('/', ' / ') + ' / ' : '', el('b', '', title(p)));
  ipc('title', title(p)); save(); drawTabs();
  outline(); links(); if (!keep) reveal(p);
}
/** Shows an attachment instead of a note. */
function view(path, keep) {
  const kind = tab.space.media[path], e = el({image: 'img', pdf: 'iframe'}[kind] || kind);
  cur = {path, embeds: []}; toc = []; near();
  // The number makes an edited file load again.
  e.src = `/file/${tab.space.id}/${path.split('/').map(E).join('/')}?${seq}`;
  if (kind === 'pdf') e.title = title(path); else if (kind === 'image') e.alt = title(path); else e.controls = true;
  doc.className = 'mv-file mv-' + kind; doc.replaceChildren(e);
  $('words').textContent = ''; closeFind(); sc.scrollTop = 0; frame(keep);
}
// The media player of WebKitGTK cannot read this app's own addresses. A file that fails for that
// reason is handed to it as a blob, once it is near the screen.
const blobs = new Map(), BIG = 500e6; // element -> address of its blob
const nearby = new IntersectionObserver(es => { for (const e of es) if (e.isIntersecting) { nearby.unobserve(e.target); toBlob(e.target).catch(report); } }, {rootMargin: '400px'});
document.addEventListener('error', e => {
  const m = e.target.closest?.('video,audio'); if (!m) return;
  if (m.src.startsWith('blob:') && !m.nextElementSibling?.matches('.mv-big')) m.after(elsewhere(m, 'This cannot be played here. Open in another app'));
  if (m.dataset.media != null) return;
  const from = m.getAttribute('src') || m.querySelector('source')?.getAttribute('src'); if (!from) return;
  const u = new URL(from, location.href); if (u.origin !== location.origin && u.protocol !== location.protocol) return;
  m.dataset.media = m.getAttribute('src') || ''; m.dataset.from = u.href; nearby.observe(m);
}, true);
/** A button that opens the file of a player in its own app. */
function elsewhere(m, text) {
  const b = el('button', 'mv-big', text), path = decodeURIComponent(new URL(m.dataset.from).pathname.replace(/^\/file\/\d+\//, ''));
  b.onclick = () => ipc('file', path); return b;
}
async function toBlob(m) {
  const parts = []; let at = 0, all = 1, type = '';
  while (at < all) {
    const r = await fetch(m.dataset.from, {headers: {Range: `bytes=${at}-`}}); if (!r.ok || !m.isConnected) return;
    const b = await r.blob(); type = r.headers.get('Content-Type') || ''; all = +(r.headers.get('Content-Range') || '').split('/')[1] || b.size;
    if (all > BIG) return m.replaceWith(elsewhere(m, 'Too large to play here. Open in another app'));
    if (!b.size) return; parts.push(b); at += b.size;
  }
  if (!m.isConnected) return;
  const url = URL.createObjectURL(new Blob(parts, {type})); blobs.set(m, url); m.src = url;
}
const dropBlobs = () => { for (const [m, url] of blobs) if (!m.isConnected) { URL.revokeObjectURL(url); blobs.delete(m); } };
// Images of unknown size grow after a saved position is set. The browser would move the page along
// with them, although the position was measured with the images in place. So scroll anchoring
// stays off until those above the position have loaded.
let settling = false;
async function settle(y, n) {
  const end = sc.getBoundingClientRect().bottom, from = sc.scrollTop;
  const late = [...doc.querySelectorAll('img:not([width])')].filter(i => !i.complete && !i.closest('.mv-far') && i.getBoundingClientRect().top < end);
  const done = Promise.all(late.map(i => new Promise(r => {
    i.addEventListener('load', r); i.addEventListener('error', r); i.loading = 'eager';
  })));
  await Promise.race([done, new Promise(r => setTimeout(r, 2000))]);
  if (n !== seq) return;
  if (sc.scrollTop === from && from < y) sc.scrollTop = y;
  requestAnimationFrame(() => { if (n === seq) sc.style.overflowAnchor = ''; });
}
// ---------- long notes
// WebKit goes through every box of a page for each step of scrolling. So in a long note the blocks
// far from the screen are left out of the drawing with `display: none`, and spacers outside the note
// take up their room; padding on the note itself would make WebKit look at every block again. They stay in the document: find, links and CSS selectors do not notice.
const GROUP = 30, LONG = 600;
const above = $('above'), below = $('below');
let far = null; // {z, groups: [{els, h, inner}], a, b, lead, trail}: groups a to b are drawn; h reaches to the
// next group, lead and trail are the space before the first and after the last
const space = (a, b) => { above.style.height = a + 'px'; below.style.height = b + 'px'; };
const near = () => { far = null; space(0, 0); };
/** Hidden blocks do not count, and columns do not stack, so notes styled with either are drawn whole. */
const oddCss = () => [...document.querySelectorAll('style.snippet'), ...doc.querySelectorAll('style')].some(s => /counter-(increment|set|reset)|column-count|columns\s*:/i.test(s.textContent));
const boxes = g => { let f, l; for (const e of g.els) if (e.getClientRects().length) { f ||= e; l = e; } return f && {top: f.getBoundingClientRect().top, end: l.getBoundingClientRect().bottom}; };
const reveal_ = (g, on) => { for (const e of g.els) e.classList.toggle('mv-far', !on); };
const chosen = () => { const s = getSelection(); return !s.isCollapsed && doc.contains(s.anchorNode); };
/** Measures groups `i` and up, which must all be drawn. */
function measure(i) {
  const {z, groups} = far, all = groups.slice(i).map(boxes);
  let next = z.getBoundingClientRect().bottom;
  far.trail = doc.getBoundingClientRect().bottom - next;
  for (let k = all.length - 1; k >= 0; k--) {
    const g = groups[i + k], b = all[k]; g.h = b ? next - b.top : 0; g.inner = b ? b.end - b.top : 0; if (b) next = b.top;
  }
  if (!i) far.lead = next - doc.getBoundingClientRect().top;
}
/** Takes in blocks that were added to the note. */
function grow() {
  const z = doc.firstChild;
  if (!far) {
    if (z.children.length < LONG || exporting || oddCss()) return;
    far = {z, groups: [], a: 0, b: 0, n: 0};
  }
  const {groups} = far, from = Math.max(0, groups.length - 1), els = [...z.children].slice(far.n); if (!els.length) return;
  // The old last group ends where the new blocks begin, so it has to be drawn for a moment.
  if (groups.length && far.b < groups.length) reveal_(groups[from], true);
  far.n += els.length; const old = groups.length;
  for (let i = 0; i < els.length; i += GROUP) groups.push({els: els.slice(i, i + GROUP)});
  measure(from);
  if (old && far.b < old) { reveal_(groups[from], false); for (const g of groups.slice(old)) reveal_(g, false); } else far.b = groups.length;
  place(true);
}
/** Draws the groups around the screen and no others. */
function place(force) {
  if (!far) return;
  const {groups} = far, view = sc.getBoundingClientRect(), room = Math.max(1500, 1.5 * view.height);
  // Pictures, diagrams and folded parts change the height of what is drawn.
  const now = []; for (let i = far.a; i < far.b; i++) { const g = groups[i], b = now[i] = boxes(g), n = b ? b.end - b.top : 0; g.h += n - g.inner; g.inner = n; }
  const tops = [0]; for (const g of groups) tops.push(tops.at(-1) + g.h);
  const y = view.top - above.getBoundingClientRect().top - far.lead;
  let a = 0, b; while (a < groups.length - 1 && tops[a + 1] < y - room) a++;
  b = a + 1; while (b < groups.length && tops[b] < y + view.height + room) b++;
  // Selected text must stay drawn to stay selected.
  if (chosen()) { a = Math.min(a, far.a); b = Math.max(b, far.b); }
  // Move only when a fair amount is due, not for every group.
  if (!force && a >= far.a && b <= far.b && a - far.a < 3 && far.b - b < 3) return;
  let hold; for (let i = Math.max(a, far.a); i < Math.min(b, far.b); i++) if (now[i]?.end > view.top) { hold = i; break; }
  for (let i = far.a; i < far.b; i++) if (i < a || i >= b) reveal_(groups[i], false);
  for (let i = a; i < b; i++) if (i < far.a || i >= far.b) reveal_(groups[i], true);
  far.a = a; far.b = b;
  // The margin of the first block has nothing above it to merge with now, so its place is measured.
  const first = boxes(groups[a]), lead = first && a ? first.top - doc.getBoundingClientRect().top - far.lead : 0;
  const up = Math.max(0, tops[a] - lead);
  space(up, b < groups.length ? Math.max(0, far.lead + tops.at(-1) + far.trail - up - doc.getBoundingClientRect().height) : 0);
  const moved = hold != null && boxes(groups[hold])?.top - now[hold].top;
  if (Math.abs(moved) > .5) sc.scrollTop += moved;
}
/** Draws everything, as if the note were short. */
function whole() {
  if (!far) return;
  const view = sc.getBoundingClientRect().top, {groups} = far; let e, y;
  for (let i = far.a; i < far.b && !e; i++) e = groups[i].els.find(e => e.getBoundingClientRect().bottom > view); y = e?.getBoundingClientRect().top;
  near(); for (const g of groups) reveal_(g, true);
  if (e) sc.scrollTop += e.getBoundingClientRect().top - y;
}
/** Starts over after something that can change the height of any block. */
const regrow = () => { if (far) { whole(); grow(); } };
let regrowT; const regrowSoon = () => { clearTimeout(regrowT); if (far) regrowT = setTimeout(() => { if (!exporting) regrow(); }, 150); };
const groupOf = e => { if (!far) return -1; const b = e?.closest?.('.markdown-preview-sizer>*'); return b ? far.groups.findIndex(g => g.els.includes(b)) : -1; };
/** Gets the surroundings of `e` drawn, so that it has a position to scroll to. */
function approach(e) {
  if (!e?.closest?.('.mv-far')) return;
  const i = groupOf(e); if (i < 0) return;
  let y = 0; for (let k = 0; k < i; k++) y += far.groups[k].h;
  sc.scrollTop += above.getBoundingClientRect().top + far.lead + y - sc.getBoundingClientRect().top; place(true);
}
sc.addEventListener('scroll', () => place(), {passive: true});
{ let w = 0; new ResizeObserver(() => { if (w !== (w = sc.clientWidth)) regrowSoon(); else place(); }).observe(sc); }
// "Select all" takes the text that is drawn; it is announced on the page itself, a selection by mouse on the text.
document.addEventListener('selectstart', e => { if (e.target === document || e.target === document.body || e.target === root) whole(); });
document.addEventListener('selectionchange', () => { if (!far && !exporting && doc.firstChild?.children?.length >= LONG && !chosen()) regrowT = setTimeout(() => { if (!far && !chosen()) grow(); }, 300); });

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
  fold(); regrow();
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
async function drawIcons(again, within = [doc]) {
  const which = again ? '.callout' : '.callout:not([data-iconed])';
  const all = within.flatMap(e => [...(e.matches(which) ? [e] : []), ...e.querySelectorAll(which)]);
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
  let shown = performance.now();
  for (let i = 1; i < d.chunks; i++) {
    const html = await (await fetch(`/api/chunk?doc=${d.doc}&i=${i}`)).text();
    if (n !== seq) return;
    const t = document.createElement('template'); t.innerHTML = html;
    prepare(t.content, d); const added = [...t.content.children];
    doc.firstChild.append(t.content); fold(); drawIcons(false, added);
    if (!settling) grow();
    // Now and then the screen and the keyboard get their turn.
    if (performance.now() - shown > 40) { await new Promise(r => setTimeout(r)); if (n !== seq) return; shown = performance.now(); }
  }
  spy();
  if (d.chunks > 1 && !$('findbar').hidden) find(!ranges.length);
}
/** The element a link names. Links made for GitHub leave out all signs of a heading, or name an `<a id>` of the note's own. */
const named = anchor => {
  const own = document.getElementById(anchor); if (own || !anchor.startsWith('h:') || anchor === 'h:') return own;
  const bare = s => s.replaceAll('-', ''), want = bare(anchor);
  return doc.querySelector('#' + CSS.escape(anchor.slice(2))) || document.getElementById(toc.find(h => bare(h.id) === want)?.id);
};
async function jump(anchor, y, n) {
  if (anchor === 'h:') sc.scrollTop = 0; // a link to just "#"
  else if (anchor) {
    let e = document.getElementById(anchor);
    if (!e) { await loading; if (n !== seq) return; e = named(anchor); }
    for (let p = e; p; p = p.parentElement) if (p.tagName === 'DETAILS') p.open = true;
    unfold(e); approach(e); e?.scrollIntoView({block: 'start'});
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
/** Marks the lines of a code block that its `data-hl`, such as "3,5-7", asks for. */
function markLines(pre) {
  if (!pre.dataset.hl) return;
  const code = pre.firstChild, text = code.textContent, starts = [0];
  for (let i = text.indexOf('\n'); i >= 0 && i + 1 < text.length; i = text.indexOf('\n', i + 1)) starts.push(i + 1);
  const at = (offset, end) => {
    const w = document.createTreeWalker(code, NodeFilter.SHOW_TEXT);
    for (let n, sum = 0; (n = w.nextNode()); sum += n.length) if (offset < sum + n.length || end && offset === sum + n.length) return [n, offset - sum];
  };
  for (const part of pre.dataset.hl.split(',')) {
    const [a, b = a] = part.split('-').map(Number);
    if (a < 1 || b < a || a > starts.length) continue;
    const from = at(starts[a - 1]), to = at(starts[b] ?? text.length, true);
    if (!from || !to) continue;
    const r = document.createRange(), mark = el('span', 'mv-hl'); r.setStart(...from); r.setEnd(...to);
    mark.append(r.extractContents()); r.insertNode(mark);
  }
}
/** Puts a mark at the start of each line, whose number is only drawn: copying and finding text do not see it. */
function numberLines(pre) {
  if (!pre.dataset.ln) return;
  const w = document.createTreeWalker(pre.firstChild, NodeFilter.SHOW_TEXT); let i = +pre.dataset.ln, fresh = true;
  for (let n = w.nextNode(); n;) {
    if (fresh && n.length) { const m = el('span', 'mv-ln'); m.dataset.i = i++; n.before(m); fresh = false; }
    const at = n.data.indexOf('\n') + 1; if (at) fresh = true;
    if (at && at < n.length) w.currentNode = n = n.splitText(at); else n = w.nextNode();
  }
}
const paint = pre => pre._paint ||= draw(pre);
async function draw(pre) {
  if (pre.dataset.l?.toLowerCase() === 'mermaid') return diagram(pre);
  numberLines(pre); if (!pre.dataset.c) return;
  const html = await (await fetch(`/api/code?doc=${pre._doc}&i=${pre.dataset.c}`)).text();
  if (html && pre.isConnected) { pre.firstChild.innerHTML = html; markLines(pre); numberLines(pre); if (!$('findbar').hidden) find(false); }
}
function prepare(scope, d) {
  for (const p of scope.querySelectorAll('pre')) {
    if (p.dataset.c || p.dataset.ln) { p._doc = d.doc; seen.observe(p); }
    markLines(p); p.append(el('button', 'mv-copy copy-code-button', 'Copy'));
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
  blank('', [o]);
}
function useSpace() {
  const s = tab.space;
  $('vault').textContent = nfc(s.name);
  q.value = ''; search(); restyle(s.look); setNotes(s); buildTree(); drawMarks(); drawTags();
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
function drawTabs() {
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
  const edge = far?.groups[far.a].els[0];
  // Blocks that are not drawn are above or below those that are.
  const top = e => !e.closest('.mv-far') ? e.getBoundingClientRect().top : e.compareDocumentPosition(edge) & Node.DOCUMENT_POSITION_FOLLOWING ? -Infinity : Infinity;
  const all = toc.map((h, i) => i), seen = hiding ? all.filter(i => !document.getElementById(toc[i].id)?.closest('.mv-folded')) : all;
  let lo = 0, hi = seen.length - 1, best = 0; const line = sc.getBoundingClientRect().top + 60;
  while (lo <= hi) {
    const m = (lo + hi) >> 1, e = document.getElementById(toc[seen[m]].id);
    if (e && top(e) <= line) { best = seen[m]; lo = m + 1; } else hi = m - 1;
  }
  const rows = $('toc').children, b = rows[best + 1];
  if (!b || b.classList.contains('on')) return;
  $('toc').querySelector('.on')?.classList.remove('on');
  b.classList.add('on'); b.scrollIntoView({block: 'nearest'});
}
sc.addEventListener('scroll', () => { spying ||= requestAnimationFrame(spy); }, {passive: true});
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
    else { if (!folded.delete(h.id)) folded.add(h.id); hiding = true; fold(); regrow(); }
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
  if (e.target.tagName === 'IMG') { const i = new Image(); i.src = e.target.src; if (e.target.closest('[src*="#invert"]:not(img)')) i.className = 'mv-invert'; $('zoom').className = ''; $('zoom').replaceChildren(i); $('zoom').hidden = false; }
});
$('zoom').onclick = e => { if (e.target.tagName === 'IMG' && !$('zoom').classList.contains('full')) $('zoom').classList.add('full'); else $('zoom').hidden = true; };

// ---------- bookmarks
/** Those of Obsidian. Like there, a file that is gone keeps its entry in the settings, but there is nothing to show for it. */
function drawMarks() {
  const s = tab.space, all = new Map(listed(s).map(p => [nfc(p), p])), rows = [];
  for (const m of s.loose ? [] : s.look.view?.bookmarks || []) {
    const p = all.get(nfc(m.to)), dir = m.kind === 'folder' && s.notes.concat(Object.keys(s.media)).find(x => nfc(x).startsWith(nfc(m.to) + '/'))?.slice(0, m.to.length);
    if (m.kind === 'file' ? !p : m.kind === 'folder' && !dir) continue;
    const b = el(m.kind === 'group' ? 'p' : 'button', m.kind === 'group' ? '' : 'mv-row', nfc(m.title) || (m.kind === 'search' ? m.to : title(m.to)));
    if (m.kind === 'file') { b.dataset.n = p; if (m.anchor) b.dataset.a = m.anchor; } else if (m.kind === 'folder') b.dataset.open = dir; else if (m.kind === 'search') b.dataset.q = m.to;
    if (p || dir) iconed(b, p || dir);
    b.style.setProperty('--d', m.depth); rows.push(b);
  }
  $('marks').hidden = !rows.some(b => b.localName === 'button'); $('marks').lastChild.replaceChildren(...rows);
}
$('marks').addEventListener('toggle', () => { ui.marks = $('marks').open; save(); });
$('marks').onclick = e => {
  const b = e.target.closest('.mv-row'), d = b?.dataset; if (!b) return;
  if (d.n) return follow(e, d.n, d.a);
  q.value = d.q || ''; search(); if (!d.open) return;
  reveal(d.open + '/'); tree.querySelector(`[data-dir="${CSS.escape(d.open)}"]`)?.scrollIntoView({block: 'start'}); save();
  if (cur) tree.querySelector(`[data-n="${CSS.escape(cur.path)}"]`)?.classList.add('on');
};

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
const peek = $('peek'); let peekT, peekOn = null, peekY = 0;
const unpeek = () => { clearTimeout(peekT); peek.hidden = true; peekOn = null; };
document.addEventListener('mouseover', e => {
  const a = e.target.closest('#doc a[data-n],#peek a[data-n]');
  if (a === peekOn && a) return;
  clearTimeout(peekT);
  if (e.target.closest('#peek')) return;
  // A moment to move from the link into the preview.
  if (!a) { if (!peek.hidden) peekT = setTimeout(unpeek, 250); peekOn = null; return; }
  peekOn = a; peekY = sc.scrollTop; peekT = setTimeout(() => showPeek(a), peek.hidden ? 450 : 150);
});
async function showPeek(a) {
  const t = tab, d = a.dataset; if (t.space.media[d.n]) return unpeek();
  const r = await fetch(api('preview', '&p=' + E(d.n) + (d.a ? '&a=' + E(d.a) : ''))); if (!r.ok || peekOn !== a || t !== tab) return;
  const box = el('div', ['markdown-preview-view markdown-rendered', ...reading()].join(' ')); box.innerHTML = await r.text();
  if (peekOn !== a) return;
  // Ids stay unique to the note itself.
  box.querySelectorAll('[id]').forEach(x => x.removeAttribute('id'));
  peek.replaceChildren(...(d.a ? [] : [el('h3', '', title(d.n))]), box); peek.hidden = false; peek.scrollTop = 0;
  box.querySelectorAll('pre').forEach(p => { markLines(p); numberLines(p); }); drawIcons(true, [box]);
  const at = a.getClientRects()[0], h = peek.offsetHeight, w = peek.offsetWidth;
  peek.style.left = Math.max(8, Math.min(at.left, innerWidth - w - 8)) + 'px';
  peek.style.top = (at.bottom + h + 8 < innerHeight ? at.bottom + 4 : Math.max(8, at.top - h - 4)) + 'px';
}
// The event for a jump made just before, such as to the top of a new note, can come late.
sc.addEventListener('scroll', () => { if (sc.scrollTop !== peekY) unpeek(); }, {passive: true}); document.addEventListener('click', e => { const a = e.target.closest('#peek a[data-n]'); if (a) { e.preventDefault(); follow(e, a.dataset.n, a.dataset.a); } if (a || !e.target.closest('#peek')) unpeek(); }, true);

// ---------- vault search
let st, sn = 0;
q.oninput = () => { clearTimeout(st); st = setTimeout(search, 60); };
function mark(node, words) {
  if (!words.length) return node;
  const re = new RegExp(words.map(w => `(?:${w})`).join('|'), 'gim'), s = node.textContent, out = []; let l = 0;
  for (const m of s.matchAll(re)) if (m[0]) { out.push(s.slice(l, m.index), el('mark', '', m[0])); l = m.index + m[0].length; }
  node.replaceChildren(...out, s.slice(l)); return node;
}
/** What to highlight, as patterns: words, phrases and what is between slashes, but no operators such as `path:`, `OR` and `-not`. */
const wanted_ = s => [...s.matchAll(/(-?)(?:(path|file|tag):)?(?:"([^"]*)"?|\/((?:[^/\\\s]|\\.)(?:[^/\\]|\\.)*)\/(?:\s|$)|(\S+))/gi)].filter(m => !m[1] && !m[2] && m[0] !== 'OR' && !/^(path|file|tag):$/i.test(m[5]))
  .map(m => { try { if (m[4]) return new RegExp(m[4]).source; } catch { m[5] = `/${m[4]}/`; } return (m[3] ?? m[5]).replace(/[.*+?^${}()|[\]\\]/g, '\\$&'); }).filter(Boolean);
async function search() {
  const s = nfc(q.value.trim()), n = ++sn;
  if (!s) { hits.hidden = true; tree.hidden = false; return; }
  const words = wanted_(s);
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
  const first = (b.querySelector('p mark') || b.querySelector('mark'))?.textContent || '';
  await follow(e, b.dataset.n);
  // Take the reader to the first match.
  $('f').value = first; await loading; find(true);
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
const canPaint = !!(window.Highlight && CSS.highlights), unpaint = () => { if (canPaint) CSS.highlights.clear(); for (const e of doc.querySelectorAll('.mv-plain')) e.classList.remove('mv-plain'); };
/** Shows text that is drawn by its background as plain text while it has a match, which would hide it. */
function plain() {
  const known = new Set(), clipped = [];
  for (const r of ranges) for (let e = r.startContainer.parentElement; e && e !== doc && !known.has(e); e = e.parentElement) {
    known.add(e); if (getComputedStyle(e).webkitBackgroundClip === 'text') clipped.push(e);
  }
  for (const e of clipped) e.classList.add('mv-plain');
}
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
  if (ranges.length && canPaint) { plain(); CSS.highlights.set('find', new Highlight(...ranges)); }
  focusHit(scroll);
}
function focusHit(scroll) {
  $('fn').textContent = $('f').value ? (ranges.length ? `${fi + 1} of ${ranges.length}${ranges.length === 5000 ? '+' : ''}` : 'No matches') : '';
  const r = ranges[fi]; if (!r) return;
  if (canPaint) { const h = new Highlight(r); h.priority = 1; CSS.highlights.set('cur', h); }
  else if (scroll) { getSelection().removeAllRanges(); getSelection().addRange(r); }
  if (!scroll) return;
  unfold(r.startContainer.parentElement); approach(r.startContainer.parentElement);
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

// ---------- export
let coverT;
/** A message over the window: until it is replaced, or for `ms`. */
function cover(text, ms) {
  clearTimeout(coverT); $('cover').hidden = !text; $('cover').textContent = text || '';
  $('cover').classList.toggle('brief', !!ms);
  if (ms) coverT = setTimeout(cover, ms);
}
let asking = null; // "pdf" or "html" while the question is on screen
/** Asks what the file should contain, if there is a choice. The answers are kept for the next time. */
function ask(kind) {
  const o = tab.space.look, n = (o.css || []).length - (o.themed ? 1 : 0), outline = kind === 'html' && toc.length > 0, pics = kind === 'html' && !!doc.querySelector('img');
  const styled = o.stock || ['theme', 'accentColor', 'baseFontSize', 'textFontFamily', 'monospaceFontFamily', 'interfaceFontFamily'].some(k => o[k]);
  if (!n && !outline && !pics && !styled) return ipc('export', kind, title(cur.path));
  asking = kind;
  $('ask-title').textContent = 'Export to ' + kind.toUpperCase(); $('ask-note').textContent = title(cur.path);
  $('ask-count').textContent = n === 1 ? 'Use the one enabled in Obsidian' : `Use the ${n} enabled in Obsidian`;
  $('outline').closest('label').hidden = !outline; $('outline').checked = ui.outline;
  $('small').closest('label').hidden = !pics; $('small').checked = ui.small;
  $('with-look').closest('label').hidden = !styled; $('with-look').checked = ui.exportLook[kind];
  $('snippets').closest('label').hidden = !n; $('snippets').checked = ui.snippets[kind];
  $('ask').hidden = false; $('ask').firstChild.focus();
}
function answer(yes) {
  const kind = asking; asking = null; $('ask').hidden = true; sc.focus();
  if (!yes || !cur) return;
  if (!$('outline').closest('label').hidden) ui.outline = $('outline').checked;
  if (!$('small').closest('label').hidden) ui.small = $('small').checked;
  if (!$('snippets').closest('label').hidden) ui.snippets = {...ui.snippets, [kind]: $('snippets').checked};
  if (!$('with-look').closest('label').hidden) ui.exportLook = {...ui.exportLook, [kind]: $('with-look').checked};
  save(); ipc('export', kind, title(cur.path));
}
$('ask').onclick = e => { const b = e.target.closest('[data-ask]'); if (b) answer(+b.dataset.ask); else if (e.target === $('ask')) answer(0); };
document.addEventListener('keydown', e => {
  if (!asking || e.isComposing) return;
  if (e.key === 'Escape' || (e.key === 'Enter' && !e.target.closest?.('[data-ask]'))) { e.preventDefault(); e.stopPropagation(); answer(e.key === 'Enter'); }
}, true);
/** Snippets are often made for a dark screen. Keeps their text readable on white paper; returns each changed element with its old inline style. */
function forPaper() {
  const old = [], set = (e, o) => { old.push([e, e.getAttribute('style')]); for (const k in o) e.style.setProperty(k, o[k], 'important'); };
  const rgb = c => (c.match(/[\d.]+/g) || []).map(Number), clear = c => rgb(c)[3] === 0;
  // The text colour itself, when it is too pale; colours chosen for single elements stay.
  const lum = c => { const [r, g, b] = rgb(c).map(x => (x /= 255) <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4); return .2126 * r + .7152 * g + .0722 * b; };
  if (1.05 / (lum(getComputedStyle(doc).color) + .05) < 4.5) set(doc, {color: '#1c2427'});
  // WebKit prints a background clipped to the text as a solid bar.
  for (const e of doc.querySelectorAll('*')) {
    const s = getComputedStyle(e);
    if (s.webkitBackgroundClip === 'text') set(e, {background: 'none', '-webkit-text-fill-color': clear(s.color) ? '#1c2427' : 'currentcolor'});
  }
  return old;
}
// Setting the attribute first keeps WebKit from leaving an empty one behind.
const undo = old => { for (const [e, s] of old.reverse()) { e.setAttribute('style', s || ''); if (s == null) e.removeAttribute('style'); } };
/** Waits for all that is otherwise only loaded or drawn when it comes into view. */
async function everything() {
  await loading;
  const pics = [...doc.querySelectorAll('img')].map(i => { i.loading = 'eager'; return i; }).filter(i => !i.complete);
  const pres = [...doc.querySelectorAll('pre[data-c],pre[data-ln]')].map(p => { seen.unobserve(p); return paint(p); });
  const come = pics.map(i => new Promise(r => { i.addEventListener('load', r); i.addEventListener('error', r); }));
  await Promise.race([Promise.all([...pres, ...come]), later(20000)]);
}
const later = ms => new Promise(r => setTimeout(r, ms));
/** The CSS with each picture from the web handed to `embed`, and without anything else from outside. The app itself never loads fonts or style sheets from the web either. */
const ownCss = (s, embed) => s.replace(/@import\s*(?:url\((?:"[^"]*"|'[^']*'|[^)]*)\)|"[^"]*"|'[^']*')[^;]*;?/gi, '')
  .replace(/@font-face\s*\{[^}]*\}/gi, f => /url\(\s*["']?(?!["']?data:)/i.test(f) ? '' : f)
  .replace(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^"')\s]*))\s*\)/gi, (m, a, b, c) => {
    const u = a ?? b ?? c;
    return !u || u[0] === '#' || /^data:/i.test(u) ? m : `url("${/^(https?:)?\/\//i.test(u) ? embed(u.replace(/^\/\//, 'https://')) : 'data:,'}")`;
  }).replace(/<\/style/gi, '<\\/style');
/** Where a link leads outside the app: a place in the note or the web. Other notes and files are not part of an export. */
function outward(a) {
  const {n, a: at, ext} = a.dataset, href = ext || a.getAttribute('href') || '';
  return at && (!n || n === cur.path) ? '#' + E(at) : !n && /^(https?|mailto|obsidian):/i.test(href) ? href : null;
}
/** Marks the section being read in the outline of an exported page, as `spy` does here. Its text becomes the script of that page, so it cannot use anything else from this file. */
function markSection(d) {
  const w = d.defaultView, box = d.getElementById('aside'), rows = [...box.querySelectorAll('#toc a')];
  const heads = rows.map(a => d.getElementById(decodeURIComponent(a.getAttribute('href').slice(1))));
  let due = 0, on;
  const mark = () => {
    due = 0; let now = rows[0];
    // Headings are in document order. Those inside a closed callout have no position.
    for (let i = 0; i < heads.length; i++) {
      const e = heads[i];
      if (!e || e.closest('details:not([open])')) continue;
      if (e.getBoundingClientRect().top > 60) break;
      now = rows[i];
    }
    if (now === on) return;
    on?.classList.remove('on'); on = now; on.classList.add('on');
    // Only the outline scrolls; scrollIntoView could move the page too.
    const r = on.getBoundingClientRect(), b = box.getBoundingClientRect();
    if (r.top < b.top) box.scrollTop += r.top - b.top; else if (r.bottom > b.bottom) box.scrollTop += r.bottom - b.bottom;
  };
  const soon = () => { due ||= w.requestAnimationFrame(mark); };
  w.addEventListener('scroll', soon, {passive: true}); w.addEventListener('resize', soon); w.addEventListener('load', soon);
  d.addEventListener('toggle', soon, true); mark();
}
/** The note as a page of its own. Each file it needs is a placeholder `<token>:<number>;` for the app to fill in from `urls`. */
function standalone() {
  const token = 'mdview' + [...crypto.getRandomValues(new Uint8Array(16))].map(b => b.toString(16).padStart(2, '0')).join(''), urls = [], listed = ui.outline && toc.length > 0;
  const embed = raw => {
    if (/^data:/i.test(raw)) return raw;
    let u; try { u = new URL(raw, location.href); } catch { return 'data:,'; }
    const hash = u.hash; u.hash = '';
    if (!/^(https?|mdview):$/.test(u.protocol)) return 'data:,';
    if (!urls.includes(u.href)) urls.push(u.href);
    return `${token}:${urls.indexOf(u.href)};${hash}`;
  };
  // Nothing loads or runs in a document made this way.
  const d = document.implementation.createHTMLDocument(title(cur.path)), page = d.documentElement;
  const meta = o => { const m = d.createElement('meta'); for (const k in o) m.setAttribute(k, o[k]); d.head.append(m); };
  const style = s => { const e = d.createElement('style'); e.textContent = s; d.head.append(e); };
  meta({charset: 'utf-8'}); d.head.prepend(d.head.lastChild);
  meta({name: 'viewport', content: 'width=device-width,initial-scale=1'});
  meta({'http-equiv': 'Content-Security-Policy', content: `default-src 'none'; ${listed ? `script-src 'nonce-${token}'; ` : ''}style-src 'unsafe-inline'; img-src data:; media-src data:; font-src data:; frame-src data:; base-uri 'none'; form-action 'none'`});
  for (const s of document.head.querySelectorAll('style')) if (!s.id) style(ownCss(s.textContent, embed));
  style('html,body{height:auto}body{display:block;overflow:visible;-webkit-user-select:text;user-select:text;cursor:auto}#doc{padding-bottom:4em}#doc img{cursor:auto}.ck{content-visibility:visible}.callout-fold{transition:none}details.callout:not([open])>.callout-title>.callout-fold{transform:rotate(-90deg)}');
  page.className = root.className; page.style.cssText = root.style.cssText;
  d.body.className = document.body.className; d.body.classList.remove('noside', 'noaside', 'tabbed');
  const note = d.importNode(doc, true); d.body.append(note);

  note.querySelectorAll('script,link,meta,base,.mv-copy,.mv-big,.collapse-indicator').forEach(e => e.remove());
  note.querySelectorAll('.is-collapsed,.mv-folded').forEach(e => e.classList.remove('is-collapsed', 'mv-folded'));
  note.querySelectorAll('.mv-plain').forEach(e => e.classList.remove('mv-plain'));
  note.querySelectorAll('.mv-far').forEach(e => e.classList.remove('mv-far'));
  for (const s of note.querySelectorAll('style')) s.textContent = ownCss(s.textContent, embed);
  for (const m of note.querySelectorAll('[data-media]')) {
    if (m.dataset.media) m.setAttribute('src', m.dataset.media); else m.removeAttribute('src');
    m.removeAttribute('data-media'); m.removeAttribute('data-from');
  }
  for (const e of note.querySelectorAll('*')) {
    const link = e.localName === 'a';
    if (link) {
      const to = outward(e);
      if (to) e.setAttribute('href', to); else { e.removeAttribute('href'); e.removeAttribute('title'); }
    }
    for (const {name, value} of [...e.attributes]) {
      if (/^on/i.test(name) || /^(srcset|loading|background|data-(n|a|f|ext|c|l|iconed))$/i.test(name)) e.removeAttribute(name);
      else if ((name === 'src' && e.localName !== 'span') || name === 'poster' || (!link && /^(xlink:)?href$/.test(name) && value[0] !== '#')) e.setAttribute(name, embed(value));
      else if (name === 'style' && /url\(/i.test(value)) e.setAttribute(name, ownCss(value, embed));
    }
  }
  if (listed) {
    const make = (t, id, parent) => { const e = d.createElement(t); if (id) e.id = id; parent.append(e); return e; };
    const list = make('nav', 'toc', make('aside', 'aside', d.body)), cap = make('div', '', list), min = Math.min(...toc.map(h => h.level));
    cap.className = 'mv-cap'; cap.textContent = 'Outline';
    for (const h of toc) {
      const a = make('a', '', list); a.className = 'mv-row'; a.textContent = a.title = nfc(h.text);
      a.setAttribute('href', '#' + E(h.id)); a.style.setProperty('--d', h.level - min);
    }
    style('@media screen{body{display:flex;align-items:flex-start}#doc{flex:1;min-width:0}#doc{padding-bottom:40vh}#aside{position:sticky;top:0;height:100vh;padding-top:14px}#aside a{text-decoration:none;cursor:pointer}}');
    // The only script that may run: nothing from the note knows the number.
    const s = make('script', '', d.body); s.setAttribute('nonce', token); s.textContent = `(${markSection})(document)`;
  }
  return {html: '<!doctype html>\n' + page.outerHTML, urls, token};
}

// ---------- commands
function cmd(c) {
  if (!tab && !['pick', 'quit', 'closetab', 'theme', 'bigger', 'smaller', 'actual', 'aside', 'side'].includes(c)) return;
  if (/^tab\d$/.test(c)) { const t = c === 'tab9' ? tabs.at(-1) : tabs[c[3] - 1]; return t && activate(t); }
  switch (c) {
    case 'quick': $('palette').hidden = false; $('p').value = ''; suggest(); $('p').focus(); break;
    case 'search': if (!sideOn()) cmd('side'); q.focus(); q.select(); break;
    case 'find': if (doc.classList.contains('mv-file')) break; $('findbar').hidden = false; { const s = String(getSelection()).trim(); if (s && !s.includes('\n')) $('f').value = s; } $('f').focus(); $('f').select(); find(true); break;
    case 'looks': showLooks($('looks').hidden); break;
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
    case 'pdf': case 'html':
      if (cur && !exporting && !doc.classList.contains('mv-file')) ask(c);
      break;
    case 'obsidian': case 'reveal': if (cur) ipc(c, cur.path); break;
  }
}
$('top').addEventListener('click', e => { const b = e.target.closest('[data-cmd]'); if (b) cmd(b.dataset.cmd); });
for (const d of document.querySelectorAll('.drag')) d.addEventListener('mousedown', e => {
  if (e.button || e.target.closest('button,.mv-tab')) return;
  e.preventDefault();
  if (e.detail === 2) return ipc('zoom');
  if (root.classList.contains('mac')) return ipc('drag');
  // On Linux the window manager takes the mouse as soon as a drag starts, and a second click would never arrive.
  const stop = new AbortController(), o = {signal: stop.signal, capture: true};
  addEventListener('mouseup', () => stop.abort(), o);
  addEventListener('mousemove', m => {
    if (!(m.buttons & 1)) return stop.abort();
    if (Math.hypot(m.screenX - e.screenX, m.screenY - e.screenY) > 3) { stop.abort(); ipc('drag'); }
  }, o);
});
document.addEventListener('keydown', e => {
  if (e.key !== 'Escape' || e.isComposing) return;
  unpeek();
  if (!$('zoom').hidden) $('zoom').hidden = true; else if (!$('menu').hidden) $('menu').hidden = true; else if (!$('looks').hidden) { showLooks(false); $('looks-button').focus(); }
  else if (!$('findbar').hidden) closeFind(); else unpaint();
});

document.addEventListener('keydown', e => {
  if (e.key === 'Tab' && e.ctrlKey) { e.preventDefault(); cmd(e.shiftKey ? 'prevtab' : 'nexttab'); }
});
// macOS handles these through its menu bar.
if (!root.classList.contains('mac')) {
  const keys = {KeyO: 'quick', KeyE: 'obsidian', KeyF: 'find', BracketLeft: 'back', BracketRight: 'forward', Backslash: 'side', Equal: 'bigger', Minus: 'smaller', Digit0: 'actual', KeyQ: 'quit', KeyW: 'closetab', KeyT: 'newtab', KeyP: 'html', PageDown: 'nexttab', PageUp: 'prevtab'};
  for (let n = 1; n <= 9; n++) keys['Digit' + n] = 'tab' + n;
  const shifted = {KeyO: 'pick', KeyR: 'reveal', KeyF: 'search', Backslash: 'aside', KeyD: 'theme', KeyP: 'pdf', Equal: 'bigger'};
  document.addEventListener('keydown', e => {
    const c = e.altKey && !e.ctrlKey ? {ArrowLeft: 'back', ArrowRight: 'forward'}[e.code] : e.ctrlKey && !e.altKey && (e.shiftKey ? shifted : keys)[e.code];
    if (c) { e.preventDefault(); cmd(c); }
  });
  for (const b of document.querySelectorAll('[title]')) b.title = b.title.replace('⇧⌘', 'Ctrl+Shift+').replace('⌘', 'Ctrl+').replace('⇧↩', 'Shift+Enter').replace('↩', 'Enter');
}

function blank(msg, body) {
  cur = null; toc = []; near(); const d = el('div', 'mv-empty'); d.append(...(msg ? [el('h2', '', msg)] : []), ...(body || []));
  doc.replaceChildren(d); $('toc').replaceChildren(); $('back-links').replaceChildren(); $('crumb').textContent = ''; $('words').textContent = '';
}
// Excluded files come last, as in Obsidian.
function setNotes(s) { const low = new Set(s.excluded); index = [...s.notes, ...Object.keys(s.media).filter(p => s.media[p] === 'pdf')].map(path => ({path, t: title(path).toLowerCase(), p: nfc(path).toLowerCase(), low: low.has(path)})); }

window.app = {
  cmd,
  /** What is being dragged over the window, or was left over after a drop. */
  dragging(d) {
    if (exporting) return;
    if (!d) return cover();
    const names = l => l.length === 1 ? `“${nfc(l[0])}”` : l.length + ' items';
    if (d.dropped || !d.open.length) return cover('mdview cannot open ' + names(d.refuse), d.dropped ? 3000 : 0);
    cover('Drop to open ' + names(d.open));
  },
  /** The place to save to is known: get the note ready and hand it over. */
  async export(kind) {
    if (!cur || exporting) return;
    const was = base(), use = {look: ui.exportLook[kind], css: ui.snippets[kind]};
    exporting = {y: sc.scrollTop, open: [], links: [], old: [], use, restyled: use.look !== ui.look || use.css !== ui.css}; cover('Exporting…');
    try {
      if (exporting.restyled) { restyle(tab.space.look); await drawIcons(true); }
      // Paper is white.
      if (kind === 'pdf') { exporting.light = true; look(); }
      // Diagrams have their colours and font built in.
      exporting.redrawn = base() !== was || use.look !== ui.look;
      if (exporting.redrawn && doc.querySelector('.mermaid')) await show(cur.path, {keep: true});
      if (kind === 'html') { await everything(); return ipc('html', '', {...standalone(), small: ui.small}); }
      await everything();
      // Nothing can be unfolded on paper.
      for (const c of doc.querySelectorAll('details.callout:not([open])')) { c.open = true; exporting.open.push(c); }
      for (const a of doc.querySelectorAll('a[href],a[data-a]')) {
        // WebKit would write a link within the note as an address of this app.
        const to = outward(a)?.replace(/^#.*/, ''); exporting.links.push([a, a.getAttribute('href')]);
        if (to) a.setAttribute('href', to); else a.removeAttribute('href');
      }
      exporting.old = forPaper(); whole();
      await later(100); ipc('print');
    } catch (e) { report(e.stack || e); app.exported('The note could not be exported'); }
  },
  exported(problem) {
    const x = exporting; exporting = null; cover(problem, problem ? 5000 : 0);
    if (!x) return;
    for (const c of x.open) c.open = false;
    undo(x.old);
    for (const [a, to] of x.links) if (to == null) a.removeAttribute('href'); else a.setAttribute('href', to);
    if (x.restyled) restyle(tab.space.look); else look();
    if (x.redrawn) recolour();
    grow(); sc.scrollTop = x.y;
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
    setNotes(tab.space); buildTree(); drawMarks(); drawTags(); if (q.value.trim()) search();
    if (cur && !doc.classList.contains('mv-file')) show(cur.path, {keep: true});
  },
  linksReady(id) { if (tab?.space.id !== id) return; drawTags(); if (cur) links(); },
  async changed(id, files, list) {
    const s = spaces.get(id); if (!s) return;
    if (list) Object.assign(s, await get('/api/files?v=' + id).catch(() => ({})));
    // Tabs in the background are drawn again when they are shown.
    if (tab?.space !== s) return;
    if (list) { setNotes(s); buildTree(); drawMarks(); }
    if (cur && !has(s, cur.path)) { ++seq; blank('This file was moved or deleted'); }
    // Redraw for the note itself, a note it embeds, or a missing target that may exist now.
    else if (cur && (files.some(f => f === cur.path || cur.embeds.includes(f)) || (list && doc.querySelector('.is-unresolved,.mv-lost')))) show(cur.path, {keep: true});
    if (q.value.trim()) search();
  },
  // One at a time, in the order the requests were made.
  opens() { return opening = opening.then(opens).catch(report); }
};
let opening = (async () => {
  const b = await get('/api/boot');
  ui = {...ui, ...b.ui}; vaults = b.vaults; $('tags').open = !!ui.tags; $('marks').open = !!ui.marks; look();
})();
// "Reload" in the menu of the right mouse button must not lose the tabs.
addEventListener('pagehide', () => { leave(); sessionStorage.tabs = JSON.stringify({at: tabs.indexOf(tab), list: tabs.map(t => ({...t, space: t.space.id}))}); });
async function reloaded() {
  if (performance.getEntriesByType('navigation')[0]?.type !== 'reload') return;
  const {at, list} = JSON.parse(sessionStorage.tabs || '{"list":[]}');
  for (const t of list) t.space = await loadSpace(t.space).catch(() => null);
  tabs.push(...list.filter(t => t.space));
  if (tabs.length) await activate(tabs.includes(list[at]) ? list[at] : tabs[0]);
}
opening = opening.then(reloaded).catch(report);
async function opens() {
  for (const o of await get('/api/opens')) {
    const s = await loadSpace(o.space).catch(() => null); if (!s) continue;
    const shown = o.note && tabs.find(t => t.space === s && t.hist[t.at]?.path === o.note);
    if (shown) { await activate(shown); continue; }
    if (tab && (o.here || tab.at < 0)) {
      // Reuse this tab: chosen from the vault menu, or still empty.
      const old = tab.space;
      if (old !== s || o.note) { Object.assign(tab, {space: s, hist: [], at: -1, side: false}); cur = null; ++seq; useSpace(); look(); nav(); release(old); }
    } else await newTab(s);
    if (o.empty) continue;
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
