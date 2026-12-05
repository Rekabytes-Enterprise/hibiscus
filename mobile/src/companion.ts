const endpoint = 'http://127.0.0.1:18473/v1';

type Item =
  | { kind: 'user' | 'assistant'; text: string }
  | { kind: 'notice'; text: string; error: boolean }
  | { kind: 'tool'; name: string; running: boolean; error: boolean };

export type Chat = {
  workspace: string;
  title: string;
  model: { provider: string; id: string } | null;
  codex: boolean | null;
  running: boolean;
  queued: number;
  items: Item[];
  diff: { text: string; truncated: boolean } | null;
};

export type Action = { kind: 'prompt'; text: string; mode: 'queue' | 'steer' } | { kind: 'stop' };
export type Command = { id: string; action: Action };
type Receipt = { status: 'pending' | 'accepted' } | { status: 'rejected'; message: string };

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isItem(value: unknown): value is Item {
  if (!isObject(value)) return false;
  switch (value.kind) {
    case 'user':
    case 'assistant':
      return typeof value.text === 'string';
    case 'notice':
      return typeof value.text === 'string' && typeof value.error === 'boolean';
    case 'tool':
      return typeof value.name === 'string' && typeof value.running === 'boolean' && typeof value.error === 'boolean';
    default:
      return false;
  }
}

function isChat(value: unknown): value is Chat {
  return isObject(value)
    && typeof value.workspace === 'string' && typeof value.title === 'string'
    && (value.model === null || (isObject(value.model) && typeof value.model.id === 'string' && typeof value.model.provider === 'string'))
    && (value.codex === null || typeof value.codex === 'boolean')
    && typeof value.running === 'boolean' && typeof value.queued === 'number'
    && Array.isArray(value.items) && value.items.every(isItem)
    && (value.diff === null || (isObject(value.diff) && typeof value.diff.text === 'string' && typeof value.diff.truncated === 'boolean'));
}

function isReceipt(value: unknown): value is Receipt {
  return isObject(value) && (value.status === 'pending' || value.status === 'accepted'
    || (value.status === 'rejected' && typeof value.message === 'string'));
}

export function isCommand(value: unknown): value is Command {
  if (!isObject(value) || !isObject(value.action) || typeof value.id !== 'string' || !/^[a-f0-9]{32}$/.test(value.id)) return false;
  const action = value.action;
  return action.kind === 'stop' || (action.kind === 'prompt' && typeof action.text === 'string'
    && (action.mode === 'queue' || action.mode === 'steer'));
}

export class CompanionError extends Error {
  constructor(message: string, readonly status: number) {
    super(message);
  }
}

async function request(path: string, token?: string, payload?: object): Promise<unknown> {
  const abort = new AbortController();
  const timeout = setTimeout(() => abort.abort(), 5000);
  try {
    const headers = new Headers({ Accept: 'application/json' });
    if (token) headers.set('Authorization', `Bearer ${token}`);
    if (payload) headers.set('Content-Type', 'application/json');
    const response = await fetch(endpoint + path, {
      method: payload ? 'POST' : 'GET',
      headers,
      body: payload ? JSON.stringify(payload) : undefined,
      signal: abort.signal,
      redirect: 'error',
    });
    const data: unknown = await response.json();
    if (!response.ok) {
      throw new CompanionError(isObject(data) && typeof data.error === 'string' ? data.error : 'Desktop rejected the request.', response.status);
    }
    return data;
  } catch (error) {
    if (error instanceof CompanionError) throw error;
    throw new CompanionError('Desktop connection unavailable. Check USB and the shared chat.', 0);
  } finally {
    clearTimeout(timeout);
  }
}

export async function pair(code: string) {
  const data = await request('/pair', undefined, { code });
  if (!isObject(data) || typeof data.token !== 'string' || !/^[a-f0-9]{64}$/.test(data.token)) {
    throw new Error('Desktop returned an invalid pairing response.');
  }
  return data.token;
}

export async function loadChat(token: string, id?: string) {
  const data = await request(id ? `/chat?receipt=${id}` : '/chat', token);
  if (!isObject(data) || !isChat(data.chat) || (data.receipt !== null && !isReceipt(data.receipt))) {
    throw new Error('Desktop returned an invalid chat response.');
  }
  return { chat: data.chat, receipt: data.receipt };
}

export async function submit(token: string, command: Command) {
  const data = await request('/actions', token, command);
  if (!isReceipt(data)) throw new Error('Desktop returned an invalid action response.');
  return data;
}
