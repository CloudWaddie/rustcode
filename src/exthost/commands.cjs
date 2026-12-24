// Local commands retain object identity. Across processes preserve URI,
// selection, range and location objects, and settle only after the callee.
let hostRequestId = 0;
const commandRequests = new Map();
const extensionCatalog = new Map();
const extensionChanges = new EventEmitter();
let activation, currentExtension;

function encodeCommandValue(value,stack=new Set()) {
  if (value == null || typeof value !== 'object') return value;
  if (value instanceof Uri) return value.toJSON();
  if (value instanceof TextDocument) return {$rc:'document',file:value._key};
  if (value instanceof TextEditor) return {$rc:'editor',view:value._view};
  if (value instanceof Selection) return {$rc:'selection',...value.toJSON()};
  if (value instanceof Range) return {$rc:'range',...value.toJSON()};
  if (value instanceof Position) return {$rc:'position',...value.toJSON()};
  if (value instanceof Location) return {$rc:'location',uri:value.uri,range:value.range};
  if (value instanceof Uint8Array) return {$rc:'bytes',bytes:Buffer.from(value).toString('base64')};
  if (stack.has(value)) throw new TypeError('Cannot send a circular command value to another extension');
  stack.add(value);
  const item = Array.isArray(value) ? value.map(child => encodeCommandValue(child,stack))
    : Object.fromEntries(Object.entries(value).map(([key,child]) => [key,encodeCommandValue(child,stack)]));
  stack.delete(value);
  return item;
}
function reviveCommandValue(value) {
  if (value == null || typeof value !== 'object') return value;
  if (Array.isArray(value)) return value.map(reviveCommandValue);
  if (value.$mid === 1 && value.scheme) return Uri.from(value);
  switch (value.$rc) {
    case 'position': return Position.of(value);
    case 'range': return Range.of(value);
    case 'selection': return new Selection(value.anchor,value.active);
    case 'location': return new Location(Uri.from(value.uri),Range.of(value.range));
    case 'document': return documents.get(value.file);
    case 'editor': return editors.get(value.view);
    case 'bytes': return new Uint8Array(Buffer.from(value.bytes,'base64'));
    default: return Object.fromEntries(Object.entries(value).map(([key,child]) => [key,reviveCommandValue(child)]));
  }
}
function commandRequest(type,data = {}) {
  return new Promise((resolve,reject) => {
    const id = ++hostRequestId;
    const message = {type,id,...encodeCommandValue(data)};
    // Catch unserializable arguments before allocating a pending request.
    JSON.stringify(message);
    commandRequests.set(id,{resolve,reject});
    send(message);
  });
}
function commandResponse(message) {
  const request = commandRequests.get(message.id);
  if (!request) return;
  commandRequests.delete(message.id);
  if (message.error) request.reject(new Error(message.error));
  else {
    try { request.resolve(reviveCommandValue(message.value)); }
    catch (error) { request.reject(error); }
  }
}
async function runCommand(command,args = []) {
  if (!command || typeof command !== 'string') throw new TypeError('A command id is required');
  if (command === 'setContext') {
    send({type:'contextChanged',key:args[0],value:args[1]});
    return;
  }
  const callback = registeredCommands.get(command);
  if (callback) return callback(...args);
  return commandRequest('executeCommand',{command,args});
}
vscode.commands.executeCommand = (command,...args) => runCommand(command,args);
vscode.commands.getCommands = async (filterInternal = false) => {
  const ids = await commandRequest('getCommands');
  return [...new Set([...registeredCommands.keys(),...ids])].filter(id => !filterInternal || !id.startsWith('_'));
};

function describeApi(api) {
  const methods = [], values = {};
  if (api == null || typeof api !== 'object') return {primitive:api};
  for (const [name,descriptor] of Object.entries(Object.getOwnPropertyDescriptors(api))) {
    if (!descriptor.enumerable || !('value' in descriptor)) continue;
    const value = descriptor.value;
    if (typeof value === 'function') methods.push(name);
    else if (value == null || ['boolean','number','string'].includes(typeof value)) values[name] = value;
  }
  return {values,methods};
}
function remoteApi(target,api) {
  if (!api?.methods) return api?.primitive;
  return Object.fromEntries([...Object.entries(api.values),...api.methods.map(method =>
    [method,(...args) => commandRequest('invokeApi',{target,method,args})])]);
}
class Extension {
  constructor(record) {
    this.id = record.id;
    this.extensionKind = 1;
    this._update(record);
  }
  _update(record) {
    this.extensionPath = record.path;
    this.extensionUri = Uri.file(record.path);
    this.packageJSON = record.manifest;
    this._local = record.id === currentExtension;
    this._declarative = !record.executable;
    this._active = !!record.active;
    if (!this._active) this._exports = undefined;
  }
  get isActive() { return this._active; }
  get exports() { return this._exports; }
  async activate() {
    if (this._local) return this._active ? this._exports : activation;
    if (this._declarative) { this._active = true; return; }
    if (!this._active || this._exports === undefined) {
      this._exports = remoteApi(this.id,await commandRequest('activateExtension',{target:this.id}));
      this._active = true;
    }
    return this._exports;
  }
}
function setExtensionCatalog(records) {
  const remaining = new Set(extensionCatalog.keys());
  for (const record of records) {
    const item = extensionCatalog.get(record.id);
    if (item) item._update(record);
    else extensionCatalog.set(record.id,new Extension(record));
    remaining.delete(record.id);
  }
  for (const id of remaining) extensionCatalog.delete(id);
  extensionChanges.fire();
}
function extensionActivity({extension,active}) {
  const item = extensionCatalog.get(extension);
  if (!item || item._local) return;
  item._active = active;
  if (!active) item._exports = undefined;
}
vscode.ExtensionKind = {UI:1,Workspace:2};
vscode.extensions = {
  get all() { return Array.from(extensionCatalog.values()); },
  getExtension(id) { return extensionCatalog.get(String(id).toLowerCase()); },
  onDidChange: extensionChanges.event
};

async function receiveInvocation(message) {
  try {
    // A newly started host may still be importing its entry point. Let a
    // registered callback run during activation, including dependency cycles.
    if (!message.command || !registeredCommands.has(message.command)) await activation;
    const args = reviveCommandValue(message.args || []);
    let result;
    if (message.operation === 'activateExtension') result = describeApi(context.extension.exports);
    else if (message.operation === 'invokeApi') {
      const api = context.extension.exports;
      const descriptor = Object.getOwnPropertyDescriptor(api,message.method);
      if (!descriptor?.enumerable || typeof descriptor.value !== 'function') throw new Error('Unknown extension API method');
      result = await descriptor.value.apply(api,args);
    } else {
      const callback = registeredCommands.get(message.command);
      if (!callback) throw new Error('Command ' + message.command + ' not found');
      result = await callback(...args);
    }
    if (message.reply != null) {
      const value = encodeCommandValue(result);
      JSON.stringify(value);
      send({type:'invocationResult',reply:message.reply,value});
    }
  } catch (error) {
    if (message.reply == null) reportError(error);
    else send({type:'invocationResult',reply:message.reply,error:String(error?.message || error)});
  }
}
