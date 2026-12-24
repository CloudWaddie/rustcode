// A button index is meaningful only within the originating extension and
// request. Keep the real actions, command arguments and cancel tokens here.
function showMessage(level,message,items) {
  const options = items[0] && typeof items[0]==='object' && !('title' in items[0]) ? items.shift() : {};
  const titles = items.map(item=>typeof item==='string' ? item : String(item?.title || ''));
  const close = items.findIndex(item=>item?.isCloseAffordance);
  const id = nextUiRequestId++;
  return new Promise(resolve=>{
    pendingUiRequests.set(id, index=>{
      if (index == null || index < 0) resolve(options.modal ? items[close] : undefined);
      else resolve(items[index]);
    });
    send({type:'message',id,level,message:String(message),items:titles,
      modal:!!options.modal,detail:options.detail,close});
  });
}

const activeProgress = new Map();
async function withProgress(options,task) {
  const id = nextUiRequestId++;
  const source = new CancellationTokenSource();
  if (options?.cancellable) activeProgress.set(id,source);
  let done = false;
  const progress = {report(value) {
    if (!done) send({type:'progressReport',id,message:value?.message,increment:value?.increment});
  }};
  send({type:'progressStart',id,title:options?.title || '',location:options?.location ?? 15,
    cancellable:!!options?.cancellable});
  try {
    return await task(progress,source.token);
  } finally {
    done = true;
    activeProgress.delete(id);
    source.dispose();
    send({type:'progressEnd',id});
  }
}

const visibleStatus = new Map();
class ExtensionStatusBarItem {
  _handle = nextStatusBarItemId++;
  _data = {text:''};
  constructor(idOrAlignment,alignmentOrPriority,priority) {
    const named = typeof idOrAlignment === 'string';
    this.id = named ? idOrAlignment : currentExtension;
    this.alignment = (named ? alignmentOrPriority : idOrAlignment) ?? 1;
    this.priority = named ? priority : alignmentOrPriority;
  }
  _update() {
    if (this._scheduled || !this._visible) return;
    this._scheduled = true;
    queueMicrotask(()=>{
      this._scheduled = false;
      if (!this._visible) return;
      send({type:'statusBarItem',id:this._handle,text:String(this.text ?? ''),name:this.name,
        tooltip:this.tooltip?.value ?? this.tooltip ?? '',visible:true,clickable:!!this.command,
        right:this.alignment===2,priority:this.priority,color:this.color?.id ?? this.color,
        background:this.backgroundColor?.id});
    });
  }
  show() {
    if (this._disposed) return;
    this._visible = true;
    visibleStatus.set(this._handle,this);
    this._update();
  }
  hide() {
    if (!this._visible) return;
    this._visible = false;
    visibleStatus.delete(this._handle);
    send({type:'statusBarItemDisposed',id:this._handle});
  }
  dispose() { this.hide(); this._disposed=true; }
}
for (const field of ['name','text','tooltip','color','backgroundColor','command','accessibilityInformation']) {
  Object.defineProperty(ExtensionStatusBarItem.prototype,field,{
    get(){return this._data[field];},set(value){this._data[field]=value;this._update();}
  });
}
function statusClick(id) {
  const command = visibleStatus.get(id)?.command;
  if (!command) return;
  const {command:name,arguments:args} = typeof command==='string' ? {command} : command;
  Promise.resolve(vscode.commands.executeCommand(name,...(args || []))).catch(reportError);
}

const statusMessages = [];
let statusLabel;
function setStatusBarMessage(text,until) {
  const entry = {text};
  statusMessages.push(entry);
  statusLabel ??= new ExtensionStatusBarItem('statusMessage',1,-Number.MAX_SAFE_INTEGER);
  statusLabel.text = text;
  statusLabel.show();
  let timer;
  const disposable = makeDisposable(()=>{
    clearTimeout(timer);
    const i = statusMessages.indexOf(entry);
    if (i>=0) statusMessages.splice(i,1);
    if (statusMessages.length) statusLabel.text = statusMessages.at(-1).text;
    else statusLabel.hide();
  });
  if (typeof until==='number') timer = setTimeout(()=>disposable.dispose(),until);
  else if (until) Promise.resolve(until).then(()=>disposable.dispose(),()=>disposable.dispose());
  return disposable;
}
Object.assign(vscode.window,{
  createStatusBarItem:(...args)=>new ExtensionStatusBarItem(...args),
  withProgress,setStatusBarMessage,
  withScmProgress:task=>withProgress({location:1},progress=>task({report:()=>progress.report({})}))
});
