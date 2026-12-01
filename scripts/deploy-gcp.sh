#!/usr/bin/env bash
# Fast (~15s) Google Cloud Run deployer for vixel.
# Mirrors the public linux/amd64 release image into GCP Artifact Registry via Cloud Build
# and deploys to Cloud Run (gracefully handling enterprise Domain Restricted Sharing org policies).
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

SRC_IMAGE="ghcr.io/tonpc64/vixel:latest"

if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    # Preferred: mirror with local Docker (e.g. Cloud Shell). Needs only Artifact Registry write access,
    # not Cloud Build / serviceusage.services.use.
    echo "==> [3/4] Mirroring $SRC_IMAGE (linux/amd64) -> $IMAGE_URI using local Docker..."
    gcloud auth configure-docker "${REGION}-docker.pkg.dev" --quiet
    docker pull --platform=linux/amd64 "$SRC_IMAGE"
    docker tag "$SRC_IMAGE" "$IMAGE_URI"
    docker push "$IMAGE_URI"
else
    # Fallback: Cloud Build (requires roles/cloudbuild.builds.editor + roles/serviceusage.serviceUsageConsumer)
    TMP_CTX="$(mktemp -d)"
    trap 'rm -rf "$TMP_CTX"' EXIT
    printf 'FROM %s\n' "$SRC_IMAGE" > "$TMP_CTX/Dockerfile"
    cat > "$TMP_CTX/cloudbuild.yaml" <<EOF
steps:
  - name: gcr.io/cloud-builders/docker
    args: ["build", "-t", "${IMAGE_URI}", "."]
images:
  - "${IMAGE_URI}"
EOF
    echo "==> [3/4] Local Docker not found; importing via Cloud Build -> $IMAGE_URI..."
    gcloud builds submit "$TMP_CTX" --config "$TMP_CTX/cloudbuild.yaml" --project "$PROJECT_ID"
fi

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
    --no-allow-unauthenticated \
    --quiet

echo "==> Enabling public unauthenticated access (if permitted by GCP Organization Policy)..."
if gcloud run services add-iam-policy-binding "$SERVICE" \
    --project "$PROJECT_ID" \
    --region "$REGION" \
    --member="allUsers" \
    --role="roles/run.invoker" \
    --quiet >/dev/null 2>&1; then
    echo "==> Public access enabled (allUsers -> roles/run.invoker)."
else
    echo "==> Note: Your GCP Organization restricts 'allUsers' (Domain Restricted Sharing)."
    echo "    Service is live! Test it via authenticated proxy:"
    echo "    gcloud run services proxy $SERVICE --project $PROJECT_ID --region $REGION --port 8080"
fi

SERVICE_URL="$(gcloud run services describe "$SERVICE" --project "$PROJECT_ID" --region "$REGION" --format='value(status.url)')"
echo "==> Deployed successfully: ${SERVICE_URL}"
