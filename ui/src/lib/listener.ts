// What the node's listeners refused or failed since it started (#232): one
// card on the SetupHub. Zero says so plainly, so the owner can tell "nothing
// happened" from "not shown"; anything else says how many and when, its
// times in this browser's own time zone and locale.
// Record: docs/build-records/2026-12-19-conn-cap.md
import type { ListenerReport } from '../generated/ListenerReport';
import { t } from './i18n';
import { when } from './restart';

const count = (value: unknown): value is number => Number.isSafeInteger(value) && (value as number) >= 0;

/** A count and its last time, as the node writes them: a time only with a
 *  count above zero (the node may not have read its clock: then null). */
function pair(n: unknown, at: unknown): boolean {
  if (!count(n)) return false;
  if (at === null) return true;
  return n > 0 && count(at);
}

/** The report exactly as the node writes it, or undefined: anything else. */
export function parseListener(value: unknown): ListenerReport | undefined {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return undefined;
  const v = value as Record<string, unknown>;
  const { refused, last_refused_unix, accept_failed, last_accept_failed_unix } = v;
  if (Object.keys(v).length !== 4) return undefined;
  if (!pair(refused, last_refused_unix) || !pair(accept_failed, last_accept_failed_unix)) return undefined;
  return {
    refused: refused as number,
    last_refused_unix: last_refused_unix as number | null,
    accept_failed: accept_failed as number,
    last_accept_failed_unix: last_accept_failed_unix as number | null,
  };
}

function line(timed: string, untimed: string, n: number, at: number | null): string {
  return (at === null ? untimed : timed).replace('{n}', String(n)).replace('{at}', at === null ? '' : when(at));
}

/** The sentences for the owner: one when nothing happened, else one for
 *  each kind that did. */
export function sentences(report: ListenerReport): string[] {
  const said: string[] = [];
  if (report.refused > 0) {
    said.push(line(t('listener.refused'), t('listener.refused.untimed'), report.refused, report.last_refused_unix));
  }
  if (report.accept_failed > 0) {
    said.push(line(t('listener.failed'), t('listener.failed.untimed'), report.accept_failed, report.last_accept_failed_unix));
  }
  return said.length === 0 ? [t('listener.none')] : said;
}
