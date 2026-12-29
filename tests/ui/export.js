test(async () => {
  const same = (what, got, want) => say(got === want ? 'PASS ' + what : `FAIL ${what}: ${got}`), css = s => ownCss(s, u => 'E:' + u);
  same('css: web pictures', css('a{background:url( "https://x.y/a(1).png" )}b{background:url(//x.y/b)}'), 'a{background:url("E:https://x.y/a(1).png")}b{background:url("E:https://x.y/b")}');
  same('css: own data and fragments stay', css(`a{b:url("data:x,)")}c{d:url('#e')}f{g:url(data:y)}`), `a{b:url("data:x,)")}c{d:url('#e')}f{g:url(data:y)}`);
  same('css: other addresses go', css('a{b:url(img/c.png)}d{e:url(file:///f)}'), 'a{b:url("data:,")}d{e:url("data:,")}');
  same('css: imports go', css(`@import url('https://x.y/css?w@400;700');@import "z.css" screen;a{}`), 'a{}');
  same('css: web fonts go, own fonts stay', css('@font-face{src:url(https://x.y/f)}@font-face{src:url("data:font/woff2,x")}a{}'), '@font-face{src:url("data:font/woff2,x")}a{}');
  same('css: cannot end its element', css('a::before{content:"</style><b>"}'), 'a::before{content:"<\\/style><b>"}');

  await until('starts', () => shows('All.md', 'the end'));
  cmd('theme'); if (base() !== 'dark') cmd('theme');
  folded.add(doc.querySelector('[data-heading="Folded"]').id); fold();
  await until('part of the note is folded', () => base() === 'dark' && !!doc.querySelector('.mv-folded'));
  await until('a broken video can be opened elsewhere', () => !!doc.querySelector('video + .mv-big'));
  sc.scrollTop = 300; await wait(50);
  // Pictures above may still grow; what counts is that the text stays where it was.
  const at = () => doc.querySelector('[data-heading="Folded"]').getBoundingClientRect().top, y = at(), still = () => Math.abs(at() - y) < 2;
  const over = () => !exporting && $('cover').hidden, code = [...doc.querySelectorAll('pre[data-c]')].at(-1);
  same('code far below is not highlighted yet', code.querySelector('span[class*=s-]'), null);
  // An export can be over before the next look at the screen, so its messages are recorded.
  const told = []; new MutationObserver(() => told.push($('cover').textContent)).observe($('cover'), {childList: true});
  const ran = n => told.filter(t => t === 'Exporting…').length === n;
  const asks = () => !$('ask').hidden, row = id => !$(id).closest('label').hidden, text = () => $('ask').innerText;
  /** Asks to export and answers the question. */
  const send = (kind, o = {}) => { cmd(kind); for (const k in o) $(k).checked = o[k]; click($('ask').querySelector('[data-ask="1"]')); };
  cmd('html'); await until('asks what an HTML file should have', () => asks() && text().includes('Export to HTML') && row('outline') && row('snippets') && row('small') && $('outline').checked && $('snippets').checked && !$('small').checked);
  $('outline').checked = $('snippets').checked = false; press($('ask').firstChild, 'Escape'); await until('escape cancels and changes nothing', () => !asks() && ui.outline && ui.snippets.html && !exporting);
  cmd('pdf'); await until('asks about snippets for a PDF', () => asks() && text().includes('Export to PDF') && !row('outline') && !row('small') && row('snippets') && !$('snippets').checked);
  click($('ask').querySelector('[data-ask="0"]')); await wait(100); await until('cancel cancels', () => !asks() && !exporting && $('cover').hidden);

  // Snippets made for a dark screen, on paper.
  const h = doc.querySelector('[data-heading="Top"]'), look_ = (e, k) => getComputedStyle(e)[k], mark = '.snippet-mark';
  same('the snippet applies on screen', [look_(h, 'webkitBackgroundClip'), look_(doc, 'color')].join(), 'text,rgb(195, 200, 198)');
  $('f').value = 'top'; find(true); same('a match in a gradient heading can be read', [look_(h, 'backgroundImage'), look_(h, 'webkitTextFillColor') !== 'rgba(0, 0, 0, 0)'].join(), 'none,true');
  closeFind(); same('and the gradient comes back', look_(h, 'webkitBackgroundClip'), 'text'); sc.scrollTop += at() - y; await wait(50);
  const styles = doc.outerHTML, old = forPaper();
  same('gradient headings become plain on paper', [look_(h, 'backgroundImage'), look_(h, 'webkitTextFillColor'), look_(h, 'color')].join(), 'none,rgb(191, 70, 91),rgb(191, 70, 91)');
  same('pale text becomes dark on paper', look_(doc, 'color'), 'rgb(28, 36, 39)');
  undo(old); { const now = doc.outerHTML; let i = 0; while (i < now.length && now[i] === styles[i]) i++; same('and all of it is undone', now === styles ? '' : styles.slice(i - 60, i + 60) + ' => ' + now.slice(i - 60, i + 60), ''); }
  const parse = () => new DOMParser().parseFromString(standalone().html, 'text/html');
  ui.outline = false; let p = parse(); same('no outline when it is off, and no script', !!p.querySelector('#aside,#toc,script') || standalone().html.includes('script-src'), false);
  ui.outline = true; p = parse(); const rows = [...p.querySelectorAll('#aside #toc a')];
  same('outline lists the headings', rows.map(a => a.textContent).join(), toc.map(h => h.text).join());
  same('outline is indented by level', rows.map(a => a.style.getPropertyValue('--d')).join(), toc.map(h => h.level - 1).join());
  same('each row leads to its heading', rows.every(a => p.getElementById(decodeURIComponent(a.getAttribute('href').slice(1)))?.matches('h1,h2,h3,h4,h5,h6')), true);
  // The app's own policy keeps the script in the page from running here, so it is started by hand.
  const f = el('iframe'); f.style.cssText = 'position:fixed;inset:0;width:1000px;height:500px'; document.body.append(f);
  f.contentDocument.open(); f.contentDocument.write(standalone().html); f.contentDocument.close();
  const fd = f.contentDocument, fw = f.contentWindow, marked = () => [...fd.querySelectorAll('#toc .on')].map(a => a.textContent).join(); markSection(fd);
  same('the outline of the page starts at the top', marked(), toc[0].text);
  fd.querySelector('[data-heading="Folded"]').scrollIntoView(); await until('it follows the page', () => marked() === 'Folded');
  fw.scrollTo(0, 0); await until('and back', () => marked() === toc[0].text); f.remove();
  ui.css = false; restyle(tab.space.look); same('no snippets when they are off', standalone().html.includes(mark), false);
  ui.css = true; restyle(tab.space.look); same('snippets when they are on', standalone().html.includes(mark), true);
  send('html', {outline: false, snippets: false}); await until('exports without either', () => ran(1) && over() && !ui.outline && !ui.snippets.html && !ui.snippets.pdf, 30000);
  same('snippets are back on screen', look_(h, 'webkitBackgroundClip'), 'text');
  cmd('html'); await until('remembers the choice', () => asks() && !$('outline').checked && !$('snippets').checked); $('outline').checked = $('snippets').checked = $('small').checked = true; press($('outline'), 'Enter');
  await until('html is done, behind a message', () => ran(2) && over() && ui.outline && ui.small, 30000);
  await until('everything was drawn for it', () => !!code.querySelector('span[class*=s-]') && !!doc.querySelector('.mermaid svg'));
  await until('html leaves the view alone', () => base() === 'dark' && still() && !!doc.querySelector('.mv-folded') && !!doc.querySelector('.mv-copy'));
  const hrefs = () => [...doc.querySelectorAll('a')].map(a => a.getAttribute('href')).join(), before = hrefs();
  let light = false, open = false; const o = new MutationObserver(() => { light ||= document.body.classList.contains('theme-light'); open ||= !!doc.querySelector('details.callout[open]'); });
  o.observe(document.body, {subtree: true, attributes: true, childList: true});
  send('pdf', {snippets: true}); await until('pdf is done', () => light && over(), 30000); o.disconnect();
  await until('links in the note are back', () => hrefs() === before);
  await until('pdf is light and unfolded', () => light && open);
  await until('pdf leaves the view as it was', () => base() === 'dark' && document.body.classList.contains('theme-dark') && still() && !doc.querySelector('details.callout[open]') && !!doc.querySelector('.mv-folded'));
  // Folded away, the diagram waits until it is seen; then it has the dark colours again.
  folded.clear(); hiding = true; fold(); doc.querySelector('[data-heading="Folded"]').scrollIntoView();
  await until('diagram is drawn again', () => !!doc.querySelector('.mermaid svg'));

  await go('Bad.md'); cmd('html'); await until('no outline without headings', () => asks() && !row('outline')); answer(1); await until('missing web pictures are counted', () => /^Saved, but 1 file /.test($('cover').textContent), 30000);
  cover(); await go('Blocked.md'); send('html'); await until('a failed save is reported', () => /^The note could not be saved/.test($('cover').textContent) && !exporting, 30000);
  cover(); send('pdf'); await until('a failed pdf is reported', () => /^The note could not be saved/.test($('cover').textContent) && !exporting, 30000);
  cover(); await go('pic.svg'); cmd('html'); cmd('pdf'); await wait(200); await until('no question for them', () => !asks()); await until('attachments are not exported', over);
  outside('no snippets'); await until('snippets are gone', () => !tab.space.look.css.length);
  await go('Bad.md'); cmd('html'); await until("Obsidian's default theme is a choice", () => asks() && row('with-look') && !row('snippets') && !row('outline')); answer(0);
  tab.space.look.stock = false; // as in a folder that Obsidian never opened
  const m = told.length; cmd('html'); await until('no question without a choice', () => !asks() && told.length > m && !exporting, 30000);
});
