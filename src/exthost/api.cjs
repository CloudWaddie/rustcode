let activeEditor;
let nextEditId = 1;
let nextClipboardId = 1;
let nextUiRequestId = 1;
const pendingUiRequests = new Map();
let nextProviderId = 1;
const completionProviders = new Map();
const webviewPanels = new Map();
const customEditorProviders = new Map();
const fileSystemProviders = new Map();
const taskProviders = new Map();
const hoverProviders = new Map();
const formattingProviders = new Map();
const documentSymbolProviders = new Map();
const definitionProviders = new Map();
const referenceProviders = new Map();
const renameProviders = new Map();
const codeActionProviders = new Map();
const treeProviders = new Map();
const treeElements = new Map();
const treeElementIds = new WeakMap();
const treePrimitiveElementIds = new Map();
let nextTreeNodeId = 1;
let nextStatusBarItemId = 1;
const activeEditorEmitter = new EventEmitter();
const textDocumentEmitter = new EventEmitter();
const saveDocumentEmitter = new EventEmitter();
const watchers = new Set();
const pendingClipboardReads = new Map();
const pendingEdits = new Map();
const registeredCommands = new Map();
const pendingCommands = [];
function treeNodeId(element) {
  if (element === undefined || element === null) return 0;
  if ((typeof element === 'object' || typeof element === 'function')) {
    if (treeElementIds.has(element)) return treeElementIds.get(element);
    const id = nextTreeNodeId++;
    treeElementIds.set(element, id);
    treeElements.set(id, element);
    return id;
  }
  const key = typeof element + ':' + String(element);
  if (treePrimitiveElementIds.has(key)) return treePrimitiveElementIds.get(key);
  const id = nextTreeNodeId++;
  treePrimitiveElementIds.set(key, id);
  treeElements.set(id, element);
  return id;
}
function serializeTreeItem(item, element) {
  const label = typeof item.label === 'string' ? item.label : (item.label && item.label.label || item.resourceUri && item.resourceUri.fsPath.split('/').pop() || '');
  return {
    id: treeNodeId(element === undefined ? item : element),
    label,
    description: item.description === true ? '' : (item.description || ''),
    tooltip: item.tooltip && item.tooltip.value || item.tooltip || '',
    collapsibleState: item.collapsibleState || 0,
    icon: item.iconPath && item.iconPath.id || '',
    contextValue: item.contextValue || '',
    command: item.command && item.command.command || ''
  };
}
function runCommand(command, args) {
  if (command === 'setContext') {
    send({ type: 'contextChanged', key: args && args[0] || '', value: args && args[1] });
    return Promise.resolve(args && args[1]);
  }
  const callback = registeredCommands.get(command);
  if (!callback) {
    pendingCommands.push([command, args || []]);
    setTimeout(() => {
      const index = pendingCommands.findIndex(([pending]) => pending === command);
      if (index >= 0 && registeredCommands.has(command)) {
        pendingCommands.splice(index, 1);
        runCommand(command, args || []);
      }
    }, 250);
    return Promise.resolve(undefined);
  }
  try { return Promise.resolve(callback(...(args || []))).catch((error) => send({ type: 'error', message: String(error && error.stack || error) })); }
  catch (error) { send({ type: 'error', message: String(error && error.stack || error) }); return Promise.resolve(undefined); }
}
function outputChannel(name) {
  name = String(name || 'Extension');
  let disposed = false;
  function post(operation, text, preserveFocus) {
    if (!disposed) send({type: 'outputLog', operation, channel: name, text, preserveFocus: !!preserveFocus});
  }
  return {
    name,
    append(value) { post('append', String(value)); },
    appendLine(value) { post('append', String(value) + '\n'); },
    replace(value) { post('replace', String(value)); },
    clear() { post('clear'); },
    show(column, preserveFocus) { post('show', '', typeof column === 'boolean' ? column : preserveFocus); },
    hide() { post('hide'); },
    dispose() { post('dispose'); disposed = true; }
  };
}
function positionValue(position) {
  if (typeof position === 'number') return { line: 0, character: position };
  return { line: Math.max(0, position && position.line || 0), character: Math.max(0, position && position.character || 0) };
}
function rangeValue(range) {
  if (!range) return null;
  return { start: positionValue(range.start), end: positionValue(range.end) };
}
function createEditBuilder(operations) {
  let open = true;
  function push(operation) {
    if (!open) throw new Error('Text editor edit is only valid during the callback');
    operations.push(operation);
  }
  return {
    _finish() { open = false; },
    insert(position, value) { push({kind:'insert',position:positionValue(position),value:String(value)}); },
    replace(range, value) {
      if (Position.isPosition(range)) range = new Range(range,range);
      push({kind:'replace',range:rangeValue(range),value:String(value)});
    },
    delete(range) { push({kind:'delete',range:rangeValue(range)}); },
    setEndOfLine(eol) { push({kind:'eol',eol}); }
  };
}
let userSettings = {};

class WorkspaceEdit {
  #files = new Map();
  #resources = [];
  get size() { return this.#files.size; }
  entries() { return [...this.#files.values()].map(({uri,edits}) => [uri,edits.slice()]); }
  has(uri) { return this.#files.has(documentKey(uri)); }
  get(uri) { return this.#files.get(documentKey(uri))?.edits.slice() || []; }
  insert(uri, position, value) { this._add(uri,TextEdit.insert(position,value)); }
  replace(uri, range, value) { this._add(uri,TextEdit.replace(range,value)); }
  delete(uri, range) { this._add(uri,TextEdit.delete(range)); }
  _add(uri,edit) {
    const file=documentKey(uri);
    if (!this.has(uri)) this.#files.set(file,{uri,edits:[],version:documents.get(file)?._trackedVersion});
    this.#files.get(file).edits.push(edit);
  }
  set(uri, edits) {
    this.#files.delete(documentKey(uri));
    for (const entry of edits || []) this._add(uri,Array.isArray(entry) ? entry[0] : entry);
  }
  createFile(uri,options) { this.#resources.push({kind:'create',file:documentKey(uri),options}); }
  deleteFile(uri,options) { this.#resources.push({kind:'delete',file:documentKey(uri),options}); }
  renameFile(oldUri,newUri,options) { this.#resources.push({kind:'rename',file:documentKey(oldUri),target:documentKey(newUri),options}); }
  fileOperations() { return this.#resources.slice(); }
  _entries() {
    const data = [...this.#files].map(([file,{edits,version}]) => ({file,version,
      operations:edits.map(edit => edit.newEol ? {kind:'eol',eol:edit.newEol} : {kind:'replace',range:rangeValue(edit.range),value:String(edit.newText ?? '')})
    }));
    return [...this.#resources,...data];
  }
}
function workspaceEntries(edit) { return edit?._entries?.() || []; }
class ExtensionStatusBarItem {
  constructor() {
    this.id = nextStatusBarItemId++;
    this._text = '';
    this._tooltip = '';
    this._command = '';
    this._visible = false;
  }
  update() { send({ type: 'statusBarItem', id: this.id, text: this._text, tooltip: this._tooltip, command: typeof this._command === 'string' ? this._command : (this._command && this._command.command || ''), visible: this._visible }); }
  get text() { return this._text; }
  set text(value) { this._text = String(value); this.update(); }
  get tooltip() { return this._tooltip; }
  set tooltip(value) { this._tooltip = value && value.value || String(value || ''); this.update(); }
  get command() { return this._command; }
  set command(value) { this._command = value; this.update(); }
  show() { this._visible = true; this.update(); }
  hide() { this._visible = false; this.update(); }
  dispose() { this._visible = false; send({ type: 'statusBarItemDisposed', id: this.id }); }
}
function showMessage(level, message, items) {
  const labels = (items || []).map((item) => typeof item === 'string' ? item : (item && item.title || String(item)));
  if (labels.length === 0) {
    send({ type: 'message', level, message: String(message), items: [] });
    return Promise.resolve(undefined);
  }
  const id = nextUiRequestId++;
  send({ type: 'message', level, message: String(message), items: labels, id });
  return new Promise((resolve) => pendingUiRequests.set(id, (index) => index == null || index < 0 ? undefined : (items || [])[index]));
}
const vscode = {
  version: '1.151.1',
  EventEmitter,
  Uri,
  WorkspaceEdit,
  commands: {
    registerCommand(command, callback, thisArg) {
      if (registeredCommands.has(command)) throw new Error('Command already registered: ' + command);
      registeredCommands.set(command, callback.bind(thisArg));
      send({ type: 'registeredCommand', command });
      return makeDisposable(() => { registeredCommands.delete(command); send({ type: 'unregisteredCommand', command }); });
    },
    registerTextEditorCommand(command, callback, thisArg) {
      return vscode.commands.registerCommand(command, async (...args) => {
        const editor = activeEditor;
        if (!editor) return undefined;
        let result;
        await editor.edit(builder => { result = callback.call(thisArg,editor,builder,...args); });
        return result;
      });
    },
    executeCommand(command, ...args) {
      if (registeredCommands.has(command)) return runCommand(command, args);
      send({ type: 'executeCommand', command, args });
      return Promise.resolve(undefined);
    },
    getCommands() { return Promise.resolve([...registeredCommands.keys()]); }
  },
  window: {
    get activeTextEditor() { return activeEditor; },
    onDidChangeActiveTextEditor: activeEditorEmitter.event,
    get visibleTextEditors() { return visibleEditors.slice(); },
    showTextDocument(...args) { return showDocument(...args); },
    showInputBox(options) { const id = nextUiRequestId++; send({ type: 'inputBox', id, prompt: options && options.prompt || '', placeHolder: options && options.placeHolder || '', value: options && options.value || '' }); return new Promise((resolve) => pendingUiRequests.set(id, resolve)); },
    showQuickPick(items, options) { const id = nextUiRequestId++; const labels = (items || []).map((item) => typeof item === 'string' ? item : (item && (item.label || item.description || item.detail) || String(item))); send({ type: 'quickPick', id, items: labels, placeHolder: options && options.placeHolder || '' }); return new Promise((resolve) => pendingUiRequests.set(id, (index) => index == null || index < 0 ? undefined : (items || [])[index])); },
    showInformationMessage(message, ...items) { return showMessage('info', message, items); },
    showWarningMessage(message, ...items) { return showMessage('warning', message, items); },
    showErrorMessage(message, ...items) { return showMessage('error', message, items); },
    createOutputChannel: outputChannel,
    createTerminal(options) {
      const name = typeof options === 'string' ? options : (options && options.name || 'Extension Terminal');
      send({ type: 'terminal', name });
      return { name, dispose() {}, hide() {}, show() {}, sendText(text) { send({ type: 'terminalText', name, message: String(text) }); } };
    },
    registerTreeDataProvider(viewId, provider) {
      treeProviders.set(viewId, provider);
      send({ type: 'registerTreeProvider', viewId });
      let subscription = null;
      if (provider && typeof provider.onDidChangeTreeData === 'function') {
        subscription = provider.onDidChangeTreeData((element) => send({ type: 'treeDataChanged', viewId, nodeId: treeNodeId(element) }));
      }
      return makeDisposable(() => { treeProviders.delete(viewId); if (subscription && subscription.dispose) subscription.dispose(); send({ type: 'unregisterTreeProvider', viewId }); });
    },
    createStatusBarItem() { return new ExtensionStatusBarItem(); },
    createQuickPick() {
      const acceptEmitter = new EventEmitter();
      const hideEmitter = new EventEmitter();
      const changeEmitter = new EventEmitter();
      const qp = {
        items: [], value: '', placeholder: '', title: '', busy: false, canSelectMany: false, selectedItems: [], activeItems: [],
        onDidAccept: acceptEmitter.event, onDidHide: hideEmitter.event, onDidChangeValue: changeEmitter.event,
        show() { send({ type: 'quickPickShow', title: qp.title, placeholder: qp.placeholder }); },
        hide() { hideEmitter.fire(); },
        dispose() { acceptEmitter.dispose(); hideEmitter.dispose(); changeEmitter.dispose(); }
      };
      return qp;
    },
    createInputBox() {
      const acceptEmitter = new EventEmitter();
      const hideEmitter = new EventEmitter();
      const changeEmitter = new EventEmitter();
      const ib = {
        value: '', placeholder: '', prompt: '', title: '', password: false,
        onDidAccept: acceptEmitter.event, onDidHide: hideEmitter.event, onDidChangeValue: changeEmitter.event,
        show() { send({ type: 'inputBoxShow', title: ib.title, prompt: ib.prompt }); },
        hide() { hideEmitter.fire(); },
        dispose() { acceptEmitter.dispose(); hideEmitter.dispose(); changeEmitter.dispose(); }
      };
      return ib;
    },
    createWebviewPanel(viewType, title, _column, _options) {
      const msgEmitter = new EventEmitter();
      const disposeEmitter = new EventEmitter();
      let html = '';
      const panel = {
        viewType, title, visible: true, active: true,
        webview: {
          get html() { return html; },
          set html(v) { html = String(v || ''); send({ type: 'webviewHtml', viewType, title, html }); },
          postMessage(msg) { send({ type: 'webviewMessage', viewType, msg }); return Promise.resolve(true); },
          onDidReceiveMessage: msgEmitter.event,
          asWebviewUri(uri) { return uri; }
        },
        onDidDispose: disposeEmitter.event,
        reveal() {},
        dispose() { webviewPanels.delete(viewType); disposeEmitter.fire(); msgEmitter.dispose(); disposeEmitter.dispose(); }
      };
      webviewPanels.set(viewType, { panel, msgEmitter });
      return panel;
    },
    registerCustomEditorProvider(viewType, provider) {
      customEditorProviders.set(viewType, provider);
      send({ type: 'registerCustomEditorProvider', viewType });
      return makeDisposable(() => customEditorProviders.delete(viewType));
    },
    registerWebviewViewProvider(viewId, _provider) {
      send({ type: 'registerWebviewViewProvider', viewId });
      return makeDisposable(() => {});
    },
    withProgress(options, task) {
      const id = nextUiRequestId++;
      const progress = { report(value) { send({ type: 'progressReport', id, message: value && value.message, increment: value && value.increment }); } };
      send({ type: 'progressStart', id, title: options && options.title || '', location: options && options.location || 15, cancellable: !!(options && options.cancellable) });
      return Promise.resolve(task(progress, new vscode.CancellationTokenSource().token)).finally(() => send({ type: 'progressEnd', id }));
    }
  },
  workspace: {
    workspaceFolders: [{ uri: Uri.file(workspaceRoot), name: path.basename(workspaceRoot), index: 0 }],
    rootPath: workspaceRoot,
    onDidChangeTextDocument: textDocumentEmitter.event,
    onDidSaveTextDocument: saveDocumentEmitter.event,
    getConfiguration: section => getConfiguration(section),
    isTrusted: true,
    applyEdit(edit) {
      const id = nextEditId++;
      send({ type: 'workspaceEdit', id, entries: workspaceEntries(edit) });
      return new Promise((resolve) => pendingEdits.set(id, resolve));
    },
    openTextDocument(...args) { return openDocument(...args); },
    saveAll(includeUntitled) { return callWorkbench('saveAll',{includeUntitled:!!includeUntitled}); },
    fs: {
      readFile(uri) { return Promise.resolve(fs.readFileSync(uri && uri.fsPath || uri)); },
      writeFile(uri, bytes) { fs.writeFileSync(uri && uri.fsPath || uri, Buffer.from(bytes)); return Promise.resolve(); },
      stat(uri) {
        return Promise.resolve().then(() => {
          const stat = fs.statSync(uri && uri.fsPath || uri);
          return { type: stat.isDirectory() ? 2 : stat.isFile() ? 1 : stat.isSymbolicLink() ? 64 : 0, ctime: stat.ctimeMs, mtime: stat.mtimeMs, size: stat.size };
        });
      },
      readDirectory(uri) {
        return Promise.resolve().then(() => fs.readdirSync(uri && uri.fsPath || uri, { withFileTypes: true }).map((entry) => [entry.name, entry.isDirectory() ? 2 : entry.isFile() ? 1 : entry.isSymbolicLink() ? 64 : 0]));
      },
      createDirectory(uri) { fs.mkdirSync(uri && uri.fsPath || uri, { recursive: true }); return Promise.resolve(); },
      delete(uri, options) { fs.rmSync(uri && uri.fsPath || uri, { recursive: !!(options && options.recursive), force: true }); return Promise.resolve(); },
      rename(source, target, options) { if (!(options && options.overwrite) && fs.existsSync(target && target.fsPath || target)) throw new Error('File exists'); fs.renameSync(source && source.fsPath || source, target && target.fsPath || target); return Promise.resolve(); },
      copy(source, target, options) { if (!(options && options.overwrite) && fs.existsSync(target && target.fsPath || target)) throw new Error('File exists'); fs.cpSync(source && source.fsPath || source, target && target.fsPath || target, { recursive: true }); return Promise.resolve(); },
      isWritableFileSystem() { return true; }
    },
    asRelativePath(file) { const value = typeof file === 'string' ? file : (file && file.fsPath || ''); return path.relative(workspaceRoot, value) || path.basename(value); },
    getWorkspaceFolder(uri) { const value = typeof uri === 'string' ? uri : (uri && uri.fsPath || ''); return value.startsWith(workspaceRoot) ? this.workspaceFolders[0] : undefined; },
    createFileSystemWatcher(pattern) {
      const createEmitter = new EventEmitter();
      const changeEmitter = new EventEmitter();
      const deleteEmitter = new EventEmitter();
      const watcher = { pattern, createEmitter, changeEmitter, deleteEmitter };
      watchers.add(watcher);
      return {
        onDidCreate: createEmitter.event,
        onDidChange: changeEmitter.event,
        onDidDelete: deleteEmitter.event,
        dispose() { watchers.delete(watcher); }
      };
    },
    registerFileSystemProvider(scheme, provider) {
      fileSystemProviders.set(scheme, provider);
      return makeDisposable(() => fileSystemProviders.delete(scheme));
    },
    registerTextDocumentContentProvider(scheme, provider) {
      if (contentProviders.has(scheme)) throw new Error('A provider for this scheme already exists');
      contentProviders.set(scheme,provider);
      const change = provider.onDidChange?.(uri => refreshVirtualDocument(uri,provider));
      return makeDisposable(() => { change?.dispose(); contentProviders.delete(scheme); });
    }
  },
  tasks: {
    registerTaskProvider(type, provider) {
      taskProviders.set(type, provider);
      return makeDisposable(() => taskProviders.delete(type));
    },
    fetchTasks() { return Promise.resolve([]); },
    executeTask(task) { return Promise.resolve({ task, terminate() {} }); }
  },
  languages: {
    registerCompletionItemProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      completionProviders.set(id, { provider, languages });
      send({ type: 'registerCompletionProvider', id, languages });
      return makeDisposable(() => { completionProviders.delete(id); send({ type: 'unregisterCompletionProvider', id }); });
    },
    registerCodeActionsProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      codeActionProviders.set(id, { provider, languages });
      send({ type: 'registerCodeActionProvider', id, languages });
      return makeDisposable(() => { codeActionProviders.delete(id); send({ type: 'unregisterCodeActionProvider', id }); });
    },
    registerRenameProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      renameProviders.set(id, { provider, languages });
      send({ type: 'registerRenameProvider', id, languages });
      return makeDisposable(() => { renameProviders.delete(id); send({ type: 'unregisterRenameProvider', id }); });
    },
    registerReferenceProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      referenceProviders.set(id, { provider, languages });
      send({ type: 'registerReferenceProvider', id, languages });
      return makeDisposable(() => { referenceProviders.delete(id); send({ type: 'unregisterReferenceProvider', id }); });
    },
    registerDefinitionProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      definitionProviders.set(id, { provider, languages });
      send({ type: 'registerDefinitionProvider', id, languages });
      return makeDisposable(() => { definitionProviders.delete(id); send({ type: 'unregisterDefinitionProvider', id }); });
    },
    registerDocumentSymbolProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      documentSymbolProviders.set(id, { provider, languages });
      send({ type: 'registerDocumentSymbolProvider', id, languages });
      return makeDisposable(() => { documentSymbolProviders.delete(id); send({ type: 'unregisterDocumentSymbolProvider', id }); });
    },
    registerHoverProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      hoverProviders.set(id, { provider, languages });
      send({ type: 'registerHoverProvider', id, languages });
      return makeDisposable(() => { hoverProviders.delete(id); send({ type: 'unregisterHoverProvider', id }); });
    },
    registerDocumentFormattingEditProvider(selector, provider) {
      const id = nextProviderId++;
      const selectors = Array.isArray(selector) ? selector : [selector];
      const languages = selectors.map((item) => typeof item === 'string' ? item : (item && item.language || '*')).filter(Boolean);
      formattingProviders.set(id, { provider, languages });
      send({ type: 'registerFormattingProvider', id, languages });
      return makeDisposable(() => { formattingProviders.delete(id); send({ type: 'unregisterFormattingProvider', id }); });
    },
    createDiagnosticCollection(name) {
      const serializeDiagnostic = (diagnostic) => ({
        range: rangeValue(diagnostic.range),
        message: String(diagnostic.message || ''),
        severity: typeof diagnostic.severity === 'number' ? diagnostic.severity : 0,
        source: diagnostic.source || name || ''
      });
      return {
        name,
        set(uri, diagnostics) {
          if (diagnostics === undefined && uri && Array.isArray(uri.entries ? [...uri.entries()] : [])) return;
          send({ type: 'diagnosticsSet', name, file: uri && uri.fsPath || '', diagnostics: (diagnostics || []).map(serializeDiagnostic) });
        },
        delete(uri) { send({ type: 'diagnosticsSet', file: uri && uri.fsPath || '', diagnostics: [] }); },
        clear() { send({ type: 'diagnosticsClear', name }); },
        dispose() { send({ type: 'diagnosticsClear', name }); },
        forEach() {}, entries() { return []; }
      };
    }
  },
  debug: { registerDebugConfigurationProvider() { return makeDisposable(() => {}); }, registerDebugAdapterDescriptorFactory() { return makeDisposable(() => {}); } },
  env: { machineId: 'rust-code', sessionId: String(process.pid), language: 'en', uiKind: 1, appName: 'rust-code', shell: process.env.SHELL || '', openExternal(uri) { send({ type: 'openExternal', uri: uri && uri.toString ? uri.toString() : String(uri || '') }); return Promise.resolve(true); }, clipboard: { writeText(text) { send({ type: 'clipboardWrite', text: String(text) }); return Promise.resolve(); }, readText() { const id = nextClipboardId++; send({ type: 'clipboardRead', id }); return new Promise((resolve) => pendingClipboardReads.set(id, resolve)); } } },
  Disposable, CancellationError, CancellationTokenSource,
  Position, Range, Selection, TextEdit, Location, MarkdownString,
  SnippetString, CompletionList, DocumentSymbol, SymbolInformation, CodeAction, CodeActionKind,
  CodeActionTriggerKind:{Invoke:1,Automatic:2},
  CompletionTriggerKind:{Invoke:0,TriggerCharacter:1,TriggerForIncompleteCompletions:2},
  SymbolTag:{Deprecated:1}, DiagnosticTag:{Unnecessary:1,Deprecated:2}, CompletionItemTag:{Deprecated:1},
  SymbolKind:Object.fromEntries('File Module Namespace Package Class Method Property Field Constructor Enum Interface Function Variable Constant String Number Boolean Array Object Key Null EnumMember Struct Event Operator TypeParameter'.split(' ').map((v,i)=>[v,i])) ,
  EndOfLine: { LF: 1, CRLF: 2 },
  TextEditorSelectionChangeKind: { Keyboard: 1, Mouse: 2, Command: 3 },
  TextEditorRevealType: { Default: 0, InCenter: 1, InCenterIfOutsideViewport: 2, AtTop: 3 },
  TextEditorCursorStyle: { Line: 1, Block: 2, Underline: 3, LineThin: 4, BlockOutline: 5, UnderlineThin: 6 },
  TextEditorLineNumbersStyle: { Off: 0, On: 1, Relative: 2 },
  TextDocumentChangeReason: { Undo: 1, Redo: 2 },
  ThemeColor: class ThemeColor { constructor(id) { this.id = id; } },
  ThemeIcon: class ThemeIcon { constructor(id, color) { this.id = id; this.color = color; } },
  TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
  TreeItem: class TreeItem { constructor(label, collapsibleState) { this.label = label; this.collapsibleState = collapsibleState || 0; } },
  CompletionItem: class CompletionItem { constructor(label, kind) { this.label = label; this.kind = kind; } },
  CompletionItemKind: { Text: 0, Method: 1, Function: 2, Constructor: 3, Field: 4, Variable: 5, Class: 6, Interface: 7, Module: 8, Property: 9, Unit: 10, Value: 11, Enum: 12, Keyword: 13, Snippet: 14, Color: 15, File: 16, Reference: 17, Folder: 18, EnumMember: 19, Constant: 20, Struct: 21, Event: 22, Operator: 23, TypeParameter: 24 },
  Diagnostic: class Diagnostic { constructor(range, message, severity) { this.range = range; this.message = message; this.severity = severity || 0; } },
  Hover: class Hover { constructor(contents, range) { this.contents = Array.isArray(contents) ? contents : [contents]; this.range = range; } },
  StatusBarAlignment: { Left: 1, Right: 2 },
  ViewColumn: { Active: -1, Beside: -2, One: 1, Two: 2, Three: 3 },
  ProgressLocation: { SourceControl: 1, Window: 10, Notification: 15 },
  DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2, Hint: 3 },
  FileType: { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
  TextDocumentSaveReason: { Manual: 1, AfterDelay: 2, FocusOut: 3 },
  ExtensionMode: { Production: 1, Development: 2, Test: 3 },
  authentication: {
    onDidChangeSessions: new EventEmitter().event,
    // A Copilot login is not permission for other extensions to use it.
    getSession(_providerId, _scopes, options) {
      return options?.createIfNone
        ? Promise.reject(new Error('No authentication provider is available.'))
        : Promise.resolve(undefined);
    },
    registerAuthenticationProvider(_id, _label, _provider) { return makeDisposable(() => {}); }
  },
  extensions: {
    all: [],
    onDidChange: new EventEmitter().event,
    getExtension(_id) { return undefined; }
  },
  lm: {
    selectChatModels() { return Promise.resolve([]); },
    onDidChangeChatModels: new EventEmitter().event
  },
  chat: {
    createChatParticipant(id, handler) {
      return { id, requestHandler: handler, iconPath: undefined, followupProvider: undefined, dispose() {} };
    }
  },
};
