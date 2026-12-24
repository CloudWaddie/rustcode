// Editor decorations belong to an editor view. Each call replaces just one
// decoration type, including when a view shares its document with a split.
const decorationTypes = new Map();
let nextDecorationType = 0;
const decorationProps = [
  'color','backgroundColor','border','borderColor','borderRadius','borderWidth','borderStyle',
  'outline','outlineColor','outlineWidth','outlineStyle','textDecoration','cursor','fontWeight',
  'fontStyle','letterSpacing','opacity','gutterIconPath','gutterIconSize','overviewRulerLane',
  'overviewRulerColor','rangeBehavior','isWholeLine'
];
const attachmentProps = [
  'contentText','contentIconPath','border','borderColor','color','backgroundColor','fontStyle',
  'fontWeight','textDecoration','height','width','margin','opacity','letterSpacing'
];

function decorationOptions(value, attachment=false, variant=false) {
  if (!value || typeof value !== 'object') return undefined;
  const result = {};
  for (const prop of attachment ? attachmentProps : decorationProps) {
    let v = value[prop];
    if (v == null) continue;
    if (v instanceof Uri) v = v.scheme === 'file' ? v.fsPath : v.toString();
    if (typeof v?.id === 'string') v = {id:v.id};
    else if (typeof v === 'string') v = v.slice(0,4096);
    else if (typeof v !== 'number' && typeof v !== 'boolean') continue;
    result[prop] = v;
  }
  if (!attachment) {
    for (const where of ['before','after']) {
      if (value[where]) result[where] = decorationOptions(value[where],true,true);
    }
    if (!variant) for (const variant of ['dark','light']) {
      if (value[variant]) result[variant] = decorationOptions(value[variant],false,true);
    }
  }
  return result;
}
function decorationHover(value) {
  if (!value) return undefined;
  return (Array.isArray(value) ? value : [value])
    .map(item => typeof item === 'string' ? item : item?.value)
    .filter(text => typeof text === 'string')
    .join('\n\n').slice(0,16384);
}
function createDecorationType(options) {
  const key = 'TextEditorDecorationType' + ++nextDecorationType;
  const type = Object.freeze({
    key,
    dispose() {
      if (decorationTypes.delete(key)) send({type:'disposeDecorations',key});
    }
  });
  decorationTypes.set(key,type);
  send({type:'defineDecorations',key,options:decorationOptions(options) || {}});
  return type;
}
function setDecorations(editor, decoration, ranges) {
  if (!decoration || typeof decoration.key !== 'string') throw new TypeError('Expected a TextEditorDecorationType');
  if (decorationTypes.get(decoration.key) !== decoration || editors.get(editor._view) !== editor) return;
  if (!Array.isArray(ranges)) throw new TypeError('Expected an array of decorations');
  const items = ranges.map(item => {
    const range = item?.range || item;
    if (!Range.isRange(range)) throw new TypeError('Invalid decoration range');
    return {range:rangeValue(Range.of(range)), hover:decorationHover(item.hoverMessage),
      options:decorationOptions(item.renderOptions)};
  });
  send({type:'editorDecorations',key:decoration.key,file:editor.document._key,view:editor._view,
    version:editor.document.version,items});
}
Object.assign(vscode,{
  DecorationRangeBehavior:{OpenOpen:0,ClosedClosed:1,OpenClosed:2,ClosedOpen:3},
  OverviewRulerLane:{Left:1,Center:2,Right:4,Full:7}
});
vscode.window.createTextEditorDecorationType = createDecorationType;
