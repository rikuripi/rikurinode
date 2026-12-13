<!-- /household (household task 4, plan P3): the household's front door, and
     the same page on every node. It reads the session (signed out: to
     /signin), then GET /api/household every few seconds: each node in join
     order, what this node last heard from it, which one hosts rikuri.local,
     and a link to each node's own page; "Add a node" leads to /add-node.
     While this node hosts rikuri.local, another node's "Open" asks it for a
     one-time sign-in ticket and goes to that node's /ticket with it, which
     signs the owner in there (P3, §10 question 7).
     "Add a phone or computer" and "Remove a lost node" (tasks 5 and 6) are
     not offered here.
     When the address stops leading to a node that serves this page (421,
     the name moved to another node, or no answer at all, the node stopped),
     the page says so and keeps asking; the first answer after that reloads
     the page, so it comes back from whichever node answers now (there the
     owner signs in once more: sessions stay per node, P3).
     Record: docs/build-records/2026-12-13-household-t4b-election.md -->
<script lang="ts">
  import type { HouseholdNode } from '../generated/HouseholdNode';
  import type { HouseholdReport } from '../generated/HouseholdReport';
  import Header from '../lib/Header.svelte';
  import { askTicket, readHousehold, readSession } from '../lib/api';
  import { t } from '../lib/i18n';
  import { shared } from '../lib/says';

  // How often the page asks again.
  const POLL_MS = 5000;

  let report = $state<HouseholdReport | null>(null);
  // What stands in the way now: nothing, the name moved, no answer, or a
  // reply the page cannot read.
  let trouble = $state<'' | 'moved' | 'away' | 'unread'>('');
  let said = $state('');
  let lost = false;
  let csrf = '';
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => () => clearTimeout(timer));

  readSession().then((outcome) => {
    if (outcome.kind === 'refused' && outcome.status === 401) return location.replace('/signin');
    if (outcome.kind !== 'ok') {
      trouble = 'unread';
      said = shared(outcome) ?? t('form.unknown');
      return;
    }
    csrf = outcome.value.csrf_token;
    poll();
  });

  // While this node hosts rikuri.local, "Open <name>" asks it for a one-time
  // ticket and goes to the node's page with it, which signs the owner in
  // there (P3); a ticket not given is said, with the plain link.
  let busy = $state(false);
  let unticketed = $state('');
  let unticketedSaid = $state('');

  async function open(node: HouseholdNode) {
    busy = true;
    unticketed = '';
    const outcome = await askTicket(csrf, node.name);
    busy = false;
    if (outcome.kind === 'ok') return location.assign(outcome.value.url);
    if (outcome.kind === 'refused' && outcome.status === 401) return location.replace('/signin');
    unticketedSaid = outcome.kind === 'refused' ? outcome.error : (shared(outcome) ?? t('form.unknown'));
    unticketed = node.name;
  }

  async function poll() {
    const outcome = await readHousehold();
    if (outcome.kind === 'ok') {
      if (lost) return location.reload();
      report = outcome.value;
      trouble = '';
      said = '';
    } else if (outcome.kind === 'refused' && outcome.status === 401) {
      return location.replace('/signin');
    } else if (outcome.kind === 'refused' && outcome.status === 421) {
      lost = true;
      trouble = 'moved';
    } else if (outcome.kind === 'offline') {
      lost = true;
      trouble = 'away';
    } else {
      trouble = 'unread';
      said = outcome.kind === 'refused' ? outcome.error : (shared(outcome) ?? t('form.unknown'));
    }
    timer = setTimeout(poll, POLL_MS);
  }

  function heard(node: HouseholdNode): string {
    if (node.state === 'here') return t('household.state.here');
    if (node.state === 'pending') return t('household.state.pending');
    if (node.state === 'unheard') return t('household.state.unheard');
    const ago = t('household.ago').replace('{seconds}', String(node.heard_ago ?? 0));
    return node.state === 'running' ? `${t('household.state.running')} ${ago}` : `${t('household.state.silent')} ${ago}`;
  }
</script>

<div class="page">
  <Header step={t('household.step')} badge={t('secure.badge')} />
  <main>
    <h1>{t('household.title')}</h1>
    {#if trouble === 'moved'}
      <p class="alert" role="alert" data-trouble="moved">{t('household.moved')}</p>
    {:else if trouble === 'away'}
      <p class="alert" role="alert" data-trouble="away">{t('household.away')}</p>
    {:else if trouble === 'unread'}
      <p class="alert" role="alert" data-trouble="unread">{t('household.unread')} {said}</p>
    {/if}
    {#if report === null && trouble === ''}
      <p class="lead" aria-busy="true">{t('form.working')}</p>
    {:else if report && !report.household}
      <section class="card">
        <p>{t('household.alone')}</p>
      </section>
    {:else if report}
      <section class="card" aria-labelledby="nodes-title">
        <h2 id="nodes-title">{t('household.nodes')}</h2>
        <ul class="nodes">
          {#each report.nodes as node (node.joined)}
            <li data-node={node.name} data-state={node.state}>
              <span class="what">
                <span class="name">{node.name}</span>
                <span class="state">{heard(node)}</span>
                {#if node.hosting}<span class="host">{t('household.hosts')}</span>{/if}
              </span>
              {#if node.state !== 'pending'}
                {#if report.hosting && node.state !== 'here'}
                  <button type="button" class="action" disabled={busy} onclick={() => open(node)}>{t('household.open').replace('{name}', node.name)}</button>
                {:else}
                  <a class="action" href={node.page}>{t('household.open').replace('{name}', node.name)}</a>
                {/if}
              {/if}
              {#if unticketed === node.name}
                <p class="alert" role="alert" data-trouble="ticket">{t('household.no_ticket').replace('{name}', node.name)} {unticketedSaid}</p>
                <a class="action" href={node.page}>{t('household.open_plain').replace('{name}', node.name)}</a>
              {/if}
            </li>
          {/each}
        </ul>
        <p class="hint">{t('household.how')}</p>
      </section>
    {/if}
    {#if report}
      <section class="card">
        <a class="action primary" href="/add-node">{t('home.add_link')}</a>
      </section>
    {/if}
  </main>
</div>

<style>
  .page { max-width: 640px; margin: 0 auto; padding: 24px 16px 40px; display: flex; flex-direction: column; gap: 24px; }
  main { display: flex; flex-direction: column; gap: 18px; }
  h1 { margin: 0; font-size: clamp(30px, 5vw, 42px); line-height: 1.1; }
  h2 { margin: 0; font-size: 21px; }
  .lead { margin: 0; color: var(--text-soft); }
  .card { background: var(--surface); border-radius: var(--radius-card); padding: 24px; box-shadow: var(--shadow); display: flex; flex-direction: column; gap: 16px; }
  .card p { margin: 0; }
  .nodes { margin: 0; padding: 0; list-style: none; display: flex; flex-direction: column; gap: 14px; }
  .nodes li { display: flex; flex-wrap: wrap; gap: 10px 16px; align-items: center; justify-content: space-between; }
  .what { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .name { font-weight: 600; overflow-wrap: anywhere; }
  .state, .hint { font-size: 15px; color: var(--text-soft); }
  .host { font-size: 15px; font-weight: 600; }
</style>
