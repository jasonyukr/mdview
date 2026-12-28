test(async () => {
  if (!sessionStorage.again) {
    await until('starts', () => shows('One.md'));
    await go('Three.md'); await until('a second note', () => shows('Three.md'));
    await newTab(tab.space, 'sub/Deep.md'); await until('a second tab', () => shows('sub/Deep.md')); await wait(100);
    sc.scrollTop = 300; await wait(100);
    sessionStorage.again = 1; location.reload(); return wait(10000);
  }
  await until('a reload keeps tabs and place', () => names() === 'Three.md *sub/Deep.md' && shows('sub/Deep.md') && Math.abs(sc.scrollTop - 300) < 2);
  if (!root.classList.contains('mac')) return;
  ipc('rightclick', '', [innerWidth - 40, innerHeight - 40]);
  await until('the menu closes the tab', () => names() === '*Three.md' && shows('Three.md'));
  cmd('back'); await until('and the other still has its history', () => shows('One.md'));
});
