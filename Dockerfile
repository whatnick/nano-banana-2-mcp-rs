# Multi-stage build for nano-banana-2-mcp-rs
# Produces a minimal container suitable for Kong AI Gateway and similar setups

# --- Build Stage ---
FROM rust:1.100-bookworm AS builder

WORKDIR /app

# Cache dependencies by building a dummy project first
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && \
    cargo build --locked --release && \
    rm -rf src

# Build the actual project
COPY src ./src
RUN touch src/main.rs && cargo build --locked --release

# --- Runtime Stage ---
FROM debian:bookworm-slim AS runtime

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates && \
    rm -rf /var/lib/apt/lists/* && \
    useradd -r -s /bin/false mcp

WORKDIR /app

COPY --from=builder /app/target/release/nano-banana-2-mcp-rs /usr/local/bin/nano-banana-2-mcp-rs

# Create output directory for generated images
RUN mkdir -p /app/generated_imgs && chown mcp:mcp /app/generated_imgs

USER mcp

ENV NANO_BANANA_OUTPUT_DIR=/app/generated_imgs
ENV RUST_LOG=info

ENV NANO_BANANA_TRANSPORT=streamable-http
ENV NANO_BANANA_BIND_ADDRESS=0.0.0.0:3000
ENV NANO_BANANA_ALLOWED_HOSTS=localhost,127.0.0.1,::1

EXPOSE 3000

ENTRYPOINT ["nano-banana-2-mcp-rs"]
