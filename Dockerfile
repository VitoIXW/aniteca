# syntax=docker/dockerfile:1
FROM rust:1-bookworm AS compilacion
WORKDIR /src

# Dependencias primero para aprovechar la caché de capas.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
    && cargo build --release \
    && rm -rf src

COPY src ./src
COPY migrations ./migrations
COPY templates ./templates
COPY static ./static
RUN touch src/main.rs src/lib.rs && cargo build --release

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends bash wget curl jq python3 ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --home-dir /nonexistent aniteca \
    && mkdir /data && chown 10001:10001 /data

COPY --from=compilacion /src/target/release/aniteca /usr/local/bin/aniteca
COPY --chmod=755 vendor/ani-es/ani-es /opt/ani-es/ani-es

USER 10001
ENV ANITECA_DB=/data/aniteca.db \
    ANITECA_ANIES=/opt/ani-es/ani-es \
    HOME=/tmp
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fs "http://127.0.0.1:${ANITECA_PUERTO:-8080}/salud" || exit 1
CMD ["aniteca"]
