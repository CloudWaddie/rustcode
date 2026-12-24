vscode.workspace.fs = {
  readFile(uri) { return fs.promises.readFile(uri.fsPath || uri.path).then((b) => new Uint8Array(b)); },
  writeFile(uri, content) { return fs.promises.writeFile(uri.fsPath || uri.path, Buffer.from(content)); },
  stat(uri) { return fs.promises.stat(uri.fsPath || uri.path).then((s) => ({ type: s.isDirectory() ? 2 : 1, ctime: s.ctimeMs, mtime: s.mtimeMs, size: s.size })); },
  readDirectory(uri) { return fs.promises.readdir(uri.fsPath || uri.path, { withFileTypes: true }).then((d) => d.map((e) => [e.name, e.isDirectory() ? 2 : 1])); },
  createDirectory(uri) { return fs.promises.mkdir(uri.fsPath || uri.path, { recursive: true }); },
  delete(uri, opts) { return fs.promises.rm(uri.fsPath || uri.path, { recursive: !!(opts && opts.recursive), force: true }); }
};
vscode.workspace.onDidChangeConfiguration = configurationChanges.event;
vscode.workspace.getWorkspaceFolder = (uri) => {
  const file = uri?.fsPath;
  if (!file) return undefined;
  return vscode.workspace.workspaceFolders.filter(folder => {
    const rel=path.relative(folder.uri.fsPath,file);
    return rel !== '..' && !rel.startsWith('..'+path.sep) && !path.isAbsolute(rel);
  }).sort((a,b)=>b.uri.fsPath.length-a.uri.fsPath.length)[0];
};
vscode.workspace.asRelativePath = (source, includeFolder = vscode.workspace.workspaceFolders.length > 1) => {
  const uri = typeof source === 'string' ? Uri.file(source) : source;
  const folder = vscode.workspace.getWorkspaceFolder(uri);
  if (!folder) return uri?.fsPath || '';
  const rel = path.relative(folder.uri.fsPath, uri.fsPath);
  return includeFolder ? path.join(folder.name, rel) : rel;
};
vscode.languages.registerInlineCompletionItemProvider = (_sel, _prov) => makeDisposable(() => {});
vscode.languages.registerCodeLensProvider = (_sel, _prov) => makeDisposable(() => {});
vscode.languages.registerInlayHintsProvider = (_sel, _prov) => makeDisposable(() => {});
vscode.languages.registerFoldingRangeProvider = (_sel, _prov) => makeDisposable(() => {});
vscode.languages.getLanguages = () => Promise.resolve(['rust', 'typescript', 'javascript', 'python', 'json', 'markdown', 'html', 'css', 'toml', 'yaml', 'shellscript']);
vscode.env = Object.assign(vscode.env || {}, {
  appName: 'Visual Studio Code',
  appRoot: extensionRoot,
  language: 'en',
  uriScheme: 'vscode',
  machineId: 'rust-code-machine',
  sessionId: 'rust-code-session',
  isTelemetryEnabled: false,
  onDidChangeTelemetryEnabled: new EventEmitter().event,
  openExternal(uri) { send({ type: 'openExternal', url: String(uri) }); return Promise.resolve(true); }
});
const originalLoad = Module._load;
Module._load = function(request, parent, isMain) {
  if (request === 'vscode') return vscode;
  return originalLoad.call(this, request, parent, isMain);
};
const pendingLines = readline.createInterface({ input: process.stdin });
pendingLines.on('line', (line) => {
  let message;
  try { message = JSON.parse(line); } catch (_) { return; }
  if (message.type === 'initialize') {
    applyConfiguration(message.configuration);
    if (Array.isArray(message.folders) && message.folders.length) {
      vscode.workspace.workspaceFolders = message.folders.map(({path:folder,name},index)=>({uri:Uri.file(folder),name,index}));
    }
    updateEditors(message.model || {});
    for (const event of message.diagnostics || []) receiveDiagnostics(event);
    activate(message.id);
    return;
  }
  if (message.type === 'configuration') applyConfiguration(message.configuration);
  if (message.type === 'configurationResult') {
    const pending = pendingConfiguration.get(message.id);
    pendingConfiguration.delete(message.id);
    if (pending) {
      if (message.error) pending.reject(new Error(message.error));
      else pending.resolve();
    }
  }
  if (message.type === 'testRequest') handleTestRequest(message);
  if (message.type === 'execute') runCommand(message.command, message.args || []);
  if (message.type === 'webviewPostMessage') {
    const entry = webviewPanels.get(message.viewType);
    if (entry && entry.msgEmitter) entry.msgEmitter.fire(message.message);
  }
  if (message.type === 'diagnosticChange') receiveDiagnostics(message);
  if (message.type === 'editorState') updateEditors(message);
  if (message.type === 'documentResponse') resolveDocumentRequest(message);
  if (message.type === 'treeChildrenRequest') {
    const provider = treeProviders.get(message.viewId);
    if (!provider || typeof provider.getChildren !== 'function') {
      send({ type: 'treeChildrenResult', requestId: message.requestId, viewId: message.viewId, parentId: message.nodeId || 0, items: [] });
    } else {
      const parent = message.nodeId ? treeElements.get(message.nodeId) : undefined;
      Promise.resolve(provider.getChildren(parent)).then(async (children) => {
        const items = [];
        for (const child of children || []) {
          let item = child;
          if (typeof provider.getTreeItem === 'function') item = await provider.getTreeItem(child);
          if (item && typeof item === 'object') {
            items.push(serializeTreeItem(item, child));
          }
        }
        send({ type: 'treeChildrenResult', requestId: message.requestId, viewId: message.viewId, parentId: message.nodeId || 0, items });
      }).catch(() => send({ type: 'treeChildrenResult', requestId: message.requestId, viewId: message.viewId, parentId: message.nodeId || 0, items: [] }));
    }
  }
  if (message.type === 'executeTreeCommand') {
    const element = treeElements.get(message.nodeId);
    runCommand(message.command, element === undefined ? [] : [element]);
  }
  if (message.type === 'codeActionRequest') {
    const entry = codeActionProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideCodeActions !== 'function') {
      send({ type: 'codeActionResult', requestId: message.requestId, actions: [] });
    } else {
      const document = getDocument(message);
      const range = Range.of(message.range || { start: { line: message.line || 0, character: message.character || 0 }, end: { line: message.line || 0, character: message.character || 0 } });
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const diagnostics = getDiagnostics(document.uri).filter(d=>range.intersection(d.range));
      if (!diagnostics.length) {
        for (const d of message.diagnostics || []) diagnostics.push(fromDiagnostic({...d,severity:Math.max(0,(d.severity||1)-1)}));
      }
      const context = { diagnostics, triggerKind: message.triggerKind || 1, only: message.only ? new CodeActionKind(message.only) : undefined };
      const serializeAction = (action) => ({
        title: action.title || '', kind: action.kind && action.kind.value || action.kind || '',
        entries: workspaceEntries(action.edit),
        command: typeof action.command === 'object' && action.command ? { command: action.command.command || '', arguments: action.command.arguments || [] } : (typeof action.command === 'string' ? { command: action.command, arguments: [] } : null)
      });
      Promise.resolve(entry.provider.provideCodeActions(document, range, context, token)).then((result) => {
        send({ type: 'codeActionResult', requestId: message.requestId, actions: (Array.isArray(result) ? result : []).map(serializeAction) });
      }).catch(() => send({ type: 'codeActionResult', requestId: message.requestId, actions: [] }));
    }
  }
  if (message.type === 'renameRequest') {
    const entry = renameProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideRenameEdits !== 'function') {
      send({ type: 'renameResult', requestId: message.requestId, entries: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve(entry.provider.provideRenameEdits(document, position, message.newName || '', token)).then((result) => {
        send({ type: 'renameResult', requestId: message.requestId, entries: workspaceEntries(result) });
      }).catch(() => send({ type: 'renameResult', requestId: message.requestId, entries: [] }));
    }
  }
  if (message.type === 'referencesRequest') {
    const entry = referenceProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideReferences !== 'function') {
      send({ type: 'referencesResult', requestId: message.requestId, locations: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const context = { includeDeclaration: message.includeDeclaration !== false };
      const serializeLocation = (location) => ({ file: location.uri && location.uri.fsPath || '', range: rangeValue(location.range) });
      Promise.resolve(entry.provider.provideReferences(document, position, context, token)).then((result) => {
        const locations = (Array.isArray(result) ? result : []).map(serializeLocation).filter((location) => location.file);
        send({ type: 'referencesResult', requestId: message.requestId, locations });
      }).catch(() => send({ type: 'referencesResult', requestId: message.requestId, locations: [] }));
    }
  }
  if (message.type === 'definitionRequest') {
    const entry = definitionProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideDefinition !== 'function') {
      send({ type: 'definitionResult', requestId: message.requestId, locations: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const serializeLocation = (location) => ({
        file: location.targetUri && location.targetUri.fsPath || location.uri && location.uri.fsPath || '',
        range: rangeValue(location.targetRange || location.range),
        selectionRange: rangeValue(location.targetSelectionRange || location.range)
      });
      Promise.resolve(entry.provider.provideDefinition(document, position, token)).then((result) => {
        const locations = (Array.isArray(result) ? result : result ? [result] : []).map(serializeLocation).filter((location) => location.file);
        send({ type: 'definitionResult', requestId: message.requestId, locations });
      }).catch(() => send({ type: 'definitionResult', requestId: message.requestId, locations: [] }));
    }
  }
  if (message.type === 'documentSymbolRequest') {
    const entry = documentSymbolProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideDocumentSymbols !== 'function') {
      send({ type: 'documentSymbolResult', requestId: message.requestId, symbols: [] });
    } else {
      const document = getDocument(message);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve(entry.provider.provideDocumentSymbols(document, token)).then((result) => {
        const serializeSymbol = (symbol) => ({
          name: symbol.name || '', detail: symbol.detail || '', kind: typeof symbol.kind === 'number' ? symbol.kind + 1 : 13,
          range: rangeValue(symbol.range), selectionRange: rangeValue(symbol.selectionRange || symbol.range),
          children: (symbol.children || []).map(serializeSymbol)
        });
        send({ type: 'documentSymbolResult', requestId: message.requestId, symbols: (Array.isArray(result) ? result : []).map(serializeSymbol) });
      }).catch(() => send({ type: 'documentSymbolResult', requestId: message.requestId, symbols: [] }));
    }
  }
  if (message.type === 'completionRequest') {
    const entry = completionProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideCompletionItems !== 'function') {
      send({ type: 'completionResult', requestId: message.requestId, items: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const context = { triggerKind: message.triggerKind ?? 0, triggerCharacter: message.triggerCharacter };
      Promise.resolve(entry.provider.provideCompletionItems(document, position, token, context)).then((result) => {
        const raw = Array.isArray(result) ? result : (result && result.items || []);
        const items = raw.slice(0, 80).map((item) => ({
          label: typeof item.label === 'string' ? item.label : (item.label && item.label.label || String(item.label || '')),
          kind: item.kind == null ? 0 : item.kind,
          detail: item.detail || '',
          documentation: typeof item.documentation === 'string' ? item.documentation : (item.documentation && item.documentation.value || ''),
          filterText: item.filterText, sortText: item.sortText,
          insertText: typeof item.insertText === 'string' ? item.insertText : item.insertText?.value,
          insertTextFormat: typeof item.insertText?.value === 'string' ? 2 : 1,
          textEdit: item.textEdit || (item.range ? (item.range.start ? {range: item.range} : { insert: item.range.inserting, replace: item.range.replacing }) : undefined),
          additionalTextEdits: item.additionalTextEdits
        }));
        send({ type: 'completionResult', requestId: message.requestId, items });
      }).catch((error) => send({ type: 'completionResult', requestId: message.requestId, items: [], error: String(error && error.stack || error) }));
    }
  }
  if (message.type === 'hoverRequest') {
    const entry = hoverProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideHover !== 'function') {
      send({ type: 'hoverResult', requestId: message.requestId, contents: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve(entry.provider.provideHover(document, position, token)).then((hover) => {
        const raw = hover && hover.contents ? (Array.isArray(hover.contents) ? hover.contents : [hover.contents]) : [];
        const contents = raw.map((item) => typeof item === 'string' ? item : (item && (item.value || item.code) || String(item)));
        send({ type: 'hoverResult', requestId: message.requestId, contents });
      }).catch(() => send({ type: 'hoverResult', requestId: message.requestId, contents: [] }));
    }
  }
  if (message.type === 'formattingRequest') {
    const entry = formattingProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideDocumentFormattingEdits !== 'function') {
      send({ type: 'formattingResult', requestId: message.requestId, edits: [] });
    } else {
      const document = getDocument(message);
      const options = { tabSize: message.tabSize || 4, insertSpaces: message.insertSpaces !== false };
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve(entry.provider.provideDocumentFormattingEdits(document, options, token)).then((result) => {
        const edits = (Array.isArray(result) ? result : []).map((edit) => ({ range: rangeValue(edit.range), newText: String(edit.newText || '') })).filter((edit) => edit.range);
        send({ type: 'formattingResult', requestId: message.requestId, edits });
      }).catch(() => send({ type: 'formattingResult', requestId: message.requestId, edits: [] }));
    }
  }
  if (message.type === 'documentSaved') {
    const doc = documents.get(message.file);
    if (doc) saveDocumentEmitter.fire(doc);
  }
  if (message.type === 'fileSystemEvent') {
    const uri = Uri.file(message.file || '');
    for (const watcher of watchers) {
      const kind = message.kind || 'change';
      if (kind === 'create') watcher.createEmitter.fire(uri);
      else if (kind === 'delete') watcher.deleteEmitter.fire(uri);
      else watcher.changeEmitter.fire(uri);
    }
  }
  if (message.type === 'editResult') {
    const resolve = pendingEdits.get(message.id);
    pendingEdits.delete(message.id);
    if (resolve) resolve(Boolean(message.success));
  }
  if (message.type === 'uiResult') {
    const resolve = pendingUiRequests.get(message.id);
    pendingUiRequests.delete(message.id);
    if (resolve) resolve(message.value);
  }
  if (message.type === 'clipboardResult') {
    const resolve = pendingClipboardReads.get(message.id);
    pendingClipboardReads.delete(message.id);
    if (resolve) resolve(String(message.text || ''));
  }
  if (message.type === 'shutdown') shutdown();

});
let extension, context, exiting = false;
pendingLines.on('close', shutdown);
async function shutdown() {
  if (exiting) return;
  exiting = true;
  const timeout = setTimeout(() => process.exit(0), 1000);
  timeout.unref();
  try {
    await extension?.deactivate?.();
    for (const item of context?.subscriptions || []) await item?.dispose?.();
  } finally { process.exit(0); }
}
async function activate(id) {
try {
  const manifest = JSON.parse(fs.readFileSync(path.join(extensionRoot, 'package.json'), 'utf8'));
  const main = manifest.main || './extension.js';
  const target = require.resolve(path.resolve(extensionRoot, main));
  if (target.endsWith('.mjs') || (manifest.type === 'module' && !target.endsWith('.cjs'))) {
    extension = await import(require('url').pathToFileURL(target).href);
  } else {
    extension = require(target);
  }
  const secretStore = new Map();
  context = {
    subscriptions: [],
    extensionPath: extensionRoot,
    extensionUri: Uri.file(extensionRoot),
    extensionMode: 1,
    extension: { id: (manifest.publisher || '') + '.' + (manifest.name || ''), extensionUri: Uri.file(extensionRoot), extensionPath: extensionRoot, isActive: true, packageJSON: manifest },
    asAbsolutePath(rel) { return path.join(extensionRoot, rel); },
    ...storage(id),
    secrets: { get(key) { return Promise.resolve(secretStore.get(key)); }, store(key, val) { secretStore.set(key, val); return Promise.resolve(); }, delete(key) { secretStore.delete(key); return Promise.resolve(); }, onDidChange: new EventEmitter().event },
  };
  vscode.extensions.all = [context.extension];
  vscode.extensions.getExtension = key => key.toLowerCase() === id ? context.extension : undefined;
  if (!extension || typeof extension.activate !== 'function') throw new Error('extension has no activate() function');
  Promise.resolve(extension.activate(context)).then(() => {
    send({ type: 'activated' });
    for (const [command, args] of pendingCommands.splice(0)) if (registeredCommands.has(command)) runCommand(command, args);
  }).catch((error) => send({ type: 'error', message: String(error && error.stack || error) }));
} catch (error) {
  send({ type: 'error', message: String(error && error.stack || error) });
}
}
