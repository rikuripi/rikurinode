<!-- /ticket (household task 4, plan P3, §10 question 7): where a link from
     the household's front door lands. The one-time ticket rides in the
     address's fragment, which the browser never sends; the page takes it
     out of the address bar at once, sends it only by fetch in a JSON body to
     POST /api/session/ticket and, signed in, goes to /home. A ticket that is
     missing, expired or used is said, with the way to sign in with the
     password instead.
     Record: docs/build-records/2026-12-13-household-t4b-election.md -->
<script lang="ts">
  import Header from '../lib/Header.svelte';
  import { isTicket, useTicket } from '../lib/api';
  import { t } from '../lib/i18n';
  import { shared } from '../lib/says';

  // What happened: still working, no ticket in the link, refused, or another answer.
  let said = $state('');
  let failed = $state(false);

  const ticket = location.hash.slice(1);
  history.replaceState(null, '', location.pathname);
  if (!isTicket(ticket)) {
    failed = true;
    said = t('ticket.none');
  } else {
    useTicket(ticket).then((outcome) => {
      if (outcome.kind === 'ok') return location.replace('/home');
      failed = true;
      said =
        outcome.kind === 'refused' && outcome.status === 401 ? t('ticket.refused') : (shared(outcome) ?? t('form.unknown'));
    });
  }
</script>

<div class="page">
  <Header step={t('ticket.step')} badge={t('secure.badge')} />
  <main>
    <h1>{t('ticket.title')}</h1>
    {#if failed}
      <p class="alert" role="alert">{said}</p>
      <a class="action primary" href="/signin">{t('signin.submit')}</a>
    {:else}
      <p class="lead" aria-busy="true">{t('form.working')}</p>
    {/if}
  </main>
</div>

<style>
  .page { max-width: 640px; margin: 0 auto; padding: 24px 16px 40px; display: flex; flex-direction: column; gap: 24px; }
  main { display: flex; flex-direction: column; gap: 18px; align-items: flex-start; }
  h1 { margin: 0; font-size: clamp(30px, 5vw, 42px); line-height: 1.1; }
  .lead { margin: 0; color: var(--text-soft); }
</style>
