/** Electron main process only. Each host chooses a trusted executable and an isolated directory. */
const { spawn } = require('node:child_process');
const { isAbsolute } = require('node:path');
const { createInterface } = require('node:readline');

function openCore(executable, directory, model, onActivity) {
  if (!isAbsolute(executable) || !isAbsolute(directory)) throw new Error('absolute_paths_required');
  const env = { ...process.env };
  if (model) {
    env.AKA_MODEL_URL = model.url ?? '';
    env.AKA_MODEL = model.name ?? '';
    env.AKA_API_KEY = model.apiKey ?? '';
    env.AKA_SYSTEM_PROMPT = model.prompt ?? '';
  }
  const child = spawn(executable, ['--data-dir', directory], {
    env, windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'],
  });
  const lines = createInterface({ input: child.stdout, crlfDelay: Infinity });
  let id = 0;
  let closed = false;
  const pending = new Map();
  const stopped = new Promise(resolve => child.once('close', resolve));

  function stop(reason) {
    closed = true;
    for (const request of pending.values()) request.reject(new Error(reason));
    pending.clear();
    child.kill();
  }

  child.on('error', () => stop('core_unavailable'));
  child.stdin.on('error', () => stop('pipe_closed'));
  child.stdout.on('error', () => stop('pipe_closed'));
  lines.on('close', () => {
    closed = true;
    if (pending.size) stop('pipe_closed');
  });
  lines.on('line', line => {
    let reply;
    try { reply = JSON.parse(line); } catch { return stop('invalid_response'); }
    if (reply?.v === 1 && reply.event === 'reflection') {
      onActivity?.(reply);
      return;
    }
    const request = pending.get(reply?.id);
    if (!request || reply.v !== 1) return stop('invalid_response');
    if (typeof reply.delta === 'string') {
      request.delta(reply.delta);
      return;
    }
    if (!Object.hasOwn(reply, 'result') && !reply.error) return stop('invalid_response');
    pending.delete(reply.id);
    if (reply.error) request.reject(new Error(reply.error));
    else request.resolve(reply.result);
  });

  async function call(command, { onDelta, signal } = {}) {
    if (signal?.aborted) throw new Error('cancelled');
    if (closed) throw new Error('core_closed');
    const number = ++id;
    const line = JSON.stringify({ v: 1, id: number, command }) + '\n';
    if (Buffer.byteLength(line) > 8 * 1024 * 1024) throw new Error('line_too_long');
    return new Promise((resolve, reject) => {
      const generation = ['chat', 'desktop', 'think', 'interject'].includes(command.op);
      const timer = setTimeout(() => stop('core_timeout'), generation ? 195000 : 15000);
      const cancel = () => call({ op: 'cancel', target: number }).catch(() => {});
      if (generation) signal?.addEventListener('abort', cancel, { once: true });
      function cleanup() {
        clearTimeout(timer);
        signal?.removeEventListener('abort', cancel);
      }
      let callbackError;
      pending.set(number, {
        delta(text) {
          if (callbackError) return;
          try { onDelta?.(text); } catch (error) { callbackError = error; cancel(); }
        },
        resolve(value) { cleanup(); if (callbackError) reject(callbackError); else resolve(value); },
        reject(error) { cleanup(); reject(callbackError ?? error); },
      });
      child.stdin.write(line);
    });
  }

  async function snapshot() {
    const { revision } = await call({ op: 'status' });
    const documents = [];
    let after = '';
    do {
      const page = await call({ op: 'read', revision, after });
      documents.push(...page.documents);
      after = page.next;
    } while (after);
    return { revision, documents };
  }

  function close() {
    if (!closed) child.stdin.end();
    closed = true;
    return stopped;
  }
  return { call, snapshot, close };
}

module.exports = { openCore };
