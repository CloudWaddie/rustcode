// Loaded in the extension process. Keep the real TestItem objects here;
// the workbench only needs their identities, display data and results.
const testControllers = new Map();
const testRequests = new Map();
const testParents = new WeakMap();
const testIds = item => {
  const ids = [];
  for (let it = item; it; it = it.parent) ids.unshift(it.id);
  return ids;
};
const testText = text => String((text && text.value) ?? text ?? '');
function serializeTestMessage(message) {
  const location = message?.location;
  const position = location?.range?.start ?? location?.range;
  return {
    text: testText(message?.message ?? message),
    expected: message?.expectedOutput, actual: message?.actualOutput,
    file: location?.uri?.fsPath, line: position?.line, column: position?.character
  };
}
vscode.TestRunProfileKind = Object.freeze({Run: 2, Debug: 4, Coverage: 8});
vscode.TestTag = class TestTag { constructor(id) { this.id = id; } };
vscode.TestMessage = class TestMessage {
  constructor(message) { this.message = message; }
  static diff(message, expected, actual) {
    const result = new vscode.TestMessage(message);
    result.expectedOutput = String(expected);
    result.actualOutput = String(actual);
    return result;
  }
};
vscode.TestRunRequest = class TestRunRequest {
  constructor(include, exclude, profile, continuous = false) {
    Object.assign(this, {include, exclude, profile, continuous});
  }
};
vscode.tests = {
  createTestController(id, label) {
    if (testControllers.has(id)) throw new Error('Duplicate test controller ' + id);
    let disposed = false, scheduled = false, nextProfile = 0;
    const profiles = new Map();
    function changed() {
      if (scheduled || disposed) return;
      scheduled = true;
      queueMicrotask(() => {
        scheduled = false;
        if (disposed) return;
        const items = [];
        function add(item) {
          const range = item.range;
          items.push({
            ids: testIds(item), label: item.label, description: item.description,
            tags: (item.tags || []).map(tag => tag.id), busy: !!item.busy,
            error: testText(item.error), file: item.uri?.fsPath,
            line: range?.start.line, column: range?.start.character, end: range?.end.line,
            resolve: !!item.canResolveChildren
          });
          item.children.forEach(add);
        }
        controller.items.forEach(add);
        send({type: 'testTree', controller: id, label: controller.label, items,
          profiles: [...profiles.entries()].map(([key, p]) => ({
            key, label: p.label, kind: p.kind, tag: p.tag?.id, preferred: !!p.isDefault
          }))});
      });
    }
    function observe(obj, key, initial) {
      let value = initial;
      Object.defineProperty(obj, key, {
        enumerable: true, get() { return value; },
        set(update) { value = update; changed(); }
      });
    }
    function collection(parent) {
      const contents = new Map();
      return {
        get size() { return contents.size; },
        get(key) { return contents.get(key); },
        add(item) {
          for (let p = parent; p; p = p.parent) {
            if (p === item) throw new Error('Circular test hierarchy');
          }
          this.delete(item.id);
          if (item.parent) item.parent.children.delete(item.id);
          if (parent) testParents.set(item, parent);
          contents.set(item.id, item);
          changed();
        },
        delete(key) {
          const item = contents.get(key);
          if (contents.delete(key)) { testParents.delete(item); changed(); }
        },
        forEach(cb, context) {
          contents.forEach((item, key) => cb.call(context, item, this));
        },
        replace(items) {
          contents.forEach(item => testParents.delete(item));
          contents.clear();
          for (const item of items) this.add(item);
          changed();
        },
        [Symbol.iterator]() { return contents[Symbol.iterator](); }
      };
    }
    const controller = {
      id, items: collection(undefined),
      createTestItem(itemId, itemLabel, uri) {
        const item = {id: itemId, uri, get parent() { return testParents.get(item); }};
        item.children = collection(item);
        for (const [key, value] of Object.entries({
          label: itemLabel, description: undefined, sortText: undefined, range: undefined,
          tags: [], busy: false, canResolveChildren: false, error: undefined
        })) observe(item, key, value);
        return item;
      },
      createRunProfile(name, kind, runHandler, isDefault = false, tag, supportsContinuousRun = false) {
        const key = nextProfile++;
        const profile = {kind, runHandler, supportsContinuousRun,
          dispose() { profiles.delete(key); changed(); }};
        observe(profile, 'isDefault', isDefault);
        observe(profile, 'label', name);
        observe(profile, 'tag', tag);
        profiles.set(key, profile);
        changed();
        return profile;
      },
      createTestRun(request, name, persist = true) {
        const state = testRequests.get(request?.requestId);
        const source = state?.source || new vscode.CancellationTokenSource();
        const onDispose = new EventEmitter();
        let ended = false;
        if (state) state.count++;
        function report(status, item, duration, message, output) {
          if (ended || source.token.isCancellationRequested || disposed) return;
          const messages = message === undefined ? [] : Array.isArray(message) ? message : [message];
          send({type: 'testEvent', controller: id, request: request?.requestId,
            status, ids: item ? testIds(item) : undefined,
            duration, messages: messages.map(serializeTestMessage), output, name});
        }
        return {
          name, isPersisted: persist, token: source.token, onDidDispose: onDispose.event,
          enqueued(item) { report('queued', item); },
          started(item) { report('running', item); },
          passed(item, duration) { report('passed', item, duration); },
          skipped(item) { report('skipped', item); },
          failed(item, message, duration) { report('failed', item, duration, message); },
          errored(item, message, duration) { report('errored', item, duration, message); },
          appendOutput(output, location, item) { report('output', item, undefined, undefined, String(output)); },
          end() {
            if (ended) return;
            ended = true;
            if (state) { state.count--; state.finish(); }
            else source.dispose();
          }
        };
      },
      invalidateTestResults(items) {
        send({type: 'testInvalidated', controller: id,
          items: items && (Array.isArray(items) ? items : [items]).map(testIds)});
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        testControllers.delete(id);
        send({type: 'testTree', controller: id, disposed: true});
      }
    };
    observe(controller, 'label', label);
    testControllers.set(id, {controller, profiles});
    changed();
    queueMicrotask(() => {
      if (!disposed && controller.resolveHandler) handleTestRequest({controller: id, action: 'resolve'});
    });
    return controller;
  }
};

async function handleTestRequest(message) {
  const {controller: id, request, action} = message;
  if (action === 'cancel') {
    const state = testRequests.get(request);
    if (state) { state.source.cancel(); state.finish(true); }
    return;
  }
  const entry = testControllers.get(id);
  if (!entry) return;
  const {controller, profiles} = entry;
  function lookup(ids) {
    let item;
    for (const key of ids) {
      item = (item ? item.children : controller.items).get(key);
      if (!item) throw new Error('Test is no longer available');
    }
    return item;
  }
  const source = new vscode.CancellationTokenSource();
  const state = { source, count: 0, complete: false,
    finish(force = false) {
      if (!force && (!this.complete || this.count !== 0)) return;
      if (request !== undefined && testRequests.delete(request)) {
        send({type: 'testEvent', request, controller: id, status: 'end'});
      }
      source.dispose();
    }
  };
  if (request !== undefined) testRequests.set(request, state);
  try {
    if (action === 'refresh' && controller.refreshHandler) {
      await controller.refreshHandler(source.token);
    } else if (action === 'resolve' || action === 'refresh') {
      await controller.resolveHandler?.(message.ids ? lookup(message.ids) : undefined);
    } else if (action === 'run') {
      const profile = profiles.get(message.profile);
      if (!profile) throw new Error('Test profile is no longer available');
      const req = new vscode.TestRunRequest(message.include?.map(lookup), message.exclude?.map(lookup), profile);
      Object.defineProperty(req, 'requestId', {value: request});
      await profile.runHandler(req, source.token);
    }
  } catch (error) {
    send({type: 'testEvent', request, controller: id, status: 'error', output: String(error?.stack || error)});
    state.count = 0;
  } finally {
    state.complete = true;
    state.finish();
  }
}
