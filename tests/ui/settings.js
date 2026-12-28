test(async () => {
  const css = (s, k, pseudo) => getComputedStyle(doc.querySelector(s), pseudo)[k], seen = s => !!doc.querySelector(s)?.getClientRects().length;
  const order = () => [...tree.querySelectorAll('[data-n]')].map(b => b.dataset.n).join(' ');
  const app = o => outside('app.json ' + JSON.stringify(o)), looks = o => outside('appearance.json ' + JSON.stringify(o));
  const head = s => doc.querySelector(`[data-heading="${s}"]`), text = s => doc.innerText.includes(s);

  // Nothing set.
  await go('Note.md'); await until('starts', () => shows('Note.md', 'four'));
  await until('default size and font', () => css('p', 'fontSize') === '16px' && css('p', 'fontFamily').includes('system-ui') && css('code', 'fontFamily').includes('ui-monospace'));
  await until('default title, properties and width', () => seen('.inline-title') && seen('.metadata-container') && doc.getBoundingClientRect().width < 900);
  await until('default line breaks, guide and tabs', () => !!doc.querySelector('.el-p br') && css('li>ul', 'content', '::before') === '""' && css('pre', 'tabSize') === '4');
  await until('default order', () => order() === 'a.md b.md c.md Note.md');

  // Folding.
  click(head('B').firstChild);
  await until('folds a section up to the next heading of its level', () => !text('two') && !text('three') && text('one') && text('four') && text('foot'));
  toc.forEach(h => h.text === 'C' && jump(h.id, 0, seq));
  await until('going to a folded heading opens it', () => text('three') && text('two'));
  click(head('A').firstChild); click(head('D').firstChild); await until('folds all', () => !text('one') && !text('three') && !text('four') && text('foot'));
  $('f').value = 'three'; find(true); await until('find opens it too', () => text('three') && !text('four')); closeFind();
  await go('a.md'); cmd('back'); await until('a fold is remembered', () => shows('Note.md', 'one') && !text('four')); click(head('D').firstChild);
  click(doc.querySelector('li>.collapse-indicator')); await until('folds a list', () => !seen('li li') && seen('li'));

  // Everything changed while the app runs.
  app({propertiesInDocument: 'hidden', showInlineTitle: false, readableLineLength: false, strictLineBreaks: true, showIndentGuide: false, rightToLeft: true, tabSize: 8, foldHeading: false, foldIndent: false, showUnsupportedFiles: true, userIgnoreFilters: ['a']});
  await until('hides title and properties', () => shows('Note.md', 'four') && !seen('.inline-title') && !seen('.metadata-container'));
  await until('full width, strict breaks', () => !doc.querySelector('.el-p br') && getComputedStyle(doc).maxWidth === 'none');
  await until('no guide, wide tabs, right to left', () => css('li>ul', 'content', '::before') === 'none' && css('pre', 'tabSize') === '8' && css('p', 'direction') === 'rtl' && css('pre', 'direction') === 'ltr');
  await until('list indent follows the tab size', () => Math.abs(parseFloat(css('ul', 'paddingRight')) - 16 * .5625 * 8) < .1);
  await until('no folding', () => !seen('.collapse-indicator') && seen('li li'));
  await until('lists other files', () => order() === 'a.md b.md c.md Note.md x.docx');
  click(tree.querySelector('[data-n="x.docx"]'));
  q.value = 'word'; search(); await until('leaves out excluded files', () => hits.querySelectorAll('.mv-hit').length === 2 && !hits.querySelector('[data-n="a.md"]')); q.value = ''; search();

  // Sort order, as Obsidian saves it.
  const sort = o => outside('workspace.json ' + JSON.stringify({left: {children: [{state: {type: 'file-explorer', state: {sortOrder: o}}}]}}));
  app({}); await until('back to the defaults', () => seen('.inline-title') && seen('.metadata-container') && css('p', 'direction') === 'ltr' && !tree.querySelector('.mv-other'));
  sort('alphabeticalReverse'); await until('name, reversed', () => order() === 'Note.md c.md b.md a.md');
  sort('byModifiedTime'); await until('newest first', () => order() === 'Note.md b.md c.md a.md');
  sort('byModifiedTimeReverse'); await until('oldest first', () => order() === 'a.md c.md b.md Note.md');

  // Fonts: a theme may suggest some, the user's own win.
  outside('themes/T/theme.css body{--font-text-theme:"Theme Font";--font-monospace-theme:"Theme Mono";--font-interface-theme:"Theme UI"}');
  looks({cssTheme: 'T', baseFontSize: 99});
  const first = f => f.replaceAll('"', '').split(', ').find(x => x !== '??');
  await until('theme fonts', () => first(css('p', 'fontFamily')) === 'Theme Font' && first(css('code', 'fontFamily')) === 'Theme Mono' && first(getComputedStyle(tree).fontFamily) === 'Theme UI');
  await until('size stays within limits', () => css('p', 'fontSize') === '30px');
  looks({cssTheme: 'T', textFontFamily: 'Mine,Other', monospaceFontFamily: 'My Mono', interfaceFontFamily: 'My UI', baseFontSize: 14});
  await until('own fonts', () => first(css('p', 'fontFamily')) === 'Mine' && first(css('code', 'fontFamily')) === 'My Mono' && first(getComputedStyle(tree).fontFamily) === 'My UI' && css('p', 'fontSize') === '14px');

  // Without a community theme come the colours of Obsidian's own, as part of its look.
  const bg = () => getComputedStyle(document.body).backgroundColor, side = () => getComputedStyle($('side')).backgroundColor;
  looks({cssTheme: '', theme: 'obsidian', accentColor: '#8176d5'});
  await until('default theme, dark', () => bg() === 'rgb(28, 28, 28)' && side() === 'rgb(40, 40, 40)' && css('p', 'color') === 'rgb(218, 218, 218)');
  // Long lines of code wrap, also in the pieces that long code is drawn in, unless a snippet says otherwise.
  const pre = document.createElement('pre'), long = 'word '.repeat(99) + 'x'.repeat(999); pre.innerHTML = `<code>${long}\n<span class=ck style="content-visibility:visible">${long}</span></code>`; doc.append(pre);
  const wide = () => pre.firstChild.scrollWidth - pre.firstChild.clientWidth;
  await until('code wraps', () => wide() <= 0 && pre.querySelector('.ck').getBoundingClientRect().height > 60);
  doc.style.setProperty('--code-white-space', 'pre'); await until('or scrolls', () => wide() > 999); doc.style.removeProperty('--code-white-space'); pre.remove();
  await until('sizes of the default theme', () => css('p', 'lineHeight') === '21px' && css('p', 'marginTop') === '16px' && Math.abs(parseFloat(css('h1:not(.inline-title)', 'fontSize')) - 14 * 1.618) < .1);
  // Marked lines, also where a coloured token runs over several of them.
  const box = document.createElement('div'); box.innerHTML = '<pre data-hl="2,4-5,9"><code>one\n<i>two\nthree\nfour</i>\nfive\n</code></pre>'; doc.append(box); prepare(box, {});
  await until('marks lines of code', () => [...box.querySelectorAll('.mv-hl')].map(m => m.textContent).join('|') === 'two\n|four\nfive\n' && box.querySelector('code').textContent === 'one\ntwo\nthree\nfour\nfive\n' && box.querySelectorAll('.mv-hl')[1].querySelector('i').textContent === 'four'); box.remove();
  // As in Obsidian, the margins may be up to four values.
  document.body.style.setProperty('--file-margins', '8px 30px'); document.body.classList.add('readable');
  await until('margins of a theme', () => { const s = getComputedStyle(doc); return s.paddingLeft === '30px' && s.paddingRight === '30px' && s.paddingTop === '8px' && s.maxWidth === '700px'; });
  document.body.style.removeProperty('--file-margins'); look();
  // Links made for GitHub, and to an `<a id>` of the note's own.
  const gh = document.createElement('div'); gh.innerHTML = '<a id="own-mark"></a>'; doc.append(gh); toc.push({id: 'h:made-up-c', level: 1, text: 'made/up.c'}); gh.append(Object.assign(document.createElement('h2'), {id: 'h:made-up-c'}));
  await until('finds headings by looser names', () => named('h:madeupc') === gh.lastChild && named('h:own-mark') === gh.firstChild && named('h:nowhere') === null && named('h:') === null && named('h:search') === null); gh.remove(); toc.pop();
  const cell = document.createElement('table'); cell.innerHTML = '<tr><td>x</td></tr>'; doc.append(cell);
  const sides = () => ['Top', 'Right', 'Bottom', 'Left'].map(k => getComputedStyle(cell.querySelector('td'))[`border${k}Style`]).join(' ');
  await until('lines around table cells', () => sides() === 'solid solid solid solid');
  ui.look = false; ui.theme = 'dark'; restyle(tab.space.look); await until('own colours without the look', () => bg() === 'rgb(23, 27, 29)' && sides() === 'none none solid none'); cell.remove();
  ui.look = true; ui.theme = null; restyle(tab.space.look); await until('and back', () => bg() === 'rgb(28, 28, 28)');
  // A theme need not set every colour: the rest is Obsidian's, not the app's. Snippets may still colour the text.
  outside('themes/T/theme.css body{--text-normal:#fff}'); outside('snippets/c.css body.theme-dark{color:#c3c8c6}');
  looks({cssTheme: 'T', theme: 'obsidian', accentColor: '#8176d5', enabledCssSnippets: ['c']});
  await until('a theme builds on the default one', () => document.body.classList.contains('themed') && bg() === 'rgb(28, 28, 28)' && side() === 'rgb(40, 40, 40)' && css('code', 'color') === 'rgb(255, 255, 255)' && css('p', 'color') === 'rgb(195, 200, 198)');
  looks({theme: 'moonstone'}); await until('default theme, light', () => bg() === 'rgb(255, 255, 255)' && side() === 'rgb(246, 246, 246)');
});
