import type { FeedbackTip, FreeSpeechResult, IntelligibilityScore } from '../api/types';
import { formatNumber } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { VERDICT_META } from '../results/verdict';
import { focusWords, freeWordVerdict, unsureWords } from './freeSpeech';
import styles from './Speak.module.css';

/** Transcript with each scored word marked; low-confidence stretches are greyed and say "not sure". */
export function Transcript({ result, label }: { result: Pick<FreeSpeechResult, 'words' | 'low_confidence_regions'>; label: string }) {
  const { t } = useT();
  const unsure = unsureWords(result);
  return (
    <p className={styles.transcript} aria-label={label} lang="en">
      {result.words.map((w, i) => {
        const v = unsure.has(i) ? 'unsure' : freeWordVerdict(w);
        const sr = v === 'unsure' ? t('speak.word.notSure') : VERDICT_META[v].label;
        return (
          <span key={`${i}-${w.start_ms}`}>
            <span className={styles.w} data-verdict={v} title={sr}>
              {w.text}
              {v === 'unsure' ? (
                <span className={styles.unsureMark} aria-hidden="true">
                  ?
                </span>
              ) : null}
              <span className="visually-hidden"> ({sr})</span>
            </span>{' '}
          </span>
        );
      })}
    </p>
  );
}

export function TranscriptLegend() {
  const { t } = useT();
  return (
    <ul className={styles.legend} aria-label={t('speak.legend.label')}>
      <li>
        <span className={styles.w} data-verdict="good">
          abc
        </span>{' '}
        {VERDICT_META.good.label}
      </li>
      <li>
        <span className={styles.w} data-verdict="close">
          abc
        </span>{' '}
        {t('speak.legend.practise')}
      </li>
      <li>
        <span className={styles.w} data-verdict="unsure">
          abc?
        </span>{' '}
        {t('speak.legend.notSure')}
      </li>
    </ul>
  );
}

/** Intelligibility score with its uncertainty band; no number when the model says it is not reliable. */
export function Intelligibility({ score }: { score: IntelligibilityScore | null }) {
  const { t } = useT();
  if (!score || !score.reliable) {
    return (
      <div className="card" data-testid="intelligibility">
        <h2 style={{ marginTop: 0 }}>{t('speak.intel.title')}</h2>
        <p>{t('speak.intel.notEnough')}</p>
      </div>
    );
  }
  const pct = (n: number) => `${Math.max(0, Math.min(100, n))}%`;
  return (
    <div className="card" data-testid="intelligibility">
      <h2 style={{ marginTop: 0 }}>{t('speak.intel.title')}</h2>
      <div className={styles.intel}>
        <span
          className={styles.intelNum}
          role="img"
          aria-label={t('speak.intel.aria', { score: score.score_0_100, low: score.ci_low_0_100, high: score.ci_high_0_100 })}
        >
          {formatNumber(score.score_0_100)}
        </span>
        <div style={{ flex: 1 }}>
          <div>{t('speak.intel.range', { low: score.ci_low_0_100, high: score.ci_high_0_100 })}</div>
          <div className={styles.bar} aria-hidden="true">
            <span className={styles.band} style={{ left: pct(score.ci_low_0_100), width: pct(score.ci_high_0_100 - score.ci_low_0_100) }} />
            <span className={styles.dot} style={{ left: pct(score.score_0_100) }} />
          </div>
        </div>
      </div>
      <p className="muted">{score.calibration === 'so762_proxy' ? t('speak.intel.proxyNote') : t('speak.intel.panelNote')}</p>
    </div>
  );
}

export function FreeSpeechResultView({ result, feedback }: { result: FreeSpeechResult; feedback: FeedbackTip[] }) {
  const { t } = useT();
  const focus = focusWords(result);
  const unsureCount = unsureWords(result).size;
  const f = result.fluency;
  return (
    <div className="stack">
      <Intelligibility score={result.intelligibility} />
      <div className="card">
        <h2 style={{ marginTop: 0 }}>{t('speak.result.transcript')}</h2>
        <Transcript result={result} label={t('speak.result.transcriptAria')} />
        <TranscriptLegend />
        {unsureCount > 0 ? <p className="muted">{t('speak.result.unsureNote', { count: unsureCount })}</p> : null}
      </div>
      <div className="card">
        <h2 style={{ marginTop: 0 }}>{t('speak.result.practise')}</h2>
        {focus.length ? (
          <ul>
            {focus.map((w, i) => (
              <li key={`${w.text}-${i}`}>
                <strong lang="en">{w.text}</strong>
              </li>
            ))}
          </ul>
        ) : (
          <p>{t('speak.result.noFocus')}</p>
        )}
        {feedback.length ? (
          <ul data-testid="tips">
            {feedback.slice(0, 2).map((tip, i) => (
              <li key={i}>{tip.message}</li>
            ))}
          </ul>
        ) : null}
      </div>
      <div className="card">
        <h2 style={{ marginTop: 0 }}>{t('speak.result.fluency')}</h2>
        <dl className={styles.stats}>
          <div>
            <dt>{t('speak.result.wpm')}</dt>
            <dd>{formatNumber(Math.round(f.speech_rate_wpm))}</dd>
          </div>
          <div>
            <dt>{t('speak.result.pauses')}</dt>
            <dd>{formatNumber(f.pause_count)}</dd>
          </div>
          <div>
            <dt>{t('speak.result.longPauses')}</dt>
            <dd>{formatNumber(f.long_pause_count)}</dd>
          </div>
          <div>
            <dt>{t('speak.result.duration')}</dt>
            <dd>{t('speak.result.seconds', { s: Math.round(result.duration_ms / 1000) })}</dd>
          </div>
        </dl>
      </div>
    </div>
  );
}
