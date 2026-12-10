import { useEffect, useRef } from 'react';
import { useNavigate } from 'react-router';
import { useT } from '../i18n/useT';
import { SHORTCUTS_EVENT } from './CommandPalette';
import { NAV } from './nav';
import s from './CommandPalette.module.css';

function isTyping(el: EventTarget | null) {
  const e = el as HTMLElement | null;
  return !!e && (e.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName));
}

/** "G then T/L/S/P" jumps to a destination; "?" opens the shortcut sheet. Off while typing or in a dialog. */
export function useGlobalShortcuts({ enabled, onHelp }: { enabled: boolean; onHelp: () => void }) {
  const nav = useNavigate();
  useEffect(() => {
    if (!enabled) return;
    let pendingG = 0;
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || isTyping(e.target) || document.querySelector('dialog[open]')) return;
      if (e.key === '?') {
        e.preventDefault();
        onHelp();
        return;
      }
      const k = e.key.toLowerCase();
      if (k === 'g') {
        pendingG = Date.now();
        return;
      }
      if (pendingG && Date.now() - pendingG < 1200) {
        const item = NAV.find((n) => n.key === k);
        pendingG = 0;
        if (item) {
          e.preventDefault();
          nav(item.to);
        }
      }
    };
    const onEvent = () => onHelp();
    window.addEventListener('keydown', onKey);
    window.addEventListener(SHORTCUTS_EVENT, onEvent);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener(SHORTCUTS_EVENT, onEvent);
    };
  }, [enabled, nav, onHelp]);
}

const ROWS: { keys: string[]; label: string }[][] = [
  [
    { keys: ['⌘/Ctrl', 'K'], label: 'shortcuts.palette' },
    { keys: ['/'], label: 'shortcuts.palette' },
    { keys: ['G', 'T'], label: 'nav.today' },
    { keys: ['G', 'L'], label: 'nav.learn' },
    { keys: ['G', 'S'], label: 'nav.speak' },
    { keys: ['G', 'P'], label: 'nav.progress' },
    { keys: ['?'], label: 'shortcuts.title' },
  ],
  [
    { keys: ['Space'], label: 'shortcuts.record' },
    { keys: ['L'], label: 'shortcuts.listen' },
    { keys: ['R'], label: 'shortcuts.again' },
    { keys: ['Enter'], label: 'shortcuts.next' },
    { keys: ['1', '2'], label: 'shortcuts.compare' },
    { keys: ['Esc'], label: 'shortcuts.leave' },
  ],
];

export function ShortcutSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useT();
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) d.showModal();
    if (!open && d.open) d.close();
  }, [open]);
  return (
    // Backdrop click closes; Escape is native to <dialog>.
    // eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-noninteractive-element-interactions
    <dialog ref={ref} className={s.dialog} aria-labelledby="shortcuts-h" onClose={onClose} onClick={(e) => e.target === ref.current && onClose()}>
      {open ? (
        <div className={s.panel} style={{ padding: 'var(--space-5)' }}>
          <div className="row spread">
            <h2 id="shortcuts-h" style={{ margin: 0 }}>
              {t('shortcuts.title')}
            </h2>
            <button type="button" className="btn small quiet" onClick={onClose}>
              {t('shortcuts.close')}
            </button>
          </div>
          {ROWS.map((group, gi) => (
            <section key={gi} aria-label={t(gi === 0 ? 'shortcuts.everywhere' : 'shortcuts.drill')}>
              <h3 className="caption" style={{ margin: 'var(--space-5) 0 var(--space-2)', fontWeight: 400 }}>
                {t(gi === 0 ? 'shortcuts.everywhere' : 'shortcuts.drill')}
              </h3>
              <dl style={{ display: 'grid', gridTemplateColumns: 'max-content 1fr', gap: 'var(--space-2) var(--space-5)', margin: 0 }}>
                {group.map((r, i) => (
                  <div key={i} style={{ display: 'contents' }}>
                    <dt>
                      {r.keys.map((k) => (
                        <kbd key={k} style={{ marginRight: 4 }}>
                          {k}
                        </kbd>
                      ))}
                    </dt>
                    <dd style={{ margin: 0 }}>{t(r.label)}</dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </div>
      ) : null}
    </dialog>
  );
}
