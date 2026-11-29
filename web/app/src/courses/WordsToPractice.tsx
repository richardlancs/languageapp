import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { Icon } from '../components/Icon';
import { t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { prefetchItem } from '../practice/prefetch';
import { coursesApi, type PracticeWord } from './api';
import { wordReasonParts } from './wordReason';
import styles from './Courses.module.css';

/**
 * "Words to practice": the engine's top words (GET /v1/me/practice-words), each with one short
 * reason and a link straight into the drill. Hidden when the list is empty or fails to load.
 */
export function WordsToPractice({ limit = 4, words: given, headingLevel = 2 }: { limit?: number; words?: PracticeWord[]; headingLevel?: 2 | 3 }) {
  useT();
  const [now] = useState(() => Date.now());
  const [loaded, setLoaded] = useState<PracticeWord[] | null>(null);
  const words = given ?? loaded;
  useEffect(() => {
    if (given) return;
    let cancelled = false;
    coursesApi
      .practiceWords(limit)
      .then((w) => !cancelled && setLoaded(w))
      .catch(() => !cancelled && setLoaded([]));
    return () => {
      cancelled = true;
    };
  }, [given, limit]);
  if (!words || words.length === 0) return null;
  const H = headingLevel === 2 ? 'h2' : 'h3';
  return (
    <section className={`card ${styles.words}`} aria-labelledby="words-h" data-testid="words-to-practice">
      <div className={styles.wordsHead}>
        <H id="words-h" className={styles.wordsTitle}>
          <Icon name="target" /> {t('words.title')}
        </H>
        <p className="muted">{t('words.sub')}</p>
      </div>
      <ul className={styles.wordList}>
        {words.slice(0, limit).map((w) => {
          const r = wordReasonParts(w, now);
          return (
          <li key={w.item_id}>
            <Link
              to={`/practice/${w.item_id}`}
              className={`${styles.wordRow} lesson-card`}
              onPointerEnter={() => void prefetchItem(w.item_id)}
              onPointerDown={() => void prefetchItem(w.item_id)}
            >
              <span className={styles.wordLine}>
                <span className={styles.wordText} lang="en">
                  {w.word}
                </span>
                {r.sound ? (
                  <span className={styles.soundChip}>
                    <span className="visually-hidden">{t('words.soundLabel')} </span>
                    {r.sound}
                  </span>
                ) : null}
              </span>
              <span className={styles.wordReason}>{r.why}</span>
              <span className={styles.wordGo}>
                <span className="visually-hidden">{t('words.practiceThis')}</span>
                <Icon name="play" />
              </span>
            </Link>
          </li>
          );
        })}
      </ul>
    </section>
  );
}
