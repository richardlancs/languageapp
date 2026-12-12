import { useEffect, useState } from 'react';

/** Learners can hide the streak (P1-8): it motivates some people and makes others feel guilty. */
const KEY = 'cs.showStreak';
const EVENT = 'cs:streak-pref';

export function readShowStreak(): boolean {
  try {
    return localStorage.getItem(KEY) !== '0';
  } catch {
    return true;
  }
}

export function writeShowStreak(show: boolean) {
  try {
    localStorage.setItem(KEY, show ? '1' : '0');
  } catch {
    // Private mode: the choice lasts for this page only.
  }
  window.dispatchEvent(new Event(EVENT));
}

/** Whether to show the streak, kept in step across components on the page. */
export function useShowStreak(): boolean {
  const [show, setShow] = useState(readShowStreak);
  useEffect(() => {
    const on = () => setShow(readShowStreak());
    window.addEventListener(EVENT, on);
    window.addEventListener('storage', on);
    return () => {
      window.removeEventListener(EVENT, on);
      window.removeEventListener('storage', on);
    };
  }, []);
  return show;
}
