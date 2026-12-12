import { api } from '../api/client';
import type { Me, UiEventName } from '../api/types';

export type EventProps = Record<string, string | number | boolean>;

/** Whether the learner has an active analytics consent (the server checks again). */
export function analyticsAllowed(me: Pick<Me, 'consents'> | null | undefined): boolean {
  return !!me?.consents.some((c) => c.type === 'analytics' && c.granted);
}

/**
 * Send one product event (dashboard plan P1-5), only with analytics consent. Fire and forget:
 * a failed send never shows an error or blocks the learner.
 */
export function track(me: Pick<Me, 'consents'> | null | undefined, name: UiEventName, props: EventProps = {}) {
  if (!analyticsAllowed(me)) return;
  void api.POST('/v1/events', { body: { id: crypto.randomUUID(), name, props } }).catch(() => undefined);
}
