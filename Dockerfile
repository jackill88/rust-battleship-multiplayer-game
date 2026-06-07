# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates/shared/Cargo.toml crates/shared/Cargo.toml
COPY crates/server/Cargo.toml crates/server/Cargo.toml
COPY crates/client/Cargo.toml crates/client/Cargo.toml

# Workspace requires every member to exist; client is not built in this image.
RUN mkdir -p crates/client/src && echo "fn main() {}" > crates/client/src/main.rs

COPY crates/shared/src crates/shared/src
COPY crates/server/src crates/server/src

RUN cargo build --release -p battleship-server

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/battleship-server /usr/local/bin/battleship-server

ENV BATTLESHIP_PORT=8080
EXPOSE 8080

USER nobody
ENTRYPOINT ["/usr/local/bin/battleship-server"]
