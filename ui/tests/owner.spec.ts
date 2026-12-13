// The owner's pages (5c.3b): claim the node, sign in, see it is yours, sign
// out. The API is stubbed with its real shapes (src/generated, from the Rust
// types); the preview sends the node's CSP, as render.spec.ts checks.
// Record: docs/build-records/2026-11-11-5c3b-claim-and-sign-in.md
import { expect, test, type Page, type Request } from '@playwright/test';
import { readFileSync } from 'node:fs';
import type { ErrorReply } from '../src/generated/ErrorReply';
import type { HubReport } from '../src/generated/HubReport';
import type { HouseholdReport } from '../src/generated/HouseholdReport';
import type { LastRestart } from '../src/generated/LastRestart';
import type { NameSuggestion } from '../src/generated/NameSuggestion';
import type { Renamed } from '../src/generated/Renamed';
import type { SessionInfo } from '../src/generated/SessionInfo';
import type { SessionOpened } from '../src/generated/SessionOpened';
import type { SetupReport } from '../src/generated/SetupReport';

const en: Record<string, string> = JSON.parse(readFileSync(new URL('../src/i18n/en.json', import.meta.url), 'utf8'));
const t = (key: string): string => {
  const text = en[key];
  if (text === undefined) throw new Error(`no text for ${key}`);
  return text;
};

const CODE = 'K7QM-4XD9-TR';
const PASSWORD = 'correct horse battery staple';
const CSRF = 'csrf-token-for-the-test';
const FP = 'AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89';
const UNCLAIMED: SetupReport = { claimed: false, claim: 'armed', ca_fingerprint_sha256: FP, names: ['rikurisetup.local'] };
const CLAIMED: SetupReport = { claimed: true, claim: 'done', ca_fingerprint_sha256: FP, names: ['rikurisetup.local'] };
const OPENED: SessionOpened = { csrf_token: CSRF, issued_unix: 1_800_000_000, expires_unix: 1_802_592_000 };
const INFO: SessionInfo = OPENED;
const NODE_ID = '12345678-9abc-4ef0-8fed-cba987654321';
// D22: the node last restarted after a power cut.
const POWER_CUT: LastRestart = { cause: 'power-cut', at_unix: 1_800_000_400, last_alive_unix: 1_800_000_000 };
// 5c.4a: the hub of a node just claimed, not yet named.
const HUB: HubReport = {
  node_id: NODE_ID,
  steps: [
    { step: 'connection', state: 'done' },
    { step: 'owner', state: 'done' },
    { step: 'name', state: 'next' },
    { step: 'power', state: 'manual' },
    { step: 'bitcoin', state: 'later' },
    { step: 'lightning', state: 'later' },
    { step: 'backup', state: 'later' },
  ],
  restart: POWER_CUT,
};

type Answer = { status: number; body?: unknown; headers?: Record<string, string> } | 'offline';

/** Stubs the API: each key is "METHOD /path"; every request is kept.
 *  5c.4a: /home reads the hub, so it answers HUB unless a test says otherwise. */
async function api(page: Page, answers: Record<string, Answer | Answer[]>): Promise<Request[]> {
  const seen: Request[] = [];
  const all: Record<string, Answer | Answer[]> = { 'GET /api/hub': { status: 200, body: HUB }, ...answers };
  const queues = new Map(Object.entries(all).map(([k, v]) => [k, Array.isArray(v) ? [...v] : [v]]));
  await page.route('**/api/**', async (route) => {
    const req = route.request();
    seen.push(req);
    const key = `${req.method()} ${new URL(req.url()).pathname}`;
    const queue = queues.get(key);
    const answer = queue && (queue.length > 1 ? queue.shift() : queue[0]);
    if (!answer) return route.fulfill({ status: 599, body: `no stub for ${key}` });
    if (answer === 'offline') return route.abort();
    return route.fulfill({
      status: answer.status,
      headers: answer.headers,
      contentType: 'application/json',
      body: answer.body === undefined ? '' : JSON.stringify(answer.body),
    });
  });
  return seen;
}

const refused = (error: string, extra: Partial<ErrorReply> = {}): ErrorReply => ({ error, ...extra });

function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on('console', (m) => { if (m.type() === 'error' && !m.text().includes('Failed to load resource')) errors.push(m.text()); });
  page.on('pageerror', (e) => errors.push(e.message));
  return errors;
}

async function fillClaim(page: Page, code = CODE, password = PASSWORD, confirm = password) {
  await page.getByLabel(t('claim.code')).fill(code);
  await page.getByLabel(t('claim.password'), { exact: true }).fill(password);
  await page.getByLabel(t('claim.confirm')).fill(confirm);
}

test.describe('the secure page leads on by the node\'s state', () => {
  test('an unclaimed node: to the claim', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/');
    await expect(page.getByRole('link', { name: t('secure.claim_link') })).toHaveAttribute('href', '/claim');
  });

  test('a claimed node, signed out: to sign-in', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED }, 'GET /api/session': { status: 401, body: refused('not signed in') } });
    await page.goto('/');
    await expect(page.getByRole('link', { name: t('secure.signin_link') })).toHaveAttribute('href', '/signin');
    await expect(page.getByRole('link', { name: t('secure.claim_link') })).toHaveCount(0);
  });

  test('a claimed node, signed in: to the node', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED }, 'GET /api/session': { status: 200, body: INFO } });
    await page.goto('/');
    await expect(page.getByRole('link', { name: t('secure.home_link') })).toHaveAttribute('href', '/home');
  });
});

test.describe('the claim', () => {
  test('asks for the code and a password typed twice, with the rule, the tip and the warning', async ({ page }) => {
    const errors = watchErrors(page);
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/claim');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(t('claim.title'));
    await expect(page.getByLabel(t('claim.code'))).toHaveAttribute('autocomplete', 'one-time-code');
    for (const label of [t('claim.password'), t('claim.confirm')]) {
      const field = page.getByLabel(label, { exact: true });
      await expect(field).toHaveAttribute('type', 'password');
      await expect(field).toHaveAttribute('autocomplete', 'new-password');
    }
    await expect(page.getByText(t('claim.tip'))).toBeVisible();
    await expect(page.getByText(t('claim.keep'))).toBeVisible();
    expect(t('claim.keep').toLowerCase()).toContain('password manager');
    await expect(page.getByRole('button', { name: t('claim.submit') })).toBeDisabled();
    expect(await page.locator('form[action]').count()).toBe(0);
    expect(errors).toEqual([]);
  });

  test('submits only when the rule holds and both passwords match', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/claim');
    const submit = page.getByRole('button', { name: t('claim.submit') });
    await fillClaim(page, CODE, 'too short', 'too short');
    await expect(page.getByText(t('claim.rule'))).toHaveAttribute('data-met', 'false');
    await expect(submit).toBeDisabled();
    await fillClaim(page, CODE, PASSWORD, PASSWORD + 'x');
    await expect(page.getByText(t('claim.rule'))).toHaveAttribute('data-met', 'true');
    await expect(page.getByText(t('claim.mismatch'))).toBeVisible();
    await expect(submit).toBeDisabled();
    await fillClaim(page, '', PASSWORD, PASSWORD);
    await expect(submit).toBeDisabled();
    await fillClaim(page);
    await expect(page.getByText(t('claim.mismatch'))).toHaveCount(0);
    await expect(submit).toBeEnabled();
  });

  // 2026-11-26 (claim-code-clarity): the owner typed the fingerprint as the
  // code, and each try counted against the node's 20. What cannot be a code
  // (claim.rs: ALPHABET, CODE_LEN, normalize) is said here and never sent.
  for (const [why, typed] of [
    ['the fingerprint', FP],
    ['a fingerprint line', 'CE:1E:B9:F8:3F:01:D0:D9:E6:8A:C4:48:75:AC:95:CE'],
    ['nine symbols', 'K7QM-4XD9-T'],
    ['eleven symbols', 'K7QM-4XD9-TRX'],
    ['a zero', 'K7QM-4XD0-TR'],
    ['a one', 'K7QM-4XD1-TR'],
    ['an O', 'K7QM-4XDO-TR'],
    ['an I', 'K7QM-4XDI-TR'],
    ['an L', 'K7QM-4XDL-TR'],
  ] as const) {
    test(`what cannot be a code is said, and nothing is sent: ${why}`, async ({ page }) => {
      const seen = await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
      await page.goto('/claim');
      const submit = page.getByRole('button', { name: t('claim.submit') });
      await fillClaim(page, typed);
      await expect(page.getByText(t('claim.not_a_code'))).toBeVisible();
      await expect(submit).toBeDisabled();
      await submit.click({ force: true });
      await page.getByLabel(t('claim.password'), { exact: true }).press('Enter');
      expect(seen.filter((r) => r.method() === 'POST')).toEqual([]);
    });
  }

  test('no hint while the code is empty, and none for a code the node could take', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/claim');
    await expect(page.getByText(t('claim.not_a_code'))).toHaveCount(0);
    await fillClaim(page);
    await expect(page.getByText(t('claim.not_a_code'))).toHaveCount(0);
  });

  test('a code half typed is not scolded until the field is left', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/claim');
    const field = page.getByLabel(t('claim.code'));
    await field.fill('K7QM');
    await expect(page.getByText(t('claim.not_a_code'))).toHaveCount(0);
    await page.getByLabel(t('claim.password'), { exact: true }).focus();
    await expect(page.getByText(t('claim.not_a_code'))).toBeVisible();
  });

  // Verifier I1: every symbol of the node's alphabet (claim.rs ALPHABET),
  // capital and small, is taken; claim.rs's own test ties the page's copy.
  for (const typed of ['ABCD-EFGH-JK', 'MNPQ-RSTU-VW', 'XYZ2-3456-78', '9ABC-DEFG-HJ',
                       'abcd-efgh-jk', 'mnpq-rstu-vw', 'xyz2-3456-78', '9abc-defg-hj']) {
    test(`every symbol the node uses is taken: ${typed}`, async ({ page }) => {
      await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
      await page.goto('/claim');
      await fillClaim(page, typed);
      await expect(page.getByText(t('claim.not_a_code'))).toHaveCount(0);
      await expect(page.getByRole('button', { name: t('claim.submit') })).toBeEnabled();
    });
  }

  for (const typed of ['k7qm-4xd9-tr', 'K7QM 4XD9 TR', 'K7QM4XD9TR']) {
    test(`a right code typed loosely is still sent, as typed: ${typed}`, async ({ page }) => {
      const seen = await api(page, {
        'GET /api/setup': { status: 200, body: UNCLAIMED },
        'POST /api/claim': { status: 201, body: OPENED },
        'GET /api/session': { status: 200, body: INFO },
      });
      await page.goto('/claim');
      await fillClaim(page, typed);
      await expect(page.getByText(t('claim.not_a_code'))).toHaveCount(0);
      await page.getByRole('button', { name: t('claim.submit') }).click();
      await expect(page).toHaveURL(/\/home$/);
      const posts = seen.filter((r) => r.method() === 'POST');
      expect(JSON.parse(posts[0]!.postData() ?? '')).toEqual({ code: typed, password: PASSWORD });
    });
  }

  test('the words say the fingerprint is not the code, and only the newest code works', () => {
    expect(t('claim.not_a_code')).toContain('fingerprint');
    expect(t('claim.code_hint')).toContain('fingerprint');
    expect(t('claim.wrong_code')).toContain('newest');
  });

  test('the rule counts characters, as the node does, not bytes', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/claim');
    await fillClaim(page, CODE, 'ééééééééééé', 'ééééééééééé'); // 11 characters, 22 bytes
    await expect(page.getByText(t('claim.rule'))).toHaveAttribute('data-met', 'false');
    await fillClaim(page, CODE, 'éééééééééééé', 'éééééééééééé'); // 12
    await expect(page.getByText(t('claim.rule'))).toHaveAttribute('data-met', 'true');
  });

  test('the show toggle reveals the passwords and hides them again', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/claim');
    const field = page.getByLabel(t('claim.password'), { exact: true });
    await page.getByRole('button', { name: t('password.show') }).click();
    await expect(field).toHaveAttribute('type', 'text');
    await page.getByRole('button', { name: t('password.hide') }).click();
    await expect(field).toHaveAttribute('type', 'password');
  });

  test('a claim sends the code and password once, in the body only, and opens the node', async ({ page }) => {
    const seen = await api(page, {
      'GET /api/setup': { status: 200, body: UNCLAIMED },
      'POST /api/claim': { status: 201, body: OPENED },
      'GET /api/session': { status: 200, body: INFO },
    });
    await page.goto('/claim');
    await fillClaim(page);
    await page.getByRole('button', { name: t('claim.submit') }).click();
    await expect(page).toHaveURL(/\/home$/);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(t('home.title'));
    const posts = seen.filter((r) => r.method() === 'POST');
    expect(posts.map((r) => new URL(r.url()).pathname)).toEqual(['/api/claim']);
    expect(posts[0]!.headers()['content-type']).toContain('application/json');
    expect(JSON.parse(posts[0]!.postData() ?? '')).toEqual({ code: CODE, password: PASSWORD });
    for (const r of seen) {
      expect(r.url()).not.toContain(encodeURIComponent(PASSWORD));
      expect(r.url()).not.toContain(CODE);
      if (r !== posts[0]) expect(r.postData() ?? '').not.toContain(PASSWORD);
    }
    expect(page.url()).not.toContain(CODE);
  });

  for (const [why, answer, key, cleared] of [
    ['a wrong code', { status: 401, body: refused('claim refused') }, 'claim.wrong_code', 'code'],
    ['an already claimed node', { status: 409, body: refused('already claimed') }, 'claim.already', 'none'],
    ['the password rule', { status: 422, body: refused('a password needs at least 12 characters (11 given)') }, 'claim.policy', 'passwords'],
    ['a server failure', { status: 500, body: refused('internal error') }, 'form.unknown', 'none'],
    ['no answer', 'offline', 'form.offline', 'none'],
    ['an answer that is not the API\'s', { status: 502, body: '<html>' }, 'form.unknown', 'none'],
    // Repair 1 (verifier I2): the framework's own refusals, in plain text, not the API's shape.
    ['a body too large', { status: 413, body: 'length limit exceeded' }, 'form.unknown', 'none'],
    ['a body the node cannot read', { status: 400, body: 'Failed to parse the request body as JSON' }, 'form.unknown', 'none'],
  ] as const) {
    test(`a refused claim: ${why}`, async ({ page }) => {
      await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED }, 'POST /api/claim': answer as Answer });
      await page.goto('/claim');
      await fillClaim(page);
      await page.getByRole('button', { name: t('claim.submit') }).click();
      await expect(page.getByRole('alert')).toContainText(t(key));
      await expect(page).toHaveURL(/\/claim$/);
      const code = page.getByLabel(t('claim.code'));
      const password = page.getByLabel(t('claim.password'), { exact: true });
      await expect(code).toHaveValue(cleared === 'code' ? '' : CODE);
      await expect(password).toHaveValue(cleared === 'passwords' ? '' : PASSWORD);
      if (key === 'claim.already') {
        await expect(page.getByRole('link', { name: t('secure.signin_link') })).toHaveAttribute('href', '/signin');
      }
    });
  }

  test('the node\'s own words for the password rule are shown', async ({ page }) => {
    const words = 'a password needs at least 12 characters (11 given)';
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED }, 'POST /api/claim': { status: 422, body: refused(words) } });
    await page.goto('/claim');
    await fillClaim(page);
    await page.getByRole('button', { name: t('claim.submit') }).click();
    await expect(page.getByRole('alert')).toContainText(words);
  });

  test('too many tries: the form waits the seconds the node says, counting down', async ({ page }) => {
    await page.clock.install();
    await api(page, {
      'GET /api/setup': { status: 200, body: UNCLAIMED },
      'POST /api/claim': { status: 429, body: refused('too many tries', { retry_after_seconds: 3 }), headers: { 'retry-after': '3' } },
    });
    await page.goto('/claim');
    await fillClaim(page);
    const submit = page.getByRole('button', { name: t('claim.submit') });
    await submit.click();
    const alert = page.getByRole('alert');
    await expect(alert).toContainText(t('form.wait').replace('{seconds}', '3'));
    await expect(submit).toBeDisabled();
    await page.clock.runFor(1000);
    await expect(alert).toContainText(t('form.wait').replace('{seconds}', '2'));
    await page.clock.runFor(2000);
    await expect(submit).toBeEnabled();
  });

  test('a node already claimed says so on arrival and leads to sign-in', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED } });
    await page.goto('/claim');
    await expect(page.getByText(t('claim.already'))).toBeVisible();
    await expect(page.getByRole('link', { name: t('secure.signin_link') })).toHaveAttribute('href', '/signin');
    await expect(page.getByLabel(t('claim.code'))).toHaveCount(0);
  });
});

test.describe('sign-in', () => {
  test('asks for the password, as a current password', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED } });
    await page.goto('/signin');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(t('signin.title'));
    const field = page.getByLabel(t('signin.password'), { exact: true });
    await expect(field).toHaveAttribute('type', 'password');
    await expect(field).toHaveAttribute('autocomplete', 'current-password');
  });

  test('a right password opens the node; the password is sent once, in the body', async ({ page }) => {
    const seen = await api(page, {
      'GET /api/setup': { status: 200, body: CLAIMED },
      'POST /api/session': { status: 201, body: OPENED },
      'GET /api/session': { status: 200, body: INFO },
    });
    await page.goto('/signin');
    await page.getByLabel(t('signin.password'), { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: t('signin.submit') }).click();
    await expect(page).toHaveURL(/\/home$/);
    const posts = seen.filter((r) => r.method() === 'POST');
    expect(posts.length).toBe(1);
    expect(JSON.parse(posts[0]!.postData() ?? '')).toEqual({ password: PASSWORD });
    for (const r of seen) expect(r.url()).not.toContain(encodeURIComponent(PASSWORD));
  });

  test('a wrong password is said plainly, and the field is cleared', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED }, 'POST /api/session': { status: 401, body: refused('sign-in refused') } });
    await page.goto('/signin');
    await page.getByLabel(t('signin.password'), { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: t('signin.submit') }).click();
    await expect(page.getByRole('alert')).toContainText(t('signin.wrong'));
    await expect(page.getByLabel(t('signin.password'), { exact: true })).toHaveValue('');
  });

  test('too many tries: the form waits', async ({ page }) => {
    await page.clock.install();
    await api(page, {
      'GET /api/setup': { status: 200, body: CLAIMED },
      'POST /api/session': { status: 429, body: refused('too many tries', { retry_after_seconds: 2 }), headers: { 'retry-after': '2' } },
    });
    await page.goto('/signin');
    await page.getByLabel(t('signin.password'), { exact: true }).fill(PASSWORD);
    const submit = page.getByRole('button', { name: t('signin.submit') });
    await submit.click();
    await expect(page.getByRole('alert')).toContainText(t('form.wait').replace('{seconds}', '2'));
    await expect(submit).toBeDisabled();
    await page.clock.runFor(2000);
    await expect(submit).toBeEnabled();
  });

  // #186 H7: while the page waits, it offers the sign-in pass from the node's
  // screen; a pass typed lifts the wait, and is sent once, in the body.
  test('too many tries: the pass from the node\'s screen gets past the wait', async ({ page }) => {
    await page.clock.install();
    const seen = await api(page, {
      'GET /api/setup': { status: 200, body: CLAIMED },
      'POST /api/session': [
        { status: 429, body: refused('too many tries', { retry_after_seconds: 300 }), headers: { 'retry-after': '300' } },
        { status: 201, body: OPENED },
      ],
      'GET /api/session': { status: 200, body: INFO },
    });
    await page.goto('/signin');
    await expect(page.getByLabel(t('signin.pass'), { exact: true })).toHaveCount(0);
    await page.getByLabel(t('signin.password'), { exact: true }).fill(PASSWORD);
    const submit = page.getByRole('button', { name: t('signin.submit') });
    await submit.click();
    await expect(submit).toBeDisabled();
    await expect(page.getByText(t('signin.pass_hint'))).toBeVisible();
    const field = page.getByLabel(t('signin.pass'), { exact: true });
    await expect(field).toHaveAttribute('autocomplete', 'off');
    await field.fill(` ${CODE} `);
    await expect(submit).toBeEnabled();
    await submit.click();
    await expect(page).toHaveURL(/\/home$/);
    const posts = seen.filter((r) => r.method() === 'POST');
    expect(posts.length).toBe(2);
    expect(JSON.parse(posts[0]!.postData() ?? '')).toEqual({ password: PASSWORD });
    expect(JSON.parse(posts[1]!.postData() ?? '')).toEqual({ password: PASSWORD, pass: CODE });
    for (const r of seen) expect(r.url()).not.toContain(CODE);
  });

  test('a refused sign-in with a pass says the password or the pass is wrong', async ({ page }) => {
    await page.clock.install();
    await api(page, {
      'GET /api/setup': { status: 200, body: CLAIMED },
      'POST /api/session': [
        { status: 429, body: refused('too many tries', { retry_after_seconds: 300 }), headers: { 'retry-after': '300' } },
        { status: 401, body: refused('sign-in refused') },
      ],
    });
    await page.goto('/signin');
    await page.getByLabel(t('signin.password'), { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: t('signin.submit') }).click();
    await page.getByLabel(t('signin.pass'), { exact: true }).fill(CODE);
    await page.getByRole('button', { name: t('signin.submit') }).click();
    await expect(page.getByRole('alert')).toContainText(t('signin.wrong_with_pass'));
    await expect(page.getByLabel(t('signin.password'), { exact: true })).toHaveValue('');
    await expect(page.getByLabel(t('signin.pass'), { exact: true })).toHaveValue(CODE);
  });

  // Repair 1 (verifier I2): every other answer is said, and the password is kept to try again.
  for (const [why, answer, key] of [
    ['a server failure', { status: 500, body: refused('internal error') }, 'form.unknown'],
    ['no answer', 'offline', 'form.offline'],
    ['an answer that is not the API\'s', { status: 502, body: '<html>' }, 'form.unknown'],
    ['a body too large', { status: 413, body: 'length limit exceeded' }, 'form.unknown'],
    ['a body the node cannot read', { status: 400, body: 'Failed to parse the request body as JSON' }, 'form.unknown'],
  ] as const) {
    test(`a refused sign-in: ${why}`, async ({ page }) => {
      await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED }, 'POST /api/session': answer as Answer });
      await page.goto('/signin');
      await page.getByLabel(t('signin.password'), { exact: true }).fill(PASSWORD);
      await page.getByRole('button', { name: t('signin.submit') }).click();
      await expect(page.getByRole('alert')).toContainText(t(key));
      await expect(page.getByRole('alert')).not.toContainText(t('signin.wrong'));
      await expect(page).toHaveURL(/\/signin$/);
      await expect(page.getByLabel(t('signin.password'), { exact: true })).toHaveValue(PASSWORD);
    });
  }

  test('an unclaimed node leads to the claim instead', async ({ page }) => {
    await api(page, { 'GET /api/setup': { status: 200, body: UNCLAIMED } });
    await page.goto('/signin');
    await expect(page.getByText(t('signin.unclaimed'))).toBeVisible();
    await expect(page.getByRole('link', { name: t('secure.claim_link') })).toHaveAttribute('href', '/claim');
  });
});

test.describe('the node, signed in', () => {
  test('says it is yours, until when, and signs out with the CSRF token', async ({ page }) => {
    const errors = watchErrors(page);
    const seen = await api(page, {
      'GET /api/session': [{ status: 200, body: INFO }, { status: 401, body: refused('not signed in') }],
      'DELETE /api/session': { status: 204 },
      'GET /api/setup': { status: 200, body: CLAIMED },
    });
    await page.goto('/home');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(t('home.title'));
    await expect(page.getByText(t('home.until').split('{date}')[0]!.trim())).toBeVisible();
    await page.getByRole('button', { name: t('home.signout') }).click();
    await expect(page).toHaveURL(/\/signin$/);
    const out = seen.find((r) => r.method() === 'DELETE');
    expect(out, 'a sign-out request').toBeTruthy();
    expect(out!.headers()['x-csrf-token']).toBe(CSRF);
    expect(errors).toEqual([]);
  });

  test('signed out already: to sign-in', async ({ page }) => {
    await api(page, { 'GET /api/session': { status: 401, body: refused('not signed in') }, 'GET /api/setup': { status: 200, body: CLAIMED } });
    await page.goto('/home');
    await expect(page).toHaveURL(/\/signin$/);
  });

  test('a sign-out that fails is said, and the page stays', async ({ page }) => {
    await api(page, {
      'GET /api/session': { status: 200, body: INFO },
      'DELETE /api/session': { status: 500, body: refused('internal error') },
    });
    await page.goto('/home');
    await page.getByRole('button', { name: t('home.signout') }).click();
    await expect(page.getByRole('alert')).toContainText(t('form.unknown'));
    await expect(page).toHaveURL(/\/home$/);
  });

  // Repair 1 (verifier I2, N4).
  test('a sign-out with no answer is said, and the page stays', async ({ page }) => {
    await api(page, { 'GET /api/session': { status: 200, body: INFO }, 'DELETE /api/session': 'offline' });
    await page.goto('/home');
    await page.getByRole('button', { name: t('home.signout') }).click();
    await expect(page.getByRole('alert')).toContainText(t('form.offline'));
    await expect(page).toHaveURL(/\/home$/);
  });

  test('a sign-out of a session that has already ended: to sign-in', async ({ page }) => {
    await api(page, {
      'GET /api/session': { status: 200, body: INFO },
      'DELETE /api/session': { status: 401, body: refused('not signed in') },
      'GET /api/setup': { status: 200, body: CLAIMED },
    });
    await page.goto('/home');
    await page.getByRole('button', { name: t('home.signout') }).click();
    await expect(page).toHaveURL(/\/signin$/);
  });
});

// Repair 1 (verifier N4): a session the page cannot read leads nowhere, rather than to a guess.
test('the secure page guesses no way on when the session cannot be read', async ({ page }) => {
  await api(page, { 'GET /api/setup': { status: 200, body: CLAIMED }, 'GET /api/session': 'offline' });
  await page.goto('/');
  await expect(page.getByText(t('state.done'))).toBeVisible();
  for (const key of ['secure.claim_link', 'secure.signin_link', 'secure.home_link']) {
    await expect(page.getByRole('link', { name: t(key) })).toHaveCount(0);
  }
});

// Repair 1 (verifier N2): the owner's pages, like the setup pages in
// render.spec.ts, fit the screen with every control at least 44 px, and are
// drawn under the node's CSP with no violation and no error.
for (const [path, answers, ready] of [
  ['/claim', { 'GET /api/setup': { status: 200, body: UNCLAIMED } }, 'claim.submit'],
  ['/signin', { 'GET /api/setup': { status: 200, body: CLAIMED } }, 'signin.submit'],
  ['/home', { 'GET /api/session': { status: 200, body: INFO } }, 'home.signout'],
] as const) {
  test(`${path} fits, with every control at least 44 px, under the node's CSP`, async ({ page }) => {
    await page.addInitScript(() => {
      const seen: string[] = [];
      (window as unknown as { __violations: string[] }).__violations = seen;
      document.addEventListener('securitypolicyviolation', (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
    });
    const errors = watchErrors(page);
    await api(page, answers as Record<string, Answer>);
    await page.goto(path);
    await expect(page.getByRole('button', { name: t(ready) })).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow, 'no sideways scroll').toBeLessThanOrEqual(0);
    const small = await page.evaluate(() =>
      [...document.querySelectorAll('a[href], button, input')]
        .filter((el) => (el as HTMLElement).offsetParent !== null)
        .map((el) => ({ text: el.textContent?.trim() || el.id, box: el.getBoundingClientRect() }))
        .filter(({ box }) => box.height < 44 || box.width < 44)
        .map(({ text }) => text),
    );
    expect(small, 'every control at least 44 px').toEqual([]);
    expect(await page.evaluate(() => (window as unknown as { __violations: string[] }).__violations)).toEqual([]);
    expect(errors).toEqual([]);
  });
}

// 5c.4a: /home is the SetupHub. Each step is said in words, its state too
// (never by colour alone), and only the node's own answer marks one done.
// Record: docs/build-records/2026-11-11-5c4a-uuid-and-setup-hub.md
test.describe('the SetupHub', () => {
  const STEPS = ['connection', 'owner', 'name', 'power', 'bitcoin', 'lightning', 'backup'] as const;

  test('lists every step in order, with its state in words, and the node\'s ID', async ({ page }) => {
    const errors = watchErrors(page);
    await api(page, { 'GET /api/session': { status: 200, body: INFO } });
    await page.goto('/home');
    await expect(page.getByRole('heading', { name: t('hub.title') })).toBeVisible();
    const items = page.getByRole('list', { name: t('hub.title') }).getByRole('listitem');
    await expect(items).toHaveCount(STEPS.length);
    for (const [i, step] of STEPS.entries()) {
      const item = items.nth(i);
      const want = HUB.steps[i]!.state;
      await expect(item).toHaveAttribute('data-step', step);
      await expect(item).toHaveAttribute('data-state', want);
      await expect(item).toContainText(t(`hub.step.${step}`));
      await expect(item).toContainText(t(`hub.state.${want}`));
    }
    await expect(items.nth(2)).toContainText(t('hub.name_next'));
    await expect(page.getByText(t('hub.node_id'))).toBeVisible();
    await expect(page.getByText(NODE_ID)).toBeVisible();
    expect(errors).toEqual([]);
  });

  test('a step the node could not read says so, and is never shown as done', async ({ page }) => {
    const hub: HubReport = { ...HUB, steps: HUB.steps.map((s) => (s.step === 'name' ? { ...s, state: 'unknown' } : s)) };
    await api(page, { 'GET /api/session': { status: 200, body: INFO }, 'GET /api/hub': { status: 200, body: hub } });
    await page.goto('/home');
    const name = page.locator('li[data-step="name"]');
    await expect(name).toHaveAttribute('data-state', 'unknown');
    await expect(name).toContainText(t('hub.state.unknown'));
    await expect(name).not.toContainText(t('hub.state.done'));
  });

  test('a named node: the name is done', async ({ page }) => {
    const hub: HubReport = { ...HUB, steps: HUB.steps.map((s) => (s.step === 'name' ? { ...s, state: 'done' } : s)) };
    await api(page, { 'GET /api/session': { status: 200, body: INFO }, 'GET /api/hub': { status: 200, body: hub } });
    await page.goto('/home');
    const name = page.locator('li[data-step="name"]');
    await expect(name).toHaveAttribute('data-state', 'done');
    await expect(name).toContainText(t('hub.state.done'));
    await expect(name).not.toContainText(t('hub.name_next'));
  });

  // Stage 1 (plan §4.1): the firmware's power-return setting, which the node
  // can't read. Record: docs/build-records/2026-11-22-power-return-step.md
  test('the power step explains the firmware setting, says it can\'t be checked, and is never done', async ({ page }) => {
    const errors = watchErrors(page);
    await api(page, { 'GET /api/session': { status: 200, body: INFO } });
    await page.goto('/home');
    const power = page.locator('li[data-step="power"]');
    await expect(power).toHaveAttribute('data-state', 'manual');
    await expect(power).toContainText(t('hub.step.power'));
    await expect(power).toContainText(t('hub.state.manual'));
    await expect(power).toContainText(t('hub.power_how'));
    await expect(power).not.toContainText(t('hub.state.done'));
    await expect(power).not.toContainText(t('hub.state.unknown'));
    await expect(power.locator('.mark')).toHaveText('i');
    expect(errors).toEqual([]);
  });

  test('signed out when the hub is read: to sign-in', async ({ page }) => {
    await api(page, {
      'GET /api/session': { status: 200, body: INFO },
      'GET /api/hub': { status: 401, body: refused('sign-in required') },
      'GET /api/setup': { status: 200, body: CLAIMED },
    });
    await page.goto('/home');
    await expect(page).toHaveURL(/\/signin$/);
  });

  for (const [why, answer] of [
    ['the node fails', { status: 500, body: refused('internal error') }],
    ['no answer', 'offline'],
    ['an answer that is not the hub', { status: 200, body: { node_id: NODE_ID, steps: [{ step: 'name', state: 'finished' }], restart: POWER_CUT } }],
    ['a step the page does not know', { status: 200, body: { node_id: NODE_ID, steps: [{ step: 'tor', state: 'done' }], restart: POWER_CUT } }],
    ['no node ID', { status: 200, body: { node_id: '', steps: HUB.steps, restart: POWER_CUT } }],
    ['a step listed twice', { status: 200, body: { node_id: NODE_ID, steps: [...HUB.steps, HUB.steps[0]], restart: POWER_CUT } }],
    // Repair 1 (verifier nit 2): only the node's whole list, in its order, is the hub.
    ['no steps', { status: 200, body: { node_id: NODE_ID, steps: [], restart: POWER_CUT } }],
    ['some steps missing', { status: 200, body: { node_id: NODE_ID, steps: HUB.steps.slice(0, 3), restart: POWER_CUT } }],
    ['the steps out of order', { status: 200, body: { node_id: NODE_ID, steps: [...HUB.steps].reverse(), restart: POWER_CUT } }],
    ['a node ID that is not a UUID', { status: 200, body: { node_id: 'x', steps: HUB.steps, restart: POWER_CUT } }],
    // D22: a restart that is neither null nor exactly the node's.
    ['no restart at all', { status: 200, body: { node_id: NODE_ID, steps: HUB.steps } }],
    ['a cause the page does not know', { status: 200, body: { ...HUB, restart: { ...POWER_CUT, cause: 'power-outage' } } }],
    ['a time that is text', { status: 200, body: { ...HUB, restart: { ...POWER_CUT, at_unix: '1800000400' } } }],
    ['a time before 1970', { status: 200, body: { ...HUB, restart: { ...POWER_CUT, at_unix: -1 } } }],
    ['a time that is not whole', { status: 200, body: { ...HUB, restart: { ...POWER_CUT, last_alive_unix: 1.5 } } }],
    ['a power cut with no time', { status: 200, body: { ...HUB, restart: { ...POWER_CUT, last_alive_unix: null } } }],
    ['a clean shutdown with no time', { status: 200, body: { ...HUB, restart: { cause: 'clean', at_unix: 9, last_alive_unix: null } } }],
    ['a first boot with a time before it', { status: 200, body: { ...HUB, restart: { cause: 'first-boot', at_unix: 9, last_alive_unix: 8 } } }],
    ['a restart with more than the node writes', { status: 200, body: { ...HUB, restart: { ...POWER_CUT, evidence: [] } } }],
    ['a restart that is a list', { status: 200, body: { ...HUB, restart: [POWER_CUT] } }],
  ] as const) {
    test(`the hub unread when ${why}: said, never a guess, and sign-out stays`, async ({ page }) => {
      await api(page, { 'GET /api/session': { status: 200, body: INFO }, 'GET /api/hub': answer as Answer });
      await page.goto('/home');
      await expect(page.getByText(t('hub.unreadable'))).toBeVisible();
      await expect(page.locator('li[data-step]')).toHaveCount(0);
      await expect(page.getByText(t('hub.state.done'), { exact: true })).toHaveCount(0);
      await expect(page.getByRole('button', { name: t('home.signout') })).toBeVisible();
    });
  }
});

// D22: why the node last restarted, in one sentence on the SetupHub, its
// times in the browser's own zone; only what the node's record shows.
// Record: docs/build-records/2026-11-19-boot-cause-sentence.md
test.describe('the last restart', () => {
  const AT = 1_800_000_400;
  const ALIVE = 1_800_000_000;
  const CASES: readonly (readonly [LastRestart, string])[] = [
    [{ cause: 'power-cut', at_unix: AT, last_alive_unix: ALIVE }, 'restart.power-cut.alive'],
    [{ cause: 'clean', at_unix: AT, last_alive_unix: ALIVE }, 'restart.clean.alive'],
    [{ cause: 'update-applied', at_unix: AT, last_alive_unix: null }, 'restart.update-applied'],
    [{ cause: 'update-applied', at_unix: AT, last_alive_unix: ALIVE }, 'restart.update-applied.alive'],
    [{ cause: 'rolled-back', at_unix: AT, last_alive_unix: null }, 'restart.rolled-back'],
    [{ cause: 'rolled-back', at_unix: AT, last_alive_unix: ALIVE }, 'restart.rolled-back.alive'],
    [{ cause: 'kernel-crash', at_unix: AT, last_alive_unix: null }, 'restart.kernel-crash'],
    [{ cause: 'kernel-crash', at_unix: AT, last_alive_unix: ALIVE }, 'restart.kernel-crash.alive'],
    [{ cause: 'watchdog', at_unix: AT, last_alive_unix: null }, 'restart.watchdog'],
    [{ cause: 'watchdog', at_unix: AT, last_alive_unix: ALIVE }, 'restart.watchdog.alive'],
    [{ cause: 'unknown', at_unix: AT, last_alive_unix: null }, 'restart.unknown'],
    [{ cause: 'unknown', at_unix: AT, last_alive_unix: ALIVE }, 'restart.unknown.alive'],
    [{ cause: 'first-boot', at_unix: AT, last_alive_unix: null }, 'restart.first-boot'],
  ];
  const card = (page: Page) => page.getByRole('region', { name: t('restart.title') });
  // The browser's own way of saying a time, as the page says it.
  const said = (page: Page, unix: number) => page.evaluate((u) => new Date(u * 1000).toLocaleString(), unix);

  for (const [restart, key] of CASES) {
    test(`${restart.cause}${restart.last_alive_unix === null ? '' : ', with a last-alive time'}: one sentence`, async ({ page }) => {
      const errors = watchErrors(page);
      await api(page, { 'GET /api/session': { status: 200, body: INFO }, 'GET /api/hub': { status: 200, body: { ...HUB, restart } } });
      await page.goto('/home');
      const want = t(key).replace('{at}', await said(page, AT)).replace('{alive}', await said(page, ALIVE));
      await expect(card(page)).toHaveAttribute('data-restart', restart.cause);
      await expect(card(page).getByRole('paragraph')).toHaveText(want);
      expect(want).not.toContain('{');
      expect(errors).toEqual([]);
    });
  }

  test('every cause the node writes has its sentence', () => {
    const causes = new Set(CASES.map(([r]) => r.cause));
    expect([...causes].sort()).toEqual(
      ['clean', 'first-boot', 'kernel-crash', 'power-cut', 'rolled-back', 'unknown', 'update-applied', 'watchdog'],
    );
  });

  test('a restart the node could not read says so, and the steps stay', async ({ page }) => {
    await api(page, { 'GET /api/session': { status: 200, body: INFO }, 'GET /api/hub': { status: 200, body: { ...HUB, restart: null } } });
    await page.goto('/home');
    await expect(card(page)).toHaveAttribute('data-restart', 'unread');
    await expect(card(page).getByRole('paragraph')).toHaveText(t('restart.unread'));
    await expect(page.locator('li[data-step]')).toHaveCount(7);
  });

  test('no claim the node cannot check', () => {
    const texts = Object.entries(en).filter(([k]) => k.startsWith('restart.')).map(([, v]) => v.toLowerCase());
    for (const word of ['funds', 'data', 'safe', 'not affected']) {
      expect(texts.filter((v) => v.includes(word)), word).toEqual([]);
    }
  });
});

// 5c.4b-2: naming the node, during setup only. The page suggests the first
// free rikuriNN, lets the owner change it, renames, and then opens the new
// name's sign-in: the session's cookie is the old name's.
// Record: docs/build-records/2026-11-13-5c4b2-naming-page.md
test.describe('naming the node', () => {
  const SUGGESTED: NameSuggestion = { name: 'rikuri03' };
  const RENAMED: Renamed = { name: 'rikuri03', host: 'rikuri03.local' };
  const NAMED: HubReport = { ...HUB, steps: HUB.steps.map((s) => (s.step === 'name' ? { ...s, state: 'done' } : s)) };
  const SIGNED_IN = { 'GET /api/session': { status: 200, body: INFO } } as const;
  const field = (page: Page) => page.getByLabel(t('name.field'));
  const submit = (page: Page) => page.getByRole('button', { name: t('name.submit') });
  const renames = (seen: Request[]) => seen.filter((r) => r.method() === 'PUT' && new URL(r.url()).pathname === '/api/node/name');

  test('the hub links to the naming page while the name is next, and not once it is done', async ({ page }) => {
    await api(page, SIGNED_IN);
    await page.goto('/home');
    const link = page.locator('li[data-step="name"]').getByRole('link', { name: t('hub.name_link') });
    await expect(link).toHaveAttribute('href', '/name');
    await page.unrouteAll();
    await api(page, { ...SIGNED_IN, 'GET /api/hub': { status: 200, body: NAMED } });
    await page.goto('/home');
    await expect(page.locator('li[data-step="name"]')).toHaveAttribute('data-state', 'done');
    await expect(page.getByRole('link', { name: t('hub.name_link') })).toHaveCount(0);
  });

  test('suggests the first free name, and renames to it with the CSRF token, once', async ({ page }) => {
    const errors = watchErrors(page);
    const seen = await api(page, {
      ...SIGNED_IN,
      'GET /api/node/name/suggestion': { status: 200, body: SUGGESTED },
      'PUT /api/node/name': { status: 200, body: RENAMED },
    });
    await page.route('https://rikuri03.local/**', (route) => route.fulfill({ status: 200, contentType: 'text/html', body: '<p>new name</p>' }));
    await page.goto('/name');
    await expect(page.getByRole('heading', { name: t('name.title') })).toBeVisible();
    await expect(field(page)).toHaveValue('rikuri03');
    await expect(page.getByText('.local', { exact: true })).toBeVisible();
    await expect(page.getByText(t('name.seen'))).toBeVisible();
    await submit(page).click();
    await expect(page.getByText(t('name.done').replace('{host}', 'rikuri03.local'))).toBeVisible();
    await expect(page.getByRole('link', { name: t('name.continue') })).toHaveAttribute('href', 'https://rikuri03.local/signin');
    const put = renames(seen);
    expect(put).toHaveLength(1);
    expect(put[0]!.postDataJSON()).toEqual({ name: 'rikuri03' });
    expect(put[0]!.headers()['x-csrf-token']).toBe(CSRF);
    await expect(page).toHaveURL('https://rikuri03.local/signin', { timeout: 10_000 });
    expect(errors).toEqual([]);
  });

  test('the owner may type their own name; it is sent in lower case', async ({ page }) => {
    const seen = await api(page, {
      ...SIGNED_IN,
      'GET /api/node/name/suggestion': { status: 200, body: SUGGESTED },
      'PUT /api/node/name': { status: 200, body: { name: 'mynode', host: 'mynode.local' } },
    });
    await page.route('https://mynode.local/**', (route) => route.fulfill({ status: 200, contentType: 'text/html', body: '<p>new name</p>' }));
    await page.goto('/name');
    await expect(field(page)).toHaveValue('rikuri03');
    await field(page).fill('MyNode');
    await submit(page).click();
    await expect(page.getByRole('link', { name: t('name.continue') })).toHaveAttribute('href', 'https://mynode.local/signin');
    expect(renames(seen)[0]!.postDataJSON()).toEqual({ name: 'mynode' });
  });

  for (const bad of ['', 'my node', '-node', 'node-', 'rikuri.local', 'riku_ri', 'localhost', 'a'.repeat(64)]) {
    test(`a name the node would refuse is not sent: ${JSON.stringify(bad.length > 20 ? '64 letters' : bad)}`, async ({ page }) => {
      const seen = await api(page, { ...SIGNED_IN, 'GET /api/node/name/suggestion': { status: 200, body: SUGGESTED } });
      await page.goto('/name');
      await expect(field(page)).toHaveValue('rikuri03');
      await field(page).fill(bad);
      await submit(page).click();
      await expect(page.getByText(t('name.rule'))).toBeVisible();
      expect(renames(seen)).toHaveLength(0);
    });
  }

  test('no free name: the field is empty and the page says to type one', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'GET /api/node/name/suggestion': { status: 200, body: { name: null } } });
    await page.goto('/name');
    await expect(page.getByText(t('name.none_free'))).toBeVisible();
    await expect(page.getByText(t('name.seen'))).toBeVisible();
    await expect(field(page)).toHaveValue('');
    await expect(submit(page)).toBeEnabled();
  });

  for (const [why, answer] of [
    ['the node could not check', { status: 503, body: refused('the node could not check which names are free') }],
    ['no answer', 'offline'],
    ['an answer that is not a suggestion', { status: 200, body: { name: 42 } }],
    ['a suggestion that is not a name', { status: 200, body: { name: 'not a name' } }],
  ] as const) {
    test(`a suggestion that fails (${why}): said, the field empty, never a guess`, async ({ page }) => {
      await api(page, { ...SIGNED_IN, 'GET /api/node/name/suggestion': answer as Answer });
      await page.goto('/name');
      await expect(page.getByText(t('name.check_failed'))).toBeVisible();
      await expect(page.getByText(t('name.seen')), 'no "checks" above "couldn’t check"').toHaveCount(0);
      await expect(field(page)).toHaveValue('');
      await expect(submit(page)).toBeEnabled();
    });
  }

  for (const [why, answer, key] of [
    ['a name in use', { status: 409, body: refused('that name is already in use on this network') }, 'name.taken'],
    ['a node already named', { status: 409, body: refused('the node already has a name') }, 'name.already'],
    ['a name the node refuses', { status: 400, body: refused('not a name for the node') }, 'name.rule'],
    ['the node fails', { status: 503, body: refused('the node could not be renamed') }, 'name.failed'],
    ['an answer that is not the new name', { status: 200, body: { name: 'rikuri03' } }, 'name.failed'],
    // Repair 2 (verifier, Important 1 and 2): the page opens only a name by
    // the rules, at exactly that name's .local.
    ['a new name that is not a name', { status: 200, body: { name: 'evil.example#', host: 'evil.example#.local' } }, 'name.failed'],
    ['a host that is not the name', { status: 200, body: { name: 'rikuri03', host: 'evil.example' } }, 'name.failed'],
    ['a host of another name', { status: 200, body: { name: 'rikuri03', host: 'rikuri04.local' } }, 'name.failed'],
    ['no answer', 'offline', 'form.offline'],
  ] as const) {
    test(`a rename refused (${why}): said, the page stays, never success`, async ({ page }) => {
      let left = false;
      await page.route('https://rikuri03.local/**', (route) => { left = true; return route.abort(); });
      await api(page, {
        ...SIGNED_IN,
        'GET /api/node/name/suggestion': { status: 200, body: SUGGESTED },
        'PUT /api/node/name': answer as Answer,
      });
      await page.goto('/name');
      await expect(field(page)).toHaveValue('rikuri03');
      await submit(page).click();
      await expect(page.getByText(t(key))).toBeVisible();
      await expect(page.getByRole('link', { name: t('name.continue') })).toHaveCount(0);
      await page.waitForTimeout(500);
      expect(left).toBe(false);
      await expect(page).toHaveURL(/\/name$/);
    });
  }

  test('signed out: to sign-in', async ({ page }) => {
    await api(page, {
      'GET /api/session': { status: 401, body: refused('sign-in required') },
      'GET /api/setup': { status: 200, body: CLAIMED },
    });
    await page.goto('/name');
    await expect(page).toHaveURL(/\/signin$/);
  });

  test('a node already named: said, with the way back, and no form', async ({ page }) => {
    const seen = await api(page, { ...SIGNED_IN, 'GET /api/hub': { status: 200, body: NAMED } });
    await page.goto('/name');
    await expect(page.getByText(t('name.already'))).toBeVisible();
    await expect(page.getByRole('link', { name: t('name.back') })).toHaveAttribute('href', '/home');
    await expect(field(page)).toHaveCount(0);
    expect(seen.filter((r) => new URL(r.url()).pathname === '/api/node/name/suggestion')).toHaveLength(0);
  });

  test('/name fits, with every control at least 44 px, under the node\'s CSP', async ({ page }) => {
    await page.addInitScript(() => {
      const seen: string[] = [];
      (window as unknown as { __violations: string[] }).__violations = seen;
      document.addEventListener('securitypolicyviolation', (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
    });
    const errors = watchErrors(page);
    await api(page, { ...SIGNED_IN, 'GET /api/node/name/suggestion': { status: 200, body: SUGGESTED } });
    await page.goto('/name');
    await expect(submit(page)).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow, 'no sideways scroll').toBeLessThanOrEqual(0);
    const small = await page.evaluate(() =>
      [...document.querySelectorAll('a[href], button, input')]
        .filter((el) => (el as HTMLElement).offsetParent !== null)
        .map((el) => ({ text: el.textContent?.trim() || el.id, box: el.getBoundingClientRect() }))
        .filter(({ box }) => box.height < 44 || box.width < 44)
        .map(({ text }) => text),
    );
    expect(small, 'every control at least 44 px').toEqual([]);
    expect(await page.evaluate(() => (window as unknown as { __violations: string[] }).__violations)).toEqual([]);
    expect(errors).toEqual([]);
  });
});

// Household task 3 (D31): adding a node from a signed-in node's own page.
// The password is confirmed by a step-up bound to this one action; the page
// follows the attempt to its end, and every refusal is said in words.
// Record: docs/build-records/2026-12-11-household-t3-join.md
test.describe('adding a node', () => {
  const SIGNED_IN = { 'GET /api/session': { status: 200, body: INFO } } as const;
  const TOKEN = 'step-up-token-for-the-test';
  const GRANTED = { status: 201, body: { token: TOKEN, expires_in_seconds: 300, bound_to: { method: 'POST', path: '/api/household/join' } } };
  const ADDRESS = '192.168.1.23';
  type Join = { state: string; check?: string; name?: string; why?: string } | 'unreadable';

  /** GET /api/household/join answers whatever `now.state` is when asked. */
  async function joinState(page: Page, first: Join): Promise<{ now: Join }> {
    const box = { now: first };
    await page.route('**/api/household/join', async (route) => {
      if (route.request().method() !== 'GET') return route.fallback();
      const body = box.now === 'unreadable' ? { state: 'check', check: '12345' } : box.now;
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    });
    return box;
  }

  async function fill(page: Page, address = ADDRESS, code = '12345678', password = PASSWORD) {
    await page.getByLabel(t('add.address')).fill(address);
    await page.getByLabel(t('add.code')).fill(code);
    await page.getByLabel(t('add.password')).fill(password);
  }
  const submit = (page: Page) => page.getByRole('button', { name: t('add.submit') });
  const posts = (seen: Request[], path: string) => seen.filter((r) => r.method() === 'POST' && new URL(r.url()).pathname === path);

  test('the node\'s page links to it', async ({ page }) => {
    await api(page, SIGNED_IN);
    await page.goto('/home');
    await expect(page.getByRole('link', { name: t('home.add_link') })).toHaveAttribute('href', '/add-node');
    await expect(page.getByText(t('home.household'))).toBeVisible();
  });

  test('asks for the address, the 8-digit code on a numeric keypad, and the password, with help', async ({ page }) => {
    const errors = watchErrors(page);
    await api(page, SIGNED_IN);
    await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(t('add.title'));
    await expect(page.getByText(t('add.lead'))).toBeVisible();
    for (const key of ['add.address_hint', 'add.code_hint', 'add.password_hint']) await expect(page.getByText(t(key))).toBeVisible();
    const code = page.getByLabel(t('add.code'));
    await expect(code).toHaveAttribute('inputmode', 'numeric');
    await expect(code).toHaveAttribute('autocomplete', 'one-time-code');
    await expect(code).toHaveAttribute('placeholder', '1234-5678');
    const password = page.getByLabel(t('add.password'));
    await expect(password).toHaveAttribute('type', 'password');
    await expect(password).toHaveAttribute('autocomplete', 'current-password');
    await expect(submit(page)).toBeDisabled();
    await fill(page);
    await expect(submit(page)).toBeEnabled();
    expect(await page.locator('form[action]').count()).toBe(0);
    expect(errors).toEqual([]);
  });

  test('confirms the password for this one action, starts, shows the check, and says how it ended', async ({ page }) => {
    const seen = await api(page, {
      ...SIGNED_IN,
      'POST /api/step-up': GRANTED,
      'POST /api/household/join': { status: 202 },
      'POST /api/household/join/answer': { status: 204 },
    });
    const join = await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page, ` ${ADDRESS} `, '12345678');
    await submit(page).click();
    await expect(page.getByText(t('add.connecting'))).toBeVisible();

    const [step] = posts(seen, '/api/step-up');
    expect(step!.headers()['x-csrf-token']).toBe(CSRF);
    expect(step!.postDataJSON()).toEqual({ password: PASSWORD, method: 'POST', path: '/api/household/join' });
    const [start] = posts(seen, '/api/household/join');
    expect(start!.headers()['x-step-up']).toBe(TOKEN);
    expect(start!.headers()['x-csrf-token']).toBe(CSRF);
    // The password goes only to the step-up; the code as the screen shows it.
    expect(start!.postDataJSON()).toEqual({ address: ADDRESS, code: '1234-5678' });
    for (const r of seen) expect(r.url()).not.toContain(encodeURIComponent(PASSWORD));

    join.now = { state: 'check', check: '042917' };
    await expect(page.getByTestId('check')).toHaveText('042 917');
    await expect(page.getByText(t('add.check'))).toBeVisible();
    await page.getByRole('button', { name: t('add.same') }).click();
    await expect.poll(() => posts(seen, '/api/household/join/answer').length).toBe(1);
    const [answer] = posts(seen, '/api/household/join/answer');
    expect(answer!.postDataJSON()).toEqual({ same: true });
    expect(answer!.headers()['x-csrf-token']).toBe(CSRF);
    join.now = { state: 'confirmed' };
    await expect(page.getByText(t('add.confirmed'))).toBeVisible();
    join.now = { state: 'proven' };
    await expect(page.getByText(t('add.proven'))).toBeVisible();
    // Sending the household is not an end: no "Start again" yet.
    await expect(page.getByRole('button', { name: t('add.again') })).toHaveCount(0);
    join.now = { state: 'added', name: 'rikuri02' };
    await expect(page.getByText(t('add.added').replace('{name}', 'rikuri02'))).toBeVisible();
    await page.getByRole('button', { name: t('add.again') }).click();
    await expect(page.getByLabel(t('add.code'))).toHaveValue('');
    await expect(page.getByLabel(t('add.address'))).toHaveValue(` ${ADDRESS} `);
  });

  test('"Different" answers no, and the refusal is said with the node\'s reason', async ({ page }) => {
    const seen = await api(page, {
      ...SIGNED_IN,
      'POST /api/step-up': GRANTED,
      'POST /api/household/join': { status: 202 },
      'POST /api/household/join/answer': { status: 204 },
    });
    const join = await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page);
    await submit(page).click();
    join.now = { state: 'check', check: '123456' };
    await page.getByRole('button', { name: t('add.different') }).click();
    await expect.poll(() => posts(seen, '/api/household/join/answer').length).toBe(1);
    expect(posts(seen, '/api/household/join/answer')[0]!.postDataJSON()).toEqual({ same: false });
    join.now = { state: 'refused', why: 'the owner said the checks differ' };
    await expect(page.getByText(t('add.refused'))).toBeVisible();
    await expect(page.getByText(t('add.refused_why').replace('{why}', 'the owner said the checks differ'))).toBeVisible();
    await expect(page.getByText(t('add.added').replace('{name}', 'rikuri02'))).toHaveCount(0);
  });

  test('a household sent but never said installed is said as unsure, with the name it is listed under', async ({ page }) => {
    await api(page, {
      ...SIGNED_IN,
      'POST /api/step-up': GRANTED,
      'POST /api/household/join': { status: 202 },
      'POST /api/household/join/answer': { status: 204 },
    });
    const join = await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page);
    await submit(page).click();
    join.now = { state: 'unsure', name: 'rikuri02', why: 'the other node closed the connection' };
    await expect(page.getByText(t('add.unsure'))).toBeVisible();
    await expect(page.getByText(t('add.unsure_name').replace('{name}', 'rikuri02'))).toBeVisible();
    await expect(page.getByText(t('add.refused_why').replace('{why}', 'the other node closed the connection'))).toBeVisible();
    await expect(page.getByText(t('add.refused'), { exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: t('add.again') })).toBeVisible();
  });

  for (const typed of ['1234567', '123456789', '1234-567', 'abcd-5678', '12345-678']) {
    test(`a code that is not 8 digits (${typed}): said, and the password is not sent`, async ({ page }) => {
      const seen = await api(page, SIGNED_IN);
      await joinState(page, { state: 'idle' });
      await page.goto('/add-node');
      await fill(page, ADDRESS, typed);
      await submit(page).click();
      await expect(page.getByText(t('add.code_rule'))).toBeVisible();
      expect(posts(seen, '/api/step-up')).toHaveLength(0);
    });
  }

  for (const typed of ['1234 5678', '1234-5678']) {
    test(`the code with a space or a hyphen (${typed}) is the screen's code`, async ({ page }) => {
      const seen = await api(page, { ...SIGNED_IN, 'POST /api/step-up': GRANTED, 'POST /api/household/join': { status: 202 } });
      await joinState(page, { state: 'idle' });
      await page.goto('/add-node');
      await fill(page, ADDRESS, typed);
      await submit(page).click();
      await expect(page.getByText(t('add.connecting'))).toBeVisible();
      expect(posts(seen, '/api/household/join')[0]!.postDataJSON()).toEqual({ address: ADDRESS, code: '1234-5678' });
    });
  }

  test('a wrong password: said and cleared, and nothing is started', async ({ page }) => {
    const seen = await api(page, { ...SIGNED_IN, 'POST /api/step-up': { status: 401, body: refused('password refused') } });
    await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page);
    await submit(page).click();
    await expect(page.getByText(t('add.wrong_password'))).toBeVisible();
    await expect(page.getByLabel(t('add.password'))).toHaveValue('');
    await expect(page).toHaveURL(/\/add-node$/);
    expect(posts(seen, '/api/household/join')).toHaveLength(0);
  });

  test('too many password tries: the wait is said', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'POST /api/step-up': { status: 429, body: refused('too many tries', { retry_after_seconds: 30 }) } });
    await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page);
    await submit(page).click();
    await expect(page.getByText(t('form.wait').replace('{seconds}', '30'))).toBeVisible();
  });

  for (const [why, answer, key] of [
    ['an address off the home network', { status: 400, body: refused('a node can be added only from an address on your home network') }, 'add.not_home'],
    ['a code the node refuses', { status: 400, body: refused("type the 8-digit code the new node's screen shows") }, 'add.code_rule'],
    ['not an address', { status: 400, body: refused("type the address the new node's screen shows, for example 192.168.1.23") }, 'add.address_rule'],
    ['no step-up', { status: 403, body: refused('step-up required') }, 'add.step_up_failed'],
    ['another join running', { status: 409, body: refused('another node is being added: wait until it ends') }, 'add.busy'],
    ['the node fails', { status: 500, body: refused('internal') }, 'form.unknown'],
    ['an answer that is not the API\'s', { status: 200, body: {} }, 'form.unknown'],
    ['no answer', 'offline', 'form.offline'],
  ] as const) {
    test(`a start refused (${why}): said, the form stays with the password`, async ({ page }) => {
      await api(page, { ...SIGNED_IN, 'POST /api/step-up': GRANTED, 'POST /api/household/join': answer as Answer });
      await joinState(page, { state: 'idle' });
      await page.goto('/add-node');
      await fill(page);
      await submit(page).click();
      await expect(page.getByText(t(key))).toBeVisible();
      await expect(page.getByText(t('add.connecting'))).toHaveCount(0);
      await expect(page.getByLabel(t('add.password'))).toHaveValue(PASSWORD);
    });
  }

  test('an answer when no check waits: said', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'POST /api/household/join/answer': { status: 409, body: refused('no check is waiting for an answer') } });
    await joinState(page, { state: 'check', check: '123456' });
    await page.goto('/add-node');
    await page.getByRole('button', { name: t('add.same') }).click();
    await expect(page.getByText(t('add.no_check'))).toBeVisible();
  });

  test('a reload during an attempt shows it again', async ({ page }) => {
    await api(page, SIGNED_IN);
    await joinState(page, { state: 'check', check: '987654' });
    await page.goto('/add-node');
    await expect(page.getByTestId('check')).toHaveText('987 654');
    await expect(submit(page)).toHaveCount(0);
  });

  test('an ended attempt from before leaves the form', async ({ page }) => {
    await api(page, SIGNED_IN);
    await joinState(page, { state: 'refused', why: 'no answer within five minutes' });
    await page.goto('/add-node');
    await expect(submit(page)).toBeVisible();
    await expect(page.getByText(t('add.refused'))).toHaveCount(0);
  });

  test('a state it cannot read: said, never a guess, and it keeps asking', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'POST /api/step-up': GRANTED, 'POST /api/household/join': { status: 202 } });
    const join = await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page);
    join.now = 'unreadable';
    await submit(page).click();
    await expect(page.getByText(t('add.unread'))).toBeVisible();
    await expect(page.getByTestId('check')).toHaveCount(0);
    join.now = { state: 'check', check: '123456' };
    await expect(page.getByTestId('check')).toHaveText('123 456');
    await expect(page.getByText(t('add.unread'))).toHaveCount(0);
  });

  test('the attempt gone (the node restarted): said, with the way to start again', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'POST /api/step-up': GRANTED, 'POST /api/household/join': { status: 202 } });
    await joinState(page, { state: 'idle' });
    await page.goto('/add-node');
    await fill(page);
    await submit(page).click();
    await expect(page.getByText(t('add.ended'))).toBeVisible();
    await expect(page.getByRole('button', { name: t('add.again') })).toBeVisible();
  });

  test('signed out: to sign-in', async ({ page }) => {
    await api(page, { 'GET /api/session': { status: 401, body: refused('sign-in required') }, 'GET /api/setup': { status: 200, body: CLAIMED } });
    await page.goto('/add-node');
    await expect(page).toHaveURL(/\/signin$/);
  });

  for (const [view, first, ready] of [
    ['the form', { state: 'idle' }, 'add.submit'],
    ['the check', { state: 'check', check: '123456' }, 'add.different'],
  ] as const) {
    test(`/add-node (${view}) fits, with every control at least 44 px, under the node's CSP`, async ({ page }) => {
      await page.addInitScript(() => {
        const seen: string[] = [];
        (window as unknown as { __violations: string[] }).__violations = seen;
        document.addEventListener('securitypolicyviolation', (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
      });
      const errors = watchErrors(page);
      await api(page, SIGNED_IN);
      await joinState(page, first);
      await page.goto('/add-node');
      await expect(page.getByRole('button', { name: t(ready) })).toBeVisible();
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      expect(overflow, 'no sideways scroll').toBeLessThanOrEqual(0);
      const small = await page.evaluate(() =>
        [...document.querySelectorAll('a[href], button, input')]
          .filter((el) => (el as HTMLElement).offsetParent !== null)
          .map((el) => ({ text: el.textContent?.trim() || el.id, box: el.getBoundingClientRect() }))
          .filter(({ box }) => box.height < 44 || box.width < 44)
          .map(({ text }) => text),
      );
      expect(small, 'every control at least 44 px').toEqual([]);
      expect(await page.evaluate(() => (window as unknown as { __violations: string[] }).__violations)).toEqual([]);
      expect(errors).toEqual([]);
    });
  }
});

// Household task 4 (plan P3): /household, the household's front door and the
// same page on every node. Record: docs/build-records/2026-12-13-household-t4b-election.md
test.describe('the household', () => {
  const SIGNED_IN = { 'GET /api/session': { status: 200, body: INFO } } as const;
  const HOUSEHOLD: HouseholdReport = {
    household: true,
    hosting: true,
    nodes: [
      { name: 'rikuri01', joined: 1, state: 'here', heard_ago: null, hosting: true, page: 'https://rikuri01.local/' },
      { name: 'rikuri02', joined: 2, state: 'running', heard_ago: 12, hosting: false, page: 'https://rikuri02.local/' },
      { name: 'rikuri03', joined: 3, state: 'silent', heard_ago: 300, hosting: false, page: 'https://rikuri03.local/' },
      { name: 'rikuri04', joined: 4, state: 'unheard', heard_ago: null, hosting: false, page: 'https://rikuri04.local/' },
      { name: 'rikuri05', joined: 5, state: 'pending', heard_ago: null, hosting: false, page: 'https://rikuri05.local/' },
    ],
  };
  const OK = { status: 200, body: HOUSEHOLD };
  const reads = (seen: Request[], path: string) => seen.filter((r) => r.method() === 'GET' && new URL(r.url()).pathname === path);
  const row = (page: Page, name: string) => page.locator(`li[data-node="${name}"]`);

  test('the node\'s page links to it', async ({ page }) => {
    await api(page, SIGNED_IN);
    await page.goto('/home');
    await expect(page.getByRole('link', { name: t('home.household_link') })).toHaveAttribute('href', '/household');
  });

  test('lists each node in words, which one answers at rikuri.local, and a link to each node\'s page', async ({ page }) => {
    const errors = watchErrors(page);
    await api(page, { ...SIGNED_IN, 'GET /api/household': OK });
    await page.goto('/household');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(t('household.title'));
    await expect(row(page, 'rikuri01')).toContainText(t('household.state.here'));
    await expect(row(page, 'rikuri01')).toContainText(t('household.hosts'));
    await expect(row(page, 'rikuri02')).toContainText(`${t('household.state.running')} ${t('household.ago').replace('{seconds}', '12')}`);
    await expect(row(page, 'rikuri02')).not.toContainText(t('household.hosts'));
    await expect(row(page, 'rikuri03')).toContainText(`${t('household.state.silent')} ${t('household.ago').replace('{seconds}', '300')}`);
    await expect(row(page, 'rikuri04')).toContainText(t('household.state.unheard'));
    await expect(row(page, 'rikuri05')).toContainText(t('household.state.pending'));
    for (const n of [1, 2, 3, 4]) {
      const name = `rikuri0${n}`;
      const open = t('household.open').replace('{name}', name);
      // This node hosts rikuri.local: its own row is the plain link, every
      // other node's asks for a sign-in ticket first.
      if (n === 1) await expect(row(page, name).getByRole('link', { name: open })).toHaveAttribute('href', `https://${name}.local/`);
      else await expect(row(page, name).getByRole('button', { name: open })).toBeVisible();
    }
    // A node still being added has no page to open yet.
    await expect(row(page, 'rikuri05').getByRole('link')).toHaveCount(0);
    await expect(row(page, 'rikuri05').getByRole('button')).toHaveCount(0);
    await expect(page.getByText(t('household.how'))).toBeVisible();
    await expect(page.getByRole('link', { name: t('home.add_link') })).toHaveAttribute('href', '/add-node');
    // Tasks 5 and 6 are not built: neither is offered.
    await expect(page.getByText(/phone or computer|lost node/i)).toHaveCount(0);
    expect(errors).toEqual([]);
  });

  test('a node in no household says so and offers adding a node', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'GET /api/household': { status: 200, body: { household: false, hosting: true, nodes: [] } } });
    await page.goto('/household');
    await expect(page.getByText(t('household.alone'))).toBeVisible();
    await expect(page.getByRole('link', { name: t('home.add_link') })).toBeVisible();
    await expect(page.locator('li[data-node]')).toHaveCount(0);
  });

  test('signed out: to sign-in', async ({ page }) => {
    await api(page, { 'GET /api/session': { status: 401, body: refused('sign-in required') } });
    await page.goto('/household');
    await expect(page).toHaveURL(/\/signin$/);
  });

  test('signed out while it watches: to sign-in', async ({ page }) => {
    await page.clock.install();
    await api(page, { ...SIGNED_IN, 'GET /api/household': [OK, { status: 401, body: refused('sign-in required') }] });
    await page.goto('/household');
    await expect(row(page, 'rikuri01')).toBeVisible();
    await page.clock.runFor(5000);
    await expect(page).toHaveURL(/\/signin$/);
  });

  test('the name moves to another node: said, asked again, and the page reloads once that node answers', async ({ page }) => {
    await page.clock.install();
    const misdirected = { status: 421, body: refused('host is not this node') };
    const seen = await api(page, { ...SIGNED_IN, 'GET /api/household': [OK, misdirected, misdirected, OK] });
    await page.goto('/household');
    await expect(row(page, 'rikuri01')).toBeVisible();
    await page.clock.runFor(5000);
    await expect(page.getByRole('alert')).toHaveText(t('household.moved'));
    // The alert already says so: wait for the second try itself, then for
    // the one after it, advancing the clock a second at a time.
    const until = (n: number) =>
      expect.poll(async () => {
        await page.clock.runFor(1000);
        return reads(seen, '/api/household').length;
      }).toBeGreaterThanOrEqual(n);
    await until(3);
    await expect(page.getByRole('alert')).toHaveText(t('household.moved'));
    expect(reads(seen, '/api/session')).toHaveLength(1);
    await until(4);
    // Reloaded: the session is read again, from whichever node answers now.
    await expect.poll(() => reads(seen, '/api/session').length).toBe(2);
    await expect(row(page, 'rikuri01')).toBeVisible();
    await expect(page.getByRole('alert')).toHaveCount(0);
  });

  test('no node answers: said, asked again, and the page reloads once one answers', async ({ page }) => {
    await page.clock.install();
    const seen = await api(page, { ...SIGNED_IN, 'GET /api/household': [OK, 'offline', OK] });
    await page.goto('/household');
    await expect(row(page, 'rikuri01')).toBeVisible();
    await page.clock.runFor(5000);
    await expect(page.getByRole('alert')).toHaveText(t('household.away'));
    await page.clock.runFor(5000);
    await expect.poll(() => reads(seen, '/api/session').length).toBe(2);
    await expect(page.getByRole('alert')).toHaveCount(0);
  });

  test('a refusal is said and never reloads the page', async ({ page }) => {
    await page.clock.install();
    // api.ts reads a 5xx as "unknown" (its body is never shown as the node's words).
    const unserved = { status: 503, body: refused('this node does not serve the household') };
    const seen = await api(page, { ...SIGNED_IN, 'GET /api/household': [unserved, OK] });
    await page.goto('/household');
    await expect(page.getByRole('alert')).toHaveText(`${t('household.unread')} ${t('form.unknown')}`);
    await page.clock.runFor(5000);
    await expect(row(page, 'rikuri01')).toBeVisible();
    await expect(page.getByRole('alert')).toHaveCount(0);
    expect(reads(seen, '/api/session')).toHaveLength(1);
  });

  for (const [why, body] of [
    ['an unknown state', { ...HOUSEHOLD, nodes: [{ ...HOUSEHOLD.nodes[0], state: 'up' }] }],
    ['a page that is not the node\'s', { ...HOUSEHOLD, nodes: [{ ...HOUSEHOLD.nodes[1], page: 'https://evil.example/' }] }],
    ['an extra field', { ...HOUSEHOLD, remove: true }],
    ['nodes without a household', { ...HOUSEHOLD, household: false }],
    ['a negative time', { ...HOUSEHOLD, nodes: [{ ...HOUSEHOLD.nodes[1], heard_ago: -1 }] }],
  ] as const) {
    test(`a reply it cannot read (${why}) lists nothing`, async ({ page }) => {
      await api(page, { ...SIGNED_IN, 'GET /api/household': { status: 200, body } });
      await page.goto('/household');
      await expect(page.getByRole('alert')).toHaveText(`${t('household.unread')} ${t('form.unknown')}`);
      await expect(page.locator('li[data-node]')).toHaveCount(0);
    });
  }

  // Household task 4, part (f): the one-time sign-in tickets (§10 question 7).
  const TICKET = 'eyJib2R5IjoiLi4uIn0_-AbC';
  const issued = (name: string) => ({ status: 201, body: { url: `https://${name}.local/ticket#${TICKET}` } });

  test('not hosting: every node is the plain link to its page', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'GET /api/household': { status: 200, body: { ...HOUSEHOLD, hosting: false } } });
    await page.goto('/household');
    for (const n of [1, 2, 3, 4]) {
      const name = `rikuri0${n}`;
      await expect(row(page, name).getByRole('link', { name: t('household.open').replace('{name}', name) })).toHaveAttribute('href', `https://${name}.local/`);
      await expect(row(page, name).getByRole('button')).toHaveCount(0);
    }
  });

  test('"Open" asks the host for a ticket and goes to the node with it', async ({ page }) => {
    const seen = await api(page, { ...SIGNED_IN, 'GET /api/household': OK, 'POST /api/household/ticket': issued('rikuri02') });
    let there = '';
    await page.route('https://rikuri02.local/**', (route) => {
      there = route.request().url();
      return route.fulfill({ status: 200, contentType: 'text/html', body: '<p>rikuri02</p>' });
    });
    await page.goto('/household');
    await row(page, 'rikuri02').getByRole('button', { name: t('household.open').replace('{name}', 'rikuri02') }).click();
    await expect(page).toHaveURL(`https://rikuri02.local/ticket#${TICKET}`);
    // The fragment never reaches a server.
    expect(there).toBe('https://rikuri02.local/ticket');
    const [ask] = seen.filter((r) => r.method() === 'POST' && new URL(r.url()).pathname === '/api/household/ticket');
    expect(ask!.postDataJSON()).toEqual({ node: 'rikuri02' });
    expect(ask!.headers()['x-csrf-token']).toBe(CSRF);
  });

  test('a ticket not given is said, with the plain link, and the page stays', async ({ page }) => {
    await api(page, {
      ...SIGNED_IN,
      'GET /api/household': OK,
      'POST /api/household/ticket': { status: 409, body: refused('this node does not answer rikuri.local now') },
    });
    await page.goto('/household');
    await row(page, 'rikuri03').getByRole('button', { name: t('household.open').replace('{name}', 'rikuri03') }).click();
    await expect(row(page, 'rikuri03').getByRole('alert')).toHaveText(
      `${t('household.no_ticket').replace('{name}', 'rikuri03')} this node does not answer rikuri.local now`,
    );
    await expect(row(page, 'rikuri03').getByRole('link', { name: t('household.open_plain').replace('{name}', 'rikuri03') })).toHaveAttribute(
      'href',
      'https://rikuri03.local/',
    );
    await expect(page).toHaveURL(/\/household$/);
  });

  for (const [why, body] of [
    ['another node\'s page', { url: `https://rikuri03.local/ticket#${TICKET}` }],
    ['another site', { url: `https://evil.example/ticket#${TICKET}` }],
    ['not a ticket', { url: 'https://rikuri02.local/ticket#a b' }],
    ['an extra field', { url: `https://rikuri02.local/ticket#${TICKET}`, more: 1 }],
  ] as const) {
    test(`a link the page cannot trust (${why}) is never followed`, async ({ page }) => {
      await api(page, { ...SIGNED_IN, 'GET /api/household': OK, 'POST /api/household/ticket': { status: 201, body } });
      await page.goto('/household');
      await row(page, 'rikuri02').getByRole('button', { name: t('household.open').replace('{name}', 'rikuri02') }).click();
      await expect(row(page, 'rikuri02').getByRole('alert')).toHaveText(`${t('household.no_ticket').replace('{name}', 'rikuri02')} ${t('form.unknown')}`);
      await expect(page).toHaveURL(/\/household$/);
    });
  }

  test('signed out when it asks: to sign-in', async ({ page }) => {
    await api(page, { ...SIGNED_IN, 'GET /api/household': OK, 'POST /api/household/ticket': { status: 401, body: refused('sign-in required') } });
    await page.goto('/household');
    await row(page, 'rikuri02').getByRole('button', { name: t('household.open').replace('{name}', 'rikuri02') }).click();
    await expect(page).toHaveURL(/\/signin$/);
  });

  test('/household fits, with every control at least 44 px, under the node\'s CSP', async ({ page }) => {
    await page.addInitScript(() => {
      const seen: string[] = [];
      (window as unknown as { __violations: string[] }).__violations = seen;
      document.addEventListener('securitypolicyviolation', (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
    });
    const errors = watchErrors(page);
    await api(page, { ...SIGNED_IN, 'GET /api/household': OK });
    await page.goto('/household');
    await expect(row(page, 'rikuri05')).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow, 'no sideways scroll').toBeLessThanOrEqual(0);
    const small = await page.evaluate(() =>
      [...document.querySelectorAll('a[href], button, input')]
        .filter((el) => (el as HTMLElement).offsetParent !== null)
        .map((el) => ({ text: el.textContent?.trim() || el.id, box: el.getBoundingClientRect() }))
        .filter(({ box }) => box.height < 44 || box.width < 44)
        .map(({ text }) => text),
    );
    expect(small, 'every control at least 44 px').toEqual([]);
    expect(await page.evaluate(() => (window as unknown as { __violations: string[] }).__violations)).toEqual([]);
    expect(errors).toEqual([]);
  });
});

// Household task 4, part (f): /ticket, where a link from the household's
// front door lands. Record: docs/build-records/2026-12-13-household-t4b-election.md
test.describe('a sign-in link from rikuri.local', () => {
  const TICKET = 'eyJib2R5IjoiLi4uIn0_-AbC';
  const exchanges = (seen: Request[]) => seen.filter((r) => r.method() === 'POST' && new URL(r.url()).pathname === '/api/session/ticket');

  test('a live ticket signs the owner in here and goes to the node\'s page', async ({ page }) => {
    const errors = watchErrors(page);
    const seen = await api(page, {
      'POST /api/session/ticket': { status: 201, body: OPENED },
      'GET /api/session': { status: 200, body: INFO },
    });
    await page.goto(`/ticket#${TICKET}`);
    await expect(page).toHaveURL(/\/home$/);
    const [sent] = exchanges(seen);
    expect(sent!.postDataJSON()).toEqual({ ticket: TICKET });
    expect(sent!.headers()['content-type']).toContain('application/json');
    expect(errors).toEqual([]);
  });

  test('an expired or used ticket is said, the address keeps no ticket, and sign-in is offered', async ({ page }) => {
    await api(page, { 'POST /api/session/ticket': { status: 401, body: refused('sign-in refused') } });
    await page.goto(`/ticket#${TICKET}`);
    await expect(page.getByRole('alert')).toHaveText(t('ticket.refused'));
    expect(new URL(page.url()).hash).toBe('');
    expect(new URL(page.url()).pathname).toBe('/ticket');
    await expect(page.getByRole('link', { name: t('signin.submit') })).toHaveAttribute('href', '/signin');
  });

  test('another answer is said in the page\'s words, never as signed in', async ({ page }) => {
    await api(page, { 'POST /api/session/ticket': { status: 503, body: refused('this node does not serve the household') } });
    await page.goto(`/ticket#${TICKET}`);
    await expect(page.getByRole('alert')).toHaveText(t('form.unknown'));
    await expect(page).toHaveURL(/\/ticket$/);
  });

  for (const [why, path] of [
    ['no fragment', '/ticket'],
    ['an empty fragment', '/ticket#'],
    ['not a ticket', '/ticket#not%20a%20ticket!'],
  ] as const) {
    test(`a link with ${why} sends nothing and offers sign-in`, async ({ page }) => {
      const seen = await api(page, {});
      await page.goto(path);
      await expect(page.getByRole('alert')).toHaveText(t('ticket.none'));
      await expect(page.getByRole('link', { name: t('signin.submit') })).toHaveAttribute('href', '/signin');
      expect(exchanges(seen)).toHaveLength(0);
    });
  }

  test('/ticket fits, with every control at least 44 px, under the node\'s CSP', async ({ page }) => {
    await page.addInitScript(() => {
      const seen: string[] = [];
      (window as unknown as { __violations: string[] }).__violations = seen;
      document.addEventListener('securitypolicyviolation', (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
    });
    const errors = watchErrors(page);
    await api(page, { 'POST /api/session/ticket': { status: 401, body: refused('sign-in refused') } });
    await page.goto(`/ticket#${TICKET}`);
    await expect(page.getByRole('alert')).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow, 'no sideways scroll').toBeLessThanOrEqual(0);
    const small = await page.evaluate(() =>
      [...document.querySelectorAll('a[href], button, input')]
        .filter((el) => (el as HTMLElement).offsetParent !== null)
        .map((el) => ({ text: el.textContent?.trim() || el.id, box: el.getBoundingClientRect() }))
        .filter(({ box }) => box.height < 44 || box.width < 44)
        .map(({ text }) => text),
    );
    expect(small, 'every control at least 44 px').toEqual([]);
    expect(await page.evaluate(() => (window as unknown as { __violations: string[] }).__violations)).toEqual([]);
    expect(errors).toEqual([]);
  });
});
