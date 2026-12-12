import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { api, call } from '../api/client';
import { Icon, type IconName } from '../components/Icon';
import { coursesApi } from '../courses/api';
import { courseTitle } from '../courses/courseText';
import { useT } from '../i18n/useT';
import { KIND_LABEL } from '../practice/kinds';
import { sessionApi } from '../session/api';
import { useTheme } from '../theme/theme';
import { GROUP_ORDER, search, skillKeywords, type Entry, type EntryGroup } from './palette';
import s from './CommandPalette.module.css';

const OPEN_EVENT = 'cs:palette';
export const SHORTCUTS_EVENT = 'cs:shortcuts';

export function openPalette() {
  window.dispatchEvent(new Event(OPEN_EVENT));
}

const GROUP_ICON: Record<EntryGroup, IconName> = {
  actions: 'sparkle',
  pages: 'arrow',
  courses: 'path',
  drills: 'target',
  speak: 'coach',
  settings: 'settings',
};

function isTyping(el: EventTarget | null) {
  const e = el as HTMLElement | null;
  return !!e && (e.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName));
}

/** Loaded on first open: courses, drills and speaking prompts. Failures leave the static entries. */
function useDynamicEntries(active: boolean): Entry[] {
  const [entries, setEntries] = useState<Entry[]>([]);
  const loaded = useRef(false);
  useEffect(() => {
    if (!active || loaded.current) return;
    loaded.current = true;
    const soft = <T,>(p: Promise<T>) => p.catch(() => null);
    void Promise.all([soft(coursesApi.list()), soft(call(api.GET('/v1/items', { params: { query: { limit: 100 } } })))]).then(([courses, items]) => {
      const out: Entry[] = [];
      for (const c of courses ?? []) out.push({ id: `c:${c.id}`, group: 'courses', label: courseTitle(c), to: `/courses/${c.id}` });
      for (const it of items?.items ?? []) {
        const speak = it.type === 'prompt';
        out.push({
          id: `i:${it.id}`,
          group: speak ? 'speak' : 'drills',
          label: it.text,
          lang: 'en',
          hint: [KIND_LABEL[it.type], it.level].filter(Boolean).join(' · '),
          keywords: skillKeywords(it.primary_skill),
          to: speak ? `/speak/free/${it.id}` : `/practice/${it.id}`,
        });
      }
      // Both failed (offline, say): try again on the next open.
      if (!courses && !items) loaded.current = false;
      setEntries(out);
    });
  }, [active]);
  return entries;
}

/**
 * ⌘K / Ctrl K (or "/"): jump to any page, course, drill or speaking prompt, or run an action.
 * A native modal <dialog> (focus trap, Escape, inert page) with the ARIA combobox + listbox pattern.
 */
export function CommandPalette() {
  const { t } = useT();
  const nav = useNavigate();
  const [, setTheme] = useTheme();
  const ref = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const [active, setActive] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const listId = useId();
  const dynamic = useDynamicEntries(open);

  const show = useCallback(() => {
    setQ('');
    setActive(0);
    setOpen(true);
  }, []);
  const close = useCallback(() => {
    ref.current?.close();
    setOpen(false);
  }, []);

  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) {
      d.showModal();
      input.current?.focus();
    }
  }, [open]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        if (ref.current?.open) close();
        else if (document.querySelector('dialog[open]')) return; // another dialog (the shortcut sheet) is open
        else show();
      } else if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target) && !ref.current?.open && !document.querySelector('dialog[open]')) {
        e.preventDefault();
        show();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener(OPEN_EVENT, show);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener(OPEN_EVENT, show);
    };
  }, [show, close]);

  const fixed = useMemo<Entry[]>(
    () => [
      {
        id: 'a:session',
        group: 'actions',
        label: t('palette.startSession'),
        keywords: 'session today practice start',
        run: async () => {
          setBusy('a:session');
          try {
            const r = await sessionApi.start();
            nav(`/session/${r.session_id}`);
          } finally {
            setBusy(null);
          }
        },
      },
      { id: 'a:check', group: 'actions', label: t('palette.check'), keywords: 'placement check focus sounds', to: '/placement' },
      { id: 'a:keys', group: 'actions', label: t('shortcuts.title'), keywords: 'keyboard shortcuts help', run: () => void window.dispatchEvent(new Event(SHORTCUTS_EVENT)) },
      { id: 'p:today', group: 'pages', label: t('nav.today'), keywords: 'home', to: '/today' },
      { id: 'p:courses', group: 'pages', label: t('nav.courses'), keywords: 'learn lessons', to: '/courses' },
      { id: 'p:practice', group: 'pages', label: t('nav.practice'), keywords: 'learn drills words sentences', to: '/practice' },
      { id: 'p:speak', group: 'pages', label: t('nav.speak'), keywords: 'conversation free speech interview', to: '/speak' },
      { id: 'p:progress', group: 'pages', label: t('nav.progress'), keywords: 'sounds mastery streak stats', to: '/progress' },
      { id: 'p:reports', group: 'pages', label: t('progress.tabs.reports'), keywords: 'weekly report goal', to: '/reports' },
      { id: 'p:account', group: 'pages', label: t('nav.account'), keywords: 'profile settings', to: '/account' },
      { id: 'p:offline', group: 'pages', label: t('palette.offline'), keywords: 'offline download', to: '/offline' },
      { id: 's:strict', group: 'settings', label: t('palette.strictness'), keywords: 'strict feedback understandable near-native', to: '/account#feedback' },
      { id: 's:language', group: 'settings', label: t('locale.label'), keywords: 'language locale', to: '/account#language' },
      { id: 's:light', group: 'settings', label: t('palette.themeLight'), keywords: 'theme light mode', run: () => setTheme('light') },
      { id: 's:dark', group: 'settings', label: t('palette.themeDark'), keywords: 'theme dark mode night', run: () => setTheme('dark') },
      { id: 's:system', group: 'settings', label: t('palette.themeSystem'), keywords: 'theme system auto', run: () => setTheme('system') },
      { id: 's:billing', group: 'settings', label: t('account.billingLink'), keywords: 'plan billing upgrade subscription', to: '/account/billing' },
      { id: 's:privacy', group: 'settings', label: t('account.privacyLink'), keywords: 'privacy export delete data', to: '/account/privacy' },
    ],
    [t, nav, setTheme],
  );

  const results = useMemo(() => search([...fixed, ...dynamic], q), [fixed, dynamic, q]);
  const current = results[Math.min(active, results.length - 1)];

  async function choose(e: Entry | undefined) {
    if (!e || busy) return;
    setFailed(false);
    if (e.to) {
      close();
      nav(e.to);
      return;
    }
    try {
      await e.run?.();
      close();
    } catch {
      // Stay open and say so; the learner can try again or pick something else.
      setFailed(true);
    }
  }

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((a) => (results.length ? (a + 1) % results.length : 0));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((a) => (results.length ? (a - 1 + results.length) % results.length : 0));
    } else if (e.key === 'Home') {
      e.preventDefault();
      setActive(0);
    } else if (e.key === 'End') {
      e.preventDefault();
      setActive(Math.max(0, results.length - 1));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      void choose(current);
    }
  }

  useEffect(() => {
    document.getElementById(`${listId}-${current?.id}`)?.scrollIntoView({ block: 'nearest' });
  }, [current, listId]);

  return (
    // Clicking the backdrop (the dialog element itself, outside the panel) closes it; Escape is native.
    // eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-noninteractive-element-interactions
    <dialog
      ref={ref}
      className={s.dialog}
      aria-label={t('palette.title')}
      onClose={() => setOpen(false)}
      onClick={(e) => {
        if (e.target === ref.current) close();
      }}
    >
      {open ? (
        <div className={s.panel}>
          <div className={s.field}>
            <Icon name="search" />
            <input
              ref={input}
              className={s.input}
              role="combobox"
              aria-expanded={results.length > 0}
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={current ? `${listId}-${current.id}` : undefined}
              aria-label={t('palette.title')}
              placeholder={t('palette.placeholder')}
              value={q}
              onChange={(e) => {
                setQ(e.target.value);
                setActive(0);
              }}
              onKeyDown={onKeyDown}
              autoComplete="off"
              spellCheck={false}
            />
            <kbd className="kbd-hint">Esc</kbd>
          </div>
          <ul id={listId} role="listbox" className={s.list} aria-label={t('palette.results')}>
            {results.map((e, i) => {
              const head = e.group !== results[i - 1]?.group ? t(`palette.group.${e.group}`) : null;
              const selected = e === current;
              return (
                <li key={e.id} role="presentation">
                  {head ? (
                    <p className={s.group} aria-hidden="true">
                      {head}
                    </p>
                  ) : null}
                  {/* Combobox pattern: options are not focusable; the input keeps focus and owns the keys (aria-activedescendant). */}
                  {/* eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/interactive-supports-focus */}
                  <div
                    id={`${listId}-${e.id}`}
                    role="option"
                    aria-selected={selected}
                    className={s.option}
                    onMouseMove={() => setActive(results.indexOf(e))}
                    onClick={() => void choose(e)}
                  >
                    <Icon name={GROUP_ICON[e.group]} />
                    <span className={s.label} lang={e.lang}>
                      {e.label}
                    </span>
                    {e.hint ? <span className={s.hint}>{e.hint}</span> : null}
                    {busy === e.id ? <span className={s.hint}>{t('shell.loading')}</span> : null}
                    <span className="visually-hidden">, {t(`palette.group.${e.group}`)}</span>
                  </div>
                </li>
              );
            })}
          </ul>
          {results.length === 0 ? <p className={s.empty}>{t('palette.empty', { q })}</p> : null}
          {failed ? (
            <p className={s.empty} role="alert">
              {t('palette.failed')}
            </p>
          ) : null}
          <p className={`${s.foot} kbd-hint`} aria-hidden="true">
            <span>
              <kbd>↑</kbd>
              <kbd>↓</kbd> {t('palette.move')}
            </span>
            <span>
              <kbd>Enter</kbd> {t('palette.open')}
            </span>
          </p>
          <p className="visually-hidden" role="status" aria-live="polite">
            {t('palette.count', { count: results.length })}
          </p>
        </div>
      ) : null}
    </dialog>
  );
}
// Order of groups is shared with the model; re-exported for tests.
export { GROUP_ORDER };
