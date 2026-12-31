// Only WebAssembly loading and browser service worker lifecycle live here.
import init from './pkg/pf_web.js';

const workers = navigator.serviceWorker;
let controller = workers?.controller;
try {
  await init();
} catch (error) {
  const notice = document.createElement('p');
  notice.role = 'alert';
  notice.textContent = 'Не удалось загрузить конструктор. Обновите страницу или проверьте подключение.';
  document.body.prepend(notice);
  throw error;
}

if (workers) {
  function changed() {
    const previous = controller;
    controller = workers.controller;
    if (!previous || !controller || previous === controller) return;
    window.__pfControllerChanged = true;
    const requested = window.__pfRequestedUpdate;
    window.__pfRequestedUpdate = false;
    // Only the initiating tab may reload, after the app checks drafts again.
    window.dispatchEvent(new CustomEvent(requested ? 'pf-update-activated' : 'pf-update-available'));
  }
  workers.addEventListener('controllerchange', changed);
  changed(); // An existing controller may have changed while WASM loaded.

  let registration, lastAnnounced;
  function announce() {
    const waiting = registration?.waiting;
    if (waiting && waiting !== lastAnnounced && workers.controller) {
      lastAnnounced = waiting;
      window.dispatchEvent(new CustomEvent('pf-update-available'));
    }
  }
  function watch() {
    const worker = registration.installing;
    worker?.addEventListener('statechange', () => {
      if (worker.state === 'installed') setTimeout(announce, 0);
    });
    announce();
  }
  let checking = false, lastCheck = -Infinity;
  async function check() {
    announce();
    if (checking || registration?.installing || registration?.waiting) return;
    if (registration && (!navigator.onLine || performance.now() - lastCheck < 60_000)) return;
    checking = true;
    try {
      if (registration) {
        lastCheck = performance.now();
        await registration.update();
      } else {
        registration = await workers.register('./sw.js', { updateViaCache: 'none' });
        window.__pfServiceWorkerRegistration = registration;
        registration.addEventListener('updatefound', watch);
        watch();
      }
    } catch (error) {
      lastCheck = -Infinity;
      console.warn('Не удалось проверить обновление автономного режима.', error);
    } finally {
      checking = false;
    }
  }
  window.addEventListener('online', () => {
    lastCheck = -Infinity;
    check();
  });
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) check();
  });
  await check();
}
