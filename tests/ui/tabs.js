test(async () => {
  await until('opens the given note with no tab bar', () => shows('One.md') && tabs.length === 1 && $('tabs').hidden);
  // A picture that comes in later would move the page along.
  await until('picture is there', () => { const i = doc.querySelector('img'); return i.complete && i.offsetHeight > 0; });
  sc.scrollTop = 700; await wait(50);
  click(link('Two.md'), meta);
  await until('modifier-click opens a tab beside', () => names() === 'One.md *Two.md' && shows('Two.md') && sc.scrollTop === 0);
  cmd('prevtab');
  await until('scroll position kept', () => shows('One.md') && Math.abs(sc.scrollTop - 700) < 2);
  click(link('Two.md'));
  await until('plain click stays in the tab', () => names() === '*Two.md Two.md' && tab.at === 1 && shows('Two.md'));
  cmd('back');
  await until('back restores note and scroll', () => shows('One.md') && Math.abs(sc.scrollTop - 700) < 2 && !$('fwd').disabled);
  cmd('newtab');
  await until('new tab asks for a note', () => !$('palette').hidden && names() === 'One.md *- Two.md' && !cur);
  $('p').value = 'three'; suggest(); press($('p'), 'Enter');
  await until('palette fills the new tab', () => names() === 'One.md *Three.md Two.md' && shows('Three.md'));
  cmd('tab9'); await until('last tab', () => names() === 'One.md Three.md *Two.md');
  cmd('nexttab'); await until('next wraps round', () => names() === '*One.md Three.md Two.md');
  for (let i = 0; i < 13; i++) cmd('nexttab');
  await until('fast switching ends on the right note', () => names() === 'One.md *Three.md Two.md' && shows('Three.md', 'third'));
  click(tree.querySelector('[data-n="Two.md"]'), {button: 1});
  await until('middle click in the tree', () => names() === 'One.md Three.md *Two.md Two.md');
  ipc('vault', ROOT + '/w');
  await until('another vault takes over the tab', () => tabs.length === 4 && tab.space.notes.includes('Beta.md') && shows('Beta.md') && tree.innerText.trim() === 'Beta');
  const id = tab.space.id; cmd('closetab');
  await until('closing goes back to a neighbour', () => tabs.length === 3 && tab.space.id !== id && !!cur);
  await until('unused vault is released', async () => !spaces.has(id) && (await fetch('/api/space?v=' + id)).status === 404);
  while (tabs.length > 1) { cmd('closetab'); await wait(20); }
  await until('bar hides with one tab', () => $('tabs').hidden && !!cur);
});
