ARG DEBIAN_VERSION=bookworm

FROM rust:slim-${DEBIAN_VERSION} AS builder

WORKDIR /app

# Install nasm on x86_64 for rav1e runtime-dispatched assembly (`uname -m` works in both BuildKit and Cloud Build/Cloud Shell)
RUN if [ "$(uname -m)" = "x86_64" ]; then \
        apt-get update && apt-get install -y --no-install-recommends nasm && rm -rf /var/lib/apt/lists/*; \
    fi

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY benches ./benches

# Build release binary and strip build artifacts in the same layer so Cloud Shell / Cloud Build 5GB disks never fill up
RUN cargo build --release --locked --bin vixel && \
    cp target/release/vixel /usr/local/bin/vixel && \
    rm -rf target /usr/local/cargo/registry /usr/local/cargo/git

# Non-root Distroless runtime (~15.9 MB total image)
FROM gcr.io/distroless/cc-debian12:nonroot

COPY --from=builder /usr/local/bin/vixel /usr/local/bin/vixel

ENV VIXEL_HOST=0.0.0.0 \
    VIXEL_PORT=8080 \
    VIXEL_LOG_FORMAT=json \
    MIMALLOC_PURGE_DELAY=0

EXPOSE 8080
USER nonroot:nonroot

ENTRYPOINT ["/usr/local/bin/vixel"]
CMD ["serve"]
