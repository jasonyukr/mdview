test(async () => {
  const part = i => doc.querySelector(`[data-heading="Part ${i}"]`), at = e => e.getBoundingClientRect().top - sc.getBoundingClientRect().top;
  const hidden = () => doc.querySelectorAll('.mv-far').length, blocks = () => doc.firstChild.children.length, seen_ = e => !!e.getClientRects().length;
  /** The screen is covered with blocks from edge to edge. */
  const filled = () => { const s = sc.getBoundingClientRect(), z = doc.firstChild.getBoundingClientRect(); return z.top <= s.top + 60 && (z.bottom >= s.bottom || sc.scrollTop + sc.clientHeight >= sc.scrollHeight - sc.clientHeight); };
  const to = async y => { sc.scrollTop = y; await wait(60); };
  await until('opens', () => shows('Long.md') && toc.length === 900); await loading;
  await until('most of it is not drawn', () => far && hidden() > blocks() * .8 && filled());
  // As tall as when everything is drawn, and each heading in its true place.
  const tall = sc.scrollHeight; whole(); await until('nothing is left hidden', () => !hidden() && !above.offsetHeight && !below.offsetHeight);
  const full = sc.scrollHeight, spots = [1, 200, 450, 899].map(i => [i, at(part(i)) + sc.scrollTop]); grow();
  await until('same height either way', () => Math.abs(tall - full) < 3 && Math.abs(sc.scrollHeight - full) < 3);
  let off = 0; for (const [i, y] of spots) { await to(y - 100); off = Math.max(off, seen_(part(i)) ? Math.abs(at(part(i)) + sc.scrollTop - y) : 1e9); }
  await until('blocks are where they belong', () => off < 3);
  let bare = 0; for (let y = 0; y < full; y += full / 40) { await to(y); if (!filled()) bare++; }
  await until('no gaps while scrolling down', () => !bare);
  for (let y = full; y > 0; y -= full / 40) { await to(y); if (!filled()) bare++; }
  await until('nor up', () => !bare && hidden() > blocks() * .8);

  jump(part(700).id, 0, seq); await until('jumps to a heading far away', () => Math.abs(at(part(700))) < 40);
  await until('the outline follows', () => $('toc').querySelector('.on')?.textContent === 'Part 700');
  await to(sc.scrollTop - 400); await until('and back', () => /Part 69\d/.test($('toc').querySelector('.on')?.textContent));
  cmd('find'); $('f').value = 'text of part 123 '; find(true);
  await until('finds text far away', () => ranges.length === 1 && seen_(part(123)) && at(part(123)) > -200 && at(part(123)) < sc.clientHeight);
  $('f').value = 'inside 602'; find(true); await until('and inside a closed callout', () => { const b = ranges[0].getBoundingClientRect(); return b.height > 0 && b.top > 0 && b.top < innerHeight; }); closeFind();

  // Folding a heading above must not leave gaps or lose the place.
  await to(0); part(1).querySelector('.collapse-indicator').dispatchEvent(new MouseEvent('click', {bubbles: true}));
  await until('folds', () => !!doc.querySelector('.mv-folded') && Math.abs(sc.scrollHeight - full) > 20 && filled());
  part(1).querySelector('.collapse-indicator').dispatchEvent(new MouseEvent('click', {bubbles: true}));
  await until('and unfolds', () => !doc.querySelector('.mv-folded') && Math.abs(sc.scrollHeight - full) < 40);
  await to(spots[2][1]); const e = part(450), y = at(e), d = [...doc.querySelectorAll('details.callout')].filter(seen_).find(d => at(d) < 0);
  d.open = true; await wait(60); const grown = at(e); await to(sc.scrollTop + 1); await until('a part that grew moves nothing twice', () => Math.abs(at(e) - grown + 1) < 3 && y < 1e6);
  await to(full / 2); const mark = [...doc.querySelectorAll('h2')].filter(seen_).find(h => at(h) > 0), was = at(mark);
  cmd('bigger'); await wait(400); await until('text size measures again', () => far && filled() && seen_(mark) && Math.abs(at(mark) - was) < sc.clientHeight); cmd('actual'); await wait(400);

  document.execCommand('selectAll'); await until('select all takes all of it', () => { const s = String(getSelection()); return s.includes('Text of part 0 ') && s.includes('Text of part 450 ') && s.includes('Text of part 899 '); });
  getSelection().removeAllRanges(); await until('then draws little again', () => hidden() > blocks() * .7);
  const r = document.createRange(), h = [...doc.querySelectorAll('h2')].find(seen_); r.selectNodeContents(h); getSelection().addRange(r); const text = String(getSelection());
  await to(sc.scrollTop + 9000); await until('selected text survives scrolling away', () => String(getSelection()) === text && seen_(h)); getSelection().removeAllRanges();

  const {html} = standalone(); await until('an export has all of it', () => !html.includes('class="el-h2 mv-far') && !/ mv-far["\s]/.test(html.slice(html.indexOf('<article'))) && html.includes('Text of part 899'));
  await to(20000); await go('Short.md'); await until('short notes are drawn whole', () => shows('Short.md') && !far && !above.offsetHeight && !below.offsetHeight);
  cmd('back'); await until('back to the same place', () => shows('Long.md') && far && Math.abs(sc.scrollTop - 20000) < 3 && filled());
  cmd('forward'); await until('forward', () => shows('Short.md')); click(doc.querySelector('a[data-n]')); await until('link to a heading far down', () => cur.path === 'Long.md' && Math.abs(at(part(700))) < 40);
  const place_ = sc.scrollTop; outside('edit'); await until('live reload keeps the place', () => doc.textContent.includes('EDITED') && Math.abs(sc.scrollTop - place_) < 3 && far && filled());
  await go('Pictures.md'); await loading; await to(15000); await go('Short.md'); cmd('back'); await until('place kept below pictures', () => cur.path === 'Pictures.md' && far && Math.abs(sc.scrollTop - 15000) < 250 && filled());
  await go('Short.md'); outside('counters'); await until('snippet arrives', () => oddCss()); await go('Long.md'); await loading; await until('numbered headings need every block drawn', () => !far && !hidden());
});
