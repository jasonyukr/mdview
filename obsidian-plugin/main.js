const { Plugin, Notice } = require('obsidian');
const { spawn } = require('child_process');
const { existsSync } = require('fs');

// Linux: an mdview installed with install-linux.sh, or else the Flatpak.
const LINUX = `for m in "$HOME/.local/bin/mdview" "$(command -v mdview)"; do
  [ -x "$m" ] && exec "$m" "$1"
done
exec flatpak run io.github.jasonyukr.mdview "$1"`;

function launch(path) {
  let cmd = ['open', '-a', 'mdview', path];
  if (process.platform === 'linux') {
    cmd = ['sh', '-c', LINUX, 'sh', path];
    // Obsidian is a Flatpak itself: start mdview outside its sandbox.
    if (existsSync('/.flatpak-info')) cmd = ['flatpak-spawn', '--host', ...cmd];
  }
  const failed = why => new Notice('Could not open mdview: ' + why);
  // On Linux this may be mdview itself, so it has to outlive Obsidian.
  const p = spawn(cmd[0], cmd.slice(1), { detached: true, stdio: 'ignore' }), start = Date.now();
  p.on('error', e => failed(e.message));
  p.on('exit', code => { if (code && Date.now() - start < 5000) failed('exit code ' + code); });
  p.unref();
}

module.exports = class extends Plugin {
  onload() {
    const open = file => launch(this.app.vault.adapter.getFullPath(file.path));

    this.registerEvent(this.app.workspace.on('file-menu', (menu, file) => {
      if (file.children || file.extension === 'md')
        menu.addItem(i => i.setTitle('Open in mdview').setIcon('book-open').setSection('system').onClick(() => open(file)));
    }));

    this.addCommand({ id: 'open', name: 'Open current note', checkCallback: checking => {
      const file = this.app.workspace.getActiveFile();
      if (file?.extension !== 'md') return false;
      if (!checking) open(file);
      return true;
    } });
  }
};
