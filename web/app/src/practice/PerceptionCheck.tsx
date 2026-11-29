import { useEffect, useRef, useState } from 'react';
import type { Accent, Item } from '../api/types';
import { Icon } from '../components/Icon';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { ReferencePlayer } from './Drill';

/** A listening item can be answered on screen only when it carries its options. */
export function hasPerceptionChoices(item: Item): boolean {
  return item.type === 'perception' && (item.meta.choices?.length ?? 0) >= 2 && typeof item.meta.answer_index === 'number';
}

/**
 * Listening check: play the example, pick the word you heard. Nothing is recorded; the answer is
 * checked on the device against `meta.answer_index`.
 */
export function PerceptionCheck({
  item,
  accent,
  onAccent,
  onNext,
  headingId,
}: {
  item: Item;
  accent: Accent;
  onAccent: (a: Accent) => void;
  onNext: () => void;
  headingId: string;
}) {
  useT();
  const [picked, setPicked] = useState<number | null>(null);
  const h1 = useRef<HTMLHeadingElement>(null);
  useEffect(() => h1.current?.focus(), [item.id]);
  const choices = item.meta.choices ?? [];
  const answer = item.meta.answer_index ?? 0;
  const right = picked === answer;
  return (
    <div className="perception">
      <h1 id={headingId} ref={h1} tabIndex={-1} className="center prompt" style={{ fontSize: 'var(--font-size-xl)', margin: '32px 0 8px' }}>
        {t('perception.question')}
      </h1>
      <div className="row" style={{ justifyContent: 'center', marginTop: 16 }}>
        <ReferencePlayer item={item} accent={accent} onAccent={onAccent} />
      </div>
      <div className="perception-choices" role="group" aria-label={t('perception.choicesLabel')}>
        {choices.map((c, i) => (
          <button
            key={c}
            type="button"
            lang="en"
            className="btn perception-choice"
            data-state={picked === null ? undefined : i === answer ? 'answer' : i === picked ? 'wrong' : undefined}
            aria-pressed={picked === i}
            disabled={picked !== null}
            onClick={() => setPicked(i)}
          >
            {c}
          </button>
        ))}
      </div>
      {picked !== null ? (
        <>
          <p className={`badge ${right ? 'v-good' : 'v-close'} perception-verdict`} role="status">
            <Icon name={right ? 'check' : 'approx'} />{' '}
            {right ? t('perception.right', { word: choices[answer] }) : t('perception.wrong', { word: choices[answer] })}
          </p>
          <div className="actions">
            <button type="button" className="btn primary" onClick={onNext}>
              {t('common.next')}
            </button>
          </div>
        </>
      ) : null}
    </div>
  );
}
