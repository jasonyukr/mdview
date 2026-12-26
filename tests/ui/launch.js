// Reports what is on screen once everything is restored; tests/ui.rs compares it.
test(async () => {
  await until('has settled', () => restored && !!cur);
  const y = sc.scrollTop; say(`SHOWS ${names()} side=${sideOn()} y=${Math.round(y)}`);
  if (cur.path === 'One.md' && !y) sc.scrollTop = 640;
  await wait(600); // saving is delayed a little
});
