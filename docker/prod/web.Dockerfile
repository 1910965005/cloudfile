FROM node:26.15.1-bookworm-slim AS build
RUN npm install --global pnpm@12.30.1
WORKDIR /workspace
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web ./
RUN pnpm build

FROM nginx:1.29-alpine
COPY docker/prod/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /workspace/dist /usr/share/nginx/html
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --retries=5 --start-period=10s \
  CMD wget -q -O - http://127.0.0.1:8080/healthz >/dev/null || exit 1
