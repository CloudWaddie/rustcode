vscode.workspace.onDidChangeConfiguration = configurationChanges.event;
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
// CommonJS goes through Module._load. ES modules use a distinct resolver.
function installEsmShim() {
  if (!Module.registerHooks && !Module.register) return;
  globalThis[Symbol.for('rust-code.vscode')] = vscode;
  const source = "const vscode=globalThis[Symbol.for('rust-code.vscode')];export default vscode;\n" +
    Object.keys(vscode).filter(key => /^[a-zA-Z_$][\w$]*$/.test(key))
      .map(key => 'export const '+key+'=vscode.'+key+';').join('\n');
  function resolve(specifier, context, next) {
    if (specifier === 'vscode') return {url:'rust-code:vscode',format:'module',shortCircuit:true};
    return next(specifier,context);
  }
  function load(url, context, next) {
    if (url === 'rust-code:vscode') return {format:'module',source,shortCircuit:true};
    return next(url,context);
  }
  if (Module.registerHooks) Module.registerHooks({resolve,load});
  else {
    const shim = 'const source='+JSON.stringify(source)+';export '+resolve.toString()+';export '+load.toString();
    Module.register('data:text/javascript;base64,'+Buffer.from(shim).toString('base64'));
  }
}
installEsmShim();
const pendingLines = readline.createInterface({ input: process.stdin });
pendingLines.on('line', (line) => {
  try { receiveMessage(line); } catch (error) { reportError(error); }
});
function receiveMessage(line) {
  let message;
  try { message = JSON.parse(line); } catch (_) { return; }
  if (message.type === 'initialize') {
    applyConfiguration(message.configuration);
    setWorkspaceFolders(message.folders, message.configuration?.workspaceFile);
    updateEditors(message.model || {});
    for (const event of message.diagnostics || []) receiveDiagnostics(event);
    if (message.terminals) receiveTerminal(message.terminals);
    currentExtension = message.id;
    setExtensionCatalog(message.extensions || []);
    activation = Promise.resolve().then(() => activate(message.id));
    activation.catch(reportError);
    return;
  }
  if (message.type.startsWith('terminal')) return receiveTerminal(message);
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
  if (message.type === 'execute') receiveInvocation(message);
  if (message.type === 'commandResponse') commandResponse(message);
  if (message.type === 'extensionCatalog') setExtensionCatalog(message.extensions);
  if (message.type === 'extensionActivity') extensionActivity(message);
  if (message.type === 'webviewPostMessage') {
    const entry = webviewPanels.get(message.viewType);
    if (entry && entry.msgEmitter) entry.msgEmitter.fire(message.message);
  }
  if (message.type === 'diagnosticChange') receiveDiagnostics(message);
  if (message.type === 'editorState') updateEditors(message);
  if (message.type === 'featureCommand') featureCommand(message);
  if (message.type === 'inlineTrigger') updateFeatures(new Set(),'inline');
  if (message.type === 'inlineHide') {
    for (const entry of editorProviders.values()) if (entry.kind==='inline') {
      for (const state of entry.previous.values()) stopFeature(state,false);
      entry.previous.clear();
    }
  }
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
    runCommand(message.command, element === undefined ? [] : [element]).catch(reportError);
  }
  if (message.type === 'codeActionRequest') {
    const entry = matchingProvider(codeActionProviders,message);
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
      Promise.resolve().then(() => entry.provider.provideCodeActions(document, range, context, token)).then((result) => {
        send({ type: 'codeActionResult', requestId: message.requestId, actions: (Array.isArray(result) ? result : []).map(serializeAction) });
      }).catch(() => send({ type: 'codeActionResult', requestId: message.requestId, actions: [] }));
    }
  }
  if (message.type === 'renameRequest') {
    const entry = matchingProvider(renameProviders,message);
    if (!entry || !entry.provider || typeof entry.provider.provideRenameEdits !== 'function') {
      send({ type: 'renameResult', requestId: message.requestId, entries: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve().then(() => entry.provider.provideRenameEdits(document, position, message.newName || '', token)).then((result) => {
        send({ type: 'renameResult', requestId: message.requestId, entries: workspaceEntries(result) });
      }).catch(() => send({ type: 'renameResult', requestId: message.requestId, entries: [] }));
    }
  }
  if (message.type === 'referencesRequest') {
    const entry = matchingProvider(referenceProviders,message);
    if (!entry || !entry.provider || typeof entry.provider.provideReferences !== 'function') {
      send({ type: 'referencesResult', requestId: message.requestId, locations: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const context = { includeDeclaration: message.includeDeclaration !== false };
      const serializeLocation = (location) => ({ file: location.uri && location.uri.fsPath || '', range: rangeValue(location.range) });
      Promise.resolve().then(() => entry.provider.provideReferences(document, position, context, token)).then((result) => {
        const locations = (Array.isArray(result) ? result : []).map(serializeLocation).filter((location) => location.file);
        send({ type: 'referencesResult', requestId: message.requestId, locations });
      }).catch(() => send({ type: 'referencesResult', requestId: message.requestId, locations: [] }));
    }
  }
  if (message.type === 'definitionRequest') {
    const entry = matchingProvider(definitionProviders,message);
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
      Promise.resolve().then(() => entry.provider.provideDefinition(document, position, token)).then((result) => {
        const locations = (Array.isArray(result) ? result : result ? [result] : []).map(serializeLocation).filter((location) => location.file);
        send({ type: 'definitionResult', requestId: message.requestId, locations });
      }).catch(() => send({ type: 'definitionResult', requestId: message.requestId, locations: [] }));
    }
  }
  if (message.type === 'documentSymbolRequest') {
    const entry = matchingProvider(documentSymbolProviders,message);
    if (!entry || !entry.provider || typeof entry.provider.provideDocumentSymbols !== 'function') {
      send({ type: 'documentSymbolResult', requestId: message.requestId, symbols: [] });
    } else {
      const document = getDocument(message);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve().then(() => entry.provider.provideDocumentSymbols(document, token)).then((result) => {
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
    const entry = matchingProvider(completionProviders,message);
    if (!entry || !entry.provider || typeof entry.provider.provideCompletionItems !== 'function') {
      send({ type: 'completionResult', requestId: message.requestId, items: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const context = { triggerKind: message.triggerKind ?? 0, triggerCharacter: message.triggerCharacter };
      Promise.resolve().then(() => entry.provider.provideCompletionItems(document, position, token, context)).then((result) => {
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
    const entry = matchingProvider(hoverProviders,message);
    if (!entry || !entry.provider || typeof entry.provider.provideHover !== 'function') {
      send({ type: 'hoverResult', requestId: message.requestId, contents: [] });
    } else {
      const document = getDocument(message);
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve().then(() => entry.provider.provideHover(document, position, token)).then((hover) => {
        const raw = hover && hover.contents ? (Array.isArray(hover.contents) ? hover.contents : [hover.contents]) : [];
        const contents = raw.map((item) => typeof item === 'string' ? item : (item && (item.value || item.code) || String(item)));
        send({ type: 'hoverResult', requestId: message.requestId, contents });
      }).catch(() => send({ type: 'hoverResult', requestId: message.requestId, contents: [] }));
    }
  }
  if (message.type === 'formattingRequest') {
    const entry = matchingProvider(formattingProviders,message);
    if (!entry || !entry.provider || typeof entry.provider.provideDocumentFormattingEdits !== 'function') {
      send({ type: 'formattingResult', requestId: message.requestId, edits: [] });
    } else {
      const document = getDocument(message);
      const options = { tabSize: message.tabSize || 4, insertSpaces: message.insertSpaces !== false };
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve().then(() => entry.provider.provideDocumentFormattingEdits(document, options, token)).then((result) => {
        const edits = (Array.isArray(result) ? result : []).map((edit) => ({ range: rangeValue(edit.range), newText: String(edit.newText || '') })).filter((edit) => edit.range);
        send({ type: 'formattingResult', requestId: message.requestId, edits });
      }).catch(() => send({ type: 'formattingResult', requestId: message.requestId, edits: [] }));
    }
  }
  if (message.type === 'documentSaved') {
    const doc = documents.get(message.file);
    if (doc) saveDocumentEmitter.fire(doc);
  }
  if (message.type === 'fileEvents') dispatchFileEvents(message.events);
  if (message.type === 'fileOperation') dispatchFileOperation(message);
  if (message.type === 'workspaceFolders') setWorkspaceFolders(message.folders, message.workspaceFile);
  if (message.type === 'editResult') {
    const resolve = pendingEdits.get(message.id);
    pendingEdits.delete(message.id);
    if (resolve) resolve(Boolean(message.success));
  }
  if (message.type === 'quickEvent') return receiveQuickEvent(message);
  if (message.type === 'statusClick') return statusClick(message.id);
  if (message.type === 'progressCancel') return activeProgress.get(message.id)?.cancel();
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
}
let extension, context, exiting = false;
pendingLines.on('close', shutdown);
async function shutdown() {
  if (exiting) return;
  exiting = true;
  const timeout = setTimeout(() => process.exit(0), 1000);
  timeout.unref();
  try {
    const stop = extension?.deactivate || extension?.default?.deactivate;
    await stop?.call(extension);
    for (const item of context?.subscriptions || []) await item?.dispose?.();
  } finally { process.exit(0); }
}
async function activate(id) {
  const self = vscode.extensions.getExtension(id);
  if (!self) throw new Error('The extension is no longer enabled.');
  const manifest = self.packageJSON;
  for (const name of manifest.extensionDependencies || []) {
    const dependency = vscode.extensions.getExtension(name);
    if (!dependency || dependency === self) throw new Error('Missing or invalid extension dependency '+name);
    await dependency.activate();
  }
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
    extension: self,
    asAbsolutePath(rel) { return path.join(extensionRoot, rel); },
    ...storage(id),
    secrets: { get(key) { return Promise.resolve(secretStore.get(key)); }, store(key, val) { secretStore.set(key, val); return Promise.resolve(); }, delete(key) { secretStore.delete(key); return Promise.resolve(); }, onDidChange: new EventEmitter().event },
  };
  const start = extension?.activate || extension?.default?.activate;
  if (typeof start !== 'function') throw new Error('Extension has no activate() function');
  self._exports = await start.call(extension,context);
  self._active = true;
  send({type:'activated'});
  return self._exports;
}
