ARG DEBIAN_VERSION=bookworm

FROM rust:slim-${DEBIAN_VERSION} AS builder

# Default to fast low-RAM codegen for Cloud Build / Cloud Shell source deploys;
# CI release workflows override with CARGO_LTO=thin CARGO_CGU=1.
ARG CARGO_LTO=off
ARG CARGO_CGU=16

WORKDIR /app

# Install nasm on x86_64 for rav1e runtime-dispatched assembly (`uname -m` works in both BuildKit and Cloud Build)
RUN if [ "$(uname -m)" = "x86_64" ]; then \
        apt-get update && apt-get install -y --no-install-recommends nasm && rm -rf /var/lib/apt/lists/*; \
    fi

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY benches ./benches

# Build release binary and strip build artifacts in the same layer so Cloud Shell / Cloud Build disks never fill up
RUN CARGO_PROFILE_RELEASE_LTO="${CARGO_LTO}" \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_CGU}" \
    cargo build --release --locked --bin vixel-server && \
    cp target/release/vixel-server /usr/local/bin/vixel-server && \
    rm -rf target /usr/local/cargo/registry /usr/local/cargo/git

# Non-root Distroless runtime (~15.9 MB total image)
FROM gcr.io/distroless/cc-debian12:nonroot

COPY --from=builder /usr/local/bin/vixel-server /usr/local/bin/vixel-server

# Note: Do NOT set VIXEL_PORT here so Google Cloud Run / PaaS `PORT` env var is respected automatically
ENV VIXEL_HOST=0.0.0.0 \
    VIXEL_LOG_FORMAT=json \
    MIMALLOC_PURGE_DELAY=0

EXPOSE 8080
USER nonroot:nonroot

ENTRYPOINT ["/usr/local/bin/vixel-server"]
CMD ["serve"]
