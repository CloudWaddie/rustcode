// Each extension has its own copy of the API objects. Commands refer to a
// native session id, even if two terminals have the same label or lose focus.
const terminalById = new Map();
const creatingTerminals = new Map();
let nextTerminalRequest = 1;
let activeTerminal;
const openedTerminal = new EventEmitter();
const closedTerminal = new EventEmitter();
const changedTerminal = new EventEmitter();
const changedTerminalState = new EventEmitter();
const changedTerminalDimensions = new EventEmitter();
const terminalExit = {Unknown:0, Shutdown:1, Process:2, User:3, Extension:4};

class ExtensionTerminal {
  _queue = [];
  _events = [];
  _interacted = false;
  _processId = new Promise(resolve => this._resolve = resolve);

  constructor(options) {
    this._options = Object.freeze({...options});
    this._name = options.name || path.basename(options.shellPath || '') || 'Terminal';
    this._pty = options.pty;
  }
  get name() { return this._name; }
  get state() { return {isInteractedWith:this._interacted, shell:this._shell}; }
  get processId() { return this._processId; }
  get exitStatus() { return this._exit; }
  get creationOptions() { return this._options; }
  get dimensions() { return this._size; }

  _afterOpen(callback) {
    if (this._exit) return;
    if (this._id == null) this._queue.push(callback);
    else callback(this._id);
  }
  _request(action, data) {
    if (this._disposed) throw new Error('Terminal has been disposed');
    this._afterOpen(id => send({type:'terminalRequest', action, id, ...data}));
  }
  sendText(text, shouldExecute = true) {
    this._request('text', {text:String(text), execute:!!shouldExecute});
  }
  show(preserveFocus = false) { this._request('show', {preserveFocus:!!preserveFocus}); }
  hide() { this._request('hide'); }
  dispose() {
    if (!this._disposed) this._request('dispose');
    this._disposed = true;
  }
  _open(data) {
    this._id = data.id;
    terminalById.set(this._id, this);
    this._update(data, true);
    openedTerminal.fire(this);
    if (this._pty) this._attach(this._pty);
    for (const callback of this._queue.splice(0)) callback(this._id);
  }
  _attach(pty) {
    if (!this._disposed) {
      this._pty=pty;
      const listen = (event, receive) => {
        if (event) this._events.push(event.call(pty, value => {
          if (!this._disposed) receive(value);
        }));
      };
      try {
        listen(pty.onDidWrite, text => this._request('write', {text:String(text)}));
        listen(pty.onDidChangeName, name => this._request('rename', {name:String(name)}));
        listen(pty.onDidClose, code => {
          this._request('exit', {code});
          this._disposed = true;
          this._pty = undefined;
          for (const event of this._events.splice(0)) event?.dispose?.();
        });
        pty.open(this._size);
      } catch (error) { reportError(error); this.dispose(); }
    }
  }
  _update(data, first = false) {
    this._name = data.name;
    if (data.ready) {
      this._resolve?.(data.pid ?? undefined);
      this._resolve = undefined;
    }
    if (this._interacted !== !!data.interacted || this._shell !== data.shell) {
      this._interacted = !!data.interacted;
      this._shell = data.shell;
      if (!first) changedTerminalState.fire(this);
    }
    const {columns,rows} = data;
    if (columns && rows && (this._size?.columns !== columns || this._size?.rows !== rows)) {
      this._size = Object.freeze({columns,rows});
      if (!first && !this._disposed) {
        try { this._pty?.setDimensions?.(this._size); } catch (error) { reportError(error); }
        changedTerminalDimensions.fire({terminal:this,dimensions:this._size});
      }
    }
  }
  _close(reason, code) {
    if (this._exit) return;
    this._disposed = true;
    this._exit = {reason, code:code ?? undefined};
    this._resolve?.(undefined);
    this._queue.length = 0;
    for (const event of this._events.splice(0)) event?.dispose?.();
    if (reason !== terminalExit.Process) {
      try { this._pty?.close(); } catch (error) { reportError(error); }
    }
    if (terminalById.delete(this._id)) closedTerminal.fire(this);
  }
}

function newExtensionTerminal(nameOrOptions, shellPath, shellArgs) {
  const options = nameOrOptions && typeof nameOrOptions === 'object'
    ? {...nameOrOptions} : {name:nameOrOptions,shellPath,shellArgs};
  if (options.cwd instanceof Uri && options.cwd.scheme !== 'file') throw new Error('Local terminals require a file URI');
  const terminal = new ExtensionTerminal(options);
  const request = nextTerminalRequest++;
  creatingTerminals.set(request,terminal);
  const create = parent => send({
    type:'terminalRequest',action:'create',request,parent,name:options.name,
    cwd:options.cwd instanceof Uri ? options.cwd.fsPath : options.cwd,
    shell:options.shellPath,args:options.shellArgs,env:options.env,
    strictEnv:!!options.strictEnv,virtual:!!options.pty,message:options.message,
    split:!!options.location?.splitActiveTerminal
  });
  const parent = options.location?.parentTerminal;
  if (parent instanceof ExtensionTerminal && !parent.exitStatus) parent._afterOpen(create);
  else create();
  return terminal;
}

function receiveTerminal(event) {
  if (event.type === 'terminalCreated') {
    const terminal = creatingTerminals.get(event.request);
    creatingTerminals.delete(event.request);
    if (event.data) terminal?._open(event.data);
    else terminal?._close(terminalExit.Unknown);
  } else if (event.type === 'terminalClosed') {
    terminalById.get(event.id)?._close(event.reason,event.code);
  } else if (event.type === 'terminalInput') {
    const terminal = terminalById.get(event.id);
    if (terminal && !terminal._disposed) {
      try { terminal._pty?.handleInput?.(event.text); } catch (error) { reportError(error); }
    }
  } else if (event.type === 'terminalState') {
    const live = new Set();
    for (const data of event.sessions) {
      live.add(data.id);
      const existing = terminalById.get(data.id);
      if (existing) existing._update(data);
      else new ExtensionTerminal({name:data.name})._open(data);
    }
    for (const [id,terminal] of terminalById) {
      if (!live.has(id)) terminal._close(terminalExit.Unknown);
    }
    const active = terminalById.get(event.active);
    if (active !== activeTerminal) {
      activeTerminal = active;
      changedTerminal.fire(active);
    }
  }
}
Object.defineProperties(vscode.window, {
  activeTerminal:{get:() => activeTerminal},
  terminals:{get:() => [...terminalById.values()]}
});
Object.assign(vscode.window, {
  createTerminal:newExtensionTerminal,
  onDidOpenTerminal:openedTerminal.event,
  onDidCloseTerminal:closedTerminal.event,
  onDidChangeActiveTerminal:changedTerminal.event,
  onDidChangeTerminalState:changedTerminalState.event,
  onDidChangeTerminalDimensions:changedTerminalDimensions.event
});
vscode.TerminalLocation = {Panel:1,Editor:2};
vscode.TerminalExitReason = terminalExit;
