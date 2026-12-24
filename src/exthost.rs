use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};

const HOST_PREFIX: &str = "__RUST_CODE_EXTENSION_HOST__";

const HOST_SCRIPT: &str = r##"'use strict';
const fs = require('fs');
const path = require('path');
const Module = require('module');
const readline = require('readline');
const extensionRoot = process.argv[2];
const workspaceRoot = process.argv[3] || process.cwd();
const settingsFile = process.argv[4] || '';
const prefix = '__RUST_CODE_EXTENSION_HOST__';
function send(value) {
  try { process.stdout.write(prefix + JSON.stringify(value) + '\n'); } catch (_) {}
}
function makeDisposable(dispose) { return { dispose }; }
class EventEmitter {
  constructor() { this.listeners = []; this.event = (listener) => { this.listeners.push(listener); return makeDisposable(() => { this.listeners = this.listeners.filter((item) => item !== listener); }); }; }
  fire(value) { for (const listener of this.listeners.slice()) { try { listener(value); } catch (error) { send({ type: 'error', message: String(error && error.stack || error) }); } } }
  dispose() { this.listeners = []; }
}
class Uri {
  constructor(scheme, fsPath) { this.scheme = scheme; this.fsPath = fsPath; this.path = fsPath; }
  static file(value) { return new Uri('file', path.resolve(value)); }
  static parse(value) { const match = /^([a-zA-Z][a-zA-Z0-9+.-]*):\/\/(.*)$/.exec(value); return new Uri(match ? match[1] : 'file', match ? '/' + match[2] : value); }
  static joinPath(base, ...segments) { return new Uri(base.scheme || 'file', path.join(base.fsPath || base.path || '', ...segments)); }
  with(change) { return new Uri(change && change.scheme || this.scheme, change && change.path || this.fsPath); }
  toString() { return this.scheme === 'file' ? 'file://' + this.fsPath : this.scheme + '://' + this.fsPath; }
}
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
const documentTextByFile = new Map();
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
  return {
    insert(position, value) { operations.push({ kind: 'insert', position: positionValue(position), value: String(value) }); },
    replace(range, value) { operations.push({ kind: 'replace', range: rangeValue(range), value: String(value) }); },
    delete(range) { operations.push({ kind: 'delete', range: rangeValue(range) }); },
    setEndOfLine() {}
  };
}
function applyEditOperations(callback) {
  const operations = [];
  try { callback(createEditBuilder(operations)); } catch (error) { send({ type: 'error', message: String(error && error.stack || error) }); }
  return operations;
}
let userSettings = {};
try { userSettings = JSON.parse(fs.readFileSync(settingsFile, 'utf8')); } catch (_) {}
class WorkspaceEdit {
  constructor() { this.entriesList = []; }
  fileOperations() { return []; }
  entries() { return this.entriesList.map((entry) => entry); }
  add(file, operation) { this.entriesList.push({ file: file && file.fsPath || String(file || ''), operations: [operation] }); }
  insert(uri, position, value) { this.add(uri, { kind: 'insert', position: positionValue(position), value: String(value) }); }
  replace(uri, range, value) { this.add(uri, { kind: 'replace', range: rangeValue(range), value: String(value) }); }
  delete(uri, range) { this.add(uri, { kind: 'delete', range: rangeValue(range) }); }
  set(uri, edits) {
    this.entriesList = this.entriesList.filter((entry) => entry.file !== (uri && uri.fsPath));
    const operations = [];
    for (const edit of edits || []) {
      if (edit.range) operations.push({ kind: 'replace', range: rangeValue(edit.range), value: String(edit.newText || '') });
    }
    this.entriesList.push({ file: uri && uri.fsPath || String(uri || ''), operations });
  }
}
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
function positionAtText(text, offset) {
  const before = text.slice(0, offset).split(/\r\n|\r|\n/);
  return { line: before.length - 1, character: before[before.length - 1].length };
}
function documentContentChange(oldText, newText) {
  let prefix = 0;
  const maxPrefix = Math.min(oldText.length, newText.length);
  while (prefix < maxPrefix && oldText[prefix] === newText[prefix]) prefix++;
  let suffix = 0;
  while (suffix < Math.min(oldText.length, newText.length) - prefix && oldText[oldText.length - 1 - suffix] === newText[newText.length - 1 - suffix]) suffix++;
  const oldEnd = oldText.length - suffix;
  const text = newText.slice(prefix, newText.length - suffix);
  if (prefix === oldEnd && text.length === 0) return [];
  return [{
    range: { start: positionAtText(oldText, prefix), end: positionAtText(oldText, oldEnd) },
    rangeOffset: prefix,
    rangeLength: oldEnd - prefix,
    text
  }];
}
const vscode = {
  version: '1.96.0',
  EventEmitter,
  Uri,
  WorkspaceEdit,
  commands: {
    registerCommand(command, callback) {
      registeredCommands.set(command, callback);
      send({ type: 'registeredCommand', command });
      return makeDisposable(() => { registeredCommands.delete(command); send({ type: 'unregisteredCommand', command }); });
    },
    registerTextEditorCommand(command, callback) {
      return vscode.commands.registerCommand(command, (...args) => {
        if (!activeEditor) return undefined;
        const operations = [];
        const result = callback(activeEditor, createEditBuilder(operations), ...args);
        if (operations.length) send({ type: 'editActive', id: nextEditId++, file: activeEditor.document.fileName, operations });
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
    get visibleTextEditors() { return activeEditor ? [activeEditor] : []; },
    showTextDocument(document) { const file = typeof document === 'string' ? document : (document && (document.fsPath || document.fileName || (document.uri && document.uri.fsPath)) || ''); send({ type: 'openFile', file }); return Promise.resolve(undefined); },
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
      return Promise.resolve(task(progress, new CancellationTokenSource().token)).finally(() => send({ type: 'progressEnd', id }));
    }
  },
  workspace: {
    workspaceFolders: [{ uri: Uri.file(workspaceRoot), name: path.basename(workspaceRoot), index: 0 }],
    rootPath: workspaceRoot,
    onDidChangeTextDocument: textDocumentEmitter.event,
    onDidSaveTextDocument: saveDocumentEmitter.event,
    getConfiguration(section) {
      const prefix = section ? section + '.' : '';
      return {
        section,
        get(key, fallback) { const full = key && key.includes('.') ? key : prefix + key; return Object.prototype.hasOwnProperty.call(userSettings, full) ? userSettings[full] : fallback; },
        has(key) { const full = key && key.includes('.') ? key : prefix + key; return Object.prototype.hasOwnProperty.call(userSettings, full); },
        update(key, value) { const full = key && key.includes('.') ? key : prefix + key; userSettings[full] = value; try { fs.writeFileSync(settingsFile, JSON.stringify(userSettings, null, 2) + '\n'); } catch (_) {} send({ type: 'configurationChanged' }); return Promise.resolve(); }
      };
    },
    applyEdit(edit) {
      const id = nextEditId++;
      send({ type: 'workspaceEdit', id, entries: edit && typeof edit.entries === 'function' ? edit.entries() : [] });
      return new Promise((resolve) => pendingEdits.set(id, resolve));
    },
    createFileSystemWatcher(globPattern) {
      const createEm = new EventEmitter();
      const changeEm = new EventEmitter();
      const deleteEm = new EventEmitter();
      return {
        globPattern,
        onDidCreate: createEm.event,
        onDidChange: changeEm.event,
        onDidDelete: deleteEm.event,
        dispose() { createEm.dispose(); changeEm.dispose(); deleteEm.dispose(); }
      };
    },
    openTextDocument(file) {
      const filename = typeof file === 'string' ? file : (file && file.fsPath || '');
      return Promise.resolve().then(() => ({ fileName: filename, uri: Uri.file(filename), getText() { try { return fs.readFileSync(filename, 'utf8'); } catch (_) { return ''; } }, save() { return Promise.resolve(true); } }));
    },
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
    registerTextDocumentContentProvider() { return makeDisposable(() => {}); }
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
  tasks: { registerTaskProvider() { return makeDisposable(() => {}); } },
  extensions: { all: [], getExtension() { return undefined; } },
  env: { machineId: 'rust-code', sessionId: String(process.pid), language: 'en', uiKind: 1, appName: 'rust-code', shell: process.env.SHELL || '', openExternal(uri) { send({ type: 'openExternal', uri: uri && uri.toString ? uri.toString() : String(uri || '') }); return Promise.resolve(true); }, clipboard: { writeText(text) { send({ type: 'clipboardWrite', text: String(text) }); return Promise.resolve(); }, readText() { const id = nextClipboardId++; send({ type: 'clipboardRead', id }); return new Promise((resolve) => pendingClipboardReads.set(id, resolve)); } } },
  Disposable: class Disposable { constructor(dispose) { this.dispose = dispose || (() => {}); } static from(...items) { return new vscode.Disposable(() => items.forEach((item) => item && item.dispose && item.dispose())); } },
  CancellationTokenSource: class CancellationTokenSource {
    constructor() { const emitter = new EventEmitter(); this.token = { isCancellationRequested: false, onCancellationRequested: emitter.event }; this._emitter = emitter; }
    cancel() { this.token.isCancellationRequested = true; this._emitter.fire(); }
    dispose() { this._emitter.dispose(); }
  },
  Position: class Position { constructor(line, character) { this.line = line; this.character = character; } },
  Range: class Range { constructor(startLine, startCharacter, endLine, endCharacter) { if (typeof startLine === 'object') { this.start = startLine; this.end = startCharacter; } else { this.start = new vscode.Position(startLine, startCharacter); this.end = new vscode.Position(endLine, endCharacter); } } },
  ThemeColor: class ThemeColor { constructor(id) { this.id = id; } },
  ThemeIcon: class ThemeIcon { constructor(id, color) { this.id = id; this.color = color; } },
  MarkdownString: class MarkdownString { constructor(value) { this.value = value || ''; } appendMarkdown(value) { this.value += value; return this; } appendText(value) { this.value += value; return this; } },
  TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
  TreeItem: class TreeItem { constructor(label, collapsibleState) { this.label = label; this.collapsibleState = collapsibleState || 0; } },
  CompletionItem: class CompletionItem { constructor(label, kind) { this.label = label; this.kind = kind; } },
  CompletionItemKind: { Text: 0, Method: 1, Function: 2, Constructor: 3, Field: 4, Variable: 5, Class: 6, Interface: 7, Module: 8, Property: 9, Unit: 10, Value: 11, Enum: 12, Keyword: 13, Snippet: 14, Color: 15, File: 16, Reference: 17, Folder: 18, EnumMember: 19, Constant: 20, Struct: 21, Event: 22, Operator: 23, TypeParameter: 24 },
  Diagnostic: class Diagnostic { constructor(range, message, severity) { this.range = range; this.message = message; this.severity = severity || 0; } },
  Hover: class Hover { constructor(contents, range) { this.contents = Array.isArray(contents) ? contents : [contents]; this.range = range; } },
  Location: class Location { constructor(uri, range) { this.uri = uri; this.range = range; } },
  StatusBarAlignment: { Left: 1, Right: 2 },
  ViewColumn: { Active: -1, Beside: -2, One: 1, Two: 2, Three: 3 },
  ProgressLocation: { SourceControl: 1, Window: 10, Notification: 15 },
  DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2, Hint: 3 },
  FileType: { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 },
  TextDocumentSaveReason: { Manual: 1, AfterDelay: 2, FocusOut: 3 },
  ExtensionMode: { Production: 1, Development: 2, Test: 3 },
  version: '1.96.0',
  authentication: {
    onDidChangeSessions: new EventEmitter().event,
    getSession(providerId, scopes, _options) {
      try {
        const copilotFile = path.join(path.dirname(settingsFile || ''), 'copilot.json');
        if (providerId === 'github' && fs.existsSync(copilotFile)) {
          const data = JSON.parse(fs.readFileSync(copilotFile, 'utf8'));
          if (data && data.github_token) {
            return Promise.resolve({
              id: 'github-copilot-session',
              accessToken: data.github_token,
              account: { id: data.github_user || 'github', label: data.github_user || 'GitHub User' },
              scopes: Array.isArray(scopes) ? scopes : ['read:user']
            });
          }
        }
      } catch (_) {}
      return Promise.resolve(undefined);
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
  tests: {
    createTestController(id, label) {
      const items = new Map();
      const collection = {
        size: 0,
        add(item) { items.set(item.id, item); collection.size = items.size; },
        delete(itemId) { items.delete(itemId); collection.size = items.size; },
        get(itemId) { return items.get(itemId); },
        forEach(cb) { items.forEach(cb); },
        replace(newItems) { items.clear(); for (const i of newItems) items.set(i.id, i); collection.size = items.size; }
      };
      return {
        id, label, items: collection,
        createTestItem(itemId, itemLabel, uri) { return { id: itemId, label: itemLabel, uri, children: collection, canResolveChildren: false, busy: false, tags: [] }; },
        createRunProfile() { return makeDisposable(() => {}); },
        createTestRun() { return { started() {}, passed() {}, failed() {}, skipped() {}, appendOutput() {}, end() {}, token: new CancellationTokenSource().token }; },
        dispose() {}
      };
    }
  }
};
vscode.workspace.fs = {
  readFile(uri) { return fs.promises.readFile(uri.fsPath || uri.path).then((b) => new Uint8Array(b)); },
  writeFile(uri, content) { return fs.promises.writeFile(uri.fsPath || uri.path, Buffer.from(content)); },
  stat(uri) { return fs.promises.stat(uri.fsPath || uri.path).then((s) => ({ type: s.isDirectory() ? 2 : 1, ctime: s.ctimeMs, mtime: s.mtimeMs, size: s.size })); },
  readDirectory(uri) { return fs.promises.readdir(uri.fsPath || uri.path, { withFileTypes: true }).then((d) => d.map((e) => [e.name, e.isDirectory() ? 2 : 1])); },
  createDirectory(uri) { return fs.promises.mkdir(uri.fsPath || uri.path, { recursive: true }); },
  delete(uri, opts) { return fs.promises.rm(uri.fsPath || uri.path, { recursive: !!(opts && opts.recursive), force: true }); }
};
vscode.workspace.onDidChangeConfiguration = new EventEmitter().event;
vscode.workspace.onDidOpenTextDocument = new EventEmitter().event;
vscode.workspace.onDidCloseTextDocument = new EventEmitter().event;
vscode.workspace.textDocuments = [];
vscode.workspace.getWorkspaceFolder = () => vscode.workspace.workspaceFolders[0];
vscode.workspace.asRelativePath = (p) => path.relative(workspaceRoot, typeof p === 'string' ? p : (p && p.fsPath || ''));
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
  if (message.type === 'execute') runCommand(message.command, message.args || []);
  if (message.type === 'webviewPostMessage') {
    const entry = webviewPanels.get(message.viewType);
    if (entry && entry.msgEmitter) entry.msgEmitter.fire(message.message);
  }
  if (message.type === 'activeEditor') {
    const file = message.file || '';
    const text = message.text || '';
    const line = message.line || 0;
    const character = message.character || 0;
    const document = {
      fileName: file,
      uri: Uri.file(file),
      languageId: message.language || 'plaintext',
      lineCount: text.split(/\r\n|\r|\n/).length,
      getText() { return text; },
      save() { send({ type: 'saveActive' }); return Promise.resolve(true); }
    };
    activeEditor = {
      document,
      selection: (() => {
        const start = new vscode.Position(message.selectionStartLine ?? line, message.selectionStartCharacter ?? character);
        const end = new vscode.Position(message.selectionEndLine ?? line, message.selectionEndCharacter ?? character);
        return { anchor: start, active: end, start, end, isEmpty: message.selectionEmpty !== false };
      })(),
      edit(callback) {
        const id = nextEditId++;
        const operations = applyEditOperations(callback);
        send({ type: 'editActive', id, file, operations });
        return new Promise((resolve) => pendingEdits.set(id, resolve));
      }
    };
    const oldText = documentTextByFile.get(file);
    documentTextByFile.set(file, text);
    const contentChanges = oldText === undefined || oldText === text ? [] : documentContentChange(oldText, text);
    activeEditorEmitter.fire(activeEditor);
    textDocumentEmitter.fire({ document, contentChanges });
  }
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
      const text = message.text || '';
      const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', getText() { return text; } };
      const range = rangeValue(message.range || { start: { line: message.line || 0, character: message.character || 0 }, end: { line: message.line || 0, character: message.character || 0 } });
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      const context = { diagnostics: message.diagnostics || [], triggerKind: message.triggerKind || 1, only: message.only };
      const serializeAction = (action) => ({
        title: action.title || '', kind: action.kind && action.kind.value || action.kind || '',
        entries: action.edit && typeof action.edit.entries === 'function' ? action.edit.entries() : [],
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
      const text = message.text || '';
      const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', getText() { return text; } };
      const position = new vscode.Position(message.line || 0, message.character || 0);
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve(entry.provider.provideRenameEdits(document, position, message.newName || '', token)).then((result) => {
        send({ type: 'renameResult', requestId: message.requestId, entries: result && typeof result.entries === 'function' ? result.entries() : [] });
      }).catch(() => send({ type: 'renameResult', requestId: message.requestId, entries: [] }));
    }
  }
  if (message.type === 'referencesRequest') {
    const entry = referenceProviders.get(message.providerId);
    if (!entry || !entry.provider || typeof entry.provider.provideReferences !== 'function') {
      send({ type: 'referencesResult', requestId: message.requestId, locations: [] });
    } else {
      const text = message.text || '';
      const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', getText() { return text; } };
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
      const text = message.text || '';
      const lines = text.split(/\r\n|\r|\n/);
      const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', lineCount: lines.length, getText() { return text; }, lineAt(line) { return { text: lines[line] || '', lineNumber: line }; } };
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
      const text = message.text || '';
      const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', getText() { return text; } };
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
      const text = message.text || '';
      const lines = text.split(/\r\n|\r|\n/);
      const document = {
        fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', lineCount: lines.length,
        getText() { return text; },
        lineAt(line) { return { text: lines[line] || '', lineNumber: line }; },
        positionAt() { return new vscode.Position(message.line || 0, message.character || 0); },
        offsetAt() { return message.offset || 0; }
      };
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
      const text = message.text || '';
      const lines = text.split(/\r\n|\r|\n/);
      const document = {
        fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', lineCount: lines.length,
        getText() { return text; },
        lineAt(line) { return { text: lines[line] || '', lineNumber: line }; }
      };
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
      const text = message.text || '';
      const lines = text.split(/\r\n|\r|\n/);
      const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', lineCount: lines.length, getText() { return text; }, lineAt(line) { return { text: lines[line] || '', lineNumber: line }; } };
      const options = { tabSize: message.tabSize || 4, insertSpaces: message.insertSpaces !== false };
      const token = { isCancellationRequested: false, onCancellationRequested() { return makeDisposable(() => {}); } };
      Promise.resolve(entry.provider.provideDocumentFormattingEdits(document, options, token)).then((result) => {
        const edits = (Array.isArray(result) ? result : []).map((edit) => ({ range: rangeValue(edit.range), newText: String(edit.newText || '') })).filter((edit) => edit.range);
        send({ type: 'formattingResult', requestId: message.requestId, edits });
      }).catch(() => send({ type: 'formattingResult', requestId: message.requestId, edits: [] }));
    }
  }
  if (message.type === 'documentSaved') {
    const text = message.text || '';
    const document = { fileName: message.file || '', uri: Uri.file(message.file || ''), languageId: message.language || 'plaintext', getText() { return text; } };
    saveDocumentEmitter.fire(document);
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
  if (message.type === 'shutdown') process.exit(0);
});
try {
  const manifest = JSON.parse(fs.readFileSync(path.join(extensionRoot, 'package.json'), 'utf8'));
  const main = manifest.main || './extension.js';
  const extension = require(path.resolve(extensionRoot, main));
  const stateStore = new Map();
  const secretStore = new Map();
  const context = {
    subscriptions: [],
    extensionPath: extensionRoot,
    extensionUri: Uri.file(extensionRoot),
    extensionMode: 1,
    extension: { id: (manifest.publisher || '') + '.' + (manifest.name || ''), extensionUri: Uri.file(extensionRoot), extensionPath: extensionRoot, isActive: true, packageJSON: manifest },
    asAbsolutePath(rel) { return path.join(extensionRoot, rel); },
    globalState: { get(key, fallback) { return stateStore.has(key) ? stateStore.get(key) : fallback; }, update(key, val) { stateStore.set(key, val); return Promise.resolve(); }, keys() { return Array.from(stateStore.keys()); }, setKeysForSync() {} },
    workspaceState: { get(key, fallback) { return stateStore.has('ws:' + key) ? stateStore.get('ws:' + key) : fallback; }, update(key, val) { stateStore.set('ws:' + key, val); return Promise.resolve(); }, keys() { return []; } },
    secrets: { get(key) { return Promise.resolve(secretStore.get(key)); }, store(key, val) { secretStore.set(key, val); return Promise.resolve(); }, delete(key) { secretStore.delete(key); return Promise.resolve(); }, onDidChange: new EventEmitter().event },
    storagePath: extensionRoot,
    storageUri: Uri.file(extensionRoot),
    globalStoragePath: extensionRoot,
    globalStorageUri: Uri.file(extensionRoot),
    logPath: extensionRoot,
    logUri: Uri.file(extensionRoot)
  };
  if (!extension || typeof extension.activate !== 'function') throw new Error('extension has no activate() function');
  Promise.resolve(extension.activate(context)).then(() => {
    send({ type: 'activated' });
    for (const [command, args] of pendingCommands.splice(0)) if (registeredCommands.has(command)) runCommand(command, args);
  }).catch((error) => send({ type: 'error', message: String(error && error.stack || error) }));
} catch (error) {
  send({ type: 'error', message: String(error && error.stack || error) });
}
"##;

#[derive(Clone, Debug)]
pub struct ExtensionInfo {
    pub id: String,
    pub root: PathBuf,
    pub commands: Vec<(String, String)>,
    pub keybindings: Vec<(String, String, String)>,
    pub activation_events: Vec<String>,
    pub tree_views: Vec<(String, String, String)>,
}

pub struct HostEvent {
    pub extension: String,
    pub value: Value,
}

struct HostProcess {
    child: Child,
    stdin: ChildStdin,
}

pub struct ExtensionHostManager {
    root: PathBuf,
    pub infos: Vec<ExtensionInfo>,
    hosts: HashMap<String, HostProcess>,
    workspace: Option<PathBuf>,
    tx: Sender<HostEvent>,
    rx: Receiver<HostEvent>,
}

impl ExtensionHostManager {
    pub fn new(root: PathBuf) -> Self {
        let (tx, rx) = channel();
        let mut manager = Self { root, infos: Vec::new(), hosts: HashMap::new(), workspace: None, tx, rx };
        manager.refresh();
        manager
    }

    pub fn running(&self)->bool { !self.hosts.is_empty() }

    pub fn set_workspace(&mut self, workspace: PathBuf) {
        self.workspace = Some(workspace);
    }

    pub fn refresh(&mut self) {
        self.infos = scan_extensions(&self.root);
    }

    pub fn activate_startup_extensions(&mut self) {
        let startup: Vec<ExtensionInfo> = self.infos.iter()
            .filter(|info| info.activation_events.iter().any(|event| event == "*" || event == "onStartupFinished"))
            .cloned()
            .collect();
        for info in startup { self.start(&info); }
    }

    pub fn start(&mut self, info: &ExtensionInfo) -> bool {
        // The workbench only sets the workspace after the user trusts it.
        if self.workspace.is_none() { return false; }
        if self.hosts.contains_key(&info.id) { return true; }
        let script = self.root.join("_extension_host.js");
        if fs::write(&script, HOST_SCRIPT).is_err() { return false; }
        let extension_dir = info.root.join("extension");
        let Some(settings) = crate::app::config_dir().map(|dir|dir.join("settings.json")) else {return false;};
        let mut command = crate::quiet_command("node");
        command.arg(script).arg(&extension_dir).arg(self.workspace.as_deref().unwrap_or_else(|| extension_dir.as_path())).arg(&settings).arg(&settings)
            .current_dir(&extension_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => return false,
        };
        let Some(stdin) = child.stdin.take() else { return false; };
        if let Some(stderr) = child.stderr.take() {
            let tx = self.tx.clone();
            let id = info.id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        let _ = tx.send(HostEvent {
                            extension: id.clone(),
                            value: serde_json::json!({ "type": "output", "name": "Extension Host", "message": line }),
                        });
                    }
                }
            });
        }
        if let Some(stdout) = child.stdout.take() {
            let tx = self.tx.clone();
            let id = info.id.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let Some(payload) = line.strip_prefix(HOST_PREFIX) else { continue; };
                    if let Ok(value) = serde_json::from_str::<Value>(payload) {
                        let _ = tx.send(HostEvent { extension: id.clone(), value });
                    }
                }
            });
        }
        self.hosts.insert(info.id.clone(), HostProcess { child, stdin });
        true
    }

    pub fn execute_command(&mut self, command: &str) -> bool {
        let Some(info) = self.infos.iter().find(|info| info.commands.iter().any(|(id, _)| id == command) || info.keybindings.iter().any(|(_, id, _)| id == command)).cloned() else { return false; };
        if !self.start(&info) { return false; }
        let Some(host) = self.hosts.get_mut(&info.id) else { return false; };
        let line = serde_json::json!({ "type": "execute", "command": command, "args": [] }).to_string();
        writeln!(host.stdin, "{line}").is_ok()
    }

    pub fn stop(&mut self, id: &str) {
        if let Some(mut host) = self.hosts.remove(id) {
            let _ = writeln!(host.stdin, "{}", serde_json::json!({"type":"shutdown"}));
            let _ = host.child.kill();
            let _ = host.child.wait();
        }
    }

    pub fn send_to(&mut self, id: &str, value: &Value) {
        if let Some(host) = self.hosts.get_mut(id) {
            let _ = writeln!(host.stdin, "{}", value.to_string());
        }
    }

    pub fn broadcast(&mut self, value: &Value) {
        let line = value.to_string();
        for host in self.hosts.values_mut() {
            let _ = writeln!(host.stdin, "{line}");
        }
    }

    pub fn poll(&mut self) -> Vec<HostEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() { events.push(event); }
        let dead: Vec<String> = self.hosts.iter_mut().filter_map(|(id, host)| {
            match host.child.try_wait() { Ok(Some(_)) => Some(id.clone()), _ => None }
        }).collect();
        for id in dead { self.hosts.remove(&id); }
        events
    }

    pub fn shutdown(&mut self) {
        self.workspace=None;
        for host in self.hosts.values_mut() {
            let _ = writeln!(host.stdin, "{}", serde_json::json!({"type":"shutdown"}));
            let _ = host.child.kill();
            let _ = host.child.wait();
        }
        self.hosts.clear();
        (self.tx,self.rx)=channel();
    }
}

impl Drop for ExtensionHostManager {
    fn drop(&mut self) { self.shutdown(); }
}

pub fn scan_extensions(root: &Path) -> Vec<ExtensionInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(root) else { return out; };
    for entry in entries.flatten() {
        let extension_dir = entry.path().join("extension");
        let manifest_path = extension_dir.join("package.json");
        let Ok(text) = fs::read_to_string(manifest_path) else { continue; };
        let Ok(json) = serde_json::from_str::<Value>(&text) else { continue; };
        let name = json.get("name").and_then(Value::as_str).unwrap_or_default();
        let publisher = json.get("publisher").and_then(Value::as_str).unwrap_or_default();
        if name.is_empty() || publisher.is_empty() { continue; }
        let commands = json.get("contributes").and_then(|value| value.get("commands")).and_then(Value::as_array)
            .map(|commands| commands.iter().filter_map(|command| {
                let id = command.get("command").and_then(Value::as_str)?;
                let title = command.get("title").and_then(Value::as_str).unwrap_or(id);
                let category = command.get("category").and_then(Value::as_str).unwrap_or("");
                let label = if category.is_empty() || title.starts_with(category) { title.to_string() } else { format!("{category}: {title}") };
                Some((id.to_string(), label))
            }).collect())
            .unwrap_or_default();
        let keybindings = json.get("contributes").and_then(|value| value.get("keybindings")).and_then(Value::as_array)
            .map(|bindings| bindings.iter().filter_map(|binding| {
                let command = binding.get("command").and_then(Value::as_str)?.to_string();
                let key = binding.get("key").and_then(Value::as_str)?.to_string();
                let when = binding.get("when").and_then(Value::as_str).unwrap_or("").to_string();
                Some((key, command, when))
            }).collect())
            .unwrap_or_default();
        let activation_events = json.get("activationEvents").and_then(Value::as_array)
            .map(|events| events.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let tree_views = json.get("contributes").and_then(|value| value.get("views")).and_then(Value::as_object)
            .map(|containers| containers.iter().flat_map(|(container, views)| {
                views.as_array().into_iter().flatten().filter_map(|view| {
                    let id = view.get("id").and_then(Value::as_str)?.to_string();
                    let name = view.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
                    Some((id, name, container.clone()))
                }).collect::<Vec<_>>()
            }).collect())
            .unwrap_or_default();
        out.push(ExtensionInfo {
            id: format!("{publisher}.{name}"),
            root: entry.path(),
            commands,
            keybindings,
            activation_events,
            tree_views,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}
