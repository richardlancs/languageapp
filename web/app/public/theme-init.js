// Apply the saved theme before first paint, so there is no flash. Same logic as src/theme/theme.ts
// (storage key 'clearspeak.theme'; theme-color values are --color-primary and --color-bg in
// web/design/tokens.json). A file rather than an inline script so the CSP can keep script-src 'self'.
(function () {
  try {
    var t = localStorage.getItem('clearspeak.theme');
    if (t === 'light' || t === 'dark') document.documentElement.setAttribute('data-theme', t);
    var dark = t === 'dark' || (t !== 'light' && window.matchMedia && matchMedia('(prefers-color-scheme: dark)').matches);
    document.querySelector('meta[name="theme-color"]').setAttribute('content', dark ? '#0E1022' : '#2F3BD6');
  } catch (e) {}
})();
