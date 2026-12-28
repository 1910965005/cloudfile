FROM node:26.15.1-bookworm-slim AS build
RUN npm install --global pnpm@12.30.1
WORKDIR /workspace
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web ./
RUN pnpm build

FROM nginx:1.30.9-alpine
# Pick up patched Alpine packages at build time so the image scan stays green.
RUN apk upgrade --no-cache
COPY docker/prod/nginx.conf.template /etc/nginx/templates/default.conf.template
COPY docker/prod/nginx-api-proxy.inc /etc/nginx/edge/api-proxy.inc
COPY docker/prod/edge-config.sh /docker-entrypoint.d/15-edge-config.sh
RUN chmod +x /docker-entrypoint.d/15-edge-config.sh
COPY --from=build /workspace/dist /usr/share/nginx/html
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --retries=5 --start-period=10s \
  CMD wget -q -O - http://127.0.0.1:8080/healthz >/dev/null || exit 1
