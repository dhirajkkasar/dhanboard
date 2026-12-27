# syntax=docker/dockerfile:1
# Dhanboard in one container: the web app is built into the server, which serves it and the API
# on one port. The database lives in the /data volume, never in the image.
#
#   docker build -t dhanboard .
#   docker run -d -p 127.0.0.1:8080:8080 -v dhanboard-data:/data --env-file ~/.config/dhanboard/docker.env dhanboard
# README.md ("Docker") says how to make that file with a token of your own.
#
# Behind a proxy that reads TLS, give its certificate authority for the build only:
#   docker build --secret id=proxy-ca,src=/path/to/ca.crt \
#     --build-arg HTTPS_PROXY --build-arg HTTP_PROXY -t dhanboard .

# ── The web app ──────────────────────────────────────────────────────────────
FROM node:22-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=secret,id=proxy-ca,required=false \
    if [ -f /run/secrets/proxy-ca ]; then export NODE_EXTRA_CA_CERTS=/run/secrets/proxy-ca; fi; \
    npm ci --no-audit --no-fund --ignore-scripts
COPY web/ ./
RUN npm run build

# ── The two programs ─────────────────────────────────────────────────────────
# The same Rust as rust-toolchain.toml.
FROM rust:1.100.1-slim-bookworm AS rust
WORKDIR /src
COPY . .
COPY --from=web /src/web/dist web/dist
RUN --mount=type=secret,id=proxy-ca,required=false \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    if [ -f /run/secrets/proxy-ca ]; then export CARGO_HTTP_CAINFO=/run/secrets/proxy-ca; fi; \
    cargo build --release --locked -p dhanboard-server -p dhan \
    && mkdir -p /out /data \
    && cp target/release/dhanboard-server target/release/dhan /out/

# ── What runs: the programs and nothing else, as a user without rights ─────────
# No shell, no package manager. TLS roots are built into the programs.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=rust /out/dhanboard-server /out/dhan /usr/local/bin/
# A new named volume takes this folder's owner, so the server can write its database there.
COPY --from=rust --chown=nonroot:nonroot /data /data
# Reachable from outside the container, so the server asks for API_TOKEN and refuses to start
# without one. The macOS Keychain is not here: the statements inbox and the Google Drive backup
# say so, and everything else works.
ENV HOST=0.0.0.0 \
    PORT=8080 \
    DHANBOARD_DB=/data/dhanboard.db \
    DHANBOARD_API=http://127.0.0.1:8080 \
    RUST_LOG=info
WORKDIR /data
VOLUME ["/data"]
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/usr/local/bin/dhanboard-server"]
