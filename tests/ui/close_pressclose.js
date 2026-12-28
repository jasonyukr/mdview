test(async () => {
  await until('both tabs are back', () => restored && names() === 'One.md *Two.md' && shows('Two.md'));
  await wait(400); say('STEP ends');
  saveTabs(); ipc('pressclose'); // a late report must not bring the tabs back
  await wait(3000); say('FAIL the app is still running');
});
