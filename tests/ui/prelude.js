// Helpers for the scripts in this folder, which run inside the page after app.js.
const wait = ms => new Promise(r => setTimeout(r, ms)), say = m => ipc('error', m);
/** Polls, so that tests take no longer than the app does. */
async function until(what, f, ms = 5000) {
  const end = performance.now() + ms;
  for (;;) {
    let v; try { v = await f(); } catch { v = false; }
    if (v) return say('PASS ' + what);
    if (performance.now() > end) return say('FAIL ' + what + ' | tabs ' + names() + ' | note ' + cur?.path + ' | y ' + Math.round(sc.scrollTop) + ' | ' + doc.innerText.replace(/\s+/g, ' ').slice(0, 120));
    await wait(10);
  }
}
const names = () => tabs.map(t => (t === tab ? '*' : '') + (t.hist[t.at]?.path || '-')).join(' ');
const click = (e, o = {}) => e.dispatchEvent(new MouseEvent(o.button ? 'auxclick' : 'click', {bubbles: true, cancelable: true, ...o}));
const press = (e, key, o = {}) => e.dispatchEvent(new KeyboardEvent('keydown', {key, bubbles: true, cancelable: true, ...o}));
const meta = root.classList.contains('mac') ? {metaKey: true} : {ctrlKey: true};
const shows = (path, text = '') => cur?.path === path && doc.innerText.includes(text);
const link = path => doc.querySelector(`a[data-n="${path}"]`);
/** Asks tests/ui.rs to do something outside the page. */
const outside = name => say('STEP ' + name);
const test = f => opening.then(f).catch(e => say('FAIL threw ' + (e.stack || e))).then(() => say('DONE'));
// The real pointer may rest anywhere over the window, and would hover over what is there.
for (const t of ['mouseover', 'mouseout', 'mousemove']) addEventListener(t, e => { if (e.isTrusted) e.stopImmediatePropagation(); }, true);
