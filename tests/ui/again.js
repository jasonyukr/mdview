test(async () => {
  await until('starts', () => shows('One.md') && tabs.length === 1);
  outside('v/Two.md'); await until('a note opens in a tab of the running app', () => names() === 'One.md *Two.md' && shows('Two.md'));
  outside('w'); await until('so does a folder', () => shows('Beta.md') && tabs.length === 3);
  outside('nothing'); await wait(300); await until('without a file nothing changes', () => shows('Beta.md') && tabs.length === 3);
});
