import createClient from "openapi-fetch";

import type { paths } from "./schema";

// Same-origin in the browser; jsdom (tests) also provides an origin, which
// `Request` requires instead of a relative path.
const baseUrl = typeof window === "undefined" ? "" : window.location.origin;

export const api = createClient<paths>({
  baseUrl,
  // Resolve the global at call time so tests can stub `fetch` after import.
  fetch: (request) => globalThis.fetch(request),
});
