/* cloudfile PWA service worker: cache static shell only, never API responses. */
const CACHE_NAME = "cloudfile-shell-v1";
const CORE_ASSETS = [
  "/",
  "/index.html",
  "/manifest.webmanifest",
  "/icon-192.png",
  "/icon-512.png",
];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE_NAME)
      .then((cache) => cache.addAll(CORE_ASSETS))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(keys.filter((key) => key !== CACHE_NAME).map((key) => caches.delete(key))),
      )
      .then(() => self.clients.claim()),
  );
});

function isSensitiveRequest(request) {
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return true;
  return (
    url.pathname.startsWith("/api/") ||
    url.pathname.startsWith("/dav/") ||
    url.pathname.startsWith("/metrics") ||
    url.pathname.startsWith("/healthz") ||
    url.pathname.startsWith("/readyz") ||
    url.pathname.startsWith("/login") ||
    url.pathname.startsWith("/device")
  );
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET" || isSensitiveRequest(request)) return;

  if (request.mode === "navigate") {
    event.respondWith(
      fetch(request).catch(() => caches.match("/index.html")),
    );
    return;
  }

  event.respondWith(
    caches.match(request).then((cached) => {
      if (cached) return cached;
      return fetch(request)
        .then((response) => {
          if (response.ok && response.type === "basic") {
            const copy = response.clone();
            void caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
          }
          return response;
        })
        .catch(() => cached);
    }),
  );
});
