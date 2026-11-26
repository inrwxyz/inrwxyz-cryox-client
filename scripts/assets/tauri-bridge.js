/* CRYOX CLIENT — Tauri v2 Native Bridge (window.inexAPI -> inex_invoke) */
(function () {
  'use strict';
  var T = window.__TAURI__;
  if (!T) { console.error('[X] Tauri API not available (withGlobalTauri must be true).'); return; }
  var tauriInvoke = T.core.invoke;

  function invoke(channel) {
    var args = Array.prototype.slice.call(arguments, 1);
    return tauriInvoke('inex_invoke', { channel: channel, args: args }).catch(function (e) {
      throw (e instanceof Error) ? e : new Error(String(e));
    });
  }
  var listeners = {};
  function on(channel, handler) {
    (listeners[channel] = listeners[channel] || []).push(handler);
  }
  T.event.listen('inex-event', function (e) {
    var p = e.payload || {};
    var list = listeners[p.channel];
    if (!list) return;
    for (var i = 0; i < list.length; i++) {
      try { list[i](null, p.data); } catch (err) { console.error(err); }
    }
  });

  var win = T.window.getCurrentWindow();

  var api = {
    minimizeWindow: function () { return win.minimize(); },
    maximizeWindow: function () { return win.toggleMaximize(); },
    closeWindow: () => invoke('window:close'),
    writeClipboardText: function (text) {
      text = String(text == null ? '' : text);
      var fallback = function () {
        var ta = document.createElement('textarea');
        ta.value = text; ta.style.position = 'fixed'; ta.style.opacity = '0';
        document.body.appendChild(ta); ta.select();
        try { document.execCommand('copy'); } catch (_) {}
        ta.remove();
      };
      if (navigator.clipboard && navigator.clipboard.writeText) {
        return navigator.clipboard.writeText(text).catch(function () { fallback(); });
      }
      fallback();
      return Promise.resolve();
    },
    openExternal: url => invoke('shell:openExternal', url),

    getBootstrapState: () => invoke('get-bootstrap-state'),

    getSettings: () => invoke('settings:get'),
    updateSettings: partial => invoke('settings:update', partial),
    resetSettings: () => invoke('settings:reset'),

    listVersions: opts => invoke('versions:list', opts),
    getSupportedLoaders: mcVersion => invoke('loaders:supported', mcVersion),

    listProfiles: () => invoke('profiles:list'),
    createProfile: payload => invoke('profiles:create', payload),
    updateProfile: (id, updates) => invoke('profiles:update', id, updates),
    deleteProfile: id => invoke('profiles:delete', id),
    setActiveProfile: id => invoke('profiles:setActive', id),
    openProfileFolder: id => invoke('profiles:openFolder', id),

    listHudMods: profileId => invoke('hud:listJars', profileId),
    uploadHudMod: () => invoke('hud:uploadJar'),

    listAccounts: () => invoke('accounts:list'),
    setActiveAccount: id => invoke('accounts:setActive', id),
    addLocalAccount: username => invoke('accounts:addLocal', username),
    removeAccount: (id, deleteCloud) => invoke('accounts:remove', id, deleteCloud),
    getMicrosoftLoginUrl: () => invoke('accounts:microsoftUrl'),
    loginMicrosoftAccount: () => invoke('accounts:microsoftLogin'),

    addSkinSlot: name => invoke('skins:addSlot', name),
    updateSkinSlot: (slotId, patch) => invoke('skins:updateSlot', slotId, patch),
    deleteSkinSlot: slotId => invoke('skins:deleteSlot', slotId),

    searchModrinth: opts => invoke('content:search', opts),
    listInstalledContent: (profileId, type) => invoke('content:listInstalled', profileId, type),
    installModrinthContent: opts => invoke('content:install', opts),
    toggleInstalledContent: (profileId, fileName, projectType) => invoke('content:toggle',
      profileId && typeof profileId === 'object' ? profileId : { profileId, fileName, projectType }),
    removeInstalledContent: (profileId, fileName, projectType) => invoke('content:remove',
      profileId && typeof profileId === 'object' ? profileId : { profileId, fileName, projectType }),
    checkContentUpdates: (profileId, projectType) => invoke('content:checkUpdates', profileId, projectType),
    updateInstalledContent: opts => invoke('content:update', opts),
    syncInstalledContent: (profileId, projectType) => invoke('content:syncInstalled', profileId, projectType),
    watchContent: profileId => invoke('content:watch', profileId),
    onContentChanged: cb => on('event:content-changed', (_, data) => cb(data)),

    bundlePortableJava: major => invoke('java:bundle', major),
    getJavaStatus: (requiredMajor, javaSetting) => invoke('java:status', requiredMajor, javaSetting),
    cancelInstallation: profileId => invoke('installation:cancel', profileId),

    launchProfile: (profileId, opts) => invoke('profile:launch', profileId, opts),
    stopProfile: profileId => invoke('profile:stop', profileId),

    selectDirectoryDialog: defaultPath => invoke('dialog:selectDirectory', defaultPath),
    openDirectoryInExplorer: key => invoke('shell:openDir', key),
    getDiscordStatus: () => invoke('discord:status'),

    listServers: () => invoke('servers:list'),
    getServer: id => invoke('servers:get', id),
    getServerVersions: loader => invoke('servers:versions', loader),
    getSystemMemory: () => invoke('servers:memory'),
    createServer: payload => invoke('servers:create', payload),
    updateServer: (id, updates) => invoke('servers:update', id, updates),
    deleteServer: id => invoke('servers:delete', id),
    openServerFolder: id => invoke('servers:openFolder', id),

    startServer: id => invoke('servers:start', id),
    stopServer: id => invoke('servers:stop', id),
    restartServer: id => invoke('servers:restart', id),
    killServer: id => invoke('servers:kill', id),
    sendServerCommand: (id, cmd) => invoke('servers:command', id, cmd),
    getServerLog: id => invoke('servers:log', id),
    getServerStats: id => invoke('servers:stats', id),

    getServerProperties: id => invoke('servers:properties:read', id),
    setServerProperties: (id, updates) => invoke('servers:properties:write', id, updates),

    getServerPlayers: id => invoke('servers:players:list', id),
    serverPlayerAction: (id, act, name, reason) => invoke('servers:players:action', id, act, name, reason),

    listServerAddons: id => invoke('servers:addons:list', id),
    searchServerAddons: (id, opts) => invoke('servers:addons:search', id, opts),
    installServerAddon: (id, opts) => invoke('servers:addons:install', id, opts),
    toggleServerAddon: (id, file) => invoke('servers:addons:toggle', id, file),
    removeServerAddon: (id, file) => invoke('servers:addons:remove', id, file),

    listServerFiles: (id, rel) => invoke('servers:files:list', id, rel),
    readServerFile: (id, rel) => invoke('servers:files:read', id, rel),
    writeServerFile: (id, rel, content) => invoke('servers:files:write', id, rel, content),
    installBedrockSupport: id => invoke('servers:bedrock:install', id),
    getServerNetwork: id => invoke('servers:network', id),

    playitShare: id => invoke('playit:share', id),
    playitRelease: id => invoke('playit:release', id),
    playitLink: () => invoke('playit:link'),
    playitCancelLink: () => invoke('playit:cancelLink'),
    playitUnlink: () => invoke('playit:unlink'),
    playitManage: () => invoke('playit:manage'),
    getPlayitState: () => invoke('playit:state'),

    accessStatus: () => invoke('access:status'),
    accessCreate: serverId => invoke('access:create', serverId),
    accessCancel: () => invoke('access:cancel'),
    accessDisconnect: () => invoke('access:disconnect'),
    p2pClaim: (code, sid) => invoke('p2p:claim', code, sid),
    p2pHostOpened: code => invoke('p2p:hostOpened', code),
    p2pHostClosed: code => invoke('p2p:hostClosed', code),
    p2pExec: (code, method, args) => invoke('p2p:exec', code, method, args),
    onP2PExpect: cb => on('event:p2p-expect', (_, data) => cb(data)),
    onP2PKick: cb => on('event:p2p-kick', (_, data) => cb(data)),
    onAccessState: cb => on('event:access-state', (_, data) => cb(data)),

    listRustVersions: () => invoke('rust:listVersions'),
    installRust: payload => invoke('rust:install', payload),
    launchRust: payload => invoke('rust:launch', payload),

    onInstallProgress: cb => on('event:install-progress', (_, data) => cb(data)),
    onGameLog: cb => on('event:game-log', (_, entry) => cb(entry)),
    onGameExit: cb => on('event:game-exit', (_, info) => cb(info)),

    onServerLog: cb => on('event:server-log', (_, data) => cb(data)),
    onServerStatus: cb => on('event:server-status', (_, data) => cb(data)),
    onServerExit: cb => on('event:server-exit', (_, data) => cb(data)),
    onServerProgress: cb => on('event:server-progress', (_, data) => cb(data)),
    onServerStats: cb => on('event:server-stats', (_, data) => cb(data)),
    onServerBedrock: cb => on('event:server-bedrock', (_, data) => cb(data)),
    onPlayitState: cb => on('event:playit-state', (_, data) => cb(data))
  };

  window.inexAPI = api;

  // frameless window drag regions
  document.addEventListener('mousedown', function (ev) {
    if (ev.button !== 0) return;
    for (var el = ev.target; el && el.nodeType === 1; el = el.parentElement) {
      var v = getComputedStyle(el).getPropertyValue('-webkit-app-region');
      if (v === 'no-drag') return;
      if (v === 'drag') {
        if (ev.detail === 2) win.toggleMaximize(); else win.startDragging();
        return;
      }
    }
  });

  // show window once painted (window is created hidden to prevent white flash)
  var shown = false;
  function showWin() { if (shown) return; shown = true; win.show().then(function () { return win.setFocus(); }).catch(function () {}); }
  if (document.readyState === 'complete') showWin(); else window.addEventListener('load', showWin);
  setTimeout(showWin, 3000);
})();
