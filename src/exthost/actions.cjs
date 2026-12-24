// Keep provider-owned CodeAction objects alive through lazy resolution.
// Each provider retains at most one query, including a cancellation token.
const actionQueries=new Map();
function cancelActionQuery(providerId,requestId) {
  const query=actionQueries.get(providerId);
  if (!query || (requestId!=null && query.id!==requestId)) return;
  actionQueries.delete(providerId);
  query.source.cancel();
  query.source.dispose();
  query.result?.dispose?.();
}
function serializeCodeAction(item,query,index) {
  const direct=typeof item.command==='string';
  const command=direct ? item : item.command;
  const resolve=!direct && !item.edit && !item.disabled && typeof query.entry.provider.resolveCodeAction==='function';
  return {
    title:item.title,kind:item.kind?.value ?? item.kind ?? '',
    disabled:item.disabled?.reason, preferred:!!item.isPreferred,
    entries:workspaceEntries(item.edit),
    command:command?.command ? {command:command.command, arguments:encodeCommandValue(command.arguments || [])} : undefined,
    resolve:resolve && index!=null ? {index,providerId:query.providerId,original:query.id} : undefined
  };
}
async function queryCodeActions(message) {
  const {requestId,providerId}=message;
  const respond=actions=>send({type:'codeActionResult',requestId,providerId,actions});
  cancelActionQuery(providerId);
  const entry=matchingProvider(codeActionProviders,message);
  if (!entry?.provider?.provideCodeActions) return respond([]);
  const query={entry,providerId,id:requestId,source:new CancellationTokenSource(),items:[]};
  actionQueries.set(providerId,query);
  try {
    const doc=getDocument(message);
    const range=Range.of(message.range);
    const diagnostics=getDiagnostics(doc.uri).filter(d=>range.intersection(d.range));
    if (!diagnostics.length) {
      for (const d of message.diagnostics || []) diagnostics.push(fromDiagnostic({...d,severity:Math.max(0,(d.severity||1)-1)}));
    }
    const only=message.only ? new CodeActionKind(message.only) : undefined;
    const kinds=entry.options[0]?.providedCodeActionKinds;
    if (only && kinds?.length && !kinds.some(kind=>only.intersects(kind))) return respond([]);
    const result=await entry.provider.provideCodeActions(doc,range,{diagnostics,only,triggerKind:message.triggerKind || 1},query.source.token);
    if (query.source.token.isCancellationRequested) {result?.dispose?.();return;}
    query.result=result;
    query.items=Array.isArray(result)?result:result?.actions || [];
    respond(query.items.map((item,index)=>serializeCodeAction(item,query,index)));
  } catch (error) {
    if (!query.source.token.isCancellationRequested) respond([]);
  }
}
async function resolveCodeAction(message) {
  const {providerId,requestId,original,index}=message;
  const query=actionQueries.get(providerId);
  const respond=action=>send({type:'codeActionResolved',requestId,providerId,action});
  if (!query || query.id!==original || !query.items[index]) return respond(null);
  try {
    const item=query.items[index];
    const result=await query.entry.provider.resolveCodeAction(item,query.source.token);
    if (!query.source.token.isCancellationRequested) respond(serializeCodeAction(result || item,query));
  } catch (error) {
    if (!query.source.token.isCancellationRequested) respond(null);
  }
}
