// Text positions exchanged with the workbench are UTF-16, as are JavaScript
// string offsets. Documents keep their identity across edits and editor splits.
const documents = new Map();
const editors = new Map();
const openDocumentEmitter = new EventEmitter();
const closeDocumentEmitter = new EventEmitter();
const visibleEditorsEmitter = new EventEmitter();
const selectionEmitter = new EventEmitter();
const visibleRangesEmitter = new EventEmitter();
const optionsEmitter = new EventEmitter();
const columnEmitter = new EventEmitter();
const documentRequests = new Map();
const contentProviders = new Map();
let visibleEditors = [];
let requestSequence = 0;

function callWorkbench(action, args = {}) {
  const id = ++requestSequence;
  const promise = new Promise((resolve,reject) => documentRequests.set(id, {resolve,reject}));
  send({type:'documentRequest', id, action, ...args});
  return promise;
}
function resolveDocumentRequest(message) {
  const request = documentRequests.get(message.id);
  if (!request) return;
  documentRequests.delete(message.id);
  if (message.error) request.reject(new Error(message.error));
  else request.resolve(message.result);
}
function documentKey(uri) {
  if (typeof uri === 'string') return uri;
  return uri.scheme === 'file' ? uri.fsPath : uri.toString();
}
function documentUri(file) {
  return path.isAbsolute(file) ? Uri.file(file) : Uri.parse(file);
}
function getDocument(message) {
  const file = message.file || '';
  const doc = documents.get(file);
  if (doc && (message.text === undefined || doc._normalized === message.text || doc.getText() === message.text)) return doc;
  return new TextDocument(message);
}
function computeChange(oldDoc, newText) {
  const oldText = oldDoc.getText();
  if (oldText === newText) return [];
  const limit = Math.min(oldText.length, newText.length);
  let start = 0;
  while (start < limit && oldText[start] === newText[start]) start++;
  let suffix = 0;
  while (suffix < limit-start && oldText[oldText.length-1-suffix] === newText[newText.length-1-suffix]) suffix++;
  const split = (s, i) => i > 0 && i < s.length &&
    ((s.charCodeAt(i-1) >= 0xd800 && s.charCodeAt(i-1) <= 0xdbff && s.charCodeAt(i) >= 0xdc00 && s.charCodeAt(i) <= 0xdfff) ||
     (s[i-1] === '\r' && s[i] === '\n'));
  if (split(oldText,start) || split(newText,start)) --start;
  if (split(oldText,oldText.length-suffix) || split(newText,newText.length-suffix)) --suffix;
  const end = oldText.length-suffix;
  return [{range:new Range(oldDoc.positionAt(start),oldDoc.positionAt(end)), rangeOffset:start,
    rangeLength:end-start, text:newText.slice(start,newText.length-suffix)}];
}

class TextDocument {
  #text;
  #starts;
  constructor(data) {
    this._key = data.file || '';
    this.uri = documentUri(this._key);
    this.fileName = this.uri.fsPath;
    this.isUntitled = this.uri.scheme === 'untitled';
    this.isClosed = false;
    this._update(data, false);
  }
  _update(data, notify = true) {
    const eol = data.eol ?? this.eol ?? 1;
    const normalized = (data.text ?? this._normalized ?? '').replace(/\r\n|\r/g, '\n');
    const text = eol === 2 ? normalized.replace(/\n/g,'\r\n') : normalized;
    const changed = this.#text !== text;
    const changes = notify && changed ? computeChange(this,text) : [];
    this._normalized = normalized;
    this.languageId = data.language ?? this.languageId ?? 'plaintext';
    this.encoding = data.encoding ?? this.encoding ?? 'utf8';
    this.version = data.version ?? (this.version || 1);
    if (data.tracked) this._trackedVersion = this.version;
    this.eol = eol;
    this.isDirty = data.dirty ?? this.isDirty ?? false;
    if (changed) {
      this.#text = text;
      this.#starts = [0];
      let i = -1;
      while ((i = text.indexOf('\n',i+1)) !== -1) this.#starts.push(i+1);
    }
    if (changes.length) textDocumentEmitter.fire({document:this,contentChanges:changes,reason:data.reason});
  }
  get lineCount() { return this.#starts.length; }
  #end(line) { return line+1 < this.lineCount ? this.#starts[line+1]-this.eol : this.#text.length; }
  lineAt(value) {
    const line = typeof value === 'number' ? value : value.line;
    if (!Number.isInteger(line) || line < 0 || line >= this.lineCount) throw new RangeError('Invalid line number');
    const text = this.#text.slice(this.#starts[line], this.#end(line));
    const range = new Range(line,0,line,text.length);
    const first = text.search(/\S/);
    return {
      lineNumber:line, text, range,
      rangeIncludingLineBreak:line+1 < this.lineCount ? new Range(line,0,line+1,0) : range,
      firstNonWhitespaceCharacterIndex:first < 0 ? text.length : first,
      isEmptyOrWhitespace:first < 0
    };
  }
  getText(range) {
    if (!range) return this.#text;
    const valid = this.validateRange(range);
    return this.#text.slice(this.offsetAt(valid.start),this.offsetAt(valid.end));
  }
  validatePosition(value) {
    if (!Position.isPosition(value)) throw new TypeError('Invalid position');
    if (value.line < 0) return new Position(0,0);
    if (value.line >= this.lineCount) return this.positionAt(this.#text.length);
    const max = this.#end(value.line)-this.#starts[value.line];
    const character = Math.min(max, Math.max(0,value.character));
    return value instanceof Position && value.character === character ? value : new Position(value.line,character);
  }
  validateRange(value) {
    if (!Range.isRange(value)) throw new TypeError('Invalid range');
    const start = this.validatePosition(value.start);
    const end = this.validatePosition(value.end);
    return value instanceof Range && start === value.start && end === value.end ? value : new Range(start,end);
  }
  offsetAt(position) {
    const p = this.validatePosition(position);
    return this.#starts[p.line] + p.character;
  }
  positionAt(offset) {
    offset = Math.max(0,Math.min(this.#text.length,Math.floor(offset) || 0));
    let lo = 0, hi = this.lineCount;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (this.#starts[mid] <= offset) lo = mid;
      else hi = mid;
    }
    return new Position(lo,Math.min(this.#end(lo),offset)-this.#starts[lo]);
  }
  getWordRangeAtPosition(pos, regex = /[\p{L}\p{M}\p{N}_]+/gu) {
    const position = this.validatePosition(pos);
    const re = new RegExp(regex.source, regex.flags.replace(/[gy]/g,'')+'g');
    const line = this.lineAt(position).text;
    for (const match of line.matchAll(re)) {
      if (!match[0]) throw new Error('Word regular expression must not match the empty string');
      if (match.index > position.character) break;
      if (match.index + match[0].length >= position.character) {
        return new Range(position.line,match.index,position.line,match.index+match[0].length);
      }
    }
    return undefined;
  }
  async save() {
    if (this.isClosed) return false;
    return Boolean(await callWorkbench('save',{file:this._key,version:this.version}));
  }
}

function asSelection(value) {
  return new Selection(value.anchor || value.start, value.active || value.end);
}
function sameRanges(a,b) {
  return a.length === b.length && a.every((r,i) => r.isEqual(b[i]) && r.isReversed === b[i].isReversed);
}
class TextEditor {
  constructor(document, view) {
    this.document = document;
    this._view = view;
    this._selections = [];
    this.visibleRanges = [];
    this.options = {};
  }
  get selection() { return this._selections[0]; }
  set selection(value) { this.selections = [value]; }
  get selections() { return this._selections.slice(); }
  set selections(values) {
    if (!Array.isArray(values) || !values.length) throw new TypeError('Expected at least one selection');
    const selections = values.map(asSelection);
    if (sameRanges(selections,this._selections)) return;
    this._selections = selections;
    send({type:'editorSelection',view:this._view,version:this.document.version,file:this.document._key,selections});
    selectionEmitter.fire({textEditor:this,selections:this.selections,kind:3});
  }
  setDecorations(type, ranges) { setDecorations(this,type,ranges); }
  revealRange(range, how = 0) {
    send({type:'editorReveal',view:this._view,file:this.document._key,range:rangeValue(range),how});
  }
  async edit(callback, options) {
    if (this.document.isClosed || !editors.has(this._view)) return false;
    const operations = [];
    const version = this.document.version;
    const builder = createEditBuilder(operations);
    callback(builder);
    builder._finish();
    if (!operations.length) return true;
    const id = nextEditId++;
    const result = new Promise(resolve => pendingEdits.set(id,resolve));
    send({type:'editActive',id,file:this.document._key,view:this._view,version,operations,options});
    return result;
  }
  async insertSnippet(snippet, location = this.selections, options) {
    const locations = Array.isArray(location) ? location : [location];
    const ranges = locations.map(r => Position.isPosition(r) ? new Range(r,r) : Range.of(r));
    return callWorkbench('snippet',{view:this._view,file:this.document._key,version:this.document.version,
      snippet:snippet.value,ranges,options});
  }
  _update(value, initial) {
    const selections = value.selections.map(asSelection);
    const ranges = (value.ranges || []).map(Range.of);
    const prior = this.viewColumn;
    const selected = !sameRanges(this._selections,selections);
    const scrolled = !sameRanges(this.visibleRanges,ranges);
    const options = JSON.stringify(this.options) !== JSON.stringify(value.options || {});
    this.viewColumn = value.column;
    this._selections = selections;
    this.visibleRanges = ranges;
    this.options = value.options || {};
    if (initial) return;
    if (prior !== value.column) columnEmitter.fire({textEditor:this,viewColumn:value.column});
    if (selected) selectionEmitter.fire({textEditor:this,selections:this.selections,kind:value.kind});
    if (scrolled) visibleRangesEmitter.fire({textEditor:this,visibleRanges:ranges});
    if (options) optionsEmitter.fire({textEditor:this,options:this.options});
  }
}

function closeDocument(file) {
  const doc = documents.get(file);
  if (!doc) return;
  documents.delete(file);
  doc.isClosed = true;
  closeDocumentEmitter.fire(doc);
}
function updateDocument(data) {
  let doc = documents.get(data.file);
  if (doc && data.language && doc.languageId !== data.language) {
    closeDocument(data.file);
    doc = undefined;
  }
  if (!doc) {
    doc = new TextDocument(data);
    documents.set(data.file,doc);
    openDocumentEmitter.fire(doc);
  } else doc._update(data);
  return doc;
}
function updateEditors(message) {
  for (const key of message.closed || []) closeDocument(key);
  for (const data of message.documents || []) updateDocument({...data,tracked:true});
  if (!message.editors) return;
  const next = [];
  for (const value of message.editors) {
    const doc = documents.get(value.file);
    if (!doc) continue;
    let editor = editors.get(value.view);
    const initial = editor?.document !== doc;
    if (initial) {
      editor = new TextEditor(doc,value.view);
      editors.set(value.view,editor);
    }
    editor._update(value, initial);
    next.push(editor);
  }
  for (const [view,editor] of editors) if (!next.includes(editor)) editors.delete(view);
  const changed = next.length !== visibleEditors.length || next.some((item,i) => visibleEditors[i] !== item);
  visibleEditors = next;
  const active = editors.get(message.active);
  const previous = activeEditor;
  activeEditor = active;
  if (changed) visibleEditorsEmitter.fire(next.slice());
  if (previous !== active) activeEditorEmitter.fire(active);
  refreshFeatures();
}
Object.defineProperty(vscode.workspace,'textDocuments',{get:()=> [...documents.values()]});
Object.assign(vscode.workspace,{
  onDidOpenTextDocument: openDocumentEmitter.event,
  onDidCloseTextDocument: closeDocumentEmitter.event
});
Object.assign(vscode.window,{
  onDidChangeVisibleTextEditors:visibleEditorsEmitter.event,
  onDidChangeTextEditorSelection:selectionEmitter.event,
  onDidChangeTextEditorVisibleRanges:visibleRangesEmitter.event,
  onDidChangeTextEditorOptions:optionsEmitter.event,
  onDidChangeTextEditorViewColumn:columnEmitter.event
});
vscode.languages.setTextDocumentLanguage = async (doc,language) => {
  if (doc.isClosed) throw new Error('Cannot set language on a closed document');
  await callWorkbench('language',{file:doc._key,language});
  return documents.get(doc._key);
};

async function refreshVirtualDocument(uri,provider) {
  const file = documentKey(uri);
  const current = documents.get(file);
  if (!current) return;
  const value = await provider.provideTextDocumentContent(uri,new CancellationTokenSource().token);
  if (typeof value !== 'string' || value === current.getText()) return;
  const data = {file,text:value,version:current.version+1};
  updateDocument(data);
  send({type:'virtualDocument', ...data});
}

async function openDocument(target = {},options = {}) {
  if (target instanceof TextDocument) return target;
  if (typeof target === 'string') target = Uri.file(path.resolve(workspaceRoot,target));
  const uri = Uri.isUri(target) ? target : undefined;
  const file = uri && documentKey(uri);
  if (documents.has(file)) return documents.get(file);
  if (uri && uri.scheme !== 'file' && uri.scheme !== 'untitled') {
    const provider = contentProviders.get(uri.scheme) || (fileSystemProviders.has(uri.scheme) && virtualFileReader);
    if (!provider) throw new Error('No text provider for ' + uri.scheme);
    const text = await provider.provideTextDocumentContent(uri,new CancellationTokenSource().token);
    if (typeof text !== 'string') throw new Error('Cannot open ' + uri);
    return updateDocument({file,text,version:1,language:'plaintext'});
  }
  const data = await callWorkbench('open',{file,language:target.language,content:target.content,encoding:options.encoding});
  return documents.get(data.file) || updateDocument(data);
}
async function showDocument(input, column, preserveFocus) {
  const doc = await openDocument(input);
  const options = typeof column === 'number' ? {viewColumn:column,preserveFocus} : (column || {});
  const view = await callWorkbench('show',{file:doc._key,content:doc.uri.scheme==='file'?undefined:doc.getText(),
    language:doc.languageId,options});
  const editor = editors.get(view);
  if (!editor) throw new Error('The requested document is no longer visible.');
  return editor;
}
