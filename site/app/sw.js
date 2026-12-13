// Focus Guard Web offline: App-Dateien zwischenspeichern. Antwort sofort aus dem Speicher, im Hintergrund
// frisch holen (neue Version beim nächsten Öffnen). VERSION ersetzt der Pages-Workflow beim Veröffentlichen.
const VERSION = "__VERSION__";
const CACHE = `focusguard-${VERSION}`;
const FILES = [
  "./", "index.html", "app.css", "app.js", "logic.js", "manifest.webmanifest",
  "icon-192.png", "icon-512.png", "icon-maskable-512.png", "apple-touch-icon.png", "../favicon.png",
  "../fonts/Inter-Regular.woff2", "../fonts/Inter-SemiBold.woff2", "../fonts/Inter-Black.woff2",
];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k.startsWith("focusguard-") && k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET" || new URL(req.url).origin !== location.origin) return;
  e.respondWith(
    caches.open(CACHE).then(async (c) => {
      const hit = await c.match(req, { ignoreSearch: true });
      const fresh = fetch(req)
        .then((res) => {
          if (res.ok) c.put(req, res.clone());
          return res;
        })
        .catch(() => hit);
      return hit || fresh;
    }),
  );
});

// Mitteilung "Zurück zu Focus Guard" angetippt: App nach vorne holen bzw. öffnen
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const url = (e.notification.data && e.notification.data.url) || self.registration.scope;
  e.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((cs) => {
      for (const c of cs) if ("focus" in c) return c.focus();
      return self.clients.openWindow(url);
    }),
  );
});
