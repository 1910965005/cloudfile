FROM rust:1.100.1-bookworm

RUN rustup component add rustfmt clippy \
    && useradd --create-home --uid 1000 --shell /bin/bash dev \
    && mkdir -p /cargo /workspace/target /workspace/web/node_modules \
    && chown -R dev:dev /cargo /workspace

ENV CARGO_HOME=/cargo
ENV CARGO_TARGET_DIR=/workspace/target
ENV PATH=/usr/local/cargo/bin:${PATH}

USER dev
WORKDIR /workspace
