#!/usr/bin/env node
// One command that gets everything Tauri needs in place. Called by `npm run dev|build` and by tauri.conf.json (beforeBuildCommand).
'use strict';
const fs = require('fs');
const path = require('path');
const { execFileSync, execSync } = require('child_process');

const root = path.join(__dirname, '..');
const run = f => execFileSync(process.execPath, [path.join(__dirname, f)], { stdio: 'inherit', cwd: root });

run('build-ui.js');

// Sync cosmetics agent jar from canonical src-tauri/resources/ copy
const agentSrc = path.join(root, 'src-tauri', 'resources', 'inex-cosmetics-agent.jar');
if (fs.existsSync(agentSrc)) {
  for (const dst of [
    path.join(root, 'src', 'default-mods', 'inex-cosmetics-agent.jar'),
    path.join(root, 'dist-ui', 'default-mods', 'inex-cosmetics-agent.jar'),
  ]) {
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(agentSrc, dst);
  }
}

console.log('prepare: 100% Native Rust build prepared');

if (!fs.existsSync(path.join(root, 'src-tauri', 'icons', 'icon.ico'))) {
  console.log('prepare: generating Tauri icons from src/inex-logo.png');
  execSync('npx --no-install tauri icon src/inex-logo.png', { stdio: 'inherit', cwd: root });
}
