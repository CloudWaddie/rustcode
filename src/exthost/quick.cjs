// Preserve the extension's objects, callbacks and button identities in this
// process. Only presentation data and indices cross the workbench boundary.
const quickInputs = new Map();
const backButton = Object.freeze({iconPath:new vscode.ThemeIcon('arrow-left'),tooltip:'Back'});
const quickFields = ['title','step','totalSteps','enabled','busy','ignoreFocusOut','value','valueSelection',
  'placeholder','prompt','password','buttons','items','canSelectMany','matchOnDescription',
  'matchOnDetail','keepScrollPosition','activeItems','selectedItems','validationMessage'];
const quickEvents = ['DidHide','DidChangeValue','DidAccept','DidChangeActive','DidChangeSelection',
  'DidTriggerButton','DidTriggerItemButton'];

function renderButton(button) {
  return {icon:button?.iconPath?.id,tooltip:button?.tooltip,location:button?.location,
    back:button===backButton,checked:button?.toggle?.checked};
}
function renderChoice(item) {
  return typeof item === 'string' ? {label:item} : {
    label:String(item?.label ?? ''),description:item?.description,detail:item?.detail,
    icon:item?.iconPath?.id,alwaysShow:item?.alwaysShow,separator:item?.kind===-1,
    buttons:item?.buttons?.map(renderButton)
  };
}
function validationError(message) {
  return typeof message === 'string' ? !!message : !!message?.message && (message.severity ?? 3) === 3;
}

class QuickInput {
  _model = {value:'',busy:false,enabled:true,password:false,ignoreFocusOut:false,buttons:[],
    items:[],activeItems:[],selectedItems:[],canSelectMany:false,matchOnDescription:false,matchOnDetail:false};
  _listeners = {};
  _version = 0;
  _pending = new Set();
  constructor(pick) {
    this._pick = pick;
    for (const name of quickEvents) {
      const emitter = this._listeners[name] = new EventEmitter();
      this['on'+name] = emitter.event;
    }
  }
  _set(key,value) {
    if (this._disposed) return;
    if (['items','buttons','selectedItems','activeItems'].includes(key)) value = Array.from(value || []);
    if (key==='value') value = String(value ?? '');
    if (this._model[key] === value) return;
    this._model[key] = value;
    if (key==='items') {
      this._version++;
      const present = new Set(value);
      for (const field of ['activeItems','selectedItems']) {
        this._model[field] = this._model[field].filter(item => present.has(item));
        this._pending.add(field);
      }
    }
    this._pending.add(key);
    if (key==='value') this._listeners.DidChangeValue.fire(value);
    if (this._id && !this._scheduled) {
      this._scheduled = true;
      queueMicrotask(()=>{
        this._scheduled = false;
        if (this._id && this._pending.size) this._send('update',this._pending);
      });
    }
  }
  _send(action,fields) {
    const data = {};
    for (const field of fields) {
      const value = this._model[field];
      if (field === 'items') data.items = value.map(renderChoice);
      else if (field === 'buttons') data.buttons = value.map(renderButton);
      else if (field === 'selectedItems' || field === 'activeItems') {
        const positions = new Map();
        this.items.forEach((item,i)=>{if (!positions.has(item)) positions.set(item,i);});
        data[field] = value.map(item=>positions.get(item)).filter(i=>i!=null);
      } else data[field] = value ?? null;
    }
    this._pending.clear();
    send({type:'quickInput',id:this._id,action,pick:this._pick,version:this._version,data});
  }
  show() {
    if (this._disposed) throw new Error('Quick input has been disposed');
    if (this._id) return;
    this._id = nextUiRequestId++;
    quickInputs.set(this._id,this);
    this._send('show',quickFields);
  }
  hide() { this._hide(true); }
  _hide(notify) {
    if (!this._id) return;
    if (notify) send({type:'quickInput',action:'hide',id:this._id});
    quickInputs.delete(this._id);
    this._id = undefined;
    this._listeners.DidHide.fire();
  }
  dispose() {
    if (this._disposed) return;
    this._disposed = true;
    this.hide();
    for (const emitter of Object.values(this._listeners)) emitter.dispose();
  }
  _event(e) {
    if (e.action === 'hide') return this._hide(false);
    if (!this.enabled) return;
    if (e.action === 'value') {
      if (e.value !== this.value) {
        this._model.value = e.value;
        this._listeners.DidChangeValue.fire(e.value);
      }
      return;
    }
    if (e.action === 'button') {
      const button = this.buttons[e.button];
      if (button) {
        if (button.toggle) button.toggle.checked = !button.toggle.checked;
        this._listeners.DidTriggerButton.fire(button);
      }
      return;
    }
    if (e.version !== this._version) return;
    if (e.action === 'itemButton') {
      const item = this.items[e.item], button = item?.buttons?.[e.button];
      if (button) this._listeners.DidTriggerItemButton.fire({item,button});
      return;
    }
    if (e.action === 'active' || e.action === 'selection' || (this._pick && e.action === 'accept')) {
      const active = e.action === 'active';
      const key = active ? 'activeItems' : 'selectedItems';
      const items = (e.indices||[]).map(i=>this.items[i]).filter(item=>item!=null && item.kind!==-1);
      const before = this._model[key];
      if (items.length!==before.length || items.some((item,i)=>before[i]!==item)) {
        this._model[key] = items;
        this._listeners[active ? 'DidChangeActive' : 'DidChangeSelection'].fire(items);
      }
    }
    if (e.action === 'accept' && this._id && !validationError(this.validationMessage)) {
      this._listeners.DidAccept.fire();
    }
  }
}
for (const key of quickFields) Object.defineProperty(QuickInput.prototype,key,{
  get(){return this._model[key];},set(value){this._set(key,value);}
});
function receiveQuickEvent(event) { quickInputs.get(event.id)?._event(event); }

function quickResult(input,token,setup) {
  if (token?.isCancellationRequested) return Promise.resolve(undefined);
  return new Promise((resolve,reject)=>{
    let ended = false;
    const finish = (result,failed=false) => {
      if (ended) return;
      ended = true;
      cancel?.dispose();
      input.dispose();
      if (failed) reject(result);
      else resolve(result);
    };
    let cancel;
    cancel = token?.onCancellationRequested(()=>finish(undefined));
    input.onDidHide(()=>finish(undefined));
    try {
      setup(finish);
      if (!ended) input.show();
    } catch (error) { finish(error,true); }
  });
}
function configureQuickInput(q, options) {
  q.placeholder = options.placeHolder;
  q.title = options.title;
  q.prompt = options.prompt;
  q.ignoreFocusOut = !!options.ignoreFocusOut;
}
function showQuickPick(items,options={},token) {
  const q = new QuickInput(true);
  configureQuickInput(q,options);
  q.canSelectMany = !!options.canPickMany;
  q.matchOnDescription = !!options.matchOnDescription;
  q.matchOnDetail = !!options.matchOnDetail;
  return quickResult(q,token,finish=>{
    const populate = list => {
      if (q._disposed) return;
      q.items = list;
      if (q.canSelectMany) q.selectedItems = q.items.filter(item=>item?.picked && item.kind!==-1);
      q.busy = false;
    };
    if (Array.isArray(items)) populate(items);
    else {
      q.busy = true;
      Promise.resolve(items).then(populate).catch(error=>finish(error,true));
    }
    q.onDidChangeActive(items=>{ if (items.length) options.onDidSelectItem?.(items[0]); });
    q.onDidAccept(()=>{
      if (!q.busy && (q.canSelectMany || q.selectedItems.length)) {
        finish(q.canSelectMany ? q.selectedItems : q.selectedItems[0]);
      }
    });
  });
}
function showInputBox(options={},token) {
  const q = new QuickInput(false);
  configureQuickInput(q,options);
  q.password = !!options.password;
  q.value = options.value;
  q.valueSelection = options.valueSelection;
  return quickResult(q,token,finish=>{
    let generation = 0;
    let validating;
    function validate(value) {
      if (!options.validateInput) return;
      const version = ++generation;
      q.validationMessage = undefined;
      validating = Promise.resolve().then(()=>options.validateInput(value)).then(message=>{
        if (version===generation) q.validationMessage = message ?? undefined;
      }).catch(error=>{if (version===generation) finish(error,true);});
    }
    validate(q.value);
    q.onDidChangeValue(validate);
    q.onDidAccept(async ()=>{
      const version = generation;
      await validating;
      if (version===generation && !validationError(q.validationMessage)) finish(q.value);
    });
  });
}
Object.assign(vscode.window,{
  showQuickPick,showInputBox,
  createQuickPick:()=>new QuickInput(true),createInputBox:()=>new QuickInput(false)
});
Object.assign(vscode,{
  QuickPickItemKind:{Separator:-1,Default:0},
  QuickInputButtons:{Back:backButton},
  QuickInputButtonLocation:{Title:1,Inline:2,Input:3},
  InputBoxValidationSeverity:{Info:1,Warning:2,Error:3}
});
