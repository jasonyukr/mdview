test(async () => {
  const row = id => !$(id).closest('label').hidden, asks = () => !$('ask').hidden, done = () => !asks() && !exporting && $('cover').hidden;
  const size_ = () => getComputedStyle(doc.querySelector('p')).fontSize, spaced = () => getComputedStyle(doc.querySelector('p')).letterSpacing === '3px';
  const same = (what, got, want) => say(got === want ? 'PASS ' + what : `FAIL ${what}: ${got}`);
  let made; const real = standalone; standalone = () => { const r = real(); made = r.html; return r; };
  /** Exports with the given switches and returns the text size, theme and snippet of the result. */
  const html = async (look, css) => {
    made = null; cmd('html'); $('with-look').checked = look; $('snippets').checked = css; answer(1);
    await until(`exports with look ${look}, snippets ${css}`, () => made && done(), 20000);
    const d = new DOMParser().parseFromString(made, 'text/html'), all = [...d.querySelectorAll('style')].map(s => s.textContent).join();
    return [d.documentElement.style.getPropertyValue('--fs'), all.includes('--from-theme') ? 'theme' : '-', all.includes('letter-spacing:3px') ? 'snippet' : '-'].join(' ');
  };
  await until('starts', () => shows('Diagram.md') && size_() === '21px' && spaced()); await until('diagram', () => !!doc.querySelector('.mermaid svg'));
  cmd('pdf'); await until('a PDF can have both', () => asks() && row('with-look') && row('snippets') && !row('outline') && $('with-look').checked && !$('snippets').checked); answer(0);
  cmd('html'); await until('so can HTML', () => asks() && row('with-look') && row('snippets') && $('with-look').checked && $('snippets').checked); answer(0);
  same('all of it', await html(true, true), '21px theme snippet');
  same('no look', await html(false, true), '16px - snippet');
  same('no snippets', await html(true, false), '21px theme -');
  same('neither', await html(false, false), '16px - -');
  await until('the screen is as before', () => size_() === '21px' && spaced() && ui.look && ui.css && document.body.classList.contains('themed'));
  await until('and so are diagrams', () => !!doc.querySelector('.mermaid svg'));
  cmd('html'); await until('remembers both', () => asks() && !$('with-look').checked && !$('snippets').checked); answer(0);
  let small = false; const o = new MutationObserver(() => { small ||= !!exporting && size_() === '16px' && base() === 'light'; }); o.observe(document, {attributes: true, subtree: true, childList: true});
  cmd('pdf'); await until('for each kind alone', () => asks() && $('with-look').checked); $('with-look').checked = false; answer(1);
  await until('a PDF without the look', () => small && done(), 20000); o.disconnect();
  await until('screen after the PDF', () => size_() === '21px' && spaced() && base() === 'dark');
  // The switches on screen do not decide what an export can have.
  ui.look = ui.css = false; restyle(tab.space.look); await until('plain on screen', () => size_() === '16px' && !spaced());
  same('still exports with everything', await html(true, true), '21px theme snippet');
  await until('stays plain on screen', () => size_() === '16px' && !spaced() && !document.body.classList.contains('themed'));
});
