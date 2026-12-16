#!/usr/bin/env bash
# Before turning MongoDB Compass Online on (docs/adr/0002-compass-online-rollout.md):
#   1. the licence-isolation check,
#   2. build the image WITH the Compass bundle on Cloud Build, tagged compass-<sha>, and nothing else: no tests, no
#      :latest tag and no deploy step (the real pipeline in cloudbuild.yaml deploys whatever it builds),
#   3. `terraform plan` with feature_compass=true, saved outside the repo by scripts/tf.sh. Read it; it applies nothing.
# Needs: gcloud (logged in, with Cloud Build and Artifact Registry access) and terraform. Run from anywhere.
set -euo pipefail
cd "$(dirname "$0")/.."

PROJECT=playground-515215
REGION=us-central1
IMAGE=us-central1-docker.pkg.dev/${PROJECT}/playground/api
TAG="compass-$(git rev-parse --short HEAD)"

echo "== 1/3 licence isolation =="
scripts/check-compass-isolation.sh

echo "== 2/3 Cloud Build: ${IMAGE}:${TAG} (BUILD_COMPASS=1, no deploy) =="
CFG="$(mktemp "${TMPDIR:-/tmp}/compass-build.XXXXXX.yaml")"
trap 'rm -f "$CFG"' EXIT
cat >"$CFG" <<'EOF'
steps:
  - name: gcr.io/cloud-builders/docker
    env: ['DOCKER_BUILDKIT=1']
    args: ['build', '-f', 'Dockerfile.api', '--build-arg', 'BUILD_COMPASS=1', '-t', '${_IMAGE}:${_TAG}', '.']
substitutions:
  _IMAGE: ''
  _TAG: ''
images: ['${_IMAGE}:${_TAG}']
timeout: 3600s
options:
  logging: CLOUD_LOGGING_ONLY
  machineType: E2_HIGHCPU_8
EOF
gcloud builds submit --project "$PROJECT" --region "$REGION" --config "$CFG" \
  --substitutions "_IMAGE=${IMAGE},_TAG=${TAG}" .

echo "== 3/3 terraform plan with feature_compass=true (nothing is applied) =="
scripts/tf.sh plan -var feature_compass=true

cat <<MSG

Built ${IMAGE}:${TAG}.
Read the plan above. Expected: one custom role (pg-compass), one database user, one secret and its version, and one new
env var on the Cloud Run service. Nothing else. If it shows more, stop and look.
MSG
