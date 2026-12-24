// Keep state outside the extension installation directory so updating a VSIX
// cannot delete it. A workspace memento has a different store for each root.
function memento(folder) {
  const file = path.join(folder, 'state.json');
  const load = () => {
    try { return new Map(Object.entries(JSON.parse(fs.readFileSync(file, 'utf8')))); }
    catch (error) { if (error.code !== 'ENOENT') throw error; return new Map(); }
  };
  let data = load();
  return {
    get(key, fallback) { return data.has(key) ? data.get(key) : fallback; },
    keys() { return Array.from(data.keys()); },
    async update(key, value) {
      const next = load();
      if (value === undefined) next.delete(key);
      else next.set(key, value);
      const encoded = JSON.stringify(Object.fromEntries(next));
      fs.mkdirSync(folder, {recursive:true, mode:0o700});
      const temporary = file + '.' + process.pid + '.tmp';
      fs.writeFileSync(temporary, encoded, {mode:0o600});
      fs.renameSync(temporary, file);
      data = next;
    },
    setKeysForSync() {}
  };
}
function storage(id) {
  const profile = path.dirname(settingsFile);
  const digest = require('crypto').createHash('sha256').update(workspaceRoot).digest('hex');
  const globalStoragePath = path.join(profile, 'globalStorage', id);
  const storagePath = path.join(profile, 'workspaceStorage', digest, id);
  const logPath = path.join(profile, 'logs', 'extensions', id);
  for (const dir of [globalStoragePath, logPath]) fs.mkdirSync(dir, { recursive:true, mode:0o700 });
  return {
    globalState: memento(globalStoragePath),
    workspaceState: memento(storagePath),
    storagePath, storageUri: Uri.file(storagePath),
    globalStoragePath, globalStorageUri: Uri.file(globalStoragePath),
    logPath, logUri: Uri.file(logPath)
  };
}

const configurationChanges = new EventEmitter();
const pendingConfiguration = new Map();
let configurationSequence = 0;
let configured = {defaults:{}, user:{}, workspace:{}};
function applyConfiguration(config) {
  configured = Object.assign({defaults:{},user:{},workspace:{}}, config || {});
  const before = userSettings;
  userSettings = {...configured.defaults, ...configured.user, ...configured.workspace};
  const changed = new Set([...Object.keys(before),...Object.keys(userSettings)]
      .filter(key => JSON.stringify(before[key]) !== JSON.stringify(userSettings[key])));
  if (changed.size) {
    configurationChanges.fire({affectsConfiguration(section) {
      return [...changed].some(k => k===section || k.startsWith(section+'.') || section.startsWith(k+'.'));
    }});
  }
}
function getConfiguration(section) {
  const name = key => section ? (key ? section + '.' + key : section) : key;
  const nested = {};
  const prefix = section ? section + '.' : '';
  for (const [k,v] of Object.entries(userSettings)) {
    if (!k.startsWith(prefix)) continue;
    const keys = k.slice(prefix.length).split('.');
    if (keys.some(s => ['__proto__','prototype','constructor'].includes(s))) continue;
    let cursor = nested;
    for (const token of keys.slice(0,-1)) {
      if (typeof cursor[token] !== 'object' || !cursor[token]) cursor[token] = {};
      cursor = cursor[token];
    }
    cursor[keys.at(-1)] = v;
  }
  const lookup = key => {
    const full = name(key);
    if (Object.prototype.hasOwnProperty.call(userSettings, full)) return userSettings[full];
    if (!key) return nested;
    return key.split('.').reduce((obj,k)=> obj && Object.prototype.hasOwnProperty.call(obj,k) ? obj[k] : undefined,nested);
  };
  return Object.assign({},nested,{
    get(key, fallback) { const v = lookup(key); return v === undefined ? fallback : v; },
    has(key) { return lookup(key) !== undefined; },
    inspect(key) {
      if (lookup(key) === undefined) return undefined;
      const full = name(key);
      return {key:full, defaultValue:configured.defaults[full], globalValue:configured.user[full], workspaceValue:configured.workspace[full]};
    },
    update(key,value,target) {
      const id = ++configurationSequence;
      return new Promise((resolve,reject)=>{
        pendingConfiguration.set(id,{resolve,reject});
        send({type:'configurationUpdate', id, key:name(key), value, workspace:!(target === true || target === 1)});
      });
    }
  });
}
