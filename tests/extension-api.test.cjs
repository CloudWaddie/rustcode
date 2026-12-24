'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

// Load the exact same ordered modules as the application. Stop before the
// Node loader hook so the tests leave the test runner's own require intact.
function host(extra = '') {
  const sent = [];
  const root = path.join(__dirname, '..', 'src');
  const files = [...fs.readFileSync(path.join(root, 'exthost.rs'), 'utf8')
    .matchAll(/include_str!\("(exthost\/[^"]+\.cjs)"\)/g)].map(match => match[1]);
  const source = files.map(name => fs.readFileSync(path.join(root, name), 'utf8')).join('\n')
    .split('const originalLoad = Module._load;')[0];
  const mock = {
    argv:['node','test',__dirname,root,path.join(root,'settings.json')],
    platform:process.platform, env:{}, pid:1, cwd:process.cwd,
    stdout:{write(line) { sent.push(JSON.parse(line.slice('__RUST_CODE_EXTENSION_HOST__'.length))); }}
  };
  const state = new Function('require', 'process', source + '\nreturn {vscode,' + extra + '};')(require, mock);
  return {...state,sent};
}

test('extension positions count UTF-16 code units and selections preserve direction', () => {
  const {vscode:v} = host();
  const at = new v.Position(1, '😀'.length);
  assert.equal(at.character,2);
  assert.ok(at.translate({characterDelta:1}).isEqual(at.with(undefined,3)));
  assert.ok(at.with({line:3}).isAfter(at));
  assert.throws(() => at.translate(-2,0));
  const selected = new v.Selection(2,7,1,2);
  assert.equal(selected.isReversed,true);
  assert.ok(selected.active.isEqual(at));
  assert.ok(selected.start.isEqual(at));
  const word = new v.Range(1,1,1,6);
  assert.ok(selected.intersection(word).isEqual(new v.Range(1,2,1,6)));
  assert.equal(word.intersection(new v.Range(2,0,2,2)),undefined);
  assert.ok(selected.union(word).contains(word));
  assert.ok(v.TextEdit.insert(at,'new').range.isEmpty);
});

test('local and virtual URIs preserve authority, escaped filenames and fragments', () => {
  const {vscode:{Uri}} = host();
  const file = path.join(__dirname,'слово #1%','😀.js');
  const u = Uri.file(file);
  assert.equal(Uri.parse(u.toString()).fsPath.toLowerCase(),file.toLowerCase());
  assert.equal(Uri.parse(u.toString()).fragment,'');
  assert.ok(u.toString().includes('%20%231%25'));
  const remote = Uri.parse('git://host/dir/x.ts?side%3D1#L4');
  assert.equal(remote.authority,'host');
  assert.equal(remote.query,'side=1');
  assert.equal(remote.fragment,'L4');
  assert.equal(Uri.joinPath(remote,'..','y.ts').with({fragment:null}).toString(),'git://host/dir/y.ts?side%3D1');
  assert.equal(Uri.parse('untitled:Untitled-1').scheme,'untitled');
  assert.throws(() => Uri.parse('relative',true));
});

test('events accept a receiver, an array of subscriptions and idempotent disposal', () => {
  const {vscode:v} = host();
  const emitter = new v.EventEmitter();
  const subscriptions = [];
  const state = {count:0};
  emitter.event(function (n) { this.count += n; },state,subscriptions);
  emitter.fire(2);
  subscriptions[0].dispose();
  subscriptions[0].dispose();
  emitter.fire(3);
  assert.equal(state.count,2);
  let cancelled=0;
  const parent = new v.CancellationTokenSource();
  const child = new v.CancellationTokenSource(parent.token);
  child.token.onCancellationRequested(() => ++cancelled);
  parent.cancel();
  parent.cancel();
  assert.equal(cancelled,1);
  assert.equal(child.token.isCancellationRequested,true);
});
test('document identity, cursor events, save state, inactive changes and closing', () => {
  const {vscode:v,updateEditors} = host('updateEditors');
  const log=[];
  v.workspace.onDidOpenTextDocument(doc => log.push(['open',doc.fileName]));
  v.workspace.onDidCloseTextDocument(doc => log.push(['close',doc.isClosed]));
  v.workspace.onDidChangeTextDocument(({document,contentChanges}) => log.push(['edit',document.version,contentChanges]));
  v.window.onDidChangeActiveTextEditor(editor => log.push(['active',editor?.viewColumn]));
  v.window.onDidChangeTextEditorSelection(e => log.push(['select',e.selections[0].active.character]));
  const file=path.join(__dirname,'x #.ts');
  const row = (view,c) => ({view,file,column:view,selections:[new v.Selection(0,c,0,c)]});
  updateEditors({documents:[{file,language:'typescript',text:'a😀b\n  café\n',eol:2,version:1}],editors:[row(1,0),row(2,4)],active:1});
  const doc = v.window.activeTextEditor.document;
  assert.equal(v.window.visibleTextEditors[1].document,doc);
  assert.equal(doc.lineCount,3);
  assert.equal(doc.lineAt(1).firstNonWhitespaceCharacterIndex,2);
  assert.equal(doc.getText(doc.lineAt(1).rangeIncludingLineBreak),'  café\r\n');
  assert.equal(doc.offsetAt(new v.Position(1,2)),8);
  assert.equal(doc.positionAt(5).character,4);
  assert.equal(doc.positionAt(6).line,1);
  assert.equal(doc.getText(doc.getWordRangeAtPosition(new v.Position(1,4))),'café');
  assert.throws(() => doc.lineAt(3));
  updateEditors({editors:[row(1,3),row(2,4)],active:1});
  updateEditors({editors:[row(1,3),row(2,4)],active:2});
  assert.deepEqual(log,[['open',file],['active',1],['select',3],['active',2]]);
  updateEditors({documents:[{file,version:2,dirty:true,text:'a😁b\n  café\n'}]});
  const [kind,version,edits] = log.at(-1);
  assert.equal(kind,'edit');
  assert.equal(version,2);
  assert.equal(doc.isDirty,true);
  assert.equal(doc.getText(edits[0].range),'😁');
  assert.equal(edits[0].text,'😁');
  assert.equal(edits[0].rangeLength,2);
  updateEditors({documents:[{file,version:2,dirty:false}],editors:[]});
  assert.equal(v.workspace.textDocuments[0],doc);
  assert.equal(doc.isDirty,false);
  assert.equal(v.window.activeTextEditor,undefined);
  updateEditors({closed:[file],editors:[]});
  assert.equal(doc.isClosed,true);
  assert.deepEqual(log.at(-1),['close',true]);
  assert.deepEqual(v.workspace.textDocuments,[]);
});
test('editor edits are versioned, ordered and resolved after the model update', async () => {
  const {vscode:v,updateEditors,pendingEdits,sent} = host('updateEditors,pendingEdits');
  const file=path.join(__dirname,'test.txt');
  updateEditors({documents:[{file,text:'one 😀',version:6}],editors:[{view:9,column:1,file,selections:[new v.Selection(0,0,0,3)]}],active:9});
  const editor = v.window.activeTextEditor;
  let builder;
  const result=editor.edit(edit => { builder=edit; edit.replace(editor.selection,'two'); });
  assert.throws(() => builder.insert(new v.Position(0,0),'wrong'));
  const call=sent.at(-1);
  assert.equal(call.file,file);
  assert.equal(call.view,9);
  assert.equal(call.version,6);
  assert.equal(call.operations[0].value,'two');
  const edit=new v.WorkspaceEdit();
  edit.insert(editor.document.uri,new v.Position(0,0),'start ');
  edit.delete(editor.document.uri,new v.Range(0,4,0,6));
  assert.equal(edit.entries().length,1);
  assert.equal(edit.get(editor.document.uri).length,2);
  updateEditors({documents:[{file,text:'two 😀',version:7,dirty:true}]});
  pendingEdits.get(call.id)(true);
  assert.equal(await result,true);
  assert.equal(editor.document.getText(editor.selection),'two');
  const applied=v.workspace.applyEdit(edit);
  const event=sent.at(-1);
  assert.equal(event.entries[0].version,6);
  pendingEdits.get(event.id)(false);
  assert.equal(await applied,false);
});

test('code actions, nested placeholders and completion types serialize correctly', () => {
  const {vscode:v} = host();
  const value = new v.SnippetString().appendText('let ').appendPlaceholder('myValue')
    .appendText(' = ').appendPlaceholder(inner => inner.appendPlaceholder('value'))
    .appendText(' + $').appendTabstop(0);
  assert.equal(value.value,'let $'+'{1:myValue} = $'+'{2:$'+'{3:value}} + \\$$0');
  const item = new v.CompletionItem('let',v.CompletionItemKind.Snippet);
  item.insertText=value;
  assert.equal(new v.CompletionList([item],true).items[0].insertText,value);
  assert.ok(v.CodeActionKind.Refactor.contains(v.CodeActionKind.RefactorExtract));
  assert.ok(!v.CodeActionKind.SourceFixAll.intersects(v.CodeActionKind.Refactor));
});
test('diagnostic batches are independent and report changed URIs', async () => {
  const {vscode:v,receiveDiagnostics,sent}=host('receiveDiagnostics');
  const a=v.languages.createDiagnosticCollection('test');
  const b=v.languages.createDiagnosticCollection('test');
  const file=v.Uri.file(path.join(__dirname,'a.ts'));
  const changes=[];
  v.languages.onDidChangeDiagnostics(e=>changes.push(e.uris));
  const one=new v.Diagnostic(new v.Range(1,2,1,5),'wrong name',v.DiagnosticSeverity.Warning);
  const two=new v.Diagnostic(new v.Range(0,0,0,1),'unresolved');
  a.set([[file,[one]],[file,[two]]]);
  b.set(file,[one]);
  assert.equal(a.get(file).length,2);
  assert.notEqual(sent[0].id,sent[1].id);
  const other={owner:'other',id:1,file:file.fsPath,diagnostics:[two]};
  receiveDiagnostics(other);
  await Promise.resolve();
  assert.equal(changes.length,1);
  assert.equal(changes[0].length,1);
  assert.equal(v.languages.getDiagnostics(file).length,4);
  a.clear();
  assert.equal(v.languages.getDiagnostics()[0][1].length,2);
  b.dispose();
  assert.throws(()=>b.get(file));
  assert.equal(v.languages.getDiagnostics(file)[0].message,'unresolved');
  receiveDiagnostics({...other,diagnostics:[]});
  assert.equal(v.languages.getDiagnostics().length,0);
});
test('file search uses each workspace root, explicit bases, exclusions and cancellation', async t => {
  const {vscode:v,setWorkspaceFolders,applyConfiguration,compileGlob} = host('setWorkspaceFolders,applyConfiguration,compileGlob');
  const root = fs.mkdtempSync(path.join(require('node:os').tmpdir(),'search-'));
  t.after(() => fs.rmSync(root,{force:true,recursive:true}));
  const folders = ['app','app-second'].map(name=>({name,path:path.join(root,name)}));
  setWorkspaceFolders(folders,path.join(root,'demo.code-workspace'));
  const w = v.workspace;
  assert.equal(w.name,'demo');
  assert.equal(w.getWorkspaceFolder(v.Uri.file(path.join(root,'app-three'))),undefined);
  assert.equal(w.getWorkspaceFolder(v.Uri.parse('test:'+w.workspaceFolders[0].uri.path)),undefined);
  const uri = rel => v.Uri.file(path.join(root,rel));
  for (const rel of ['app/.git/store.ts','app/src/sub/demo.js','app/src/a.ts','app/src/b.c','app-second/x.ts','app/build/lib.ts']) {
    await w.fs.writeFile(uri(rel),Buffer.from(rel));
  }
  applyConfiguration({user:{'files.exclude':{'**/build':true}}});
  const paths = async (...args) => (await w.findFiles(...args)).map(item=>w.asRelativePath(item).split(path.sep).join('/')).sort();
  assert.deepEqual(await paths('**/*.{ts,js}'),['app-second/x.ts','app/src/a.ts','app/src/sub/demo.js']);
  assert.deepEqual(await paths('**/*.ts',null),['app-second/x.ts','app/.git/store.ts','app/build/lib.ts','app/src/a.ts']);
  assert.deepEqual(await paths(new v.RelativePattern(uri('app/src'),'[a-e].?s')),['app/src/a.ts']);
  assert.deepEqual(await paths(new v.RelativePattern(w.workspaceFolders[0],'src/**/*'),
    new v.RelativePattern(uri('app/src'),'sub/**')),['app/src/a.ts','app/src/b.c']);
  assert.equal((await paths('**',null,2)).length,2);
  const c = new v.CancellationTokenSource();
  c.cancel();
  assert.deepEqual(await paths('**/*',undefined,100,c.token),[]);
  assert.equal(compileGlob('src/{**/test-?,[!b]}.js')('src/sub/test-7.js'),true);
  assert.equal(compileGlob('src/[!b].js')('src/b.js'),false);
  assert.equal(compileGlob('**/*[[]1[]].ts')('index[1].ts'),true);
  assert.equal(compileGlob('*.rs')('src/lib.rs'),false);
});

test('workspace.fs distinguishes errors, handles overwrite flags and keeps URI schemes separate', async t => {
  const {vscode:v} = host();
  const temp = fs.mkdtempSync(path.join(require('node:os').tmpdir(),'workspace-'));
  t.after(() => fs.rmSync(temp,{recursive:true,force:true}));
  const files = v.workspace.fs;
  const dir = v.Uri.file(temp);
  const file = v.Uri.joinPath(dir,'a.txt'), other = v.Uri.joinPath(dir,'b.txt');
  await files.writeFile(file,Buffer.from('original'));
  await files.copy(file,other);
  await files.writeFile(other,Buffer.from('changed'));
  for (const op of ['copy','rename']) {
    await assert.rejects(files[op](file,other),err => err instanceof v.FileSystemError && err.code === 'FileExists');
    assert.equal(new TextDecoder().decode(await files.readFile(other)),'changed');
  }
  await files.rename(file,other,{overwrite:true});
  assert.deepEqual(await files.readDirectory(dir),[['b.txt',v.FileType.File]]);
  await assert.rejects(files.readFile(file),{code:'FileNotFound'});
  const virtual = other.with({scheme:'example'});
  await assert.rejects(files.readFile(virtual),{code:'Unavailable'});
  const register = v.workspace.registerFileSystemProvider('example',{
    readFile:async uri => Buffer.from('virtual'),
    writeFile:() => assert.fail('read-only')
  },{isReadonly:true});
  assert.equal(files.isWritableFileSystem('example'),false);
  const doc = await v.workspace.openTextDocument(virtual);
  assert.equal(doc.getText(),'virtual');
  await assert.rejects(files.writeFile(virtual,Buffer.from('no')),{code:'NoPermissions'});
  assert.equal(new TextDecoder().decode(await files.readFile(other)),'original');
  register.dispose();
  assert.equal(files.isWritableFileSystem('example'),undefined);
  await files.delete(other);
  assert.deepEqual(await files.readDirectory(dir),[]);
});

test('watcher globs and ignore flags apply before file events while Explorer emits operations', () => {
  const {vscode:v,dispatchFileEvents,dispatchFileOperation,applyConfiguration} =
    host('dispatchFileEvents,dispatchFileOperation,applyConfiguration');
  applyConfiguration({user:{'files.watcherExclude':{'**/skip/**':true}}});
  const w = v.workspace;
  const base = v.Uri.joinPath(w.workspaceFolders[0].uri,'src');
  const watcher = w.createFileSystemWatcher(new v.RelativePattern(base,'**/*.ts'),false,true);
  const events = [];
  watcher.onDidCreate(uri => events.push('+'+w.asRelativePath(uri)));
  watcher.onDidChange(() => events.push('change'));
  watcher.onDidDelete(uri => events.push('-'+w.asRelativePath(uri)));
  const src = path.join(base.fsPath,'a.ts');
  dispatchFileEvents([['create',src],['create',path.join(base.fsPath,'skip','b.ts')],['create',src+'x'],
    ['create',path.join(base.fsPath,'..','outside.ts')],['change',src],['delete',src]]);
  watcher.dispose();
  dispatchFileEvents([['create',src]]);
  assert.deepEqual(events,['+'+path.join('src','a.ts'),'-'+path.join('src','a.ts')]);
  w.onDidRenameFiles(({files}) => events.push(files[0].newUri.fsPath));
  dispatchFileOperation({kind:'rename',files:[[src,src+'x']]});
  assert.equal(events.at(-1),src+'x');
});
test('local commands keep receivers and remote replies resolve independently with typed values',async()=>{
  const {vscode:v,sent,commandResponse}=host('commandResponse');
  const sub=v.commands.registerCommand('echo',function(value){return [this.marker,value]}, {marker:3});
  const obj={foo:1};
  const args=await v.commands.executeCommand('echo',obj);
  assert.equal(args[0],3);
  assert.equal(args[1],obj);
  sub.dispose();
  const first=v.commands.executeCommand('echo',new v.Position(1,2));
  const a=sent.at(-1);
  const second=v.commands.executeCommand('failure');
  const b=sent.at(-1);
  assert.equal(a.args[0].$rc,'position');
  commandResponse({id:b.id,error:'cancelled'});
  commandResponse({id:a.id,value:a.args[0]});
  assert.deepEqual(await first,new v.Position(1,2));
  await assert.rejects(second,/cancelled/);
  const listing=v.commands.getCommands(true);
  commandResponse({id:sent.at(-1).id,value:['one','_internal','one','two']});
  assert.deepEqual(await listing,['one','two']);
});
test('language selectors respect scheme, language, relative pattern and wildcard scores',()=>{
  const {vscode:v,updateDocument}=host('updateDocument');
  const doc=updateDocument({file:path.join(__dirname,'a.rs'),text:'fn main() {}',language:'rust'});
  const match=selector=>v.languages.match(selector,doc);
  assert.equal(match('*'),5);
  assert.equal(match('rust'),10);
  assert.equal(match({language:'rust',scheme:'untitled'}),0);
  assert.equal(match([{language:'c'},{scheme:'file',pattern:'**/*.rs'}]),10);
  assert.equal(match({pattern:new v.RelativePattern(__dirname,'*.rs')}),10);
  assert.equal(match({pattern:new v.RelativePattern(path.dirname(__dirname),'*.rs')}),0);
  assert.equal(match({notebookType:'jupyter-notebook'}),0);
});

test('visible features resolve provider commands and cancel obsolete inline requests',async()=>{
  const {vscode:v,updateEditors,sent,featureCommand}=host('updateEditors,featureCommand');
  const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms));
  const file=path.join(__dirname,'x.js');
  const update=(text,version)=>updateEditors({documents:[{file,text,version,language:'javascript'}],
    editors:[{view:1,column:1,file,selections:[new v.Selection(0,text.length,0,text.length)]}],active:1});
  update('go',1);
  let callback,resolve,token;
  v.commands.registerCommand('check',value=>{callback=value;});
  const lens=v.languages.registerCodeLensProvider({scheme:'file',pattern:'**/*.js'},{
    provideCodeLenses(){return [new v.CodeLens(new v.Range(0,0,0,2))];},
    resolveCodeLens(item){item.command={title:'Go',command:'check',arguments:[42]};return item;}
  });
  const inline=v.languages.registerInlineCompletionItemProvider('javascript',{
    provideInlineCompletionItems(doc,pos,context,cancel){
      if (doc.version===2) {token=cancel;return new Promise(done=>{resolve=done;});}
      return new v.InlineCompletionList([new v.InlineCompletionItem(' now',new v.Range(pos,pos))]);
    }
  });
  await wait(80);
  const initial=sent.find(m=>m.kind==='lens');
  assert.equal(initial.items[0].label,'Go');
  featureCommand({...initial,index:0});
  assert.equal(callback,42);
  update('good',2);
  await wait(160);
  assert.equal(token.isCancellationRequested,false);
  update('go',3);
  assert.equal(token.isCancellationRequested,true);
  resolve([new v.InlineCompletionItem('stale')]);
  await wait(170);
  const results=sent.filter(entry=>entry.kind==='inline' && entry.items.length>0);
  assert.equal(results.length,1);
  assert.equal(results[0].version,3);
  assert.equal(results[0].items[0].text,' now');
  lens.dispose();
  assert.deepEqual(sent.at(-1).items,[]);
  inline.dispose();
});
test('terminals preserve identity, queued operations and exit status independent of name and focus',async () => {
  const {vscode:v,receiveTerminal:receive,sent} = host('receiveTerminal');
  const win = v.window;
  const events = [];
  win.onDidOpenTerminal(t=>events.push(['open',t]));
  win.onDidCloseTerminal(t=>events.push(['close',t]));
  win.onDidChangeActiveTerminal(t=>events.push(['active',t]));
  win.onDidChangeTerminalState(t=>events.push(['state',t]));
  const one = win.createTerminal('Shared','/bin/sh',['-i']);
  const two = win.createTerminal({name:'Shared',cwd:v.Uri.file(__dirname),location:{parentTerminal:one}});
  one.sendText('text',false);
  two.show(true);
  assert.equal(sent.length,1);
  assert.deepEqual(sent[0].args,['-i']);
  const first = {id:10,name:'Shared',pid:678,ready:true};
  const second = {id:34,name:'Shared',pid:123,ready:true};
  receive({type:'terminalCreated',request:1,data:first});
  assert.equal(sent[1].parent,10);
  assert.equal(sent[1].cwd,__dirname);
  assert.deepEqual(sent[2],{type:'terminalRequest',action:'text',id:10,text:'text',execute:false});
  receive({type:'terminalCreated',request:2,data:second});
  assert.equal(sent.at(-1).id,34);
  assert.equal(sent.at(-1).preserveFocus,true);
  receive({type:'terminalState',active:34,sessions:[{...first,interacted:true},second]});
  assert.deepEqual(win.terminals,[one,two]);
  assert.equal(win.activeTerminal,two);
  assert.equal(await one.processId,678);
  assert.deepEqual(events,[['open',one],['open',two],['state',one],['active',two]]);
  one.sendText('line');
  assert.equal(sent.at(-1).id,10);
  assert.equal(sent.at(-1).execute,true);
  receive({type:'terminalClosed',id:10,code:3,reason:v.TerminalExitReason.Process});
  assert.deepEqual(win.terminals,[two]);
  assert.deepEqual(events.at(-1),['close',one]);
  assert.deepEqual(one.exitStatus,{code:3,reason:2});
  assert.throws(()=>one.show(),/disposed/);
  two.dispose();
  two.dispose();
  assert.equal(sent.filter(e=>e.action==='dispose').length,1);
});

test('an extension pseudoterminal can output, resize, accept input and stop listening on close',async () => {
  const {vscode:v,receiveTerminal:receive,sent} = host('receiveTerminal');
  const write = new v.EventEmitter(), rename = new v.EventEmitter();
  const events = [];
  const terminal = v.window.createTerminal({name:'Demo',pty:{
    onDidWrite:write.event,onDidChangeName:rename.event,
    open(size){events.push(size);write.fire('Hello');},
    close(){events.push('closed');},
    setDimensions(size){events.push(size);},
    handleInput(s){events.push(s);write.fire(s.toUpperCase());}
  }});
  const data={name:'Demo',id:42,ready:true,columns:80,rows:15};
  receive({type:'terminalCreated',request:sent[0].request,data});
  assert.equal(sent[0].virtual,true);
  assert.equal(sent[1].text,'Hello');
  receive({type:'terminalState',active:42,sessions:[{...data,columns:51}]});
  receive({type:'terminalInput',id:42,text:'input'});
  assert.equal(sent.at(-1).text,'INPUT');
  assert.equal(await terminal.processId,undefined);
  rename.fire('Next');
  assert.equal(sent.at(-1).name,'Next');
  receive({type:'terminalClosed',id:42,reason:v.TerminalExitReason.User});
  write.fire('stale');
  assert.equal(sent.at(-1).name,'Next');
  assert.deepEqual(events,[{columns:80,rows:15},{columns:51,rows:15},'input','closed']);
});
test('quick pick awaits items, keeps original objects and resolves multiple selections',async()=>{
  const {vscode:v,receiveQuickEvent:event,sent} = host('receiveQuickEvent');
  const items = [{label:'Header',kind:v.QuickPickItemKind.Separator},
    {label:'One',picked:true,privateData:{answer:42}},{label:'Two'}];
  const selected=[];
  const pending=v.window.showQuickPick(Promise.resolve(items),{
    onDidSelectItem:item=>selected.push(item), canPickMany:true, placeHolder:'Filter'
  });
  assert.ok(sent[0].data.busy);
  await new Promise(resolve=>setImmediate(resolve));
  const {id,version,data} = sent.at(-1);
  assert.equal(data.busy,false);
  assert.ok(data.items[0].separator);
  assert.equal(data.items[1].privateData,undefined);
  assert.deepEqual(data.selectedItems,[1]);
  event({id,version,action:'active',indices:[2]});
  assert.equal(selected[0],items[2]);
  event({id,version,action:'accept',indices:[0,1,2]});
  const result=await pending;
  assert.equal(result.length,2);
  assert.equal(result[0],items[1]);
  assert.equal(result[1],items[2]);
  assert.equal(sent.at(-1).action,'hide');
  const source=new v.CancellationTokenSource();
  const cancelled=v.window.showQuickPick(new Promise(()=>{}),{},source.token);
  source.cancel();
  assert.equal(await cancelled,undefined);
});

test('input accepts warnings, blocks errors and ignores validation for stale text',async()=>{
  const {vscode:v,receiveQuickEvent:event,sent} = host('receiveQuickEvent');
  const wait={};
  const pending=v.window.showInputBox({
    value:'A',password:true,valueSelection:[0,1],
    validateInput:value=>new Promise(r=>{wait[value]=r;})
  });
  const {id,version}=sent[0];
  assert.equal(sent[0].data.password,true);
  event({id,version,action:'value',value:'B'});
  event({id,version,action:'accept'});
  await Promise.resolve();
  wait.B('Check value');
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(sent.at(-1).data.validationMessage,'Check value');
  event({id,version,action:'value',value:'C'});
  event({id,version,action:'accept'});
  await Promise.resolve();
  wait.C({message:'Caution',severity:v.InputBoxValidationSeverity.Warning});
  wait.A('Stale');
  assert.equal(await pending,'C');
  assert.equal(sent.at(-1).action,'hide');
});

test('dynamic pickers maintain identity through refresh, buttons, hide and re-show',async()=>{
  const {vscode:v,receiveQuickEvent:event,sent} = host('receiveQuickEvent');
  const q=v.window.createQuickPick();
  const button={iconPath:new v.ThemeIcon('close'),tooltip:'Remove'};
  const items = [{label:'One',buttons:[button]},{label:'Two'}];
  q.items=items;
  q.buttons=[v.QuickInputButtons.Back];
  const log=[];
  q.onDidTriggerButton(b=>log.push(b));
  q.onDidTriggerItemButton(e=>log.push(e.item,e.button));
  q.onDidAccept(()=>log.push(q.selectedItems[0]));
  q.onDidChangeValue(value=>{q.items=[{label:value}];});
  q.onDidHide(()=>log.push('hide'));
  q.show();
  const {id,version} = sent[0];
  event({id,version,action:'button',button:0});
  event({id,version,action:'itemButton',item:0,button:0});
  event({id,version,action:'value',value:'Three'});
  event({id,version,action:'accept',indices:[1]});
  await Promise.resolve();
  const updated=sent.at(-1);
  assert.equal(updated.data.items[0].label,'Three');
  assert.notEqual(updated.version,version);
  event({id,version:updated.version,action:'accept',indices:[0]});
  event({id,action:'hide'});
  q.show();
  assert.notEqual(sent.at(-1).id,id);
  q.dispose();
  assert.deepEqual(log,[v.QuickInputButtons.Back,items[0],button,q.items[0],'hide','hide']);
});
test('message options never become actions and resolve the original selected item or modal close affordance',async()=>{
  const {vscode:{window:win},pendingUiRequests:requests,sent}=host('pendingUiRequests');
  const choice={title:'Open',result:{file:1}};
  const ok=win.showInformationMessage('Done',choice,'Cancel');
  const shown=sent.at(-1);
  assert.deepEqual(shown.items,['Open','Cancel']);
  requests.get(shown.id)(0);
  assert.equal(await ok,choice);
  const close={title:'No',isCloseAffordance:true};
  const question=win.showWarningMessage('Replace?',{modal:true,detail:'A file exists.'},'Yes',close);
  const modal=sent.at(-1);
  assert.equal(modal.modal,true);
  assert.equal(modal.detail,'A file exists.');
  assert.deepEqual(modal.items,['Yes','No']);
  requests.get(modal.id)(null);
  assert.equal(await question,close);
  const dismissed=win.showErrorMessage('Dismiss');
  requests.get(sent.at(-1).id)(null);
  assert.equal(await dismissed,undefined);
});

test('progress reporters return callback results and dispose cancellation sources even when the callback throws',async()=>{
  const {vscode:v,sent,activeProgress:active}=host('activeProgress');
  const result=v.window.withProgress({location:v.ProgressLocation.Notification,title:'Build',cancellable:true},
    (progress,token)=>new Promise(resolve=>{
      progress.report({message:'Checking',increment:43});
      token.onCancellationRequested(()=>resolve('cancelled'));
    }));
  const id=sent[0].id;
  assert.equal(sent.at(-1).increment,43);
  active.get(id).cancel();
  assert.equal(await result,'cancelled');
  assert.equal(sent.at(-1).type,'progressEnd');
  assert.equal(active.size,0);
  await assert.rejects(v.window.withProgress({location:10},()=>{throw new Error('test');}),/test/);
  assert.equal(sent.at(-1).type,'progressEnd');
});

test('status items retain command arguments, priorities and stacked status messages',async()=>{
  const {vscode:v,sent,statusClick}=host('statusClick');
  const calls=[];
  v.commands.registerCommand('test.status',arg=>calls.push(arg));
  const item=v.window.createStatusBarItem('project',v.StatusBarAlignment.Right,31);
  item.text='$(check) Ready';
  item.tooltip=new v.MarkdownString('Good');
  item.command={command:'test.status',arguments:[item]};
  item.show();
  await Promise.resolve();
  const event=sent.at(-1);
  assert.equal(event.right,true);
  assert.equal(event.priority,31);
  assert.equal(event.tooltip,'Good');
  statusClick(event.id);
  await Promise.resolve();
  assert.equal(calls[0],item);
  item.dispose();
  item.show();
  await Promise.resolve();
  assert.equal(sent.at(-1).type,'statusBarItemDisposed');
  const first=v.window.setStatusBarMessage('base');
  const second=v.window.setStatusBarMessage('next');
  await Promise.resolve();
  assert.equal(sent.at(-1).text,'next');
  second.dispose();
  await Promise.resolve();
  assert.equal(sent.at(-1).text,'base');
  first.dispose();
  assert.equal(sent.at(-1).type,'statusBarItemDisposed');
});
test('workspace edits preserve interleaved file operations, contents and review metadata', () => {
  const {vscode:v} = host();
  const edit=new v.WorkspaceEdit();
  const a=v.Uri.file('/one'), b=v.Uri.file('/two');
  const pos=new v.Position(0,0);
  const important={label:'Review replacements', needsConfirmation:true};
  edit.createFile(a,{contents:new Uint8Array([0, 1, 254, 255])});
  edit.insert(a,pos,'A',important);
  edit.insert(b,pos,'B');
  edit.insert(a,pos,'C');
  edit.renameFile(a,b,{overwrite:true},important);
  edit.deleteFile(a,{ignoreIfNotExists:true});
  edit.insert(b,pos,'D');
  const entries=edit._entries();
  assert.deepEqual(entries.map(x=>x.kind||x.file),['create','/one','/two','rename','delete','/two']);
  assert.equal(entries[0].options.contents,'AAH+/w==');
  assert.deepEqual(entries[1].operations.map(o=>o.value),['A','C']);
  assert.equal(entries[1].operations[0].metadata.label,'Review replacements');
  assert.equal(entries[3].metadata.needsConfirmation,true);
  assert.deepEqual(edit.get(b).map(x=>x.newText), ['B','D']);
  edit.set(b, [[v.TextEdit.setEndOfLine(v.EndOfLine.CRLF),important]]);
  assert.deepEqual(edit._entries().map(x=>x.kind||x.file),['create','/one','rename','delete','/two']);
  assert.equal(edit._entries().at(-1).operations[0].eol,2);
  edit.set(a,undefined);
  assert.equal(edit.size,1);
  assert.equal(edit.fileOperations().length,3);
});
test('lazy code actions retain originals, check filters and invalidate late queries', async () => {
  const {vscode:v,sent,queryCodeActions,resolveCodeAction,reviveCommandValue}=host('queryCodeActions,resolveCodeAction,reviveCommandValue');
  const file=path.join(__dirname,'action.ts');
  const range=new v.Range(0,2,0,6);
  let released, cancelled=false, resolveCount=0;
  const action=new v.CodeAction('Rename',v.CodeActionKind.RefactorRewrite);
  const sub=v.languages.registerCodeActionsProvider('typescript',{
    async provideCodeActions(doc,selection,ctx,token){
      assert.ok(range.isEqual(selection));
      if(ctx.triggerKind===2) {
        token.onCancellationRequested(()=>cancelled=true);
        await new Promise(r=>released=r);
      }
      return [action];
    },
    resolveCodeAction(item){
      assert.equal(action,item);
      resolveCount++;
      item.edit=new v.WorkspaceEdit();
      item.edit.replace(v.Uri.file(file),range,'name');
      item.command={command:'report',arguments:[v.Uri.file(file),range]};
    }
  },{providedCodeActionKinds:[v.CodeActionKind.Refactor]});
  const providerId=sent.at(-1).id;
  const req={providerId,file,text:'😀word',language:'typescript',range:range.toJSON()};
  const pending=queryCodeActions({...req,requestId:1,triggerKind:2});
  await queryCodeActions({...req,requestId:2,only:'quickfix'});
  assert.equal(cancelled,true);
  assert.deepEqual(sent.at(-1).actions,[]);
  released();
  await pending;
  await queryCodeActions({...req,requestId:3,only:'refactor'});
  const {resolve}=sent.at(-1).actions[0];
  assert.equal(resolveCount,0);
  await resolveCodeAction({...resolve,requestId:4});
  const result=sent.at(-1).action;
  assert.equal(resolveCount,1);
  assert.equal(result.entries[0].operations[0].value,'name');
  assert.ok(reviveCommandValue(result.command.arguments)[1].isEqual(range));
  assert.equal(sent.filter(msg=>msg.requestId===1).length,0);
  sub.dispose();
  await resolveCodeAction({...resolve,requestId:5});
  assert.equal(sent.at(-1).action,null);
});
test('task providers keep folder scope, quoted arguments, metadata and cancellation independent', async () => {
  const {vscode:v,sent,receiveTask,decodeTask,taskValue}=host('receiveTask,decodeTask,taskValue');
  const scope=v.workspace.workspaceFolders[0];
  const t=new v.Task({type:'demo',key:'n'},scope,'Sample','Example',new v.ShellExecution(
    'sample',[{value:'one two',quoting:v.ShellQuoting.Strong}],{cwd:scope.uri,env:{MODE:'test'}}),'$sample');
  t.group=v.TaskGroup.Build;
  t.presentationOptions={reveal:v.TaskRevealKind.Never,panel:v.TaskPanelKind.Dedicated};
  t.detail='Includes options';
  const token=v.tasks.registerTaskProvider('demo',{
    provideTasks(){return [t]},
    resolveTask(task){task.execution=new v.ProcessExecution('tool',{cwd:scope.uri.fsPath});return task;}
  });
  const config={...taskValue(t),execution:undefined,origin:'local',name:'override'};
  await receiveTask({type:'taskCollect',id:7,kind:'demo',configured:[config]});
  const result=sent.at(-1);
  assert.equal(result.type,'taskCatalog');
  assert.equal(result.items.length,2);
  const [built,configured]=result.items.map(decodeTask);
  assert.equal(built.scope,scope);
  assert.equal(built.group.id,'build');
  assert.equal(built.presentationOptions.panel,2);
  assert.equal(built.presentationOptions.reveal,3);
  assert.equal(built.execution.options.cwd,scope.uri.fsPath);
  assert.deepEqual(built.problemMatchers,['$sample']);
  assert.deepEqual(built.execution.args,[{value:'one two',quoting:2}]);
  assert.equal(configured.execution.process,'tool');
  assert.equal(result.items[1].configured,'local');
  token.dispose();
  let cancelled=false;
  v.tasks.registerTaskProvider('demo',{provideTasks(token){
    return new Promise(resolve=>token.onCancellationRequested(()=>{cancelled=true;resolve([t])}));
  }});
  const pending=receiveTask({type:'taskCollect',id:9,kind:'demo'});
  receiveTask({type:'taskCollectCancel',id:9});
  await pending;
  assert.ok(cancelled);
  assert.ok(!sent.some(msg=>msg.type==='taskCatalog' && msg.id===9));
});
test('task promise and process events share one handle and expose the real exit status', async () => {
  const {vscode:v,sent,receiveTask,taskValue}=host('receiveTask,taskValue');
  const task=new v.Task({type:'test'},v.TaskScope.Workspace,'Run','Tests',new v.ProcessExecution('node',['script.js']),[]);
  const rows=[];
  v.tasks.onDidStartTask(({execution})=>rows.push(['start',execution,v.tasks.taskExecutions.length]));
  v.tasks.onDidStartTaskProcess(({execution,processId})=>rows.push(['pid',execution,processId]));
  v.tasks.onDidEndTaskProcess(({execution,exitCode})=>rows.push(['exit',execution,exitCode]));
  v.tasks.onDidEndTask(({execution})=>rows.push(['end',execution,v.tasks.taskExecutions.length]));
  const request=v.tasks.executeTask(task);
  receiveTask({type:'taskResponse',id:sent.at(-1).id,execution:81});
  const handle=await request;
  assert.equal(handle.task,task);
  assert.deepEqual(rows,[]);
  receiveTask({type:'taskStart',id:81,task:taskValue(task)});
  receiveTask({type:'taskProcess',id:81,pid:281});
  handle.terminate();
  assert.equal(sent.at(-1).execution,81);
  receiveTask({type:'taskExit',id:81,code:7});
  receiveTask({type:'taskEnd',id:81});
  assert.deepEqual(rows,[['start',handle,1],['pid',handle,281],['exit',handle,7],['end',handle,0]]);
  assert.equal(v.tasks.taskExecutions.length,0);
  const bad=v.tasks.executeTask(task);
  receiveTask({type:'taskResponse',id:sent.at(-1).id,error:'unknown provider'});
  await assert.rejects(bad,/unknown provider/);
  assert.deepEqual(await v.tasks.fetchTasks({version:'0.1.0'}),[]);
});
test('custom tasks distinguish host ownership and detach after the pseudoterminal exits', async () => {
  const {vscode:v,sent,receiveTask,taskValue,decodeTask,terminalById}=host('receiveTask,taskValue,decodeTask,terminalById');
  const written=new v.EventEmitter(),closed=new v.EventEmitter();
  let opened=0,stopped=0;
  const local=new v.Task({type:'custom'},v.TaskScope.Workspace,'Run','Provider',
    new v.CustomExecution(async def=>({
      onDidWrite:written.event,onDidClose:closed.event,
      open(size){assert.equal(size.columns,80);assert.equal(def.target,'resolved');opened++},
      close(){stopped++}
    })));
  const wire=taskValue(local);
  const other=decodeTask({...wire,owner:'other.host'});
  await assert.rejects(other.execution.callback(),/another extension/);
  taskValue(other);
  await receiveTask({type:'taskOpen',key:wire.execution.key,definition:{target:'resolved'},
    terminal:{id:33,name:'Run',columns:80,rows:30,ready:true}});
  assert.equal(opened,1);
  assert.equal(sent.at(-1).action,'taskOpened');
  written.fire('example');
  assert.equal(sent.at(-1).text,'example');
  closed.fire(7);
  assert.equal(sent.at(-1).action,'exit');
  assert.equal(sent.at(-1).code,7);
  terminalById.get(33)._close(3);
  written.fire('stale');
  assert.equal(sent.at(-1).action,'exit');
  assert.equal(stopped,0);
});
test('debuggers resolve before and after substitution and cancel a pending launch',async()=>{
  const {vscode:v,sent,receiveDebug}=host('receiveDebug');
  const folder=v.workspace.workspaceFolders[0];
  const records=[];
  let cancelled=false;
  const registration=v.debug.registerDebugConfigurationProvider('demo',{
    provideDebugConfigurations(root){assert.equal(root,folder);return [{name:'Initial',type:'demo',request:'launch'}];},
    async resolveDebugConfiguration(root,config,token){
      records.push([root,config.file]);
      if (config.defer) return new Promise(resolve=>token.onCancellationRequested(()=>{cancelled=true;resolve(config);}));
      return {...config,stage:1};
    },
    resolveDebugConfigurationWithSubstitutedVariables(root,config){records.push([root,config.file]);return {...config,stage:2};}
  });
  const ask=(id,phase,configuration)=>receiveDebug({type:'debugPrepare',id,phase,configuration,kind:'demo',trigger:1,folder:folder.uri.fsPath});
  await ask(1,'initial');
  assert.equal(sent.at(-1).configurations[0].name,'Initial');
  await ask(2,'resolve',{file:'${workspaceFolder}/file'});
  assert.equal(sent.at(-1).configuration.stage,1);
  await ask(3,'substitute',{file:'resolved/file',stage:1});
  assert.equal(sent.at(-1).configuration.stage,2);
  assert.deepEqual(records,[[folder,'${workspaceFolder}/file'],[folder,'resolved/file']]);
  const later=ask(4,'resolve',{defer:true});
  receiveDebug({type:'debugCancel',id:4});
  await later;
  assert.equal(cancelled,true);
  assert.ok(!sent.some(m=>m.type==='debugPrepared'&&m.id===4));
  registration.dispose();
  await ask(5,'initial');
  assert.deepEqual(sent.at(-1).configurations,[]);
});
test('an inline debug adapter, tracker and UI share session identity until disposal',async()=>{
  const {vscode:v,sent,receiveDebug}=host('receiveDebug');
  const d=v.debug,log=[];
  const events=new v.EventEmitter();
  const folder=v.workspace.workspaceFolders[0];
  const info={id:'s1',name:'Example',kind:'demo',folder:folder.uri.fsPath,configuration:{request:'launch'}};
  let first;
  const factory=d.registerDebugAdapterDescriptorFactory('demo',{
    createDebugAdapterDescriptor(session,exe){
      first=session;
      assert.equal(first.workspaceFolder,folder);
      assert.equal(exe.command,'tool');
      return new v.DebugAdapterInlineImplementation({
        onDidSendMessage:events.event,
        handleMessage(message){
          log.push(['handle',message.command]);
          events.fire({type:'response',command:message.command,request_seq:message.seq,success:true});
        },
        dispose(){log.push(['disposed']);}
      });
    }
  });
  assert.throws(()=>d.registerDebugAdapterDescriptorFactory('demo',{}),/already registered/);
  d.registerDebugAdapterTrackerFactory('*',{createDebugAdapterTracker(session){
    assert.equal(session,first);
    return {
      onWillStartSession(){log.push(['will start']);},
      onWillReceiveMessage(m){log.push(['in',m.command]);},
      onDidSendMessage(m){log.push(['out',m.command]);},
      onWillStopSession(){log.push(['stop']);}
    };
  }});
  d.onDidStartDebugSession(session=>log.push(['started',session===first,d.activeDebugSession===session]));
  d.onDidTerminateDebugSession(session=>log.push(['ended',session===first,d.activeDebugSession===session]));
  d.onDidReceiveDebugSessionCustomEvent(event=>log.push([event.event,event.body.value,event.session===first]));
  await receiveDebug({type:'debugPrepare',kind:'demo',phase:'descriptor',id:10,session:info,executable:{command:'tool'}});
  assert.deepEqual(sent.at(-1).descriptor,{kind:'inline'});
  await receiveDebug({type:'debugPrepare',kind:'demo',phase:'track',id:11,session:info});
  receiveDebug({type:'debugProtocol',session:info.id,direction:'in',inline:true,items:[{command:'initialize',seq:1}]});
  assert.equal(sent.at(-1).message.request_seq,1);
  receiveDebug({type:'debugStart',session:info});
  receiveDebug({type:'debugFocus',session:info.id,threadId:7,frameId:9});
  assert.equal(d.activeStackItem.session,first);
  assert.equal(d.activeStackItem.frameId,9);
  receiveDebug({type:'debugCustom',session:info.id,event:'demoEvent',body:{value:12}});
  const reply=first.customRequest('ping',{x:5});
  const request=sent.at(-1);
  assert.equal(request.session,info.id);
  assert.equal(request.command,'ping');
  receiveDebug({type:'debugResult',id:request.id,result:{ok:true}});
  assert.deepEqual(await reply,{ok:true});
  receiveDebug({type:'debugEnd',session:info.id});
  const count=sent.length;
  events.fire({type:'response'});
  assert.equal(sent.length,count);
  assert.equal(d.activeDebugSession,undefined);
  assert.equal(d.activeStackItem,undefined);
  assert.deepEqual(log,[['will start'],['in','initialize'],['handle','initialize'],['out','initialize'],
    ['started',true,true],['demoEvent',12,true],['stop'],['disposed'],['ended',true,true]]);
  factory.dispose();
});
test('breakpoints ignore stale snapshots while adds and removes are in flight',()=>{
  const {vscode:v,sent,receiveDebug}=host('receiveDebug');
  const bp=new v.SourceBreakpoint(new v.Location(v.Uri.file('/tmp/original'),new v.Position(1,6)),true,'value > 0','4','point');
  const changes=[];
  v.debug.onDidChangeBreakpoints(e=>changes.push([e.added.length,e.removed.length,e.changed.length]));
  v.debug.addBreakpoints([bp]);
  const add=sent.at(-1);
  assert.equal(add.items[0].line,2);
  assert.equal(add.items[0].column,7);
  receiveDebug({type:'debugPoints',items:[]});
  assert.equal(v.debug.breakpoints[0],bp);
  receiveDebug({type:'debugPointsAck',id:add.id});
  receiveDebug({type:'debugPoints',items:add.items});
  receiveDebug({type:'debugPoints',items:[{...add.items[0],line:3}]});
  assert.equal(bp.location.range.start.line,2);
  v.debug.removeBreakpoints([bp]);
  receiveDebug({type:'debugPoints',items:add.items});
  receiveDebug({type:'debugPointsAck',id:sent.at(-1).id});
  receiveDebug({type:'debugPoints',items:[]});
  assert.deepEqual(v.debug.breakpoints,[]);
  assert.deepEqual(changes,[[1,0,0],[0,0,1],[0,1,0]]);
});
test('editor decorations preserve view identity, range options, hover and disposal', () => {
  const {vscode:v,updateEditors,sent}=host('updateEditors');
  const file = path.join(__dirname,'sample.ts');
  const row = view => ({view,column:view,file,selections:[new v.Selection(0,0,0,0)]});
  updateEditors({documents:[{file,language:'typescript',text:'a😀b',version:2}],editors:[row(1),row(2)],active:1});
  const [left,right] = v.window.visibleTextEditors;
  const style = v.window.createTextEditorDecorationType({
    rangeBehavior:v.DecorationRangeBehavior.OpenClosed,overviewRulerLane:v.OverviewRulerLane.Full,
    color:new v.ThemeColor('editorWarning.foreground'),light:{color:'#802200'},after:{contentText:'!'}
  });
  assert.equal(sent.at(-1).type,'defineDecorations');
  assert.deepEqual(sent.at(-1).options,{rangeBehavior:2,overviewRulerLane:7,color:{id:'editorWarning.foreground'},
    light:{color:'#802200'},after:{contentText:'!'}});
  const range = new v.Range(0,1,0,3);
  left.setDecorations(style,[range]);
  assert.equal(sent.at(-1).view,1);
  assert.equal(sent.at(-1).items[0].range.end.character,3);
  right.setDecorations(style,[{range,hoverMessage:[new v.MarkdownString('**a**'),'b'],
    renderOptions:{after:{contentText:'(emoji)',margin:'0 1em'}}}]);
  assert.equal(sent.at(-1).file,file);
  assert.equal(sent.at(-1).key,style.key);
  assert.equal(sent.at(-1).version,2);
  assert.equal(sent.at(-1).view,2);
  assert.equal(sent.at(-1).items[0].hover,'**a**\n\nb');
  assert.equal(sent.at(-1).items[0].options.after.margin,'0 1em');
  assert.throws(()=>right.setDecorations(style,[{}]));
  left.setDecorations(style,[]);
  assert.deepEqual(sent.at(-1).items,[]);
  updateEditors({editors:[row(1)],active:1});
  const n=sent.length;
  right.setDecorations(style,[range]);
  style.dispose(); style.dispose();
  left.setDecorations(style,[range]);
  assert.equal(sent.length,n+1);
  assert.deepEqual(sent.at(-1),{type:'disposeDecorations',key:style.key});
});
test('hover requests preserve Markdown, signatures, ranges and independent cancellation', async () => {
  const {vscode:v,sent,queryHover,updateEditors}=host('queryHover,updateEditors');
  const file=path.join(__dirname,'hover.ts');
  updateEditors({documents:[{file,language:'typescript',version:8,text:'😀name'}]});
  const releases=[];
  let cancelled=0;
  const registration=v.languages.registerHoverProvider('typescript',{provideHover(doc,pos,token) {
    assert.equal(doc.getText(),'😀name');
    assert.equal(pos.character,2);
    token.onCancellationRequested(()=>cancelled++);
    return new Promise(resolve=>releases.push(resolve));
  }});
  const providerId=sent.at(-1).id;
  const msg={providerId,file,version:8,line:0,character:2};
  const a=queryHover({...msg,requestId:1});
  const b=queryHover({...msg,requestId:2});
  assert.equal(cancelled,1);
  releases[0](new v.Hover('stale'));
  releases[1](new v.Hover([{language:'ts',value:'let a: number'},new v.MarkdownString('**message**')],new v.Range(0,2,0,6)));
  await Promise.all([a,b]);
  const results=sent.filter(m=>m.type==='hoverResult');
  assert.equal(results.length,1);
  assert.deepEqual(results[0].contents,[{language:'ts',value:'let a: number'},{kind:'markdown',value:'**message**'}]);
  assert.equal(results[0].range.start.character,2);
  assert.equal(results[0].providerId,providerId);
  const c=queryHover({...msg,requestId:3});
  registration.dispose();
  assert.equal(cancelled,2);
  releases[2](undefined);
  await c;
  assert.equal(sent.filter(m=>m.type==='hoverResult').length,1);
});
test('signature help carries selected overloads, offset pairs, trigger metadata and cancellation', async()=>{
  const {vscode:v,updateEditors,sent,querySignature}=host('updateEditors,querySignature');
  const file=path.join(__dirname,'sig.ts');
  updateEditors({documents:[{file,language:'typescript',version:4,text:'foo(🤔,'}]});
  const trace=[];
  const sub=v.languages.registerSignatureHelpProvider('typescript',{
    provideSignatureHelp(doc,pos,token,context) {
      trace.push(context);
      if (trace.length===3) return new Promise(resolve=>token.onCancellationRequested(()=>resolve()));
      const sig=new v.SignatureInformation('foo(🤔, age)',new v.MarkdownString('**example**'));
      sig.parameters=[new v.ParameterInformation([4,6],'plain'),new v.ParameterInformation('age','*age*')];
      const help=new v.SignatureHelp();
      help.signatures=[sig,sig];
      help.activeSignature=1;
      help.activeParameter=1;
      return help;
    }
  },{triggerCharacters:['(','，'],retriggerCharacters:[',']});
  const {id:providerId,triggerCharacters,retriggerCharacters}=sent.at(-1);
  assert.deepEqual(triggerCharacters,['(','，']);
  assert.deepEqual(retriggerCharacters,[',']);
  const query={providerId,file,version:4,line:0,character:7};
  await querySignature({...query,requestId:10,context:{triggerKind:1,isRetrigger:false}});
  const {result}=sent.at(-1);
  assert.equal(result.activeSignature,1);
  assert.deepEqual(result.signatures[0].parameters[0].label,[4,6]);
  assert.deepEqual(result.signatures[1].parameters[1].documentation,{kind:'plaintext',value:'*age*'});
  await querySignature({...query,requestId:11,context:{triggerKind:2,triggerCharacter:',',isRetrigger:true,activeSignatureHelp:result}});
  const previous=trace[1].activeSignatureHelp;
  assert.equal(trace[1].triggerKind,v.SignatureHelpTriggerKind.TriggerCharacter);
  assert.ok(previous instanceof v.SignatureHelp);
  assert.equal(previous.activeSignature,1);
  assert.ok(previous.signatures[1] instanceof v.SignatureInformation);
  assert.ok(previous.signatures[1].documentation instanceof v.MarkdownString);
  assert.ok(previous.signatures[0].parameters[1] instanceof v.ParameterInformation);
  assert.equal(previous.signatures[0].parameters[1].documentation,'*age*');
  const pending=querySignature({...query,requestId:12});
  sub.dispose();
  await pending;
  assert.deepEqual(sent.filter(e=>e.type==='signatureResult').map(e=>e.requestId),[10,11]);
  v.languages.registerSignatureHelpProvider('typescript',{},'(',':');
  assert.deepEqual(sent.at(-1).triggerCharacters,['(',':']);
});
