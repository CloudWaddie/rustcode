// Task definitions and task executions have separate identities. The same
// definition can be run repeatedly or appear in multiple workspace folders.
const TaskScope={Global:1, Workspace:2};
const ShellQuoting={Escape:1, Strong:2, Weak:3};
const TaskRevealKind={Always:1, Silent:2, Never:3};
const TaskPanelKind={Shared:1, Dedicated:2, New:3};
class TaskGroup {
  constructor(id,isDefault){this.id=id;this.isDefault=isDefault;}
}
for (const name of ['Clean','Build','Rebuild','Test']) TaskGroup[name]=new TaskGroup(name.toLowerCase());
class ProcessExecution {
  constructor(process,args,options) {
    if (typeof process!=='string' || !process) throw new TypeError('A process name is required');
    this.process=process;
    this.args=Array.isArray(args) ? args : [];
    this.options=Array.isArray(args) ? options : args ?? options;
  }
}
class ShellExecution {
  constructor(command,args,options) {
    if (Array.isArray(args)) {
      this.command=command;
      this.args=args;
      this.options=options;
    } else {
      if (typeof command!=='string') throw new TypeError('A shell command line is required');
      this.commandLine=command;
      this.options=args ?? options;
    }
  }
}
class CustomExecution {
  constructor(callback) {
    if (typeof callback!=='function') throw new TypeError('A pseudoterminal callback is required');
    this.callback=callback;
  }
}
class Task {
  constructor(definition,scope,name,source,execution,matchers) {
    if (!definition || typeof definition.type!=='string' || !definition.type) throw new TypeError('A task definition with a type is required');
    if (typeof scope==='string') {
      matchers=execution;
      execution=source;
      source=name;
      name=scope;
      scope=undefined;
    }
    if (typeof name!=='string'||!name||typeof source!=='string') throw new TypeError('A task name and source are required');
    Object.assign(this,{definition,scope,name,source,execution,isBackground:false,
      presentationOptions:{},runOptions:{},problemMatchers:[].concat(matchers || [])});
  }
}
Object.assign(vscode,{Task,TaskScope,TaskGroup,ProcessExecution,ShellExecution,CustomExecution,TaskRevealKind,TaskPanelKind,ShellQuoting});

const taskStarted=new EventEmitter(),taskEnded=new EventEmitter();
const taskProcessStarted=new EventEmitter(),taskProcessEnded=new EventEmitter();
const taskExecutions=new Map(),taskRequests=new Map(),taskQueries=new Map();
const customCallbacks=new Map(),customKeys=new WeakMap(),taskOrigins=new WeakMap();
// The last successful provider result pins callbacks while a task picker
// can reference them. Executions requested directly are retained by their
// task handles. Never replace a local callback with a remote host's key.
const suppliedTasks=new WeakMap();
const collectedCustoms=new FinalizationRegistry(key=>customCallbacks.delete(key));
let taskSequence=0;

function executionValue(execution) {
  if (!execution) return;
  if (execution instanceof CustomExecution) {
    let key=customKeys.get(execution);
    if (!key) {
      key=++taskSequence;
      customKeys.set(execution,key);
      customCallbacks.set(key,new WeakRef(execution));
      collectedCustoms.register(execution,key);
    }
    return {kind:'custom',key};
  }
  let options=execution.options;
  if (options?.cwd instanceof Uri) options={...options,cwd:options.cwd.fsPath};
  if (execution instanceof ProcessExecution) return {kind:'process',command:execution.process,args:execution.args,options};
  if (execution instanceof ShellExecution) return {kind:'shell',commandLine:execution.commandLine,command:execution.command,args:execution.args,options};
  throw new TypeError('Unsupported task execution');
}
function taskValue(task) {
  if (!(task instanceof Task)) throw new TypeError('A Task is required');
  const scope=typeof task.scope==='number'?task.scope:task.scope?.uri?.fsPath;
  return {
    definition:task.definition,scope,name:task.name,source:task.source,detail:task.detail,
    group:task.group && {id:task.group.id,isDefault:task.group.isDefault},
    isBackground:!!task.isBackground,problemMatchers:[].concat(task.problemMatchers || []),
    presentation:task.presentationOptions,runOptions:task.runOptions,execution:executionValue(task.execution),
    origin:taskOrigins.get(task)
  };
}
function decodeTask(wire) {
  const scope=typeof wire.scope==='string' ? vscode.workspace.workspaceFolders.find(folder=>folder.uri.fsPath===wire.scope) : wire.scope;
  let execution;
  const e=wire.execution;
  if (e?.kind==='process') execution=new ProcessExecution(e.command,e.args || [],e.options);
  if (e?.kind==='shell') execution=e.commandLine!=null ? new ShellExecution(e.commandLine,e.options) : new ShellExecution(e.command,e.args || [],e.options);
  if (e?.kind==='custom') {
    if (!wire.owner || wire.owner===currentExtension) execution=customCallbacks.get(e.key)?.deref();
    execution??=new CustomExecution(()=>Promise.reject(new Error('This task belongs to another extension')));
    customKeys.set(execution,e.key);
  }
  const task=new Task(wire.definition,scope,wire.name,wire.source,execution,wire.problemMatchers);
  if (wire.group?.id) task.group=new TaskGroup(wire.group.id,wire.group.isDefault);
  task.detail=wire.detail ?? undefined;
  task.isBackground=!!wire.isBackground;
  task.presentationOptions=wire.presentation || {};
  task.runOptions=wire.runOptions || {};
  if (wire.origin) taskOrigins.set(task,wire.origin);
  return task;
}

function taskRequest(action,value,task) {
  return new Promise((resolve,reject)=>{
    const id=++taskSequence;
    const message={type:'taskRequest',id,action,...value};
    JSON.stringify(message);
    taskRequests.set(id,{resolve,reject,task});
    send(message);
  });
}
function executionHandle(id,task) {
  return {task, terminate(){send({type:'taskRequest',action:'terminate',execution:id});}};
}
vscode.tasks={
  registerTaskProvider(type,provider) {
    if (!type || !provider || typeof provider.provideTasks!=='function') throw new TypeError('Invalid task provider');
    const id=++taskSequence;
    taskProviders.set(id,{type,provider});
    send({type:'taskProvider',id,kind:type,register:true});
    return makeDisposable(()=>{
      taskProviders.delete(id);
      send({type:'taskProvider',id,kind:type,register:false});
    });
  },
  async fetchTasks(filter={}) {
    if (filter.version && filter.version!=='2.0.0') return [];
    return taskRequest('fetch',{kind:filter.type});
  },
  async executeTask(task) {return taskRequest('execute',{task:taskValue(task)},task);},
  get taskExecutions(){return [...taskExecutions.values()].filter(exec=>exec.started);},
  onDidStartTask:taskStarted.event,onDidEndTask:taskEnded.event,
  onDidStartTaskProcess:taskProcessStarted.event,onDidEndTaskProcess:taskProcessEnded.event
};

async function collectTasks(message) {
  const {id,kind}=message;
  const source=new CancellationTokenSource();
  taskQueries.set(id,source);
  const items=[];
  try {
    const providers=()=>[...taskProviders.values()].filter(entry=>entry.type===kind);
    if (!providers().length && message.waitForActivation) await activation;
    await Promise.all(providers().map(async ({provider})=>{
      let tasks=[];
      const keep=[];
      try {tasks=await provider.provideTasks(source.token) || [];}
      catch(error){if(!source.token.isCancellationRequested) reportError(error);}
      for (const task of tasks) {
        if (task?.definition?.type===kind && task.execution) {
          items.push(taskValue(task));
          if (task.execution instanceof CustomExecution) keep.push(task.execution);
        }
      }
      for (const wire of message.configured || []) {
        if (source.token.isCancellationRequested) return;
        if (!provider.resolveTask) continue;
        try {
          const original=decodeTask(wire);
          const task=await provider.resolveTask(original,source.token);
          if (task?.definition===original.definition && task.definition.type===kind && task.execution) {
            items.push({...taskValue(task),configured:wire.origin});
            if (task.execution instanceof CustomExecution) keep.push(task.execution);
          }
        } catch(error){if(!source.token.isCancellationRequested) reportError(error);}
      }
      if (!source.token.isCancellationRequested) suppliedTasks.set(provider,keep);
    }));
  } finally {
    taskQueries.delete(id);
    if (!source.token.isCancellationRequested) send({type:'taskCatalog',id,kind,items});
    source.dispose();
  }
}

async function openCustomTask(message) {
  const {terminal,definition,key}=message;
  let session=terminalById.get(terminal.id);
  if (!session) {
    session=new ExtensionTerminal({name:terminal.name});
    session._open(terminal);
  }
  try {
    const callback=customCallbacks.get(key)?.deref()?.callback;
    if (!callback) throw new Error('No custom task for this execution');
    const pty=await callback(definition);
    if (session.exitStatus || session._disposed) {pty?.close?.();return;}
    if (!pty?.onDidWrite || !pty?.open) throw new Error('Custom tasks must return a Pseudoterminal');
    session._attach(pty);
    if (!session._disposed) session._request('taskOpened');
  } catch(error) {
    reportError(error);
    if (!session.exitStatus) send({type:'terminalRequest',id:terminal.id,action:'exit',code:1});
  }
}
function receiveTask(message) {
  const {id}=message;
  if (message.type==='taskCollect') return collectTasks(message).catch(reportError);
  if (message.type==='taskCollectCancel') return taskQueries.get(id)?.cancel();
  if (message.type==='taskOpen') return openCustomTask(message).catch(reportError);
  if (message.type==='taskResponse') {
    const req=taskRequests.get(id);
    if (!req) return;
    taskRequests.delete(id);
    if (message.error) return req.reject(new Error(message.error));
    try {
      if (!req.task) return req.resolve(message.tasks.map(decodeTask));
      const execution=taskExecutions.get(message.execution) || executionHandle(message.execution,req.task);
      taskExecutions.set(message.execution,execution);
      req.resolve(execution);
    } catch(error){req.reject(error);}
    return;
  }
  const execution=taskExecutions.get(id);
  if (message.type==='taskStart') {
    if (execution?.started) return;
    const handle=execution || executionHandle(id,decodeTask(message.task));
    handle.started=true;
    taskExecutions.set(id,handle);
    taskStarted.fire({execution:handle});
  } else if (execution) {
    if (message.type==='taskProcess') taskProcessStarted.fire({execution,processId:message.pid ?? undefined});
    if (message.type==='taskExit') taskProcessEnded.fire({execution,exitCode:message.code ?? undefined});
    if (message.type==='taskEnd') {
      taskExecutions.delete(id);
      taskEnded.fire({execution});
    }
  }
}
