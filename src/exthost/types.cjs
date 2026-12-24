'use strict';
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
function reportError(error) {
  send({type: 'error', message: String(error?.stack || error)});
}

class Disposable {
  #call;
  constructor(call) { this.#call = call; }
  dispose() {
    const call = this.#call;
    this.#call = undefined;
    call?.();
  }
  static from(...items) {
    return new Disposable(() => {
      let failure;
      for (const item of items) {
        try { item?.dispose?.(); } catch (error) { failure ??= error; }
      }
      if (failure) throw failure;
    });
  }
}
function makeDisposable(call) { return new Disposable(call); }

class EventEmitter {
  #listeners = new Set();
  event = (callback, thisArg, disposables) => {
    const entry = {callback, thisArg};
    this.#listeners?.add(entry);
    const subscription = makeDisposable(() => this.#listeners?.delete(entry));
    disposables?.push(subscription);
    return subscription;
  };
  fire(value) {
    if (!this.#listeners) return;
    for (const entry of [...this.#listeners]) {
      if (!this.#listeners?.has(entry)) continue;
      try { entry.callback.call(entry.thisArg, value); } catch (error) { reportError(error); }
    }
  }
  dispose() { this.#listeners = undefined; }
}

class CancellationError extends Error {
  constructor() { super('Canceled'); this.name = 'Canceled'; }
}
class CancellationTokenSource {
  #emitter = new EventEmitter();
  #subscription;
  #cancelled = false;
  constructor(parent) {
    const source = this;
    this.token = {
      get isCancellationRequested() { return source.#cancelled; },
      onCancellationRequested(callback, thisArg, disposables) {
        if (!source.#cancelled) return source.#emitter.event(callback, thisArg, disposables);
        const timer = setTimeout(() => callback.call(thisArg), 0);
        const sub = makeDisposable(() => clearTimeout(timer));
        disposables?.push(sub);
        return sub;
      }
    };
    if (parent?.isCancellationRequested) this.cancel();
    else this.#subscription = parent?.onCancellationRequested(() => this.cancel());
  }
  cancel() {
    if (this.#cancelled) return;
    this.#cancelled = true;
    this.#emitter.fire();
    this.#emitter.dispose();
  }
  dispose(cancel = false) {
    if (cancel) this.cancel();
    this.#subscription?.dispose();
    this.#emitter.dispose();
  }
}

function decoded(value = '') {
  return value.replace(/(?:%[\da-f]{2})+/gi, part => {
    try { return decodeURIComponent(part); } catch { return part; }
  });
}
function encoded(value, minimal = false) {
  if (minimal) return value.replace(/[?#]/g, c => encodeURIComponent(c));
  return encodeURIComponent(value).replace(/[!'()*]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase());
}

class Uri {
  constructor(scheme, authority, pathname, query = '', fragment = '') {
    this.scheme = scheme;
    this.authority = authority;
    this.path = pathname;
    this.query = query;
    this.fragment = fragment;
    if (!/^[a-zA-Z][\w+.-]*$/.test(scheme)) throw new Error('Invalid URI scheme');
    if (authority && pathname && !pathname.startsWith('/')) throw new Error('An absolute path is required with an authority');
    if (!authority && pathname.startsWith('//')) throw new Error('A URI path cannot start with two slashes');
  }
  static file(value) {
    let name = String(value);
    if (process.platform === 'win32') name = name.replace(/\\/g, '/');
    let authority = '';
    if (name.startsWith('//')) {
      const slash = name.indexOf('/', 2);
      authority = name.slice(2, slash < 0 ? undefined : slash);
      name = slash < 0 ? '/' : name.slice(slash);
    }
    return new Uri('file', authority, name.startsWith('/') ? name : '/' + name);
  }
  static parse(value, strict = false) {
    const m = /^(?:([^:/?#]+):)?(?:\/\/([^/?#]*))?([^?#]*)(?:\?([^#]*))?(?:#([\s\S]*))?$/.exec(value);
    if (!m || (!m[1] && strict)) throw new Error('A URI scheme is required');
    return Uri.from({scheme:m[1] || 'file', authority:decoded(m[2]), path:decoded(m[3]), query:decoded(m[4]), fragment:decoded(m[5])});
  }
  static from(parts) {
    let {scheme, authority = '', path: part = '', query = '', fragment = ''} = parts;
    if (['file','http','https'].includes(scheme) && !part.startsWith('/')) part = '/' + part;
    return new Uri(scheme, authority, part, query, fragment);
  }
  static isUri(value) {
    return value instanceof Uri || (!!value && typeof value.scheme === 'string' &&
      typeof value.path === 'string' && typeof value.with === 'function' && typeof value.fsPath === 'string');
  }
  static joinPath(base, ...segments) {
    if (!base?.path) throw new Error('Cannot join an empty URI path');
    return base.with({path:path.posix.join(base.path, ...segments)});
  }
  get fsPath() {
    let result = this.path;
    if (this.authority && this.scheme === 'file') result = '//' + this.authority + result;
    else if (/^\/[a-zA-Z]:/.test(result)) result = result[1].toLowerCase() + result.slice(2);
    return process.platform === 'win32' ? result.replace(/\//g, '\\') : result;
  }
  with(change) {
    if (!change) return this;
    const parts = {};
    for (const field of ['scheme','authority','path','query','fragment']) {
      parts[field] = change[field] === undefined ? this[field] : (change[field] ?? '');
    }
    return Uri.from(parts);
  }
  toString(skipEncoding = false) {
    const base = this.authority || this.scheme === 'file' ? '//' + this.authority : '';
    const name = this.path.split('/').map(p => encoded(p, skipEncoding)).join('/');
    const query = this.query ? '?' + encoded(this.query, skipEncoding) : '';
    const fragment = this.fragment ? '#' + (skipEncoding ? this.fragment : encoded(this.fragment)) : '';
    return this.scheme + ':' + base + name + query + fragment;
  }
  toJSON() {
    return {$mid:1, scheme:this.scheme, authority:this.authority, path:this.path,
      query:this.query, fragment:this.fragment, fsPath:this.fsPath};
  }
}

class Position {
  constructor(line, character) {
    if (!Number.isInteger(line) || !Number.isInteger(character) || line < 0 || character < 0) throw new RangeError('Invalid position');
    this.line = line;
    this.character = character;
  }
  static isPosition(p) { return !!p && Number.isInteger(p.line) && Number.isInteger(p.character); }
  static of(p) { return p instanceof Position ? p : new Position(p.line, p.character); }
  compareTo(p) { return this.line - p.line || this.character - p.character; }
  isBefore(p) { return this.compareTo(p) < 0; }
  isBeforeOrEqual(p) { return this.compareTo(p) <= 0; }
  isAfter(p) { return this.compareTo(p) > 0; }
  isAfterOrEqual(p) { return this.compareTo(p) >= 0; }
  isEqual(p) { return !!p && this.line === p.line && this.character === p.character; }
  translate(lineDelta = 0, characterDelta = 0) {
    if (typeof lineDelta === 'object') ({lineDelta = 0, characterDelta = 0} = lineDelta);
    return this.with(this.line + lineDelta, this.character + characterDelta);
  }
  with(line = this.line, character = this.character) {
    if (typeof line === 'object') ({line = this.line, character = this.character} = line);
    return line === this.line && character === this.character ? this : new Position(line, character);
  }
  toJSON() { return {line:this.line, character:this.character}; }
}

class Range {
  constructor(a, b, c, d) {
    const start = Position.isPosition(a) ? Position.of(a) : new Position(a,b);
    const end = Position.isPosition(b) ? Position.of(b) : new Position(c,d);
    [this.start,this.end] = start.isAfter(end) ? [end,start] : [start,end];
  }
  static isRange(r) { return Position.isPosition(r?.start) && Position.isPosition(r?.end); }
  static of(r) { return r instanceof Range ? r : new Range(r.start,r.end); }
  get isEmpty() { return this.start.isEqual(this.end); }
  get isSingleLine() { return this.start.line === this.end.line; }
  contains(p) {
    if (Range.isRange(p)) return this.contains(p.start) && this.contains(p.end);
    return Position.isPosition(p) && this.start.isBeforeOrEqual(p) && this.end.isAfterOrEqual(p);
  }
  isEqual(r) { return !!r && this.start.isEqual(r.start) && this.end.isEqual(r.end); }
  intersection(r) {
    const left = this.start.isAfter(r.start) ? this.start : r.start;
    const right = this.end.isBefore(r.end) ? this.end : r.end;
    return Position.of(left).isAfter(right) ? undefined : new Range(left,right);
  }
  union(r) {
    return new Range(this.start.isBefore(r.start) ? this.start : r.start, this.end.isAfter(r.end) ? this.end : r.end);
  }
  with(start = this.start, end = this.end) {
    if (!Position.isPosition(start)) ({start=this.start,end=this.end} = start);
    return this.start.isEqual(start) && this.end.isEqual(end) ? this : new Range(start,end);
  }
  toJSON() { return {start:this.start,end:this.end}; }
}

class Selection extends Range {
  constructor(a,b,c,d) {
    super(a,b,c,d);
    this.anchor = Position.isPosition(a) ? Position.of(a) : new Position(a,b);
    this.active = Position.isPosition(b) ? Position.of(b) : new Position(c,d);
  }
  get isReversed() { return this.active.isBefore(this.anchor); }
  toJSON() { return {...super.toJSON(),anchor:this.anchor,active:this.active}; }
}

class TextEdit {
  constructor(range, newText) { this.range = range; this.newText = newText; }
  static insert(pos, text) { return new TextEdit(new Range(pos,pos),text); }
  static delete(range) { return new TextEdit(range,''); }
  static replace(range, text) { return new TextEdit(range,text); }
  static setEndOfLine(eol) { const edit = new TextEdit(new Range(0,0,0,0),''); edit.newEol = eol; return edit; }
}
class Location {
  constructor(uri, range) { this.uri = uri; this.range = Position.isPosition(range) ? new Range(range,range) : range; }
}
class MarkdownString {
  constructor(value = '', supportThemeIcons = false) {
    this.value = value;
    this.supportThemeIcons = supportThemeIcons;
    this.isTrusted = false;
    this.supportHtml = false;
  }
  appendMarkdown(value) { this.value += value; return this; }
  appendText(value) {
    this.value += String(value).replace(/[\\\x60*_{}[\]()#+\-.!>]/g, '\\$&').replace(/\n/g, '\n\n');
    return this;
  }
  appendCodeblock(value, language = '') {
    const fence = '\x60'.repeat(Math.max(3,...(value.match(/\x60+/g)||[]).map(v => v.length+1)));
    this.value += '\n' + fence + language + '\n' + value + '\n' + fence + '\n';
    return this;
  }
}
class SnippetString {
  #next = 1;
  constructor(value = '') { this.value = value; }
  appendText(text) {
    this.value += text.replace(/[\\$}]/g, '\\$&');
    return this;
  }
  appendTabstop(number = this.#next++) { this.value += '$' + number; return this; }
  #nested(value, variable = false) {
    if (typeof value === 'function') {
      const inner = new SnippetString();
      inner.#next = this.#next;
      value(inner);
      this.#next = inner.#next;
      return inner.value;
    }
    return value.replace(variable ? /[$}]/g : /[\\$}]/g, '\\$&');
  }
  appendPlaceholder(value, number = this.#next++) {
    this.value += '$' + '{' + number + ':' + this.#nested(value) + '}';
    return this;
  }
  appendChoice(values, number = this.#next++) {
    this.value += '$' + '{' + number + '|' + values.map(value=>value.replace(/[,\\|]/g,'\\$&')).join(',') + '|}';
    return this;
  }
  appendVariable(name, value) {
    this.value += '$' + '{' + name + (value === undefined ? '' : ':' + this.#nested(value,true)) + '}';
    return this;
  }
}
class CompletionList {
  constructor(items = [],isIncomplete = false) { this.items = items; this.isIncomplete = isIncomplete; }
}
class DocumentSymbol {
  constructor(name,detail,kind,range,selectionRange) {
    Object.assign(this,{name,detail,kind,range,selectionRange,children:[]});
  }
}
class SymbolInformation {
  constructor(name,kind,rangeOrContainer,uriOrLocation,container) {
    this.name = name;
    this.kind = kind;
    this.location = uriOrLocation instanceof Location ? uriOrLocation : new Location(uriOrLocation,rangeOrContainer);
    this.containerName = typeof rangeOrContainer === 'string' ? rangeOrContainer : container || '';
  }
}
class CodeActionKind {
  constructor(value) { this.value = value; }
  append(part) { return new CodeActionKind(this.value ? this.value+'.'+part : part); }
  contains(other) { return !this.value || this.value === other.value || other.value.startsWith(this.value+'.'); }
  intersects(other) { return this.contains(other) || other.contains(this); }
}
for (const [key,value] of Object.entries({Empty:'',QuickFix:'quickfix',Refactor:'refactor',RefactorExtract:'refactor.extract',
  RefactorInline:'refactor.inline',RefactorMove:'refactor.move',RefactorRewrite:'refactor.rewrite',Source:'source',
  SourceOrganizeImports:'source.organizeImports',SourceFixAll:'source.fixAll',Notebook:'notebook'})) {
  CodeActionKind[key] = new CodeActionKind(value);
}
class CodeAction {
  constructor(title,kind) { this.title = title; this.kind = kind; }
}
