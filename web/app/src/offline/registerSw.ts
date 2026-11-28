/** Register the service worker (production builds; in dev only with VITE_ENABLE_SW=1). */
export function registerServiceWorker() {
  if (!('serviceWorker' in navigator)) return;
  if (import.meta.env.DEV && import.meta.env.VITE_ENABLE_SW !== '1') return;
  window.addEventListener('load', () => {
    navigator.serviceWorker
      .register('/sw.js')
      .then(() => navigator.serviceWorker.ready)
      .then((reg) => {
        // First visit: the worker missed the files the page already loaded; hand it the list.
        const urls = performance
          .getEntriesByType('resource')
          .map((e) => e.name)
          .filter((u) => u.startsWith(location.origin) && !u.includes('/v1/'));
        reg.active?.postMessage({ type: 'cache-urls', urls: [location.href, ...urls] });
      })
      .catch(() => undefined);
  });
}
