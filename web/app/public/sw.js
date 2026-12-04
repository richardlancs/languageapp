/* Clearspeak service worker: app shell offline. Drill packs and queued attempts live in IndexedDB
 * (src/offline), not here. /v1 and /__mock requests are never intercepted. */
const SHELL = 'cs-shell-v2';
const PRECACHE = ['/', '/theme-init.js', '/manifest.webmanifest', '/icon.svg', '/icon-192.png', '/icon-512.png'];

self.addEventListener('install', (e) => {
  e.waitUntil(
    caches
      .open(SHELL)
      .then((c) => c.addAll(PRECACHE))
      .catch(() => undefined)
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches
      .keys()
      .then((ks) => Promise.all(ks.filter((k) => k.startsWith('cs-shell-') && k !== SHELL).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('message', (e) => {
  if (e.data && e.data.type === 'cache-urls') {
    e.waitUntil(
      caches.open(SHELL).then((c) =>
        Promise.all(e.data.urls.map((u) => c.add(u).catch(() => undefined))),
      ),
    );
  }
});

self.addEventListener('push', (e) => {
  let data = {};
  try {
    data = e.data ? e.data.json() : {};
  } catch (_) {
    /* plain text */
  }
  e.waitUntil(
    self.registration.showNotification(data.title || 'Clearspeak', {
      body: data.body || 'You have reviews due today.',
      icon: '/icon-192.png',
      data: { url: data.url || '/today' },
    }),
  );
});

self.addEventListener('notificationclick', (e) => {
  e.notification.close();
  e.waitUntil(self.clients.openWindow((e.notification.data && e.notification.data.url) || '/today'));
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== location.origin || url.pathname.startsWith('/v1/') || url.pathname.startsWith('/__mock/') || url.pathname === '/sw.js') return;

  if (req.mode === 'navigate') {
    // Network first; offline falls back to the cached shell (the SPA routes on its own).
    e.respondWith(
      fetch(req)
        .then((res) => {
          const copy = res.clone();
          caches.open(SHELL).then((c) => c.put('/', copy));
          return res;
        })
        .catch(() => caches.match('/', { ignoreVary: true }).then((r) => r || Response.error())),
    );
    return;
  }
  // Static files: serve the cached copy at once and refresh it in the background.
  e.respondWith(
    caches.open(SHELL).then(async (c) => {
      const hit = await c.match(req, { ignoreVary: true });
      const net = fetch(req)
        .then((res) => {
          if (res.ok) c.put(req, res.clone());
          return res;
        })
        .catch(() => null);
      return hit || (await net) || Response.error();
    }),
  );
});
