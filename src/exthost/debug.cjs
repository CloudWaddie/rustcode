// Debugger registrations live in the extension process. The application owns
// launch selection, trust checks, breakpoints and the active DAP connection.
class DebugAdapterExecutable {
  constructor(command,args=[],options) {
    if (!command || typeof command!=='string') throw new TypeError('A debug adapter command is required');
    Object.assign(this,{command,args,options});
  }
}
class DebugAdapterServer {
  constructor(port,host) { Object.assign(this,{port,host}); }
}
class DebugAdapterNamedPipeServer {
  constructor(path) { this.path=path; }
}
class DebugAdapterInlineImplementation {
  constructor(implementation) { this.implementation=implementation; }
}
class DebugThread {
  constructor(session,threadId) {Object.assign(this,{session,threadId});}
}
class DebugStackFrame {
  constructor(session,threadId,frameId) {Object.assign(this,{session,threadId,frameId});}
}
let debugSequence=0;
const debugProviders=new Map(),debugPreparations=new Map(),debugRequests=new Map();
const debugSessions=new Map(),debugImplementations=new Map(),debugTrackers=new Map();
let currentDebugSession,currentDebugFrame;
const debugStarted=new EventEmitter(),debugStopped=new EventEmitter(),debugActive=new EventEmitter();
const debugRenamed=new EventEmitter(),debugStack=new EventEmitter(),debugCustom=new EventEmitter();
const debugBreakpoints=new Map(),debugPointsChanged=new EventEmitter();
const pendingPointChanges=new Map();
function sendPointChanges(action,bps,changes) {
  const id=++debugSequence;
  for (const bp of bps) pendingPointChanges.set(bp.id,id);
  send({type:'debugRequest',id,action,...changes});
}

class Breakpoint {
  constructor(enabled=true,condition,hitCondition,logMessage,mode) {
    Object.assign(this,{enabled,condition,hitCondition,logMessage,mode});
    this.id=require('crypto').randomUUID();
  }
}
class SourceBreakpoint extends Breakpoint {
  constructor(location,...args) {super(...args);this.location=location;}
}
class FunctionBreakpoint extends Breakpoint {
  constructor(functionName,...args) {super(...args);this.functionName=functionName;}
}
function encodeBreakpoint(bp) {
  const {id,enabled,condition,hitCondition,logMessage,mode}=bp;
  const item={id,enabled,condition,hitCondition,logMessage,mode};
  if (bp instanceof SourceBreakpoint && bp.location.uri.scheme==='file') {
    const {uri,range}=bp.location;
    return {...item,path:uri.fsPath,line:range.start.line+1,column:range.start.character+1};
  }
  if (bp instanceof FunctionBreakpoint) return {...item,name:bp.functionName};
}
function readBreakpoint(item) {
  const args=[item.enabled,item.condition,item.hitCondition,item.logMessage,item.mode].map(x=>x??undefined);
  const bp=item.path ? new SourceBreakpoint(new Location(Uri.file(item.path),new Position(item.line-1,(item.column||1)-1)),...args)
                     : new FunctionBreakpoint(item.name,...args);
  bp.id=item.id;
  return bp;
}
function fireBreakpoints(added=[],removed=[],changed=[]) {
  if (added.length+removed.length+changed.length) debugPointsChanged.fire({added,removed,changed});
}
function syncBreakpoints(items) {
  const live=new Set(),added=[],removed=[],changed=[];
  for (const item of items || []) {
    if (pendingPointChanges.has(item.id)) continue;
    live.add(item.id);
    const old=debugBreakpoints.get(item.id);
    const bp=readBreakpoint(item);
    if (!old) {added.push(bp);debugBreakpoints.set(bp.id,bp);}
    else if (JSON.stringify(encodeBreakpoint(bp))!==JSON.stringify(encodeBreakpoint(old))) {
      Object.assign(old,bp);
      changed.push(old);
    }
  }
  for (const [id,bp] of debugBreakpoints) {
    if (!live.has(id) && !pendingPointChanges.has(id)) {removed.push(bp);debugBreakpoints.delete(id);}
  }
  fireBreakpoints(added,removed,changed);
}

function debugRequest(action,data={}) {
  return new Promise((resolve,reject)=>{
    const id=++debugSequence;
    const message={type:'debugRequest',id,action,...data};
    JSON.stringify(message);
    debugRequests.set(id,{resolve,reject});
    send(message);
  });
}
function debugFolder(file) {
  return vscode.workspace.workspaceFolders?.find(folder=>folder.uri.fsPath===file);
}
function getDebugSession(info) {
  let session=debugSessions.get(info.id);
  if (!session) {
    let name=info.name;
    session={
      id:info.id,type:info.kind,configuration:info.configuration,
      workspaceFolder:debugFolder(info.folder),
      parentSession:debugSessions.get(info.parent),
      get name(){return name;},
      set name(value){
        if (typeof value==='string' && value!==name) {
          name=value;
          send({type:'debugRequest',action:'rename',session:info.id,name});
        }
      },
      customRequest(command,args){return debugRequest('custom',{session:info.id,command,args});},
      getDebugProtocolBreakpoint(bp){return debugRequest('breakpoint',{session:info.id,point:bp.id});},
      _update(value){name=value;}
    };
    debugSessions.set(info.id,session);
  }
  return session;
}
function registerDebugProvider(role,kind,provider,trigger=1) {
  if (typeof kind!=='string' || !kind || !provider) throw new TypeError('A debugger type and provider are required');
  if (role==='descriptor' && [...debugProviders.values()].some(e=>e.role===role&&e.kind===kind)) {
    throw new Error('A debug adapter descriptor factory is already registered for '+kind);
  }
  const id=++debugSequence;
  debugProviders.set(id,{role,kind,provider,trigger});
  const event={type:'debugProvider',id,kind,role,trigger};
  send({...event,register:true});
  return makeDisposable(()=>{debugProviders.delete(id);send({...event,register:false});});
}
function debugConsoleWrite(value) {send({type:'debugRequest',action:'write',text:String(value)});}
Object.assign(vscode,{Breakpoint,SourceBreakpoint,FunctionBreakpoint,DebugThread,DebugStackFrame,
  DebugAdapterExecutable,DebugAdapterServer,DebugAdapterNamedPipeServer,DebugAdapterInlineImplementation,
  DebugConfigurationProviderTriggerKind:{Initial:1,Dynamic:2}});
vscode.debug={
  get activeDebugSession(){return currentDebugSession;},
  get activeStackItem(){return currentDebugFrame;},
  activeDebugConsole:{append:debugConsoleWrite,appendLine(value){debugConsoleWrite(value+'\n');}},
  get breakpoints(){return [...debugBreakpoints.values()];},
  onDidChangeBreakpoints:debugPointsChanged.event,
  onDidStartDebugSession:debugStarted.event,
  onDidTerminateDebugSession:debugStopped.event,
  onDidChangeActiveDebugSession:debugActive.event,
  onDidChangeActiveStackItem:debugStack.event,
  onDidChangeDebugSessionName:debugRenamed.event,
  onDidReceiveDebugSessionCustomEvent:debugCustom.event,
  registerDebugConfigurationProvider(kind,provider,trigger){return registerDebugProvider('config',kind,provider,trigger);},
  registerDebugAdapterDescriptorFactory(kind,provider){return registerDebugProvider('descriptor',kind,provider);},
  registerDebugAdapterTrackerFactory(kind,provider){return registerDebugProvider('tracker',kind,provider);},
  startDebugging(folder,configuration,options){
    if (options?.id) options={parentSession:options};
    return debugRequest('start',{folder:folder?.uri.fsPath,configuration,parent:options?.parentSession?.id,noDebug:options?.noDebug});
  },
  stopDebugging(session){return debugRequest('stop',{session:session?.id});},
  addBreakpoints(bps) {
    const added=[],items=[];
    for (const bp of bps) {
      const item=encodeBreakpoint(bp);
      if (item && !debugBreakpoints.has(bp.id)) {
        debugBreakpoints.set(bp.id,bp);
        added.push(bp);
        items.push(item);
      }
    }
    if (items.length) sendPointChanges('add',added,{items});
    fireBreakpoints(added);
  },
  removeBreakpoints(bps) {
    const removed=bps.filter(bp=>debugBreakpoints.delete(bp.id));
    if (removed.length) sendPointChanges('remove',removed,{ids:removed.map(bp=>bp.id)});
    fireBreakpoints([],removed);
  },
  asDebugSourceUri(source,session=currentDebugSession) {
    if (source.sourceReference>0) {
      const query=(session ? 'session='+encodeURIComponent(session.id)+'&':'')+'ref='+source.sourceReference;
      return new Uri('debug','',source.path||source.name||'unknown',query);
    }
    if (source.path) return Uri.file(source.path);
    throw new Error('A source path or source reference is required');
  }
};
function callTrackers(id,method,...args) {
  for (const tracker of debugTrackers.get(id) || []) {
    try {tracker[method]?.(...args);} catch (error) {reportError(error);}
  }
}
function attachDebugAdapter(id,descriptor) {
  if (descriptor instanceof DebugAdapterExecutable) {
    return {kind:'executable',command:descriptor.command,args:descriptor.args,options:descriptor.options};
  }
  if (descriptor instanceof DebugAdapterServer) return {kind:'server',host:descriptor.host,port:descriptor.port};
  if (descriptor instanceof DebugAdapterNamedPipeServer) return {kind:'pipe',path:descriptor.path};
  const adapter=descriptor.implementation;
  if (!adapter?.onDidSendMessage || typeof adapter.handleMessage!=='function') throw new TypeError('Invalid debug adapter descriptor');
  const subscription=adapter.onDidSendMessage(message=>{
    if (debugImplementations.get(id)?.adapter!==adapter) return;
    callTrackers(id,'onDidSendMessage',message);
    send({type:'debugAdapter',session:id,message});
  });
  debugImplementations.set(id,{adapter,subscription});
  return {kind:'inline'};
}
async function prepareDebug(message) {
  const {id,phase,kind}=message;
  const result={type:'debugPrepared',id};
  const token=new CancellationTokenSource();
  debugPreparations.set(id,token);
  try {
    if (message.waitForActivation) await activation;
    if (token.token.isCancellationRequested) return;
    const folder=debugFolder(message.folder);
    const selected=role=>[...debugProviders.values()].filter(e=>e.role===role && (e.kind===kind||e.kind==='*'));
    if (phase==='resolve'||phase==='substitute') {
      let config=message.configuration;
      const method=phase==='resolve'?'resolveDebugConfiguration':'resolveDebugConfigurationWithSubstitutedVariables';
      for (const {provider} of selected('config')) {
        if (typeof provider[method]!=='function') continue;
        config=await provider[method](folder,config,token.token);
        if (!config || token.token.isCancellationRequested) {result.cancelled=true;break;}
        if (typeof config!=='object') throw new TypeError('A launch configuration is required');
      }
      result.configuration=config;
    } else if (phase==='initial') {
      const configs=[];
      for (const {provider,trigger,kind:type} of selected('config')) {
        if (trigger!==message.trigger || !provider.provideDebugConfigurations) continue;
        const entries=await provider.provideDebugConfigurations(folder,token.token);
        for (const entry of entries || []) configs.push({type,...entry});
      }
      result.configurations=configs;
    } else if (phase==='descriptor') {
      const factory=selected('descriptor')[0]?.provider;
      if (factory) {
        const session=getDebugSession(message.session),exe=message.executable;
        const descriptor=await factory.createDebugAdapterDescriptor(session,
          exe ? new DebugAdapterExecutable(exe.command,exe.args,exe.options) : undefined);
        if (token.token.isCancellationRequested) descriptor?.implementation?.dispose?.();
        else if (descriptor) result.descriptor=attachDebugAdapter(session.id,descriptor);
      }
    } else if (phase==='track') {
      const trackers=[],session=getDebugSession(message.session);
      for (const {provider} of selected('tracker')) {
        try {
          const tracker=await provider.createDebugAdapterTracker(session);
          if (tracker) trackers.push(tracker);
        } catch(error){reportError(error);}
      }
      if (trackers.length && !token.token.isCancellationRequested) {
        debugTrackers.set(session.id,trackers);
        callTrackers(session.id,'onWillStartSession');
        result.tracking=true;
      }
    }
    JSON.stringify(result);
  } catch (error) {
    result.error=String(error?.message || error);
  } finally {
    debugPreparations.delete(id);
    if (!token.token.isCancellationRequested) {
      send(result.error ? {type:'debugPrepared',id,error:result.error} : result);
    }
    token.dispose();
  }
}
function debugProtocol(message) {
  const {session,items,direction}=message;
  for (const item of items) {
    if (direction==='out') {
      callTrackers(session,'onDidSendMessage',item);
    } else {
      callTrackers(session,'onWillReceiveMessage',item);
      const impl=debugImplementations.get(session);
      if (!impl || !message.inline) continue;
      const onError=error=>{
        callTrackers(session,'onError',error);
        send({type:'debugAdapter',session,error:String(error?.message || error)});
      };
      try {Promise.resolve(impl.adapter.handleMessage(item)).catch(onError);}
      catch (error) {onError(error);}
    }
  }
}
function debugFinish(id,error,code) {
  const session=debugSessions.get(id);
  if (!session) return;
  const impl=debugImplementations.get(id);
  if (error) callTrackers(id,'onError',new Error(error));
  if (code!=null) callTrackers(id,'onExit',code,undefined);
  callTrackers(id,'onWillStopSession');
  debugTrackers.delete(id);
  debugImplementations.delete(id);
  try {impl?.subscription?.dispose?.();impl?.adapter.dispose?.();} catch (e){reportError(e);}
  if (currentDebugSession===session) {
    debugStopped.fire(session);
    currentDebugSession=undefined;
    debugActive.fire(undefined);
    if (currentDebugFrame) {currentDebugFrame=undefined;debugStack.fire(undefined);}
  }
  debugSessions.delete(id);
}
function receiveDebug(message) {
  const {type,id}=message;
  if (type==='debugPrepare') return prepareDebug(message);
  if (type==='debugCancel') return debugPreparations.get(id)?.cancel();
  if (type==='debugPointsAck') {
    for (const [key,request] of pendingPointChanges) {
      if (id===request) pendingPointChanges.delete(key);
    }
    return;
  }
  if (type==='debugPoints') return syncBreakpoints(message.items);
  if (type==='debugResult') {
    const pending=debugRequests.get(id);
    if (!pending) return;
    debugRequests.delete(id);
    return message.error ? pending.reject(new Error(message.error)) : pending.resolve(message.result ?? undefined);
  }
  if (type==='debugProtocol') return debugProtocol(message);
  if (type==='debugStart') {
    const session=getDebugSession(message.session);
    if (currentDebugSession!==session) {
      currentDebugSession=session;
      debugActive.fire(session);
      debugStarted.fire(session);
    }
    return;
  }
  if (type==='debugEnd') return debugFinish(message.session,message.error,message.code);
  const session=debugSessions.get(message.session);
  if (!session) return;
  if (type==='debugRename') {
    session._update(message.name);
    debugRenamed.fire(session);
  }
  if (type==='debugCustom') debugCustom.fire({session,event:message.event,body:message.body});
  if (type==='debugFocus' && currentDebugSession===session) {
    currentDebugFrame=message.threadId==null ? undefined : message.frameId==null ?
      new DebugThread(session,message.threadId) : new DebugStackFrame(session,message.threadId,message.frameId);
    debugStack.fire(currentDebugFrame);
  }
}
