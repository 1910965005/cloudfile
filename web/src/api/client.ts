import createClient from "openapi-fetch";

import { getPlatform } from "../platform";
import type { paths } from "./schema";

// Same-origin in the browser; jsdom (tests) also provides an origin, which
// `Request` requires instead of a relative path.
const baseUrl = getPlatform().environment.origin();

export const api = createClient<paths>({
  baseUrl,
  // Route every generated API request through the platform transport boundary.
  fetch: (request) => getPlatform().transport.fetch(request),
});
