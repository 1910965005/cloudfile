FROM node:26.15.1-bookworm-slim

RUN npm install --global pnpm@12.30.1 \
    && mkdir -p /pnpm-store /workspace/web/node_modules \
    && chown -R node:node /pnpm-store /workspace

ENV npm_config_store_dir=/pnpm-store

USER node
WORKDIR /workspace
