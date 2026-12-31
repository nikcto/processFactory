FROM rust:1.101-trixie AS builder
WORKDIR /work
COPY Cargo.lock ./
RUN rustup target add wasm32-unknown-unknown \
    && version="$(awk -F '"' '/^name = "wasm-bindgen"$/ {getline; print $2; exit}' Cargo.lock)" \
    && test -n "$version" \
    && cargo install --locked --version "=$version" wasm-bindgen-cli

COPY Cargo.toml ./
COPY crates/ crates/
RUN cargo run --locked -p pf-build -- --release \
    && test -s dist/index.html \
    && cargo build --release --locked -p pf-server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /work/target/release/pf-server /usr/local/bin/pf-server
COPY --from=builder /work/dist/ /srv/web/
ENV PF_WEB_DIR=/srv/web PF_SERVER_BIND=0.0.0.0:8000
USER 10001:10001
EXPOSE 8000
STOPSIGNAL SIGINT
HEALTHCHECK --interval=10s --timeout=5s --start-period=30s --retries=6 \
    CMD ["curl", "-fsS", "--max-time", "3", "http://127.0.0.1:8000/api/health/ready"]
ENTRYPOINT ["/usr/local/bin/pf-server"]
