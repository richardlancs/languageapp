import { useEffect, useState } from 'react';
import { useT } from '../i18n/useT';

/**
 * Scoring status (P5-UX-4, visibility of system status): says which stage the take is in and
 * shows a bar that moves fast at first and eases toward the end, so it never sits still at
 * 99%. The result screen replaces it when scoring finishes.
 */
export type Stage = 'sending' | 'listening';

const TARGET: Record<Stage, number> = { sending: 30, listening: 92 };

export function StageProgress({ stage }: { stage: Stage }) {
  const { t } = useT();
  // Start a little behind the target and move on the next frame, so the transition runs.
  const [width, setWidth] = useState(stage === 'sending' ? 8 : 40);
  useEffect(() => {
    const id = requestAnimationFrame(() => setWidth(TARGET[stage]));
    return () => cancelAnimationFrame(id);
  }, [stage]);
  return (
    <div className="stage-progress" data-stage={stage}>
      <p className="status-line" role="status">
        {stage === 'sending' ? t('practice.take.sending') : t('practice.take.listening')}
      </p>
      <div className="stage-bar" aria-hidden="true">
        <i style={{ width: `${width}%` }} />
      </div>
    </div>
  );
}
