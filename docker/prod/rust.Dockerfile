FROM rust:1.100.1-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p cloudfile -p cloudfile-preview -p cloudfile-dav -p cloudfile-cli

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --shell /usr/sbin/nologin cloudfile
COPY --from=build /build/target/release/cloudfile /usr/local/bin/cloudfile
COPY --from=build /build/target/release/cloudfile-preview /usr/local/bin/cloudfile-preview
COPY --from=build /build/target/release/cloudfile-dav /usr/local/bin/cloudfile-dav
COPY --from=build /build/target/release/cloudfile-cli /usr/local/bin/cloudfile-cli
USER cloudfile
WORKDIR /home/cloudfile
CMD ["cloudfile", "api", "--bind", "0.0.0.0:8080"]
