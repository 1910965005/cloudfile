COMPOSE ?= docker compose
DC = $(COMPOSE)

.PHONY: up down clean tools api prod-config prod-up prod-down rust-fmt rust-lint rust-test rust-compat contract contract-check web-install web-api web-typecheck web-build web-test

up:
	$(DC) up -d postgres rustfs dex

down:
	$(DC) down

clean:
	$(DC) down --volumes --remove-orphans

tools:
	$(DC) build rust web

api:
	$(DC) --profile app up --build api worker preview-worker web-dev

PROD_DIR = deploy/compose
PROD_COMPOSE = -f $(PROD_DIR)/compose.yaml -f $(PROD_DIR)/compose.http.yaml --env-file $(PROD_DIR)/.env
PROD_COMPOSE_HTTPS = -f $(PROD_DIR)/compose.yaml -f $(PROD_DIR)/compose.caddy.yaml --env-file $(PROD_DIR)/.env

prod-init:
	./scripts/init-prod-env.sh

prod-config:
	$(DC) $(PROD_COMPOSE) config -q

prod-config-https:
	$(DC) $(PROD_COMPOSE_HTTPS) config -q

prod-up:
	$(DC) $(PROD_COMPOSE) up -d

prod-up-https:
	$(DC) $(PROD_COMPOSE_HTTPS) up -d

prod-down:
	$(DC) $(PROD_COMPOSE) down

rust-fmt:
	$(DC) run --rm rust cargo fmt --all -- --check

rust-lint:
	$(DC) run --rm rust cargo clippy --workspace --all-targets -- -D warnings

rust-test:
	$(DC) run --rm rust cargo test --workspace --all-targets

rust-compat:
	$(DC) run --rm rust cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture

contract:
	$(DC) run --rm rust cargo run -p cloudfile -- openapi --output openapi/openapi.json

contract-check:
	$(DC) run --rm rust sh -c 'cargo run -q -p cloudfile -- openapi --output /tmp/openapi.json && diff -u openapi/openapi.json /tmp/openapi.json'

web-install:
	$(DC) run --rm web pnpm install --frozen-lockfile --store-dir /pnpm-store

web-api:
	$(DC) run --rm web pnpm generate:api

web-typecheck:
	$(DC) run --rm web pnpm typecheck

web-build:
	$(DC) run --rm web pnpm build

web-test:
	$(DC) run --rm web pnpm test
