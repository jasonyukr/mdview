// Reports what is on screen after a launch; tests/ui.rs compares it.
test(async () => {
  await until('has settled', () => !!cur);
  say(`SHOWS ${names()} side=${sideOn()} y=${Math.round(sc.scrollTop)}`);
  await wait(600); // saving is delayed a little
});
