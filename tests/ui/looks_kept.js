test(async () => {
  await until('the choice was kept', () => shows('One.md') && getComputedStyle(doc).fontSize === '16px' && getComputedStyle(doc.querySelector('p')).letterSpacing === '3px');
  click($('looks-button')); await until('and is shown', () => !$('looks').hidden && !$('use-look').checked && $('use-css').checked);
});
