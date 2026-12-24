// A collection belongs to one extension. Its optional display name is not an
// identifier and two extensions may contribute to the same problem list.
const diagnosticChanges = new EventEmitter();
const localDiagnostics = new Map();
const otherDiagnostics = new Map();
let nextCollection = 0;
let pendingDiagnosticUris = new Map();

function announceDiagnostics(uri) {
  if (!pendingDiagnosticUris.size) {
    queueMicrotask(() => {
      const uris = [...pendingDiagnosticUris.values()];
      pendingDiagnosticUris.clear();
      if (uris.length) diagnosticChanges.fire({uris});
    });
  }
  pendingDiagnosticUris.set(documentKey(uri),uri);
}
function fromDiagnostic(item) {
  const d = new vscode.Diagnostic(Range.of(item.range),item.message,item.severity);
  for (const field of ['source','code','tags','data']) if (item[field] !== undefined) d[field] = item[field];
  if (Array.isArray(item.relatedInformation)) {
    d.relatedInformation = item.relatedInformation.flatMap(r => {
      if (!r.location?.uri || !Range.isRange(r.location.range)) return [];
      const uri = typeof r.location.uri === 'string' ? Uri.parse(r.location.uri) : Uri.from(r.location.uri);
      return [new vscode.DiagnosticRelatedInformation(new Location(uri,Range.of(r.location.range)),r.message)];
    });
  }
  return d;
}

function receiveDiagnostics({owner,id,file,diagnostics}) {
  const key = JSON.stringify([owner,id,file]);
  if (diagnostics?.length) otherDiagnostics.set(key,{file,diagnostics:diagnostics.map(fromDiagnostic)});
  else otherDiagnostics.delete(key);
  announceDiagnostics(documentUri(file));
}

class DiagnosticCollection {
  #data = new Map();
  #id = ++nextCollection;
  #disposed = false;
  constructor(name) {
    this.name = name || 'collection' + this.#id;
    localDiagnostics.set(this.#id,this);
  }
  #check() {
    if (this.#disposed) throw new Error('Diagnostic collection is disposed');
  }
  #publish(file,items) {
    const diagnostics = items.map(d => ({
      message:String(d.message || ''),range:rangeValue(d.range),severity:d.severity ?? 0,
      source:d.source || this.name,code:d.code,tags:d.tags,relatedInformation:d.relatedInformation
    }));
    send({type:'diagnosticsSet',id:this.#id,name:this.name,file,diagnostics});
  }
  set(uri,entries) {
    this.#check();
    if (uri === undefined) { this.clear(); return; }
    if (Array.isArray(uri)) {
      const merged = new Map();
      for (const [target,list] of uri) {
        const key = documentKey(target);
        const prior = merged.get(key)?.items || [];
        merged.set(key,{target,items:list ? prior.concat(list) : []});
      }
      for (const {target,items} of merged.values()) this.set(target,items);
      return;
    }
    if (!entries?.length) { this.delete(uri); return; }
    const file = documentKey(uri);
    const items = entries.slice();
    if (items.some(d=>!Range.isRange(d.range))) throw new TypeError('A diagnostic must have a range');
    this.#data.set(file,{uri,items});
    this.#publish(file,items);
    announceDiagnostics(uri);
  }
  get(uri) { this.#check(); return this.#data.get(documentKey(uri))?.items.slice(); }
  has(uri) { this.#check(); return this.#data.has(documentKey(uri)); }
  delete(uri) {
    this.#check();
    const file = documentKey(uri);
    if (!this.#data.delete(file)) return;
    this.#publish(file,[]);
    announceDiagnostics(uri);
  }
  clear() {
    this.#check();
    if (!this.#data.size) return;
    for (const {uri} of this.#data.values()) announceDiagnostics(uri);
    this.#data.clear();
    send({type:'diagnosticsClear',id:this.#id,name:this.name});
  }
  dispose() {
    if (!this.#disposed) {
      this.clear();
      this.#disposed = true;
      localDiagnostics.delete(this.#id);
    }
  }
  *entries() {
    this.#check();
    for (const {uri,items} of this.#data.values()) yield [uri,items.slice()];
  }
  [Symbol.iterator]() { return this.entries(); }
  forEach(callback,thisArg) {
    for (const [uri,items] of this.entries()) callback.call(thisArg,uri,items,this);
  }
}
function getDiagnostics(uri) {
  const result = new Map();
  function add(key,values) {
    const list = result.get(key) || [];
    for (const d of values) list.push(d);
    result.set(key,list);
  }
  for (const collection of localDiagnostics.values()) {
    for (const [target,items] of collection) add(documentKey(target),items);
  }
  for (const {file,diagnostics} of otherDiagnostics.values()) add(file,diagnostics);
  if (uri) return result.get(documentKey(uri)) || [];
  return [...result].map(([key,values])=>[documentUri(key),values]);
}
vscode.DiagnosticRelatedInformation = class DiagnosticRelatedInformation {
  constructor(location,message) {this.location=location;this.message=message;}
};
vscode.languages.getDiagnostics = getDiagnostics;
vscode.languages.onDidChangeDiagnostics = diagnosticChanges.event;
vscode.languages.createDiagnosticCollection = name => new DiagnosticCollection(name);
