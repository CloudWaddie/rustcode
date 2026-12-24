// RustCode's stdio adapter for a single local Node.js program. The inspector
// is started on an ephemeral loopback port owned by this child only.
'use strict';
const { spawn } = require('node:child_process');
const { fileURLToPath, pathToFileURL } = require('node:url');
const path = require('node:path');
let serial = 0;
let input = Buffer.alloc(0);
let child;
let socket;
let nextCommand = 0;
let nextReference = 0;
let started = false;
let paused = false;
let stepping = false;
let stopAtEntry = false;
let disconnectTimer;
let frames = [];
const commands = new Map();
const scripts = new Map();
const references = new Map();
const sources = new Map();

function send(message) {
    const data = Buffer.from(JSON.stringify({ ...message, seq: ++serial }));
    process.stdout.write('Content-Length: ' + data.length + '\r\n\r\n');
    process.stdout.write(data);
}
function event(event, body = {}) {
    send({ type: 'event', event, body });
}
function output(category, output) {
    if (output) event('output', { category, output });
}
function call(method, params = {}) {
    return new Promise((resolve, reject) => {
        if (!socket || socket.readyState !== 1) return reject(new Error('Inspector is disconnected.'));
        const id = ++nextCommand;
        commands.set(id, { resolve, reject });
        socket.send(JSON.stringify({ id, method, params }));
    });
}
function localFile(url) {
    if (!url || !url.startsWith('file:')) return null;
    try { return fileURLToPath(url); } catch { return null; }
}
// The runtime writes the shutdown notice to stderr independently of the
// inspector transport. Drain the final resume/step reply before disconnecting.
function drainAndClose() {
    if (!disconnectTimer) {
        disconnectTimer = setTimeout(() => socket?.close(), 1000);
        disconnectTimer.unref();
    }
    if (commands.size === 0 && !paused) {
        clearTimeout(disconnectTimer);
        disconnectTimer = undefined;
        socket?.close();
    }
}
function onMessage({ data }) {
    const { id, method, params, error, result } = JSON.parse(data);
    if (id) {
        const command = commands.get(id);
        if (command) {
            commands.delete(id);
            if (error) command.reject(new Error(error.message));
            else command.resolve(result);
            if (disconnectTimer) drainAndClose();
        }
        return;
    }
    if (method === 'Debugger.scriptParsed') {
        scripts.set(params.scriptId, localFile(params.url));
    } else if (method === 'Debugger.breakpointResolved') {
        const location = params.location;
        const file = scripts.get(location.scriptId);
        if (file) event('breakpoint', {
            reason: 'changed',
            breakpoint: { verified: true, source: { path: file }, line: location.lineNumber + 1 }
        });
    } else if (method === 'Debugger.paused') {
        const entry = !started;
        started = true;
        const hit = params.hitBreakpoints && params.hitBreakpoints.length;
        const exception = params.reason === 'exception' || params.reason === 'promiseRejection';
        if (entry && !stopAtEntry && !hit && !exception && params.reason === 'Break on start') {
            call('Debugger.resume').catch(e => output('stderr', e.message));
            return;
        }
        paused = true;
        references.clear();
        frames = params.callFrames.filter(f => scripts.get(f.location.scriptId));
        if (!frames.length && params.callFrames.length) frames = [params.callFrames[0]];
        const reason = hit ? 'breakpoint' : exception ? 'exception' : entry ? 'entry' : stepping ? 'step' : 'pause';
        stepping = false;
        event('stopped', { reason, threadId: 1, allThreadsStopped: true, description: params.data?.description });
    } else if (method === 'Debugger.resumed') {
        frames = [];
        references.clear();
        if (paused) event('continued', { threadId: 1, allThreadsContinued: true });
        paused = false;
        if (disconnectTimer) drainAndClose();
    }
}
async function connect(url) {
    socket = new WebSocket(url);
    socket.onmessage = onMessage;
    socket.onclose = () => {
        clearTimeout(disconnectTimer);
        disconnectTimer = undefined;
        for (const c of commands.values()) c.reject(new Error('Inspector session ended.'));
        commands.clear();
    };
    await new Promise((ok, fail) => {
        socket.onopen = ok;
        socket.onerror = () => fail(new Error('Could not connect to the Node.js inspector.'));
    });
    await call('Runtime.enable');
    await call('Debugger.enable');
    await call('Debugger.setBlackboxPatterns', { patterns: ['^node:', '^internal/'] }).catch(() => {});
    event('initialized');
}
async function launch(args) {
    if (typeof WebSocket !== 'function') throw new Error('The built-in JavaScript debugger requires Node.js 22 or newer.');
    if (!args.program) throw new Error('Choose a JavaScript file to launch.');
    const env = { ...process.env, ...args.env };
    for (const key in env) if (env[key] === null) delete env[key];
    stopAtEntry = Boolean(args.stopOnEntry || args.stopOnStart);
    const options = (args.runtimeArgs || []).filter(a => !a.startsWith('--inspect'));
    const argv = [...options, '--inspect-brk=127.0.0.1:0', args.program, ...(args.args || [])];
    await new Promise((ok, fail) => {
        child = spawn(process.execPath, argv, { cwd: args.cwd, env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
        child.on('error', fail);
        child.once('spawn', () => {
            event('process', { name: path.basename(args.program), systemProcessId: child.pid, isLocalProcess: true, startMethod: 'launch' });
            const relative = path.relative(args.cwd, args.program);
            const file = relative.startsWith('..') ? args.program : '.' + path.sep + relative;
            output('console', process.execPath + ' ' + file + '\n');
        });
        child.stdout.setEncoding('utf8').on('data', text => output('stdout', text));
        let connected = false;
        let pending = '';
        child.stderr.setEncoding('utf8').on('data', text => {
            pending += text;
            const lines = pending.split('\n');
            pending = lines.pop();
            for (const line of lines) {
                const match = /^Debugger listening on (ws:\/\/127\.0\.0\.1:\d+\/[a-f0-9-]+)/i.exec(line);
                if (!connected && match) {
                    connected = true;
                    connect(match[1]).then(ok, fail);
                } else if (line.startsWith('Waiting for the debugger to disconnect')) {
                    drainAndClose();
                } else if (!line.startsWith('For help, see: https://nodejs.org') && !line.startsWith('Debugger attached.')) {
                    output('stderr', line + '\n');
                }
            }
        });
        child.once('close', code => {
            output('stderr', pending);
            if (!connected) fail(new Error('Node.js exited before starting the inspector.'));
            event('exited', { exitCode: code || 0 });
            event('terminated');
        });
    });
}
async function setBreakpoints(args) {
    const source = args.source.path;
    const original = sources.get(source) || [];
    const ids = [];
    for (const id of original) await call('Debugger.removeBreakpoint', { breakpointId: id }).catch(() => {});
    const url = pathToFileURL(path.resolve(source)).href;
    const breakpoints = [];
    for (const bp of args.breakpoints) {
        try {
            const result = await call('Debugger.setBreakpointByUrl', {
                url, lineNumber: bp.line - 1, columnNumber: (bp.column || 1) - 1, condition: bp.condition || ''
            });
            ids.push(result.breakpointId);
            const location = result.locations[0];
            breakpoints.push({ verified: true, line: location ? location.lineNumber + 1 : bp.line, source: args.source });
        } catch (e) {
            breakpoints.push({ verified: false, line: bp.line, message: e.message });
        }
    }
    sources.set(source, ids);
    return { breakpoints };
}
function reference(object, meta = {}) {
    if (!object?.objectId) return 0;
    references.set(++nextReference, { object, ...meta });
    return nextReference;
}
function display(object) {
    if (!object) return '<accessor>';
    if (object.type === 'string') return JSON.stringify(object.value);
    if (object.type === 'object' && object.subtype === 'array' && object.preview) {
        const items = object.preview.properties.filter(p => /^\d+$/.test(p.name)).slice(0, 8);
        if (items.length) return '[' + items.map(p => p.value).join(', ') + (object.preview.overflow ? ', …' : '') + ']';
    }
    if (object.unserializableValue !== undefined) return object.unserializableValue;
    if ('value' in object) return String(object.value);
    if (object.type === 'object' && object.preview) {
        const list = object.preview.properties.slice(0, 5).map(p => p.name + ': ' + p.value);
        if (object.preview.overflow || object.preview.properties.length > 5) list.push('…');
        return '{' + list.join(', ') + '}';
    }
    return (object.description || object.type).split('\n')[0];
}
function variable(name, object, expression) {
    return { name, value: display(object), type: object?.subtype || object?.type,
        variablesReference: reference(object, { expression }), evaluateName: expression };
}
function scopes(id) {
    const frame = frames[id - 1];
    if (!frame) return { scopes: [] };
    return { scopes: frame.scopeChain.map((scope, index) => {
        const local = scope.type === 'local';
        const name = scope.type[0].toUpperCase() + scope.type.slice(1);
        return {
            name: local && frame.functionName ? name + ': ' + frame.functionName : name,
            variablesReference: reference(scope.object, { frame, index, local }),
            expensive: scope.type === 'global'
        };
    }) };
}
async function variables(args) {
    const ref = references.get(args.variablesReference);
    if (!ref) return { variables: [] };
    const { result, internalProperties } = await call('Runtime.getProperties', {
        objectId: ref.object.objectId, ownProperties: true, generatePreview: true
    });
    const vars = result.filter(p => (p.enumerable || ref.frame) && !(ref.local && !p.value)).map(p => {
        const name = p.name;
        const expr = ref.frame ? name : ref.expression ? ref.expression + '[' + JSON.stringify(name) + ']' : undefined;
        return variable(name, p.value, expr);
    });
    if (ref.local) vars.sort((a,b) => a.name.localeCompare(b.name));
    if (ref.local && ref.frame.this) vars.push(variable('this', ref.frame.this, 'this'));
    if (!ref.frame) {
        for (const p of internalProperties || []) {
            if (p.name === '[[Prototype]]') vars.push(variable(p.name, p.value));
        }
    }
    const start = args.start || 0;
    return { variables: vars.slice(start, start + (args.count || 1000)) };
}
async function evaluate(expression, frame, hover) {
    const params = { expression, generatePreview: true, silent: true,
        throwOnSideEffect: hover, timeout: hover ? 150 : 5000, objectGroup: 'rust-code' };
    const response = frame
        ? await call('Debugger.evaluateOnCallFrame', { ...params, callFrameId: frame.callFrameId })
        : await call('Runtime.evaluate', params);
    if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description || response.exceptionDetails.text);
    return response.result;
}
async function setVariable(args) {
    const parent = references.get(args.variablesReference);
    if (!parent) throw new Error('This stack frame is no longer active.');
    const value = await evaluate(args.value, parent.frame || frames[0], false);
    const argument = { value: value.value, objectId: value.objectId, unserializableValue: value.unserializableValue };
    if (parent.frame) {
        await call('Debugger.setVariableValue', { scopeNumber: parent.index, variableName: args.name,
            newValue: argument, callFrameId: parent.frame.callFrameId });
    } else {
        await call('Runtime.callFunctionOn', { objectId: parent.object.objectId,
            functionDeclaration: 'function(k,v){this[k]=v}', arguments: [{ value: args.name }, argument] });
    }
    return variable(args.name, value);
}
function stop() {
    socket?.close();
    if (child && child.exitCode === null && child.signalCode === null) child.kill();
}
async function handle(command, a) {
    switch (command) {
        case 'initialize':
            return {
                supportsConfigurationDoneRequest: true,
                supportsConditionalBreakpoints: true,
                supportsLoadedSourcesRequest: true,
                supportsEvaluateForHovers: true,
                supportsSetVariable: true,
                exceptionBreakpointFilters: [
                    { filter: 'all', label: 'Caught Exceptions' },
                    { filter: 'uncaught', label: 'Uncaught Exceptions' }
                ]
            };
        case 'launch': return launch(a);
        case 'setBreakpoints': return setBreakpoints(a);
        case 'setExceptionBreakpoints': {
            const state = a.filters.includes('all') ? 'all' : a.filters.includes('uncaught') ? 'uncaught' : 'none';
            await call('Debugger.setPauseOnExceptions', { state });
            return {};
        }
        case 'configurationDone':
            await call('Runtime.runIfWaitingForDebugger');
            return {};
        case 'loadedSources':
            return { sources: [...new Set(scripts.values())].filter(Boolean).map(file => ({ name: path.basename(file), path: file })) };
        case 'threads':
            return { threads: [{ id: 1, name: 'Main Thread' }] };
        case 'stackTrace': {
            const stackFrames = frames.map((frame, i) => {
                const file = scripts.get(frame.location.scriptId);
                return {
                    id: i + 1, name: frame.functionName || '<anonymous>',
                    source: file ? { name: path.basename(file), path: file } : undefined,
                    line: frame.location.lineNumber + 1, column: frame.location.columnNumber + 1
                };
            });
            return { stackFrames, totalFrames: frames.length };
        }
        case 'scopes': return scopes(a.frameId);
        case 'variables': return variables(a);
        case 'setVariable': return setVariable(a);
        case 'evaluate': {
            const value = await evaluate(a.expression, frames[a.frameId - 1], a.context === 'hover');
            return { result: display(value), type: value.type, variablesReference: reference(value, { expression: a.expression }) };
        }
        case 'next':
        case 'stepIn':
        case 'stepOut':
        case 'continue':
        case 'pause': {
            const method = { next: 'stepOver', stepIn: 'stepInto', stepOut: 'stepOut', continue: 'resume', pause: 'pause' }[command];
            stepping = !['continue', 'pause'].includes(command);
            await call('Debugger.' + method);
            return { allThreadsContinued: true };
        }
        case 'disconnect':
        case 'terminate':
            stop();
            return {};
        default: throw new Error('Unsupported request for a local Node.js program: ' + command);
    }
}

async function dispatch(message) {
    const reply = { type: 'response', request_seq: message.seq, command: message.command };
    try {
        const body = await handle(message.command, message.arguments || {});
        send({ ...reply, success: true, body: body || {} });
    } catch (error) {
        send({ ...reply, success: false, message: error.message });
    }
}
let queue = Promise.resolve();
process.stdin.on('data', data => {
    input = Buffer.concat([input, data]);
    for (;;) {
        const end = input.indexOf('\r\n\r\n');
        if (end === -1 && input.length <= 8192) return;
        if (end === -1 || end > 8192) throw new Error('Invalid request header.');
        const header = input.toString('ascii', 0, end);
        const len = Number(/^Content-Length:\s*(\d+)/im.exec(header)?.[1]);
        if (!Number.isSafeInteger(len) || len > 64 * 1024 * 1024) throw new Error('Invalid request length.');
        const next = end + 4 + len;
        if (next > input.length) return;
        const message = JSON.parse(input.toString('utf8', end + 4, next));
        input = input.subarray(next);
        queue = queue.then(() => dispatch(message));
    }
});
for (const signal of ['SIGTERM', 'SIGINT']) process.on(signal, () => { stop(); process.exit(0); });
process.stdin.on('end', stop);
process.on('exit', stop);
