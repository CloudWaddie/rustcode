// A native node:test reporter. This receives real assertion values, durations
// and locations before conversion to a human-readable TAP stream.
const {inspect} = require('node:util');
const value = value => value === undefined ? undefined :
  inspect(value, {depth: 8, colors: false, maxArrayLength: 100, breakLength: 78});
const packet = data => '@rust-code-test ' + JSON.stringify(data) + '\n';
module.exports = async function* (events) {
  for await (const {type, data} of events) {
    if (type === 'test:stdout' || type === 'test:stderr') {
      yield data.message;
      continue;
    }
    if (!['test:start', 'test:pass', 'test:fail'].includes(type)) continue;
    const error = data.details?.error?.cause ?? data.details?.error;
    const trace = String(error?.stack ?? error?.message ?? '');
    const position = trace.split('\n').find(s => s.includes(data.file + ':'))?.match(/:(\d+):(\d+)\)?$/);
    const message = error ? {
      text: trace, file: data.file,
      line: position ? Number(position[1])-1 : undefined,
      column: position ? Number(position[2])-1 : undefined,
      expected: value(error.expected), actual: value(error.actual)
    } : undefined;
    yield packet({
      file: data.file, name: data.name, line: data.line - 1, duration: data.details?.duration_ms,
      status: data.skip || data.todo ? 'skipped' : type === 'test:start' ? 'running' :
        type === 'test:pass' ? 'passed' : 'failed', message
    });
  }
}
