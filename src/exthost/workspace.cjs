// The same file service backs workspace.fs and virtual text documents.
// Never treat an unregistered scheme as a path on the local machine.
class FileSystemError extends Error {
  constructor(messageOrUri, code = 'Unknown') {
    super(messageOrUri?.toString() || code);
    this.code = code;
    this.name = code + ' (FileSystemError)';
  }
}
for (const code of ['FileExists','FileNotFound','FileNotADirectory','FileIsADirectory','NoPermissions','Unavailable']) {
  FileSystemError[code] = value => new FileSystemError(value,code);
}
const FileChangeType = {Changed:1, Created:2, Deleted:3};
const FilePermission = {Readonly:1};
const fileChanges = new EventEmitter();
const fileCreations = new EventEmitter();
const fileDeletions = new EventEmitter();
const fileRenames = new EventEmitter();
const folderChanges = new EventEmitter();
Object.assign(vscode,{FileChangeType,FilePermission,FileSystemError});
const nodeFiles = fs.promises;

function setWorkspaceFolders(folders,workspaceFile) {
  if (!Array.isArray(folders)) return;
  const workspace = vscode.workspace;
  const before = workspace.workspaceFolders || [];
  const after = folders.map(({path:folder,name},index) => ({uri:Uri.file(folder), name:name || path.basename(folder), index}));
  const added = after.filter(item => !before.some(other => other.uri.fsPath === item.uri.fsPath));
  const removed = before.filter(item => !after.some(other => other.uri.fsPath === item.uri.fsPath));
  workspace.workspaceFolders = after;
  workspace.rootPath = after[0]?.uri.fsPath;
  workspace.workspaceFile = workspaceFile ? Uri.file(workspaceFile) : undefined;
  workspace.name = workspaceFile ? path.basename(workspaceFile,'.code-workspace') :
    after.length > 1 ? 'Untitled (Workspace)' : after[0]?.name;
  if (added.length || removed.length) folderChanges.fire({added,removed});
}

function fileType(stat) { return stat.isFile() ? 1 : stat.isDirectory() ? 2 : stat.isSymbolicLink() ? 64 : 0; }
async function statLocal(uri) {
  let stat = await nodeFiles.lstat(uri.fsPath);
  const link = stat.isSymbolicLink();
  if (link) stat = await nodeFiles.stat(uri.fsPath).catch(() => stat);
  const result = {type:fileType(stat) | (link ? 64 : 0), ctime:stat.ctimeMs, mtime:stat.mtimeMs, size:stat.size};
  if (!(stat.mode & 0o222)) result.permissions = FilePermission.Readonly;
  return result;
}
async function ensureTarget(target, options) {
  if (!options.overwrite) {
    try {
      await nodeFiles.lstat(target.fsPath);
      throw FileSystemError.FileExists(target);
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
    }
  }
  await nodeFiles.mkdir(path.dirname(target.fsPath),{recursive:true});
}
const localFiles = {
  stat:statLocal,
  async readFile(uri) { return new Uint8Array(await nodeFiles.readFile(uri.fsPath)); },
  async writeFile(uri,bytes) {
    await nodeFiles.mkdir(path.dirname(uri.fsPath),{recursive:true});
    await nodeFiles.writeFile(uri.fsPath,bytes);
  },
  async readDirectory(uri) {
    const items = await nodeFiles.readdir(uri.fsPath,{withFileTypes:true});
    const result = [];
    for (const item of items) {
      const type = item.isSymbolicLink() ? (await statLocal(Uri.joinPath(uri,item.name))).type : fileType(item);
      result.push([item.name,type]);
    }
    return result;
  },
  async createDirectory(uri) { await nodeFiles.mkdir(uri.fsPath,{recursive:true}); },
  async delete(uri,options) {
    if (options.useTrash) return callWorkbench('trash',{file:uri.fsPath,recursive:options.recursive});
    const stat = await nodeFiles.lstat(uri.fsPath);
    if (stat.isDirectory() && !options.recursive) return nodeFiles.rmdir(uri.fsPath);
    return nodeFiles.rm(uri.fsPath,{recursive:!!options.recursive});
  },
  async rename(source,target,options) {
    if (source.fsPath === target.fsPath) return;
    await ensureTarget(target,options);
    await nodeFiles.rename(source.fsPath,target.fsPath);
  },
  async copy(source,target,options) {
    await ensureTarget(target,options);
    await nodeFiles.cp(source.fsPath,target.fsPath,{recursive:true,force:!!options.overwrite,errorOnExist:!options.overwrite});
  }
};

async function fileServiceCall(method,uri,...args) {
  const record = fileSystemProviders.get(uri.scheme);
  const provider = uri.scheme === 'file' ? localFiles : record?.provider;
  if (typeof provider?.[method] !== 'function') throw FileSystemError.Unavailable(uri);
  if (record?.readonly && !['readFile','readDirectory','stat'].includes(method)) throw FileSystemError.NoPermissions(uri);
  if ((method === 'rename' || method === 'copy') && uri.scheme !== args[0].scheme) {
    throw FileSystemError.Unavailable('Cross-provider file transfers are unavailable');
  }
  try { return await provider[method](uri,...args); }
  catch (error) {
    if (error instanceof FileSystemError) throw error;
    const code = {EEXIST:'FileExists',ENOENT:'FileNotFound',ENOTDIR:'FileNotADirectory',
      EISDIR:'FileIsADirectory',EACCES:'NoPermissions',EPERM:'NoPermissions',EROFS:'NoPermissions',EBUSY:'Unavailable'}[error?.code];
    throw new FileSystemError(error?.message || uri,code);
  }
}

const workspaceFiles = {
  isWritableFileSystem(scheme) {
    if (scheme === 'file') return true;
    const record = fileSystemProviders.get(scheme);
    return record && !record.readonly;
  },
  stat:uri => fileServiceCall('stat',uri),
  readFile:uri => fileServiceCall('readFile',uri),
  readDirectory:uri => fileServiceCall('readDirectory',uri),
  createDirectory:uri => fileServiceCall('createDirectory',uri),
  writeFile:(uri,data) => fileServiceCall('writeFile',uri,data,{create:true,overwrite:true}),
  delete:(uri,options) => fileServiceCall('delete',uri,{recursive:false,useTrash:false,...options}),
  rename:(uri,target,options) => fileServiceCall('rename',uri,target,{overwrite:false,...options}),
  copy:(uri,target,options) => fileServiceCall('copy',uri,target,{overwrite:false,...options})
};

function registerFileSystemProvider(scheme,provider,options = {}) {
  if (scheme === 'file' || fileSystemProviders.has(scheme)) throw new Error('A file system provider already exists for ' + scheme);
  const record = {provider, readonly:!!options.isReadonly, subscriptions:[]};
  fileSystemProviders.set(scheme,record);
  const changes = provider.onDidChangeFile?.(events => {
    for (const {uri,type} of events) {
      if (uri.scheme !== scheme) continue;
      fileChanges.fire({uri,kind:type === 2 ? 'create' : type === 3 ? 'delete' : 'change'});
      if (type === 1 && documents.has(documentKey(uri))) refreshVirtualDocument(uri,virtualFileReader).catch(reportError);
    }
  });
  return makeDisposable(() => {
    changes?.dispose();
    for (const watch of watchers) watch.detach(scheme);
    fileSystemProviders.delete(scheme);
  });
}
const virtualFileReader = {
  async provideTextDocumentContent(uri) { return new TextDecoder().decode(await workspaceFiles.readFile(uri)); }
};
function configuredPatterns(key,defaults) {
  const configured = getConfiguration('files').get(key);
  if (typeof configured === 'string') {
    return configured.split(',').map(item => item.trim()).filter(Boolean).map(name => compileGlob('**/'+name));
  }
  const patterns = Object.assign(Object.fromEntries(defaults.map(pattern => [pattern,true])),configured);
  return Object.keys(patterns).filter(value => patterns[value] === true).map(value => compileGlob(value));
}
async function findFiles(include, exclude, maxResults, token) {
  if (token?.isCancellationRequested || maxResults <= 0) return [];
  const base = typeof include === 'string' ? null : new RelativePattern(include.baseUri || include.base,include.pattern);
  const match = compileGlob(base?.pattern ?? include);
  const excluded = exclude ? resourceGlob(exclude) : undefined;
  const defaults = exclude === undefined ? configuredPatterns('exclude',
    ['**/.git','**/.svn','**/.hg','**/CVS','**/.DS_Store','**/Thumbs.db']) : [];
  const folders = base ? [base.baseUri] : (vscode.workspace.workspaceFolders || []).map(folder => folder.uri);
  const results = new Map();
  for (const root of folders) {
    const pending = [[root,'']];
    while (pending.length) {
      if (token?.isCancellationRequested) return [];
      const [directory,prefix] = pending.pop();
      let entries;
      try { entries = await workspaceFiles.readDirectory(directory); }
      catch (error) {
        if (['NoPermissions','FileNotFound','FileNotADirectory'].includes(error?.code)) continue;
        throw error;
      }
      for (const [name,type] of entries) {
        if (name === '..' || name === '.' || /[/\\]/.test(name)) continue;
        const rel = prefix + name;
        if (defaults.some(matcher => matcher(rel))) continue;
        const uri = Uri.joinPath(directory,name);
        if (excluded?.(uri)) continue;
        if (type === 2) pending.push([uri,rel+'/']);
        else if (type & 1 && match(rel)) {
          results.set(uri.toString(),uri);
          if (results.size >= maxResults) return [...results.values()];
        }
      }
    }
  }
  return token?.isCancellationRequested ? [] : [...results.values()];
}

function createFileSystemWatcher(pattern,ignoreCreateEvents=false,ignoreChangeEvents=false,ignoreDeleteEvents=false) {
  const match = resourceGlob(pattern,true);
  const create = new EventEmitter(), change = new EventEmitter(), remove = new EventEmitter();
  const base = typeof pattern === 'string' ? undefined : new RelativePattern(pattern.baseUri || pattern.base,pattern.pattern);
  const watch = base && fileSystemProviders.get(base.baseUri.scheme)?.provider?.watch?.(base.baseUri,{
    recursive:base.pattern.includes('/') || base.pattern.includes('**'), excludes:[]
  });
  const changes = fileChanges.event(({kind,uri}) => {
    if (!match(uri)) return;
    if (kind === 'create') { if (!ignoreCreateEvents) create.fire(uri); }
    else if (kind === 'delete') { if (!ignoreDeleteEvents) remove.fire(uri); }
    else if (!ignoreChangeEvents) change.fire(uri);
  });
  const subscription = Disposable.from(changes,create,change,remove,watch);
  const watcher = {
    ignoreCreateEvents, ignoreChangeEvents, ignoreDeleteEvents,
    onDidCreate:create.event, onDidChange:change.event, onDidDelete:remove.event,
    detach(scheme) { if (base?.baseUri.scheme === scheme) watcher.dispose(); },
    dispose() { watchers.delete(watcher); subscription.dispose(); }
  };
  watchers.add(watcher);
  return watcher;
}
function dispatchFileEvents(events) {
  if (!watchers.size) return;
  const excludes = configuredPatterns('watcherExclude',['**/.git/objects/**','**/.git/subtree-cache/**','**/node_modules/*/**','**/.hg/store/**']);
  for (const [kind,file] of events) {
    const uri = Uri.file(file);
    const folder = workspaceFolder(uri);
    const rel = folder && relativeResource(folder.uri,uri);
    if (rel && excludes.some(test => test(rel))) continue;
    fileChanges.fire({kind,uri});
  }
}
function dispatchFileOperation({kind,files}) {
  if (kind === 'rename') fileRenames.fire({files:files.map(([from,to]) => ({oldUri:Uri.file(from),newUri:Uri.file(to)}))});
  else (kind === 'create' ? fileCreations : fileDeletions).fire({files:files.map(name => Uri.file(name))});
}
Object.assign(vscode.workspace,{
  name:path.basename(workspaceRoot), fs:workspaceFiles, findFiles, registerFileSystemProvider,
  createFileSystemWatcher, getWorkspaceFolder:workspaceFolder,
  onDidChangeWorkspaceFolders:folderChanges.event,
  onDidCreateFiles:fileCreations.event,onDidDeleteFiles:fileDeletions.event,onDidRenameFiles:fileRenames.event,
  onDidGrantWorkspaceTrust:new EventEmitter().event,
  asRelativePath(source, includeFolder = vscode.workspace.workspaceFolders.length > 1) {
    const uri = typeof source === 'string' ? Uri.file(source) : source;
    const folder = workspaceFolder(uri);
    if (!folder) return uri?.fsPath || '';
    const rel = relativeResource(folder.uri,uri);
    return includeFolder ? path.join(folder.name, rel) : rel.split('/').join(path.sep);
  }
});
