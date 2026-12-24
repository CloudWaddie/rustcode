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
