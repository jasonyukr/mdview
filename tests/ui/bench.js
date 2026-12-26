// Opens an even spread of about 150 notes, then scrolls through the three with the most elements.
// WebKit draws no frames for a window that is fully covered, which would hang the run.
const drawn = () => Promise.race([new Promise(r => requestAnimationFrame(r)),
  wait(3000).then(() => { throw new Error('no frames are drawn; keep the window uncovered (' + document.visibilityState + ')'); })]);
test(async () => {
  const all = tab.space.notes, every = Math.max(1, Math.floor(all.length / 150)), seen_ = [], start = performance.now();
  const at_ = (l, f) => l[Math.floor((l.length - 1) * f)].toFixed(0);
  for (let i = 0; i < all.length && performance.now() - start < 25000; i += every) {
    const t = performance.now(); await show(all[i], {}); void sc.scrollHeight; const first = performance.now() - t;
    await loading; void sc.scrollHeight;
    seen_.push({path: all[i], first, full: performance.now() - t, size: doc.getElementsByTagName('*').length});
  }
  for (const k of ['first', 'full']) { const l = seen_.map(n => n[k]).sort((a, b) => a - b); say(`SHOWS open, ${k}: ${l.length} notes, p50 ${at_(l, .5)} p90 ${at_(l, .9)} max ${at_(l, 1)} ms`); }
  for (const n of seen_.sort((a, b) => b.size - a.size).slice(0, 3)) {
    await show(n.path, {}); await loading; await drawn(); await drawn();
    const l = [], h = sc.scrollHeight, by = Math.max(300, h / 150); let last = performance.now();
    for (let y = 0; y < h && l.length < 150; y += by) { sc.scrollTop = y; await drawn(); const now = performance.now(); l.push(now - last); last = now; }
    l.sort((a, b) => a - b); say(`SHOWS scroll, ${n.size} elements: p50 ${at_(l, .5)} p95 ${at_(l, .95)} max ${at_(l, 1)} ms per frame`);
  }
});
