// Language selectors use the same scores as vscode.languages.match.
// A matching wildcard is weaker than an exact scheme, language or pattern.
const knownLanguages = new Set([
  'plaintext','rust','typescript','typescriptreact','javascript','javascriptreact','python','json',
  'jsonc','markdown','html','css','scss','less','toml','yaml','shellscript','cpp','c','csharp',
  'go','java','php','xml','sql','lua','ruby','swift','kotlin','powershell','dockerfile','diff'
]);
const selectorPatterns = new WeakMap();
function matchSelector(selector,document) {
  if (Array.isArray(selector)) return selector.reduce((score,filter) => Math.max(score,matchSelector(filter,document)),0);
  if (typeof selector === 'string') return selector === '*' ? 5 : selector === document.languageId ? 10 : 0;
  if (!selector || typeof selector !== 'object') return 0;
  let score = 0;
  for (const [field,value] of [['language',document.languageId],['scheme',document.uri.scheme],['notebookType',document.notebook?.notebookType]]) {
    if (selector[field] == null) continue;
    if (value == null) return 0;
    if (selector[field] === '*') score = Math.max(score,5);
    else if (selector[field] === value) score = 10;
    else return 0;
  }
  if (selector.pattern) {
    let match = selectorPatterns.get(selector);
    if (!match) { match = resourceGlob(selector.pattern); selectorPatterns.set(selector,match); }
    if (!match(document.uri)) return 0;
    score = 10;
  }
  return score;
}
vscode.languages.match = matchSelector;
vscode.languages.getLanguages = async () => {
  const ids = new Set(knownLanguages);
  for (const doc of documents.values()) ids.add(doc.languageId);
  for (const pkg of vscode.extensions.all) {
    for (const item of pkg.packageJSON.contributes?.languages || []) if (item.id) ids.add(item.id);
  }
  return [...ids];
};

for (const [method,kind,providers] of [
  ['CompletionItem','Completion',completionProviders], ['CodeActions','CodeAction',codeActionProviders],
  ['Rename','Rename',renameProviders], ['Reference','Reference',referenceProviders],
  ['Definition','Definition',definitionProviders], ['DocumentSymbol','DocumentSymbol',documentSymbolProviders],
  ['Hover','Hover',hoverProviders], ['DocumentFormattingEdit','Formatting',formattingProviders]
]) {
  vscode.languages['register'+method+'Provider'] = (selector,provider,...options) => {
    const id=nextProviderId++;
    const languages=[].concat(selector).map(s=>typeof s === 'string' ? s : s?.language || '*');
    providers.set(id,{selector,provider,languages,options});
    send({type:'register'+kind+'Provider',id,languages});
    return makeDisposable(() => {
      if (kind==='CodeAction') cancelActionQuery(id);
      if (kind==='Hover') cancelPositionQuery(id);
      providers.delete(id);
      send({type:'unregister'+kind+'Provider',id});
    });
  };
}
function matchingProvider(registry,message) {
  const entry = registry.get(message.providerId);
  return entry && matchSelector(entry.selector,getDocument(message)) ? entry : undefined;
}

class InlineCompletionItem {
  constructor(insertText,range,command) { Object.assign(this,{insertText,range,command}); }
}
class InlineCompletionList {
  constructor(items) { this.items=items; }
}
class CodeLens {
  constructor(range,command) { Object.assign(this,{range,command}); }
  get isResolved() { return !!this.command; }
}
class FoldingRange {
  constructor(start,end,kind) { Object.assign(this,{start,end,kind}); }
}
class InlayHint {
  constructor(position,label,kind) { Object.assign(this,{position,label,kind}); }
}
class InlayHintLabelPart {
  constructor(value) { this.value=value; }
}
Object.assign(vscode,{
  InlineCompletionItem,InlineCompletionList,CodeLens,FoldingRange,InlayHint,InlayHintLabelPart,
  FoldingRangeKind:{Comment:1,Imports:2,Region:3},InlayHintKind:{Type:1,Parameter:2},
  InlineCompletionTriggerKind:{Invoke:0,Automatic:1}
});

// A provider owns at most one current request per visible document. Keep
// commands in the owning JS context so arguments can contain local objects.
const editorProviders = new Map();
let editorRequest = 0;
function stopFeature(state,clear) {
  clearTimeout(state.timer);
  state.source.dispose(true);
  state.result?.dispose?.();
  if (clear && state.sent) send({...state.header,items:[]});
}
function registerEditorProvider(kind,event) {
  return (selector,provider) => {
    const entry = {selector,provider,kind,id:nextProviderId++,previous:new Map()};
    editorProviders.set(entry.id,entry);
    const subscription = provider[event]?.(() => updateFeature(entry,new Set(),true));
    updateFeature(entry,new Set());
    return makeDisposable(() => {
      subscription?.dispose();
      editorProviders.delete(entry.id);
      for (const state of entry.previous.values()) stopFeature(state,true);
      entry.previous.clear();
    });
  };
}
Object.assign(vscode.languages,{
  registerCodeLensProvider:registerEditorProvider('lens','onDidChangeCodeLenses'),
  registerInlayHintsProvider:registerEditorProvider('hints','onDidChangeInlayHints'),
  registerFoldingRangeProvider:registerEditorProvider('folds','onDidChangeFoldingRanges'),
  registerInlineCompletionItemProvider:registerEditorProvider('inline','onDidChangeInlineCompletions')
});

function updateFeatures(changed = new Set(), trigger) {
  for (const entry of editorProviders.values()) {
    if (!trigger || trigger === entry.kind) updateFeature(entry,changed,!!trigger);
  }
}
function updateFeature(entry,changed,force = false) {
  const {previous,kind,selector} = entry;
  const current = new Set();
  const inline = kind === 'inline';
  const config = getConfiguration('editor');
  const pref = config.get({lens:'codeLens',hints:'inlayHints.enabled',inline:'inlineSuggest.enabled',folds:'folding'}[kind]);
  const visible = (pref === false || pref === 'off') ? [] : inline ? [activeEditor].filter(Boolean) : visibleEditors;
  for (const editor of visible) {
    const doc = editor.document, file=doc._key;
    if (current.has(file) || !matchSelector(selector,doc)) continue;
    current.add(file);
    const position = editor.selection.active;
    const previousState = previous.get(file);
    const ranges = visible.filter(e => e.document === doc).flatMap(e=>e.visibleRanges);
    const start = Math.max(0,Math.min(...ranges.map(range=>range.start.line),doc.lineCount-1)-10);
    const end = Math.min(doc.lineCount-1,Math.max(0,...ranges.map(range=>range.end.line))+10);
    const signature = [doc.version,inline ? [editor._view,position.line,position.character].join('/') :
      kind==='hints' ? [start,end].join('/') : ''].join(':');
    if (!force && previousState?.signature === signature) continue;
    if (previousState) {
      stopFeature(previousState,inline);
      previous.delete(file);
    }
    if (inline && (!editor.selection.isEmpty || (!force && !changed.has(doc)))) continue;
    const header = {type:'editorFeatures',kind,id:entry.id,request:++editorRequest,file,version:doc.version,
      view:editor._view,position:inline ? position : undefined};
    const state = {header,signature,source:new CancellationTokenSource(),commands:[]};
    previous.set(file,state);
    state.timer = setTimeout(async () => {
      const token=state.source.token;
      let items=[];
      try {
        const range=new Range(new Position(start,0),doc.lineAt(end).range.end);
        items=await provideFeatures(entry,state,doc,range,position,force,token);
      } catch (error) { if (!token.isCancellationRequested && !(error instanceof CancellationError)) reportError(error); }
      if (token.isCancellationRequested || previous.get(file) !== state || doc.version !== header.version) return;
      state.sent=true;
      send({...header,items});
    }, inline && !force ? 100 : 20);
  }
  for (const [file,state] of previous) {
    if (!current.has(file)) { stopFeature(state,true); previous.delete(file); }
  }
}
const editorChanges = new Set();
textDocumentEmitter.event(event => editorChanges.add(event.document));
configurationChanges.event(() => {
  for (const entry of editorProviders.values()) updateFeature(entry,new Set(),entry.kind!=='inline');
});
function refreshFeatures(){
  updateFeatures(editorChanges);
  editorChanges.clear();
}
function featureCommand(message) {
  const state=editorProviders.get(message.id)?.previous.get(message.file);
  if (!state || message.request!==state.header.request) return;
  const action=state.commands[message.index];
  if (action?.command) runCommand(action.command,action.arguments).catch(reportError);
}
function featureLabel(value) { return typeof value === 'string' ? value : value?.value || ''; }
async function provideFeatures(entry,state,doc,range,position,explicit,token) {
  const provider=entry.provider;
  const action=command => command?.command ? state.commands.push(command)-1 : undefined;
  if (entry.kind==='folds') {
    const result=await provider.provideFoldingRanges(doc,{},token);
    return (result || []).slice(0,10000).map(item=>[item.start,item.end]);
  }
  if (entry.kind==='hints') {
    const result=await provider.provideInlayHints(doc,range,token);
    return (result || []).slice(0,3000).map(item=>({
      position:item.position,kind:item.kind,label:Array.isArray(item.label)?item.label.map(featureLabel).join(''):featureLabel(item.label),
      left:!!item.paddingLeft,right:!!item.paddingRight,tooltip:featureLabel(item.tooltip),
      action:action(Array.isArray(item.label) && item.label.find(part=>part.command)?.command)
    }));
  }
  if (entry.kind==='lens') {
    const result=await provider.provideCodeLenses(doc,token);
    const items=[];
    for (let item of (result || []).slice(0,3000)) {
      if (token.isCancellationRequested) break;
      if (!item.command && provider.resolveCodeLens) item=await provider.resolveCodeLens(item,token) || item;
      if (item.command) items.push({position:item.range.start,label:item.command.title,
        tooltip:item.command.tooltip,action:action(item.command)});
    }
    return items;
  }
  const result=await provider.provideInlineCompletionItems(doc,position,{triggerKind:explicit ? 0 : 1},token);
  if (token.isCancellationRequested) { result?.dispose?.(); return []; }
  state.result=result;
  return (Array.isArray(result)?result:result?.items || []).slice(0,30).map(item=>{
    const span=item.range || doc.getWordRangeAtPosition(position) || new Range(position,position);
    return {range:span,text:featureLabel(item.insertText),snippet:item.insertText instanceof SnippetString,
      filterText:item.filterText,action:action(item.command)};
  });
}
// Each registered hover provider receives a real cancellation token. A
// slower provider can contribute alongside faster and empty responses.
// Every registered language provider has a distinct id, even when its
// selector and trigger characters are identical to an earlier provider.
const positionQueries = new Map();
function cancelPositionQuery(id,requestId) {
  const current=positionQueries.get(id);
  if (!current || (requestId!=null && requestId!==current.request)) return;
  positionQueries.delete(id);
  current.source.dispose(true);
}
function hoverPart(item) {
  if (typeof item === 'string') return {kind:'markdown',value:item};
  const value=item?.value ?? item?.code;
  if (typeof value !== 'string') return undefined;
  if (typeof item.language==='string') return {language:item.language,value};
  return {kind:'markdown',value};
}
async function positionQuery(message,registry,defaults,provide) {
  const {providerId,requestId}=message;
  cancelPositionQuery(providerId);
  const source = new CancellationTokenSource();
  const query={request:requestId,source};
  positionQueries.set(providerId,query);
  const response={requestId,providerId,...defaults};
  try {
    const entry=matchingProvider(registry,message);
    if (!entry?.provider) return;
    const doc=getDocument(message);
    if (message.version!=null && doc.version!==message.version) return;
    const position=new Position(message.line,message.character);
    await provide(response,entry.provider,doc,position,source.token);
  } catch (error) {
    if (!source.token.isCancellationRequested && !(error instanceof CancellationError)) reportError(error);
  } finally {
    if (positionQueries.get(providerId)===query) {
      positionQueries.delete(providerId);
      source.dispose();
      send(response);
    }
  }
}
function queryHover(message) {
  return positionQuery(message,hoverProviders,{type:'hoverResult',contents:[]},async(response,provider,doc,pos,token)=>{
    const hover=await provider.provideHover?.(doc,pos,token);
    if (!hover) return;
    if (Range.isRange(hover.range)) response.range=rangeValue(hover.range);
    const raw=Array.isArray(hover.contents)?hover.contents:[hover.contents];
    response.contents=raw.slice(0,64).map(hoverPart).filter(item=>item?.value);
  });
}
