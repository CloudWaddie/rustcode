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

// Text edits in a segment share a document version. A resource operation
// ends that segment so subsequent edits see the new document identity.
class WorkspaceEdit {
  #files = new Map();
  #ordered = [];
  #segment = new Map();
  get size() { return this.#files.size; }
  entries() { return [...this.#files.values()].map(({uri,edits}) => [uri,edits.slice()]); }
  has(uri) { return this.#files.has(documentKey(uri)); }
  get(uri) { return this.#files.get(documentKey(uri))?.edits.slice() || []; }
  insert(uri, position, value, metadata) { this._add(uri,TextEdit.insert(position,value),metadata); }
  replace(uri, range, value, metadata) { this._add(uri,TextEdit.replace(range,value),metadata); }
  delete(uri, range, metadata) { this._add(uri,TextEdit.delete(range),metadata); }
  _add(uri,edit,metadata) {
    const file=documentKey(uri);
    if (!this.#files.has(file)) this.#files.set(file,{uri,edits:[]});
    this.#files.get(file).edits.push(edit);
    if (!this.#segment.has(file)) {
      const entry={file,version:documents.get(file)?._trackedVersion,edits:[]};
      this.#segment.set(file,entry);
      this.#ordered.push(entry);
    }
    this.#segment.get(file).edits.push({edit,metadata});
  }
  set(uri, edits) {
    const file=documentKey(uri);
    this.#files.delete(file);
    this.#ordered=this.#ordered.filter(entry=>entry.kind || entry.file!==file);
    this.#segment.delete(file);
    for (const entry of edits || []) {
      if (Array.isArray(entry)) this._add(uri,entry[0],entry[1]);
      else this._add(uri,entry);
    }
  }
  #resource(data) {
    this.#segment.clear();
    this.#ordered.push(data);
  }
  createFile(uri,options,metadata) { this.#resource({kind:'create',file:documentKey(uri),options,metadata}); }
  deleteFile(uri,options,metadata) { this.#resource({kind:'delete',file:documentKey(uri),options,metadata}); }
  renameFile(oldUri,newUri,options,metadata) {
    this.#resource({kind:'rename',file:documentKey(oldUri),target:documentKey(newUri),options,metadata});
  }
  fileOperations() { return this.#ordered.filter(entry=>entry.kind); }
  _entries() {
    return this.#ordered.map(entry=>{
      if (entry.kind) {
        const {contents,...options}=entry.options || {};
        if (contents!==undefined) options.contents=Buffer.from(contents).toString('base64');
        return {...entry,options};
      }
      return {file:entry.file,version:entry.version,operations:entry.edits.map(({edit,metadata})=>
        edit.newEol ? {kind:'eol',eol:edit.newEol,metadata} :
          {kind:'replace',range:rangeValue(edit.range),value:String(edit.newText ?? ''),metadata})};
    });
  }
}
function workspaceEntries(edit) { return edit?._entries?.() || []; }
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
  },
  window: {
    get activeTextEditor() { return activeEditor; },
    onDidChangeActiveTextEditor: activeEditorEmitter.event,
    get visibleTextEditors() { return visibleEditors.slice(); },
    showTextDocument(...args) { return showDocument(...args); },
    showInformationMessage(message, ...items) { return showMessage('info', message, items); },
    showWarningMessage(message, ...items) { return showMessage('warning', message, items); },
    showErrorMessage(message, ...items) { return showMessage('error', message, items); },
    createOutputChannel: outputChannel,
    registerTreeDataProvider(viewId, provider) {
      treeProviders.set(viewId, provider);
      send({ type: 'registerTreeProvider', viewId });
      let subscription = null;
      if (provider && typeof provider.onDidChangeTreeData === 'function') {
        subscription = provider.onDidChangeTreeData((element) => send({ type: 'treeDataChanged', viewId, nodeId: treeNodeId(element) }));
      }
      return makeDisposable(() => { treeProviders.delete(viewId); if (subscription && subscription.dispose) subscription.dispose(); send({ type: 'unregisterTreeProvider', viewId }); });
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
  languages: {},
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
