FROM rust:1-trixie AS build
WORKDIR /work
COPY Cargo.toml Cargo.lock schema.sql tutor.txt ./
COPY src src
RUN cargo test --locked && cargo build --release --locked
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
COPY --from=build /work/target/release/decktalk /usr/local/bin/decktalk
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/decktalk"]
