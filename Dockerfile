FROM rust:1.98.0-bookworm@sha256:e70e2eec3d495fd5c8e0be74adda86507dfac7f51a724fbf9813ff59b2b247c7 AS builder
WORKDIR /src
COPY . .
RUN cargo build --locked --release --bin iouring-mcp-redis

FROM debian:bookworm-slim@sha256:abd67ffcfa541b485a3dff59865ab629aa048a6c613e639d36e7456b0b229241 AS runtime
RUN useradd --system --uid 10001 --create-home sqring
COPY --from=builder /src/target/release/iouring-mcp-redis /usr/local/bin/sqring
COPY deploy/config.json /etc/sqring/config.json
COPY deploy/seccomp-io-uring-overlay.json /etc/sqring/seccomp-io-uring-overlay.json
COPY docs/security/seccomp.md /usr/share/doc/sqring/seccomp.md
RUN sha256sum /etc/sqring/seccomp-io-uring-overlay.json > /etc/sqring/seccomp-io-uring-overlay.sha256
USER 10001:10001
EXPOSE 3000
ENTRYPOINT ["/usr/local/bin/sqring", "--config", "/etc/sqring/config.json"]
