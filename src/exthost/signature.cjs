// Signature and parameter documentation use plain text for strings. Only
// MarkdownString values opt into formatting. Offset pairs refer to UTF-16.
class SignatureHelp {
  constructor() { this.signatures=[]; this.activeSignature=0; this.activeParameter=0; }
}
class SignatureInformation {
  constructor(label,documentation) { Object.assign(this,{label,documentation,parameters:[]}); }
}
class ParameterInformation {
  constructor(label,documentation) { Object.assign(this,{label,documentation}); }
}
Object.assign(vscode,{ SignatureHelp,SignatureInformation,ParameterInformation,
  SignatureHelpTriggerKind:{Invoke:1,TriggerCharacter:2,ContentChange:3} });

const signatureProviders = new Map();
vscode.languages.registerSignatureHelpProvider = (selector,provider,...options) => {
  const id=nextProviderId++;
  const languages=[].concat(selector).map(s=>typeof s === 'string' ? s : s?.language || '*');
  const metadata=typeof options[0]==='object' ? options[0] : {triggerCharacters:options};
  const strings=values=>Array.isArray(values)?values.filter(v=>typeof v==='string' && v.length>0):[];
  signatureProviders.set(id,{selector,provider,languages});
  send({type:'registerSignatureProvider',id,languages,triggerCharacters:strings(metadata?.triggerCharacters),
    retriggerCharacters:strings(metadata?.retriggerCharacters)});
  return makeDisposable(()=>{
    cancelPositionQuery(id);
    signatureProviders.delete(id);
    send({type:'unregisterSignatureProvider',id});
  });
};

function signatureDoc(text) {
  if (typeof text==='string') return {kind:'plaintext',value:text};
  if (typeof text?.value==='string') return {kind:'markdown',value:text.value};
}
function reviveSignatures(data) {
  if (!Array.isArray(data?.signatures)) return undefined;
  const doc=d=>d?.kind==='markdown'?new MarkdownString(d.value):d?.value??d;
  const help=new SignatureHelp();
  help.activeSignature=data.activeSignature??0;
  help.activeParameter=data.activeParameter??0;
  help.signatures=data.signatures.map(s=>{
    const sig=new SignatureInformation(s.label,doc(s.documentation));
    sig.parameters=(s.parameters||[]).map(p=>new ParameterInformation(p.label,doc(p.documentation)));
    if (s.activeParameter!=null) sig.activeParameter=s.activeParameter;
    return sig;
  });
  return help;
}
function querySignature(message) {
  return positionQuery(message,signatureProviders,{type:'signatureResult'},async(response,provider,doc,pos,token)=>{
    const context=message.context || {};
    const help=await provider.provideSignatureHelp?.(doc,pos,token,{
      triggerKind:context.triggerKind||1,
      triggerCharacter:context.triggerCharacter??undefined,
      isRetrigger:!!context.isRetrigger,
      activeSignatureHelp:reviveSignatures(context.activeSignatureHelp)
    });
    if (!Array.isArray(help?.signatures) || !help.signatures.length) return;
    response.result={
      activeSignature:help.activeSignature??0, activeParameter:help.activeParameter??0,
      signatures:help.signatures.slice(0,256).filter(s=>typeof s?.label==='string').map(s=>({
        label:s.label,documentation:signatureDoc(s.documentation),activeParameter:s.activeParameter,
        parameters:(s.parameters||[]).slice(0,512).map(p=>({label:p.label,documentation:signatureDoc(p.documentation)}))
      }))
    };
  });
}
