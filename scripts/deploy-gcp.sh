#!/usr/bin/env bash
# Fast (~20s) Google Cloud Run deployer for vixel.
# Note: Cloud Run does not allow deploying `ghcr.io/*` images directly without Artifact Registry,
# and compiling Rust from scratch in Cloud Build's small default VM is slow.
# This script packages the prebuilt static Linux release binary into Artifact Registry via Cloud Build in seconds!
#
# Usage:
#   ./scripts/deploy-gcp.sh <GCP_PROJECT_ID> [REGION] [SERVICE_NAME]
# Example:
#   ./scripts/deploy-gcp.sh my-gcp-project asia-southeast1 vixel

set -euo pipefail

PROJECT_ID="${1:-}"
REGION="${2:-asia-southeast1}"
SERVICE="${3:-vixel}"
REPO_NAME="vixel-docker"

if [ -z "$PROJECT_ID" ]; then
    echo "Usage: $0 <GCP_PROJECT_ID> [REGION=asia-southeast1] [SERVICE_NAME=vixel]" >&2
    exit 1
fi

echo "==> [1/4] Enabling required Cloud Run, Artifact Registry & Cloud Build APIs on project '$PROJECT_ID'..."
gcloud services enable \
    run.googleapis.com \
    artifactregistry.googleapis.com \
    cloudbuild.googleapis.com \
    --project "$PROJECT_ID"

echo "==> [2/4] Ensuring Artifact Registry repository '$REPO_NAME' exists in '$REGION'..."
if ! gcloud artifacts repositories describe "$REPO_NAME" --location="$REGION" --project="$PROJECT_ID" >/dev/null 2>&1; then
    gcloud artifacts repositories create "$REPO_NAME" \
        --repository-format=docker \
        --location="$REGION" \
        --description="vixel container images" \
        --project="$PROJECT_ID"
fi

IMAGE_URI="${REGION}-docker.pkg.dev/${PROJECT_ID}/${REPO_NAME}/${SERVICE}:latest"

TMP_CTX="$(mktemp -d)"
trap 'rm -rf "$TMP_CTX"' EXIT

cat > "$TMP_CTX/Dockerfile" <<'EOF'
FROM alpine:3.21 AS fetcher
RUN apk add --no-cache curl tar && \
    curl -fsSL "https://github.com/TonPC64/vixel/releases/latest/download/vixel-linux-x86_64-musl.tar.gz" | tar -xz && \
    chmod +x vixel-linux-x86_64-musl/vixel

FROM alpine:3.21
RUN apk add --no-cache ca-certificates tzdata && \
    addgroup -g 65532 -S nonroot && \
    adduser -u 65532 -S -G nonroot -H -D nonroot
COPY --from=fetcher /vixel-linux-x86_64-musl/vixel /usr/local/bin/vixel
ENV VIXEL_HOST=0.0.0.0 VIXEL_LOG_FORMAT=json MIMALLOC_PURGE_DELAY=0
USER nonroot:nonroot
ENTRYPOINT ["/usr/local/bin/vixel"]
CMD ["serve"]
EOF

echo "==> [3/4] Building lightweight image in Cloud Build (~15s using prebuilt release binary) -> $IMAGE_URI..."
gcloud builds submit "$TMP_CTX" --tag "$IMAGE_URI" --project "$PROJECT_ID"

echo "==> [4/4] Deploying '$SERVICE' to Google Cloud Run ($REGION, Gen2, 512Mi)..."
gcloud run deploy "$SERVICE" \
    --image "$IMAGE_URI" \
    --project "$PROJECT_ID" \
    --region "$REGION" \
    --platform managed \
    --execution-environment gen2 \
    --memory 512Mi \
    --cpu 1 \
    --port 8080 \
    --set-env-vars "VIXEL_LOG_FORMAT=json,VIXEL_AUTO_WEBP=true,VIXEL_ALLOW_UNSIGNED=true" \
    --allow-unauthenticated

echo "==> Deployed successfully!"
