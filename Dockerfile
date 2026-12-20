# rubook 映像：Rust 編譯的 rubook + Python/Node kernel（Lean 需另裝，不含）
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked && cp target/release/rubook /rubook

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends python3 nodejs rustc \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /rubook /usr/local/bin/rubook
COPY examples /srv/examples
WORKDIR /srv
EXPOSE 8766
ENTRYPOINT ["rubook", "--host", "0.0.0.0", "--port", "8766", "--file", "/srv/examples"]
