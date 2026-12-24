// File search, file event filters and document selectors share VS Code globs.
// String patterns use workspace-relative paths. RelativePattern is anchored
// to its own base, which can be a URI, a folder or an absolute file name.
class RelativePattern {
  constructor(base, pattern) {
    if (typeof pattern !== 'string') throw new TypeError('A glob pattern is required');
    this.baseUri = typeof base === 'string' ? Uri.file(base) : base?.uri || base;
    if (!Uri.isUri(this.baseUri)) throw new TypeError('A folder or URI is required');
    this.pattern = pattern;
  }
  get base() { return this.baseUri.fsPath; }
  set base(name) { this.baseUri = Uri.file(name); }
  toJSON() { return {baseUri:this.baseUri,base:this.base,pattern:this.pattern}; }
}

function relativeResource(folder, uri) {
  if (folder.scheme !== uri.scheme || folder.authority !== uri.authority) return undefined;
  const relative = folder.scheme === 'file'
    ? path.relative(folder.fsPath, uri.fsPath).split(path.sep).join('/')
    : path.posix.relative(folder.path, uri.path);
  return relative === '..' || relative.startsWith('../') || path.isAbsolute(relative) ? undefined : relative;
}

function workspaceFolder(uri) {
  let closest;
  for (const folder of vscode.workspace.workspaceFolders || []) {
    if (relativeResource(folder.uri,uri) !== undefined && (!closest || folder.uri.path.length > closest.uri.path.length)) closest = folder;
  }
  return closest;
}

// Avoid handing a user-supplied pattern to the regular expression engine.
// Match one segment at a time, with ** allowed to consume zero directories.
function globSegment(source, ignoreCase) {
  if (source === '*') return () => true;
  const letters = Array.from(ignoreCase ? source.toLowerCase() : source);
  const tokens = [];
  for (let i=0;i<letters.length;i++) {
    const c = letters[i];
    if (c === '[') {
      const negated = letters[i+1] === '!' || letters[i+1] === '^';
      const start = i+(negated ? 2 : 1);
      const end = letters.indexOf(']',start+1);
      if (end > start) {
        const ranges = [];
        for (let j=start;j<end;j++) {
          const left = letters[j];
          if (j+2 < end && letters[j+1] === '-') j += 2;
          ranges.push([left,letters[j]]);
        }
        tokens.push(value => negated !== ranges.some(([lo,hi]) => lo <= value && value <= hi));
        i = end;
        continue;
      }
    }
    if (c === '*') { if (tokens.at(-1) !== '*') tokens.push('*'); }
    else tokens.push(c === '?' ? () => true : value => value === c);
  }
  return segment => {
    const chars = Array.from(ignoreCase ? segment.toLowerCase() : segment);
    let star=-1, back=0, input=0, token=0;
    while (input < chars.length) {
      if (tokens[token] === '*') { star=token++; back=input; }
      else if (tokens[token]?.(chars[input])) { token++; input++; }
      else if (star !== -1) { token=star+1; input=++back; }
      else return false;
    }
    while (tokens[token] === '*') token++;
    return token === tokens.length;
  };
}

function globAlternatives(pattern) {
  const result = [], stack = [pattern];
  while (stack.length) {
    const source = stack.pop();
    const match = /\{([^{}]*,[^{}]*)\}/.exec(source);
    if (!match) { result.push(source); continue; }
    const alternatives = match[1].split(',');
    if (stack.length + result.length + alternatives.length > 1024) throw new RangeError('Too many glob alternatives');
    for (const item of alternatives) stack.push(source.slice(0,match.index) + item + source.slice(match.index+match[0].length));
  }
  return result;
}
function compileGlob(pattern, ignoreCase = process.platform !== 'linux') {
  if (typeof pattern !== 'string') throw new TypeError('Expected a glob pattern');
  const alternatives = globAlternatives(pattern.replace(/\\/g,'/').replace(/^\.\//,'')).map(value =>
    value.split('/').map(segment => segment === '**' ? '**' : globSegment(segment,ignoreCase)));
  return relative => {
    const parts = relative.split('/');
    return alternatives.some(tokens => {
      let token=0, part=0, star=-1, back=0;
      while (part < parts.length) {
        if (tokens[token] === '**') { star=token++; back=part; }
        else if (tokens[token]?.(parts[part])) { token++; part++; }
        else if (star !== -1) { token=star+1; part=++back; }
        else return false;
      }
      while (tokens[token] === '**') token++;
      return token === tokens.length;
    });
  };
}
function resourceGlob(pattern, restrict = false) {
  const relative = typeof pattern === 'string' ? null : new RelativePattern(pattern.baseUri || pattern.base, pattern.pattern);
  const source = relative?.pattern ?? pattern;
  const match = compileGlob(source);
  return uri => {
    const folder = relative?.baseUri || workspaceFolder(uri)?.uri;
    if (restrict && !folder) return false;
    const value = folder ? relativeResource(folder,uri) : uri.path;
    return value !== undefined && (match(value) || (!relative && match(uri.path)));
  };
}
Object.assign(vscode, {RelativePattern});
