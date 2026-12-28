test(async () => {
  await until('both tabs are back', () => restored && names() === 'One.md *Two.md' && shows('Two.md'));
  await wait(400); say('STEP ends');
  cmd('closetab'); await until('one is left', () => tabs.length === 1); say('STEP ends'); cmd('closetab');
  await wait(3000); say('FAIL the app is still running');
});
