import { createContext } from 'react';

/**
 * The one piece of advice a result shows (FIX-007). `ResultsView` offers the top template tip as
 * `tip`, so the coach card has text to show before (or without) the coach's own note, and the coach
 * card reports its final text through `report`, so the tips list never repeats it.
 */
export interface AdviceContextValue {
  tip: string | null;
  report: (text: string | null) => void;
}

export const AdviceContext = createContext<AdviceContextValue>({ tip: null, report: () => undefined });
