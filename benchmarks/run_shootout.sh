#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BENCH_DIR="$ROOT_DIR/benchmarks"
FIXTURES_DIR="$BENCH_DIR/fixtures"
RESULTS_DIR="$BENCH_DIR/results"
REPORT_FILE="$BENCH_DIR/RESULTS.md"
NET_NAME="vixel-bench-net"

VIXEL_IMAGE="${VIXEL_BENCH_IMAGE:-ghcr.io/tonpc64/vixel:latest}"
CPUS="${BENCH_CPUS:-4}"

mkdir -p "$FIXTURES_DIR" "$RESULTS_DIR"

# Locate or build the async HTTP load generator.
if [ -n "${VIXEL_BIN:-}" ] && [ -x "${VIXEL_BIN}" ]; then
    echo "==> [1/5] Using prebuilt vixel binary at $VIXEL_BIN"
elif command -v vixel-server >/dev/null 2>&1; then
    VIXEL_BIN="$(command -v vixel-server)"
    echo "==> [1/5] Using installed vixel-server at $VIXEL_BIN"
else
    echo "==> [1/5] Building release vixel-server binary..."
    cargo build --release --bin vixel-server --manifest-path "$ROOT_DIR/Cargo.toml"
    VIXEL_BIN="$ROOT_DIR/target/release/vixel-server"
fi

echo "==> [2/5] Fetching real-world photographic test images from picsum.photos..."
if [ ! -s "$FIXTURES_DIR/photo_12mp.jpg" ]; then
    curl -fsSL "https://picsum.photos/id/1015/4000/3000.jpg" -o "$FIXTURES_DIR/photo_12mp.jpg"
fi
if [ ! -s "$FIXTURES_DIR/photo_1080p.jpg" ]; then
    curl -fsSL "https://picsum.photos/id/1025/1920/1080.jpg" -o "$FIXTURES_DIR/photo_1080p.jpg"
fi
ls -lh "$FIXTURES_DIR/photo_12mp.jpg" "$FIXTURES_DIR/photo_1080p.jpg"

echo "==> [3/5] Preparing isolated Docker network & local static origin..."
docker network inspect "$NET_NAME" >/dev/null 2>&1 || docker network create "$NET_NAME" >/dev/null
docker rm -f bench-origin bench-vixel bench-imaginary bench-imageproxy bench-imgproxy bench-truss >/dev/null 2>&1 || true

if ! docker image inspect "$VIXEL_IMAGE" >/dev/null 2>&1; then
    echo "    Building $VIXEL_IMAGE locally..."
    docker build -t "$VIXEL_IMAGE" "$ROOT_DIR"
fi

docker run -d --name bench-origin --network "$NET_NAME" \
    -v "$FIXTURES_DIR:/usr/share/nginx/html:ro" \
    nginx:alpine >/dev/null

parse_mem_mib() {
    python3 -c '
import re, sys
s = sys.argv[1].split("/")[0].strip()
m = re.match(r"([0-9.]+)\s*([KMGTP]?i?B)", s, re.I)
if not m:
    print("0.0"); sys.exit(0)
val, unit = float(m.group(1)), m.group(2).lower()
mult = {"b": 1/(1024*1024), "kb": 1/1024, "kib": 1/1024, "mb": 1.0, "mib": 1.0, "gb": 1024.0, "gib": 1024.0}.get(unit, 1.0)
print(f"{val * mult:.1f}")
' "$1"
}

read_kernel_cgroup_peak_mib() {
    local cid="$1"
    for p in "/sys/fs/cgroup/system.slice/docker-${cid}.scope/memory.peak" "/sys/fs/cgroup/docker/${cid}/memory.peak"; do
        if [ -r "$p" ]; then
            local bytes
            bytes=$(cat "$p" 2>/dev/null || echo "0")
            if [ "$bytes" -gt 0 ] 2>/dev/null; then
                python3 -c "print(f'{int(\"$bytes\") / (1024*1024):.1f}')"
                return 0
            fi
        fi
    done
    echo "0.0"
}

image_size_mb() {
    local img="$1"
    local bytes
    bytes=$(docker image inspect "$img" --format '{{.Size}}' 2>/dev/null || echo "0")
    python3 -c "print(f'{int(\"$bytes\") / (1024*1024):.1f}')"
}

run_target_bench() {
    local name="$1"
    local engine_desc="$2"
    local container="$3"
    local image="$4"
    local scenario="$5"
    local url="$6"
    local concurrency="$7"
    local duration="$8"

    sleep 1
    local full_id
    full_id=$(docker inspect -f '{{.Id}}' "$container")
    local idle_raw
    idle_raw=$(docker stats --no-stream --format "{{.MemUsage}}" "$container" 2>/dev/null || echo "0MiB / 0MiB")
    local idle_mb
    idle_mb=$(parse_mem_mib "$idle_raw")

    local peak_file="$RESULTS_DIR/${container}_${scenario}_rss.txt"
    : > "$peak_file"
    (
        while docker inspect -f '{{.State.Running}}' "$container" 2>/dev/null | grep -q true; do
            docker stats --no-stream --format "{{.MemUsage}}" "$container" 2>/dev/null >> "$peak_file" || true
            sleep 0.1
        done
    ) &
    local sampler_pid=$!

    local json_out
    json_out=$("$VIXEL_BIN" bench --url "$url" --concurrency "$concurrency" -d "$duration" --json)

    kill "$sampler_pid" >/dev/null 2>&1 || true
    wait "$sampler_pid" 2>/dev/null || true

    sleep 1
    local oom_killed
    oom_killed=$(docker inspect -f '{{.State.OOMKilled}}' "$container" 2>/dev/null || echo "false")
    local settled_raw
    settled_raw=$(docker stats --no-stream --format "{{.MemUsage}}" "$container" 2>/dev/null || echo "0MiB / 0MiB")
    local settled_mb
    settled_mb=$(parse_mem_mib "$settled_raw")
    local kernel_peak_mb
    kernel_peak_mb=$(read_kernel_cgroup_peak_mib "$full_id")

    local peak_mb
    peak_mb=$(python3 - "$peak_file" "$idle_mb" "$settled_mb" "$kernel_peak_mb" <<'PY'
import re, sys
peak = max(float(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4]))
with open(sys.argv[1]) as f:
    for line in f:
        s = line.split("/")[0].strip()
        m = re.match(r"([0-9.]+)\s*([KMGTP]?i?B)", s, re.I)
        if m:
            val, unit = float(m.group(1)), m.group(2).lower()
            mult = {"b": 1/(1024*1024), "kb": 1/1024, "kib": 1/1024, "mb": 1.0, "mib": 1.0, "gb": 1024.0, "gib": 1024.0}.get(unit, 1.0)
            peak = max(peak, val * mult)
print(f"{peak:.1f}")
PY
)
    local img_mb
    img_mb=$(image_size_mb "$image")

    python3 - "$name" "$engine_desc" "$scenario" "$json_out" "$idle_mb" "$peak_mb" "$settled_mb" "$img_mb" "$oom_killed" >> "$RESULTS_DIR/rows_${scenario}.md" <<'PY'
import json, sys
name, eng, scen, raw, idle, peak, settled, img_mb, oom = sys.argv[1:10]
d = json.loads(raw)
err_label = f"{d['errors']} (OOMKilled)" if oom == "true" else str(d['errors'])
print(f"| **{name}** | {eng} | {d['requests_per_sec']:.1f} | {d['p50_ms']:.2f} | {d['p95_ms']:.2f} | {d['p99_ms']:.2f} | {idle} MB | **{peak} MB** | {settled} MB | {err_label} | {img_mb} MB |")
PY
    local summary
    summary=$(echo "$json_out" | python3 -c 'import json,sys; d=json.load(sys.stdin); print("{:.1f} req/s, p50={:.2f}ms, p99={:.2f}ms, ok={}, errs={}".format(d["requests_per_sec"], d["p50_ms"], d["p99_ms"], d["success_2xx"], d["errors"]))')
    echo "    [$scenario] $name -> $summary, peak=${peak_mb}MB, settled=${settled_mb}MB (oom=$oom_killed), img=${img_mb}MB"
}

rm -f "$RESULTS_DIR"/rows_*.md

echo "==> [4/5] Running Fair Apples-to-Apples Container Benchmarks (--cpus=$CPUS --memory=512m)..."

# ---------------------------------------------------------------------------
# 1. vixel (100% Pure Rust)
# ---------------------------------------------------------------------------
docker run -d --name bench-vixel --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -e VIXEL_ALLOW_UNSIGNED=true -e VIXEL_ALLOW_PRIVATE_IPS=true -e VIXEL_AUTO_WEBP=false \
    -p 18081:8080 "$VIXEL_IMAGE" >/dev/null
sleep 1
run_target_bench "vixel" "Pure Rust (IDCT + SIMD)" "bench-vixel" "$VIXEL_IMAGE" "w1_12mp_jpeg" \
    "http://127.0.0.1:18081/crop?width=300&height=200&quality=82&nocache=true&url=http://bench-origin/photo_12mp.jpg" 8 8
docker rm -f bench-vixel >/dev/null

docker run -d --name bench-vixel --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -e VIXEL_ALLOW_UNSIGNED=true -e VIXEL_ALLOW_PRIVATE_IPS=true -e VIXEL_AUTO_WEBP=false \
    -p 18081:8080 "$VIXEL_IMAGE" >/dev/null
sleep 1
run_target_bench "vixel" "Pure Rust (IDCT + SIMD)" "bench-vixel" "$VIXEL_IMAGE" "w2_1080p_jpeg" \
    "http://127.0.0.1:18081/crop?width=600&height=400&quality=82&nocache=true&url=http://bench-origin/photo_1080p.jpg" 8 8
run_target_bench "vixel" "Pure Rust (L1 RAM Cache)" "bench-vixel" "$VIXEL_IMAGE" "w3_warm_cache" \
    "http://127.0.0.1:18081/px/unsafe/300x200,q82/http://bench-origin/photo_12mp.jpg" 64 6
docker rm -f bench-vixel >/dev/null

docker run -d --name bench-vixel --network "$NET_NAME" --cpus="$CPUS" --memory="128m" --memory-swap="128m" \
    -e VIXEL_ALLOW_UNSIGNED=true -e VIXEL_ALLOW_PRIVATE_IPS=true -e VIXEL_AUTO_WEBP=false \
    -p 18081:8080 "$VIXEL_IMAGE" >/dev/null
sleep 1
run_target_bench "vixel" "Pure Rust (IDCT + SIMD)" "bench-vixel" "$VIXEL_IMAGE" "w4_128mb_burst" \
    "http://127.0.0.1:18081/crop?width=300&height=200&quality=82&nocache=true&url=http://bench-origin/photo_12mp.jpg" 16 6
docker rm -f bench-vixel >/dev/null 2>&1 || true

# ---------------------------------------------------------------------------
# 2. darthsim/imgproxy (Go + C libvips)
# ---------------------------------------------------------------------------
docker pull darthsim/imgproxy:latest >/dev/null
docker run -d --name bench-imgproxy --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -e IMGPROXY_CONCURRENCY="$CPUS" -e IMGPROXY_AUTO_WEBP=false \
    -p 18084:8080 darthsim/imgproxy:latest >/dev/null
sleep 2
run_target_bench "imgproxy" "Go + C libvips" "bench-imgproxy" "darthsim/imgproxy:latest" "w1_12mp_jpeg" \
    "http://127.0.0.1:18084/insecure/rs:fill:300:200/q:82/plain/http://bench-origin/photo_12mp.jpg@jpg" 8 8
docker rm -f bench-imgproxy >/dev/null

docker run -d --name bench-imgproxy --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -e IMGPROXY_CONCURRENCY="$CPUS" -e IMGPROXY_AUTO_WEBP=false \
    -p 18084:8080 darthsim/imgproxy:latest >/dev/null
sleep 2
run_target_bench "imgproxy" "Go + C libvips" "bench-imgproxy" "darthsim/imgproxy:latest" "w2_1080p_jpeg" \
    "http://127.0.0.1:18084/insecure/rs:fill:600:400/q:82/plain/http://bench-origin/photo_1080p.jpg@jpg" 8 8
docker rm -f bench-imgproxy >/dev/null

docker run -d --name bench-imgproxy --network "$NET_NAME" --cpus="$CPUS" --memory="128m" --memory-swap="128m" \
    -e IMGPROXY_CONCURRENCY="$CPUS" -e IMGPROXY_AUTO_WEBP=false \
    -p 18084:8080 darthsim/imgproxy:latest >/dev/null
sleep 2
run_target_bench "imgproxy" "Go + C libvips" "bench-imgproxy" "darthsim/imgproxy:latest" "w4_128mb_burst" \
    "http://127.0.0.1:18084/insecure/rs:fill:300:200/q:82/plain/http://bench-origin/photo_12mp.jpg@jpg" 16 6
docker rm -f bench-imgproxy >/dev/null 2>&1 || true

# ---------------------------------------------------------------------------
# 3. h2non/imaginary (Go + C libvips — without -concurrency throttle so it doesn't return HTTP 429)
# ---------------------------------------------------------------------------
docker pull h2non/imaginary:latest >/dev/null
docker run -d --name bench-imaginary --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -p 18082:9000 h2non/imaginary:latest -enable-url-source >/dev/null
sleep 2
run_target_bench "imaginary" "Go + C libvips" "bench-imaginary" "h2non/imaginary:latest" "w1_12mp_jpeg" \
    "http://127.0.0.1:18082/crop?width=300&height=200&quality=82&url=http://bench-origin/photo_12mp.jpg" 8 8
docker rm -f bench-imaginary >/dev/null

docker run -d --name bench-imaginary --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -p 18082:9000 h2non/imaginary:latest -enable-url-source >/dev/null
sleep 2
run_target_bench "imaginary" "Go + C libvips" "bench-imaginary" "h2non/imaginary:latest" "w2_1080p_jpeg" \
    "http://127.0.0.1:18082/crop?width=600&height=400&quality=82&url=http://bench-origin/photo_1080p.jpg" 8 8
docker rm -f bench-imaginary >/dev/null

docker run -d --name bench-imaginary --network "$NET_NAME" --cpus="$CPUS" --memory="128m" --memory-swap="128m" \
    -p 18082:9000 h2non/imaginary:latest -enable-url-source >/dev/null
sleep 2
run_target_bench "imaginary" "Go + C libvips" "bench-imaginary" "h2non/imaginary:latest" "w4_128mb_burst" \
    "http://127.0.0.1:18082/crop?width=300&height=200&quality=82&url=http://bench-origin/photo_12mp.jpg" 16 6
docker rm -f bench-imaginary >/dev/null 2>&1 || true

# ---------------------------------------------------------------------------
# 4. nao1215/truss (100% Pure Rust — rate limit disabled & concurrent slots raised so 0 HTTP 503s)
# ---------------------------------------------------------------------------
docker pull ghcr.io/nao1215/truss:latest >/dev/null
TRUSS_URL_W1=$(docker run --rm --entrypoint /truss ghcr.io/nao1215/truss:latest sign \
    --base-url "http://127.0.0.1:18085" --url "http://bench-origin/photo_12mp.jpg" \
    --key-id bench --secret secret123 --expires 2500000000 --width 300 --height 200 --fit cover --format jpeg --quality 82)
TRUSS_URL_W2=$(docker run --rm --entrypoint /truss ghcr.io/nao1215/truss:latest sign \
    --base-url "http://127.0.0.1:18085" --url "http://bench-origin/photo_1080p.jpg" \
    --key-id bench --secret secret123 --expires 2500000000 --width 600 --height 400 --fit cover --format jpeg --quality 82)

docker run -d --name bench-truss --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -e TRUSS_DISABLE_ACCEPT_NEGOTIATION=true -e TRUSS_RATE_LIMIT_RPS=0 -e TRUSS_RATE_LIMIT_BURST=10000 -e TRUSS_MAX_CONCURRENT_TRANSFORMS=64 \
    -p 18085:8080 ghcr.io/nao1215/truss:latest \
    --bind 0.0.0.0:8080 --allow-insecure-url-sources \
    --signed-url-key-id bench --signed-url-secret secret123 \
    --public-base-url "http://127.0.0.1:18085" >/dev/null
sleep 2
run_target_bench "truss" "Pure Rust (image crate)" "bench-truss" "ghcr.io/nao1215/truss:latest" "w1_12mp_jpeg" \
    "$TRUSS_URL_W1" 8 8
docker rm -f bench-truss >/dev/null

docker run -d --name bench-truss --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -e TRUSS_DISABLE_ACCEPT_NEGOTIATION=true -e TRUSS_RATE_LIMIT_RPS=0 -e TRUSS_RATE_LIMIT_BURST=10000 -e TRUSS_MAX_CONCURRENT_TRANSFORMS=64 \
    -p 18085:8080 ghcr.io/nao1215/truss:latest \
    --bind 0.0.0.0:8080 --allow-insecure-url-sources \
    --signed-url-key-id bench --signed-url-secret secret123 \
    --public-base-url "http://127.0.0.1:18085" >/dev/null
sleep 2
run_target_bench "truss" "Pure Rust (image crate)" "bench-truss" "ghcr.io/nao1215/truss:latest" "w2_1080p_jpeg" \
    "$TRUSS_URL_W2" 8 8
docker rm -f bench-truss >/dev/null

docker run -d --name bench-truss --network "$NET_NAME" --cpus="$CPUS" --memory="128m" --memory-swap="128m" \
    -e TRUSS_DISABLE_ACCEPT_NEGOTIATION=true -e TRUSS_RATE_LIMIT_RPS=0 -e TRUSS_RATE_LIMIT_BURST=10000 -e TRUSS_MAX_CONCURRENT_TRANSFORMS=64 \
    -p 18085:8080 ghcr.io/nao1215/truss:latest \
    --bind 0.0.0.0:8080 --allow-insecure-url-sources \
    --signed-url-key-id bench --signed-url-secret secret123 \
    --public-base-url "http://127.0.0.1:18085" >/dev/null
sleep 2
run_target_bench "truss" "Pure Rust (image crate)" "bench-truss" "ghcr.io/nao1215/truss:latest" "w4_128mb_burst" \
    "$TRUSS_URL_W1" 16 6
docker rm -f bench-truss >/dev/null 2>&1 || true

# ---------------------------------------------------------------------------
# 5. willnorris/imageproxy (100% Pure Go)
# ---------------------------------------------------------------------------
docker pull ghcr.io/willnorris/imageproxy:latest >/dev/null
docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 >/dev/null
sleep 2
run_target_bench "imageproxy" "Pure Go (imaging)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w1_12mp_jpeg" \
    "http://127.0.0.1:18083/300x200,q82/http://bench-origin/photo_12mp.jpg" 8 8
docker rm -f bench-imageproxy >/dev/null 2>&1 || true

docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 >/dev/null
sleep 2
run_target_bench "imageproxy" "Pure Go (imaging)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w2_1080p_jpeg" \
    "http://127.0.0.1:18083/600x400,q82/http://bench-origin/photo_1080p.jpg" 8 8
docker rm -f bench-imageproxy >/dev/null 2>&1 || true

docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="$CPUS" --memory="512m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 -cache memory:128:1h >/dev/null
sleep 2
run_target_bench "imageproxy" "Pure Go (RAM Cache)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w3_warm_cache" \
    "http://127.0.0.1:18083/300x200,q82/http://bench-origin/photo_12mp.jpg" 64 6
docker rm -f bench-imageproxy >/dev/null 2>&1 || true

docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="$CPUS" --memory="128m" --memory-swap="128m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 >/dev/null
sleep 2
run_target_bench "imageproxy" "Pure Go (imaging)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w4_128mb_burst" \
    "http://127.0.0.1:18083/300x200,q82/http://bench-origin/photo_12mp.jpg" 16 6
docker rm -f bench-imageproxy >/dev/null 2>&1 || true

docker rm -f bench-origin >/dev/null 2>&1 || true

echo "==> [5/5] Writing benchmark report to $REPORT_FILE..."
cat > "$REPORT_FILE" <<EOF
# Benchmark Results: \`vixel\` vs Rust & Go Image Servers

Measured on dedicated Linux \`x86_64\` (4 vCPUs, cgroup v2) using real camera photographs from \`picsum.photos\` served over a local zero-latency \`nginx:alpine\` origin container so network jitter does not affect results. Every server was configured to avoid artificial rate-limit (\`429\`/\`503\`) rejections at the tested concurrency.

### Workload 1: Cold 12 MP Camera Photo (\`4000x3000\` JPEG → \`300x200\` JPEG \`q=82\`, \`c=8\`, \`--cpus=4 --memory=512m\`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w1_12mp_jpeg.md" 2>/dev/null || true)

### Workload 2: Cold 1080p Camera Photo (\`1920x1080\` JPEG → \`600x400\` JPEG \`q=82\`, \`c=8\`, \`--cpus=4 --memory=512m\`, uncached)

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w2_1080p_jpeg.md" 2>/dev/null || true)

### Workload 3: Warm In-Memory Cache (\`c=64\`, \`--cpus=4 --memory=512m\`)
*(Note: \`imgproxy\` and \`imaginary\` are stateless transform servers by design and rely on an external CDN for response caching).*

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w3_warm_cache.md" 2>/dev/null || true)

### Workload 4: Tight 128 MiB Container Burst (\`--cpus=4 --memory=128m --memory-swap=128m\`, \`c=16\` × 12 MP JPEG)
*(Tests out-of-the-box cgroup v2 memory behavior under burst concurrency).*

| Server | Engine | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak cgroup RAM | Post-Load RSS | Errors | Image Size |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w4_128mb_burst.md" 2>/dev/null || true)
EOF

cat "$REPORT_FILE"
