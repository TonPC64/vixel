# syntax=docker/dockerfile:1
ARG DEBIAN_VERSION=bookworm

FROM rust:slim-${DEBIAN_VERSION} AS builder

ARG TARGETARCH
WORKDIR /app

# Install nasm for rav1e x86_64 AVX2/AVX-512 assembly routines (zero impact on final distroless image)
RUN if [ "$TARGETARCH" = "amd64" ]; then \
        apt-get update && apt-get install -y --no-install-recommends nasm && rm -rf /var/lib/apt/lists/*; \
    fi

# Cache crate dependencies separately from application source
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src benches && \
    echo "fn main() {}" > src/main.rs && \
    echo "" > src/lib.rs && \
    echo "fn main() {}" > benches/engine_bench.rs && \
    if [ "$TARGETARCH" = "amd64" ]; then \
        export RUSTFLAGS="-C target-cpu=x86-64-v3"; \
    fi && \
    cargo build --release --bin vixel && \
    rm -rf src benches

# Build actual vixel binary with SIMD target optimizations
COPY src ./src
COPY benches ./benches
RUN touch src/main.rs src/lib.rs && \
    if [ "$TARGETARCH" = "amd64" ]; then \
        export RUSTFLAGS="-C target-cpu=x86-64-v3"; \
    fi && \
    cargo build --release --bin vixel

# Ultra-minimal non-root Distroless runtime (~20 MB total image, zero shell/C-codec CVEs)
FROM gcr.io/distroless/cc-debian12:nonroot

COPY --from=builder /app/target/release/vixel /usr/local/bin/vixel

ENV VIXEL_HOST=0.0.0.0 \
    VIXEL_PORT=8080 \
    VIXEL_LOG_FORMAT=json \
    MIMALLOC_PURGE_DELAY=0

EXPOSE 8080
USER nonroot:nonroot

ENTRYPOINT ["/usr/local/bin/vixel"]
CMD ["serve"]
