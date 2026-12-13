// The owner's API calls (5c.3b), through the types generated from the Rust
// ones (src/generated, ts-rs). Every answer becomes one outcome, and anything
// that is not exactly the API's shape is "unknown", never a guess (EVID-02).
// Secrets travel only in a JSON body to the same origin, never in a URL.
// Record: docs/build-records/2026-11-11-5c3b-claim-and-sign-in.md
import type { ClaimRequest } from '../generated/ClaimRequest';
import type { ErrorReply } from '../generated/ErrorReply';
import type { HubReport } from '../generated/HubReport';
import type { HubStep } from '../generated/HubStep';
import type { HouseholdNode } from '../generated/HouseholdNode';
import type { HouseholdReport } from '../generated/HouseholdReport';
import type { NodeState } from '../generated/NodeState';
import type { JoinAnswer } from '../generated/JoinAnswer';
import type { JoinReport } from '../generated/JoinReport';
import type { JoinStart } from '../generated/JoinStart';
import type { NameSuggestion } from '../generated/NameSuggestion';
import type { Renamed } from '../generated/Renamed';
import type { SetupStep } from '../generated/SetupStep';
import type { StepState } from '../generated/StepState';
import type { SessionInfo } from '../generated/SessionInfo';
import type { SessionOpened } from '../generated/SessionOpened';
import type { SignInRequest } from '../generated/SignInRequest';
import type { TicketAsk } from '../generated/TicketAsk';
import type { TicketExchange } from '../generated/TicketExchange';
import type { TicketIssued } from '../generated/TicketIssued';
import { parseRestart } from './restart';

export type Outcome<T> =
  | { kind: 'ok'; value: T }
  | { kind: 'refused'; status: number; error: string }
  | { kind: 'wait'; seconds: number }
  | { kind: 'offline' }
  | { kind: 'unknown' };

const CSRF_HEADER = 'x-csrf-token';

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
}

export function parseErrorReply(value: unknown): ErrorReply | null {
  const v = record(value);
  if (!v || typeof v['error'] !== 'string') return null;
  const wait = v['retry_after_seconds'];
  if (wait !== undefined && !(Number.isInteger(wait) && (wait as number) >= 0)) return null;
  return wait === undefined ? { error: v['error'] } : { error: v['error'], retry_after_seconds: wait as number };
}

export function parseSession(value: unknown): SessionInfo | SessionOpened | null {
  const v = record(value);
  if (!v) return null;
  const { csrf_token, issued_unix, expires_unix } = v;
  if (typeof csrf_token !== 'string' || csrf_token === '') return null;
  if (!Number.isInteger(issued_unix) || !Number.isInteger(expires_unix)) return null;
  return { csrf_token, issued_unix: issued_unix as number, expires_unix: expires_unix as number };
}

// 5c.4a: the hub's closed sets, as the Rust enums write them (hub.rs).
const STEPS: readonly SetupStep[] = ['connection', 'owner', 'name', 'power', 'bitcoin', 'lightning', 'backup'];
const STATES: readonly StepState[] = ['done', 'next', 'later', 'unknown', 'manual'];

// node_id.rs's form: version 4, variant 10, lowercase, 8-4-4-4-12.
const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

/** A hub exactly as the node writes it, or null: a node ID that is not its
 *  UUID, or anything but every step once, in the node's order, with a state
 *  this page knows, makes the whole reply unreadable (repair 1, nit 2). So
 *  does a restart (D22) that is neither null nor exactly the node's. */
export function parseHub(value: unknown): HubReport | null {
  const v = record(value);
  const id = v?.['node_id'];
  const list = v?.['steps'];
  if (typeof id !== 'string' || !UUID_V4.test(id) || !Array.isArray(list) || list.length !== STEPS.length) return null;
  const steps: HubStep[] = [];
  for (const [i, item] of list.entries()) {
    const s = record(item);
    const state = s?.['state'];
    if (s?.['step'] !== STEPS[i] || !(STATES as readonly unknown[]).includes(state)) return null;
    steps.push({ step: STEPS[i]!, state: state as StepState });
  }
  const said = v?.['restart'];
  const restart = said === null ? null : parseRestart(said);
  if (restart === undefined) return null;
  return { node_id: id, steps, restart };
}

async function body(reply: Response): Promise<unknown> {
  try {
    return await reply.json();
  } catch {
    return undefined;
  }
}

/** One call: `ok` only for the status this call expects and a body `parse` accepts. */
async function call<T>(
  method: string,
  path: string,
  expect: number,
  parse: (value: unknown) => T | null,
  init: { json?: unknown; headers?: Record<string, string> } = {},
): Promise<Outcome<T>> {
  let reply: Response;
  try {
    reply = await fetch(path, {
      method,
      cache: 'no-store',
      credentials: 'same-origin',
      headers: {
        accept: 'application/json',
        ...(init.json === undefined ? {} : { 'content-type': 'application/json' }),
        ...init.headers,
      },
      body: init.json === undefined ? undefined : JSON.stringify(init.json),
    });
  } catch {
    return { kind: 'offline' };
  }
  if (reply.status === expect) {
    const value = parse(expect === 204 ? null : await body(reply));
    return value === null ? { kind: 'unknown' } : { kind: 'ok', value };
  }
  const refusal = parseErrorReply(await body(reply));
  if (reply.status === 429) {
    const seconds = refusal?.retry_after_seconds ?? Number(reply.headers.get('retry-after'));
    return Number.isInteger(seconds) && seconds > 0 ? { kind: 'wait', seconds } : { kind: 'unknown' };
  }
  if (refusal && reply.status >= 400 && reply.status < 500) {
    return { kind: 'refused', status: reply.status, error: refusal.error };
  }
  return { kind: 'unknown' };
}

export function claim(request: ClaimRequest): Promise<Outcome<SessionOpened>> {
  return call('POST', '/api/claim', 201, parseSession, { json: request });
}

export function signIn(request: SignInRequest): Promise<Outcome<SessionOpened>> {
  return call('POST', '/api/session', 201, parseSession, { json: request });
}

/** The session behind this browser's cookie: ok, refused 401 (signed out), or another outcome. */
export function readSession(): Promise<Outcome<SessionInfo>> {
  return call('GET', '/api/session', 200, parseSession);
}

/** What setup still needs: ok, refused 401 (signed out), or another outcome. */
export function readHub(): Promise<Outcome<HubReport>> {
  return call('GET', '/api/hub', 200, parseHub);
}

// Household task 4 (P3): front_page.rs's closed set.
const NODE_STATES: readonly NodeState[] = ['here', 'running', 'silent', 'unheard', 'pending'];

/** The household exactly as the node writes it, or null: a node with a
 *  state this page does not know, a page that is not its own name's, or any
 *  extra field makes the whole reply unreadable, never a guess. */
export function parseHousehold(value: unknown): HouseholdReport | null {
  const v = record(value);
  if (!v || Object.keys(v).length !== 3) return null;
  const { household, hosting, nodes } = v;
  if (typeof household !== 'boolean' || typeof hosting !== 'boolean' || !Array.isArray(nodes)) return null;
  if (!household && nodes.length !== 0) return null;
  const read: HouseholdNode[] = [];
  for (const item of nodes) {
    const n = record(item);
    if (!n || Object.keys(n).length !== 6) return null;
    const { name, joined, state, heard_ago, hosting: hosts, page } = n;
    if (typeof name !== 'string' || nodeName(name) !== name) return null;
    if (!Number.isInteger(joined) || (joined as number) < 1) return null;
    if (!(NODE_STATES as readonly unknown[]).includes(state)) return null;
    if (heard_ago !== null && !(Number.isInteger(heard_ago) && (heard_ago as number) >= 0)) return null;
    if (typeof hosts !== 'boolean' || page !== `https://${name}.local/`) return null;
    read.push({ name, joined: joined as number, state: state as NodeState, heard_ago: heard_ago as number | null, hosting: hosts, page });
  }
  return { household, hosting, nodes: read };
}

export function readHousehold(): Promise<Outcome<HouseholdReport>> {
  return call('GET', '/api/household', 200, parseHousehold);
}

// Household task 4 (P3, §10 question 7): ticket.rs's unpadded base64url,
// within its cap.
const TICKET = /^[A-Za-z0-9_-]{1,2048}$/;

/** The link the host issued for `node`, exactly `https://<node>.local/ticket#<ticket>`, or null. */
export function parseTicketIssued(node: string, value: unknown): TicketIssued | null {
  const v = record(value);
  if (!v || Object.keys(v).length !== 1 || typeof v['url'] !== 'string') return null;
  const prefix = `https://${node}.local/ticket#`;
  const url = v['url'];
  return url.startsWith(prefix) && TICKET.test(url.slice(prefix.length)) ? { url } : null;
}

/** A one-time link that signs the owner in at `node`'s own page. */
export function askTicket(csrf: string, node: string): Promise<Outcome<TicketIssued>> {
  const ask: TicketAsk = { node };
  return call('POST', '/api/household/ticket', 201, (v) => parseTicketIssued(node, v), {
    json: ask,
    headers: { [CSRF_HEADER]: csrf },
  });
}

/** Whether `text` has a ticket's form (the page checks before it sends it). */
export function isTicket(text: string): boolean {
  return TICKET.test(text);
}

/** This node's own session for a ticket from the household's front door. */
export function useTicket(ticket: string): Promise<Outcome<SessionOpened>> {
  const exchange: TicketExchange = { ticket };
  return call('POST', '/api/session/ticket', 201, parseSession, { json: exchange });
}

export function signOut(csrf: string): Promise<Outcome<true>> {
  return call('DELETE', '/api/session', 204, () => true, { headers: { [CSRF_HEADER]: csrf } });
}

// 5c.4b-2: the node's name, by hostname.rs's rules: one label of lower-case
// letters, digits and inner hyphens, at most 63, and not `localhost`.
const LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;

/** The name the node would take for `typed`, in lower case, or null. */
export function nodeName(typed: string): string | null {
  const name = typed.toLowerCase();
  return LABEL.test(name) && name !== 'localhost' ? name : null;
}

/** A suggestion exactly as the node writes it: a name by the rules, or null. */
export function parseSuggestion(value: unknown): NameSuggestion | null {
  const v = record(value);
  if (!v || !('name' in v)) return null;
  const name = v['name'];
  if (name === null) return { name: null };
  return typeof name === 'string' && nodeName(name) === name ? { name } : null;
}

/** The node's answer to a rename: its new name, and the host that is `<name>.local`. */
export function parseRenamed(value: unknown): Renamed | null {
  const v = record(value);
  const name = v?.['name'];
  const host = v?.['host'];
  if (typeof name !== 'string' || nodeName(name) !== name || host !== `${name}.local`) return null;
  return { name, host };
}

/** The first free rikuriNN, or none: ok, refused 401 (signed out), or another outcome. */
export function readSuggestion(): Promise<Outcome<NameSuggestion>> {
  return call('GET', '/api/node/name/suggestion', 200, parseSuggestion);
}

export function renameNode(csrf: string, name: string): Promise<Outcome<Renamed>> {
  return call('PUT', '/api/node/name', 200, parseRenamed, { json: { name }, headers: { [CSRF_HEADER]: csrf } });
}

// Household task 3 (D31): adding a node. The password is confirmed by a
// step-up bound to exactly the one action it allows, sent beside it.
// Record: docs/build-records/2026-12-11-household-t3-join.md
const STEP_UP_HEADER = 'x-step-up';
const JOIN_PATH = '/api/household/join';

/** A step-up's token, or null: only a non-empty string. */
export function parseStepUp(value: unknown): string | null {
  const token = record(value)?.['token'];
  return typeof token === 'string' && token !== '' ? token : null;
}

/** The password again, for one action: ok with a token, refused 401 (wrong password), wait, or another outcome. */
export function stepUp(csrf: string, password: string, method: string, path: string): Promise<Outcome<string>> {
  return call('POST', '/api/step-up', 201, parseStepUp, { json: { password, method, path }, headers: { [CSRF_HEADER]: csrf } });
}

/** The 8-digit join code as the new node's screen shows it (1234-5678), with or without the hyphen or a space. */
export function joinCode(typed: string): string | null {
  const m = /^(\d{4})[- ]?(\d{4})$/.exec(typed.trim());
  return m ? `${m[1]}-${m[2]}` : null;
}

/** Where adding a node stands, exactly as the node writes it, or null. */
export function parseJoin(value: unknown): JoinReport | null {
  const v = record(value);
  switch (v?.['state']) {
    case 'idle':
    case 'connecting':
    case 'confirmed':
    case 'proven':
      return Object.keys(v).length === 1 ? ({ state: v['state'] } as JoinReport) : null;
    case 'check': {
      const check = v['check'];
      return typeof check === 'string' && /^\d{6}$/.test(check) ? { state: 'check', check } : null;
    }
    case 'refused': {
      const why = v['why'];
      return typeof why === 'string' && why.trim() !== '' ? { state: 'refused', why } : null;
    }
    case 'added': {
      const name = v['name'];
      return typeof name === 'string' && name.trim() !== '' && Object.keys(v).length === 2 ? { state: 'added', name } : null;
    }
    case 'unsure': {
      const name = v['name'];
      const why = v['why'];
      return typeof name === 'string' && name.trim() !== '' && typeof why === 'string' && why.trim() !== ''
        ? { state: 'unsure', name, why }
        : null;
    }
    default:
      return null;
  }
}

/** Starts adding the node at `address`: ok (accepted), refused 400/403/409 with words, or another outcome. */
export function startJoin(csrf: string, stepUpToken: string, start: JoinStart): Promise<Outcome<true>> {
  return call('POST', JOIN_PATH, 202, () => true, {
    json: start,
    headers: { [CSRF_HEADER]: csrf, [STEP_UP_HEADER]: stepUpToken },
  });
}

export function readJoin(): Promise<Outcome<JoinReport>> {
  return call('GET', JOIN_PATH, 200, parseJoin);
}

/** The owner's answer to the 6-digit check: ok, refused 409 (no check waits), or another outcome. */
export function answerJoin(csrf: string, answer: JoinAnswer): Promise<Outcome<true>> {
  return call('POST', `${JOIN_PATH}/answer`, 204, () => true, { json: answer, headers: { [CSRF_HEADER]: csrf } });
}
