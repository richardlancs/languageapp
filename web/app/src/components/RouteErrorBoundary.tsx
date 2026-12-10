import { Component, type ReactNode } from 'react';
import { useT } from '../i18n/useT';

function Fallback() {
  const { t } = useT();
  return (
    <section role="alert">
      <h1>{t('routeError.title')}</h1>
      <p className="lead">{t('routeError.body')}</p>
      <button type="button" className="btn primary" onClick={() => window.location.reload()}>
        {t('routeError.reload')}
      </button>
    </section>
  );
}

/**
 * Catches a page that fails to load or render (most often a code chunk missing after a deploy) and
 * offers a reload, instead of unmounting the whole app. `resetKey` (the path) clears it on navigation.
 */
export class RouteErrorBoundary extends Component<{ children: ReactNode; resetKey: string }, { failed: boolean; key: string }> {
  state = { failed: false, key: this.props.resetKey };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  static getDerivedStateFromProps(props: { resetKey: string }, state: { failed: boolean; key: string }) {
    return props.resetKey !== state.key ? { failed: false, key: props.resetKey } : null;
  }
  render() {
    return this.state.failed ? <Fallback /> : this.props.children;
  }
}

/** A stale tab after a deploy asks for chunks that no longer exist: reload once to pick up the new build. */
export function reloadOnStaleChunks() {
  window.addEventListener('vite:preloadError', (e) => {
    const k = 'clearspeak.chunkReload';
    if (sessionStorage.getItem(k)) return; // already tried: let the boundary show
    sessionStorage.setItem(k, '1');
    e.preventDefault();
    window.location.reload();
  });
}
