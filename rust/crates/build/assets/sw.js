// Generated with a content digest; an update waits for explicit app approval.
const CACHE = __CACHE__;
const ASSETS = __ASSETS__;
const absolute = new Set(ASSETS.map(path => new URL(path, self.registration.scope).href));
const shell = new URL('./index.html', self.registration.scope).href;
self.addEventListener('install', event => {
  event.waitUntil(caches.open(CACHE).then(cache => cache.addAll(
    [...absolute].map(url => new Request(url, { cache: 'reload' }))
  )));
});
self.addEventListener('activate', event => event.waitUntil((async () => {
  for (const key of await caches.keys()) {
    if (key.startsWith('pf-rust-') && key !== CACHE) await caches.delete(key);
  }
  await self.clients.claim();
})()));
self.addEventListener('message', event => {
  if (event.data?.type === 'SKIP_WAITING') event.waitUntil(self.skipWaiting());
});
self.addEventListener('fetch', event => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== 'GET' || url.origin !== self.location.origin ||
      url.pathname === '/api' || url.pathname.startsWith('/api/')) return;
  // Always pair the current HTML with its corresponding JS and WebAssembly.
  // Never store API responses, user documents, or arbitrary URLs in this cache.
  const entry = request.mode === 'navigate' ? shell : request.url;
  if (!absolute.has(entry)) return;
  event.respondWith(caches.open(CACHE).then(async cache =>
    (await cache.match(entry)) || fetch(request)
  ));
});
