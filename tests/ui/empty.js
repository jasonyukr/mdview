test(async () => {
  await until('starts without a note', () => !cur && names() === '*-' && doc.innerText.trim() === 'Go to note');
  await until('but with the vault', () => !!tree.querySelector('[data-n="One.md"]') && $('tabs').hidden);
  click(tree.querySelector('[data-n="One.md"]'));
  await until('a note opens in the empty tab', () => names() === '*One.md' && shows('One.md'));
  click(tree.querySelector('[data-n="Two.md"]'), {button: 1});
  await until('and another beside it', () => names() === 'One.md *Two.md' && shows('Two.md'));
  await wait(500); cmd('closetab'); await until('one is left', () => tabs.length === 1);
  say('STEP ends'); cmd('closetab');
  await wait(3000); say('FAIL the app is still running');
});
