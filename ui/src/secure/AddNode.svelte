<!-- /add-node (household task 3, D31): adding a node to the household from a
     signed-in node's own page (owner's option A, 2026-12-11). It reads the
     session (signed out: to /signin), then where the last attempt stands, so
     a reload in the middle of one shows it again. The form takes the new
     node's address and the 8-digit join code its screen shows (numeric
     keypad on phones), and the owner's password: the password goes only to
     POST /api/step-up, for this one action, and its token beside
     POST /api/household/join. The page then follows GET /api/household/join:
     connecting, the 6-digit check to compare with the new node's screen,
     answered by POST /api/household/join/answer, and how it ended. Every
     refusal is said in words; a reply it cannot read is never success.
     Record: docs/build-records/2026-12-11-household-t3-join.md -->
<script lang="ts">
  import type { JoinReport } from '../generated/JoinReport';
  import type { SessionInfo } from '../generated/SessionInfo';
  import Header from '../lib/Header.svelte';
  import { answerJoin, joinCode, readJoin, readSession, startJoin, stepUp } from '../lib/api';
  import { t } from '../lib/i18n';
  import { shared, waitText } from '../lib/says';

  // How often the page asks where adding the node stands.
  const POLL_MS = 1000;
  // join_host.rs's TargetError and join.rs's code refusal, as the node words them.
  const NOT_HOME = 'a node can be added only from an address on your home network';
  const NO_CODE = "type the 8-digit code the new node's screen shows";

  let session = $state<SessionInfo | null>(null);
  let phase = $state<'loading' | 'form' | 'running' | 'unread'>('loading');
  let report = $state<JoinReport | null>(null);
  let address = $state('');
  let code = $state('');
  let password = $state('');
  let busy = $state(false);
  let said = $state('');
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => () => clearTimeout(timer));

  const ended = $derived(['added', 'unsure', 'refused', 'idle'].includes(report?.state ?? ''));
  const ready = $derived(address.trim() !== '' && code.trim() !== '' && password !== '' && !busy);
  const check = $derived(report?.state === 'check' ? `${report.check.slice(0, 3)} ${report.check.slice(3)}` : '');

  readSession().then(async (outcome) => {
    if (outcome.kind === 'refused' && outcome.status === 401) return location.replace('/signin');
    if (outcome.kind !== 'ok') {
      phase = 'unread';
      said = shared(outcome) ?? t('form.unknown');
      return;
    }
    session = outcome.value;
    const now = await readJoin();
    if (now.kind === 'refused' && now.status === 401) return location.replace('/signin');
    // An attempt still running is shown again; an ended one, or none, leaves the form.
    if (now.kind === 'ok' && ['connecting', 'check', 'confirmed', 'proven'].includes(now.value.state)) {
      report = now.value;
      phase = 'running';
      timer = setTimeout(poll, POLL_MS);
      return;
    }
    if (now.kind !== 'ok') said = t('add.unread');
    phase = 'form';
  });

  async function poll() {
    const now = await readJoin();
    if (now.kind === 'refused' && now.status === 401) return location.replace('/signin');
    if (now.kind === 'ok') {
      report = now.value;
      if (said === t('add.unread')) said = '';
    } else said = t('add.unread');
    if (!ended) timer = setTimeout(poll, POLL_MS);
  }

  function refusedStart(status: number, error: string): string {
    if (status === 400 && error === NOT_HOME) return t('add.not_home');
    if (status === 400 && error === NO_CODE) return t('add.code_rule');
    if (status === 400) return t('add.address_rule');
    if (status === 403) return t('add.step_up_failed');
    if (status === 409) return t('add.busy');
    return t('add.failed');
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!session || !ready || phase !== 'form') return;
    const typed = joinCode(code);
    if (typed === null) {
      said = t('add.code_rule');
      return;
    }
    busy = true;
    said = t('form.working');
    const granted = await stepUp(session.csrf_token, password, 'POST', '/api/household/join');
    if (granted.kind !== 'ok') {
      busy = false;
      if (granted.kind === 'refused' && granted.status === 401) {
        // The step-up's 401 is a wrong password; a lost session is the next call's.
        password = '';
        said = t('add.wrong_password');
      } else if (granted.kind === 'wait') said = waitText(granted.seconds);
      else said = shared(granted) ?? t('add.failed');
      return;
    }
    const started = await startJoin(session.csrf_token, granted.value, { address: address.trim(), code: typed });
    busy = false;
    if (started.kind === 'ok') {
      password = '';
      said = '';
      report = { state: 'connecting' };
      phase = 'running';
      timer = setTimeout(poll, POLL_MS);
      return;
    }
    if (started.kind === 'refused' && started.status === 401) return location.replace('/signin');
    said = started.kind === 'refused' ? refusedStart(started.status, started.error) : (shared(started) ?? t('add.failed'));
  }

  async function answer(same: boolean) {
    if (!session || busy) return;
    busy = true;
    const outcome = await answerJoin(session.csrf_token, { same });
    busy = false;
    if (outcome.kind === 'ok') {
      said = '';
      // Until the next read says otherwise, the answer is on its way.
      if (same) report = { state: 'confirmed' };
      return;
    }
    if (outcome.kind === 'refused' && outcome.status === 401) return location.replace('/signin');
    said = outcome.kind === 'refused' && outcome.status === 409 ? t('add.no_check') : (shared(outcome) ?? t('form.unknown'));
  }

  function again() {
    clearTimeout(timer);
    report = null;
    code = '';
    said = '';
    phase = 'form';
  }
</script>

<div class="page">
  <Header step={t('add.step')} badge={t('secure.badge')} />
  <main>
    <h1>{t('add.title')}</h1>
    {#if phase === 'loading'}
      <p class="lead" aria-busy="true">{t('form.working')}</p>
    {:else if phase === 'form'}
      <p class="lead">{t('add.lead')}</p>
      <form class="card" method="post" onsubmit={submit} novalidate>
        <div class="field">
          <label for="address">{t('add.address')}</label>
          <input id="address" type="text" bind:value={address} autocomplete="off" autocapitalize="none"
                 spellcheck="false" inputmode="url" placeholder="192.168.1.23" aria-describedby="address-hint" />
          <p class="hint" id="address-hint">{t('add.address_hint')}</p>
        </div>
        <div class="field">
          <label for="code">{t('add.code')}</label>
          <input id="code" type="text" bind:value={code} autocomplete="one-time-code" inputmode="numeric"
                 maxlength="9" placeholder="1234-5678" aria-describedby="code-hint" />
          <p class="hint" id="code-hint">{t('add.code_hint')}</p>
        </div>
        <div class="field">
          <label for="password">{t('add.password')}</label>
          <input id="password" type="password" bind:value={password} autocomplete="current-password"
                 aria-describedby="password-hint" />
          <p class="hint" id="password-hint">{t('add.password_hint')}</p>
        </div>
        {#if said}<p class="alert" role="alert">{said}</p>{/if}
        <button type="submit" class="action primary" disabled={!ready}>{t('add.submit')}</button>
      </form>
      <a class="back" href="/home">{t('add.back')}</a>
    {:else if phase === 'running' && report}
      <section class="card" aria-live="polite" data-join={report.state}>
        {#if report.state === 'connecting'}
          <p aria-busy="true">{t('add.connecting')}</p>
        {:else if report.state === 'check'}
          <h2>{t('add.check_title')}</h2>
          <p class="check" data-testid="check">{check}</p>
          <p>{t('add.check')}</p>
          <div class="answers">
            <button type="button" class="action primary" disabled={busy} onclick={() => answer(true)}>{t('add.same')}</button>
            <button type="button" class="action strong" disabled={busy} onclick={() => answer(false)}>{t('add.different')}</button>
          </div>
        {:else if report.state === 'confirmed'}
          <p aria-busy="true">{t('add.confirmed')}</p>
        {:else if report.state === 'proven'}
          <p aria-busy="true">{t('add.proven')}</p>
        {:else if report.state === 'added'}
          <p class="end">{t('add.added').replace('{name}', report.name)}</p>
        {:else if report.state === 'unsure'}
          <p class="end">{t('add.unsure')}</p>
          <p>{t('add.unsure_name').replace('{name}', report.name)}</p>
          <p>{t('add.refused_why').replace('{why}', report.why)}</p>
        {:else if report.state === 'refused'}
          <p class="end">{t('add.refused')}</p>
          <p>{t('add.refused_why').replace('{why}', report.why)}</p>
        {:else}
          <p class="end">{t('add.ended')}</p>
        {/if}
        {#if ended}
          <button type="button" class="action primary" onclick={again}>{t('add.again')}</button>
          <a class="back" href="/home">{t('add.back')}</a>
        {/if}
      </section>
      {#if said}<p class="alert" role="alert">{said}</p>{/if}
    {/if}
    {#if phase === 'unread' && said}<p class="alert" role="alert">{said}</p>{/if}
  </main>
</div>

<style>
  .page { max-width: 640px; margin: 0 auto; padding: 24px 16px 40px; display: flex; flex-direction: column; gap: 24px; }
  main { display: flex; flex-direction: column; gap: 18px; }
  h1 { margin: 0; font-size: clamp(30px, 5vw, 42px); line-height: 1.1; }
  h2 { margin: 0; font-size: 21px; }
  .lead { margin: 0; color: var(--text-soft); }
  .card { background: var(--surface); border-radius: var(--radius-card); padding: 24px; box-shadow: var(--shadow); display: flex; flex-direction: column; gap: 18px; }
  .card p { margin: 0; }
  .check { font-family: ui-monospace, monospace; font-size: clamp(34px, 9vw, 48px); font-weight: 600; letter-spacing: 0.08em; }
  .answers { display: flex; flex-wrap: wrap; gap: 12px; }
  .end { font-weight: 600; }
  .back { align-self: flex-start; min-height: 44px; display: inline-flex; align-items: center; }
</style>
