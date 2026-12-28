test(async () => {
  await until('starts without a note', () => restored && !cur && names() === '*-' && doc.innerText.includes('New tab'));
  await until('but with the vault', () => !!tree.querySelector('[data-n="One.md"]') && $('tabs').hidden);
  click(tree.querySelector('[data-n="One.md"]'));
  await until('a note opens in the empty tab', () => names() === '*One.md' && shows('One.md'));
  await wait(500);
});
