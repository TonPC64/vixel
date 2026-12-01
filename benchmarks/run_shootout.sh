#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BENCH_DIR="$ROOT_DIR/benchmarks"
FIXTURES_DIR="$BENCH_DIR/fixtures"
RESULTS_DIR="$BENCH_DIR/results"
REPORT_FILE="$BENCH_DIR/RESULTS.md"
NET_NAME="vixel-bench-net"

mkdir -p "$FIXTURES_DIR" "$RESULTS_DIR"

echo "==> [1/5] Building release vixel binary..."
cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"
VIXEL_BIN="$ROOT_DIR/target/release/vixel"

echo "==> [2/5] Generating deterministic test image corpus in $FIXTURES_DIR..."
python3 - "$FIXTURES_DIR" <<'PY'
import os, sys, struct

out_dir = sys.argv[1]

def write_bmp(path, w, h):
    row_stride = (w * 3 + 3) & ~3
    pixel_size = row_stride * h
    file_size = 54 + pixel_size
    with open(path, "wb") as f:
        f.write(b"BM" + struct.pack("<IHHI", file_size, 0, 0, 54))
        f.write(struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 24, 0, pixel_size, 2835, 2835, 0, 0))
        row = bytearray(row_stride)
        for y in range(h):
            y_mod = (y * 3) & 255
            for x in range(w):
                off = x * 3
                row[off] = (x + y_mod) & 255
                row[off + 1] = ((x * 2) ^ y_mod) & 255
                row[off + 2] = (180 - (y_mod >> 1)) & 255
            f.write(row)

if not os.path.exists(os.path.join(out_dir, "12mp.jpg")):
    write_bmp(os.path.join(out_dir, "raw_12mp.bmp"), 4000, 3000)
if not os.path.exists(os.path.join(out_dir, "1080p.png")):
    write_bmp(os.path.join(out_dir, "raw_1080p.bmp"), 1920, 1080)
PY

if [ -f "$FIXTURES_DIR/raw_12mp.bmp" ]; then
    "$VIXEL_BIN" process "$FIXTURES_DIR/raw_12mp.bmp" -o "$FIXTURES_DIR/12mp.jpg" -q 88 --format jpeg
    rm -f "$FIXTURES_DIR/raw_12mp.bmp"
fi
if [ -f "$FIXTURES_DIR/raw_1080p.bmp" ]; then
    "$VIXEL_BIN" process "$FIXTURES_DIR/raw_1080p.bmp" -o "$FIXTURES_DIR/1080p.png" --format png
    rm -f "$FIXTURES_DIR/raw_1080p.bmp"
fi

echo "==> [3/5] Preparing Docker network & building vixel Distroless image..."
docker network inspect "$NET_NAME" >/dev/null 2>&1 || docker network create "$NET_NAME" >/dev/null
docker rm -f bench-origin bench-vixel bench-vixel-cached bench-imaginary bench-imageproxy bench-imgproxy bench-truss >/dev/null 2>&1 || true

docker build -t ghcr.io/tonpc64/vixel:bench "$ROOT_DIR"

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

image_size_mb() {
    local img="$1"
    local bytes
    bytes=$(docker image inspect "$img" --format '{{.Size}}' 2>/dev/null || echo "0")
    python3 -c "print(f'{int(\"$bytes\") / (1024*1024):.1f}')"
}

run_target_bench() {
    local name="$1"
    local container="$2"
    local image="$3"
    local scenario="$4"
    local url="$5"
    local concurrency="$6"
    local duration="$7"

    sleep 1
    local idle_raw
    idle_raw=$(docker stats --no-stream --format "{{.MemUsage}}" "$container" 2>/dev/null || echo "0MiB / 0MiB")
    local idle_mb
    idle_mb=$(parse_mem_mib "$idle_raw")

    local peak_file="$RESULTS_DIR/${container}_${scenario}_rss.txt"
    : > "$peak_file"
    (
        while docker inspect -f '{{.State.Running}}' "$container" 2>/dev/null | grep -q true; do
            docker stats --no-stream --format "{{.MemUsage}}" "$container" 2>/dev/null >> "$peak_file" || true
            sleep 0.15
        done
    ) &
    local sampler_pid=$!

    local json_out
    json_out=$("$VIXEL_BIN" bench --url "$url" -c "$concurrency" -d "$duration" --json)

    kill "$sampler_pid" >/dev/null 2>&1 || true
    wait "$sampler_pid" 2>/dev/null || true

    sleep 1
    local oom_killed
    oom_killed=$(docker inspect -f '{{.State.OOMKilled}}' "$container" 2>/dev/null || echo "false")
    local settled_raw
    settled_raw=$(docker stats --no-stream --format "{{.MemUsage}}" "$container" 2>/dev/null || echo "0MiB / 0MiB")
    local settled_mb
    settled_mb=$(parse_mem_mib "$settled_raw")

    local peak_mb
    peak_mb=$(python3 - "$peak_file" "$idle_mb" "$settled_mb" <<'PY'
import re, sys
peak = max(float(sys.argv[2]), float(sys.argv[3]))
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

    python3 - "$name" "$scenario" "$json_out" "$idle_mb" "$peak_mb" "$settled_mb" "$img_mb" "$oom_killed" >> "$RESULTS_DIR/rows_${scenario}.md" <<'PY'
import json, sys
name, scen, raw, idle, peak, settled, img_mb, oom = sys.argv[1:9]
d = json.loads(raw)
err_label = f"{d['errors']} (OOM!)" if oom == "true" else str(d['errors'])
print(f"| **{name}** | {d['requests_per_sec']:.1f} | {d['p50_ms']:.2f} | {d['p95_ms']:.2f} | {d['p99_ms']:.2f} | {idle} MB | **{peak} MB** | {settled} MB | {err_label} | {img_mb} MB |")
PY
    local summary
    summary=$(echo "$json_out" | python3 -c 'import json,sys; d=json.load(sys.stdin); print("{:.1f} req/s, p50={:.2f}ms, p99={:.2f}ms, errs={}".format(d["requests_per_sec"], d["p50_ms"], d["p99_ms"], d["errors"]))')
    echo "    [$scenario] $name -> $summary, peak_rss=${peak_mb}MB (oom=$oom_killed), img=${img_mb}MB"
}

rm -f "$RESULTS_DIR"/rows_*.md

echo "==> [4/5] Executing Containerized Shootout (--cpus=4 --memory=512m)..."

# 1. vixel (100% Pure Rust: IDCT + SIMD + mimalloc)
docker run -d --name bench-vixel --network "$NET_NAME" --cpus="4" --memory="512m" \
    -e VIXEL_ALLOW_UNSIGNED=true -e VIXEL_ALLOW_PRIVATE_IPS=true -e VIXEL_AUTO_WEBP=false \
    -p 18081:8080 ghcr.io/tonpc64/vixel:bench >/dev/null
sleep 1
run_target_bench "vixel (Pure Rust SIMD+IDCT)" "bench-vixel" "ghcr.io/tonpc64/vixel:bench" "w1_12mp_thumb" \
    "http://127.0.0.1:18081/crop?width=300&height=200&quality=82&nocache=true&url=http://bench-origin/12mp.jpg" 24 6
run_target_bench "vixel (Pure Rust SIMD+IDCT)" "bench-vixel" "ghcr.io/tonpc64/vixel:bench" "w2_1080p_webp" \
    "http://127.0.0.1:18081/fit?width=600&height=338&type=webp&nocache=true&url=http://bench-origin/1080p.png" 16 6
run_target_bench "vixel (Warm L1 Bytes Cache)" "bench-vixel" "ghcr.io/tonpc64/vixel:bench" "w3_warm_cache" \
    "http://127.0.0.1:18081/px/unsafe/300x200,q82/http://bench-origin/12mp.jpg" 128 5
docker rm -f bench-vixel >/dev/null

# vixel Tight-Memory Survival (128 MB container RAM limit, c=24 concurrent 12 MP JPEGs!)
docker run -d --name bench-vixel --network "$NET_NAME" --cpus="4" --memory="128m" --memory-swap="128m" \
    -e VIXEL_ALLOW_UNSIGNED=true -e VIXEL_ALLOW_PRIVATE_IPS=true -e VIXEL_AUTO_WEBP=false \
    -p 18081:8080 ghcr.io/tonpc64/vixel:bench >/dev/null
sleep 1
run_target_bench "vixel (Pure Rust SIMD+IDCT)" "bench-vixel" "ghcr.io/tonpc64/vixel:bench" "w4_128mb_survival" \
    "http://127.0.0.1:18081/crop?width=300&height=200&quality=82&nocache=true&url=http://bench-origin/12mp.jpg" 24 5
docker rm -f bench-vixel >/dev/null

# 2. nao1215/truss (100% Pure Rust competitor)
docker pull ghcr.io/nao1215/truss:latest >/dev/null
TRUSS_URL_W1=$(docker run --rm --entrypoint /truss ghcr.io/nao1215/truss:latest sign \
    --base-url "http://127.0.0.1:18085" --url "http://bench-origin/12mp.jpg" \
    --key-id bench --secret secret123 --expires 2500000000 --width 300 --height 200 --fit cover --format jpeg --quality 82)
TRUSS_URL_W2=$(docker run --rm --entrypoint /truss ghcr.io/nao1215/truss:latest sign \
    --base-url "http://127.0.0.1:18085" --url "http://bench-origin/1080p.png" \
    --key-id bench --secret secret123 --expires 2500000000 --width 600 --height 338 --fit contain --format webp)

docker run -d --name bench-truss --network "$NET_NAME" --cpus="4" --memory="512m" \
    -e TRUSS_DISABLE_ACCEPT_NEGOTIATION=true -e TRUSS_RATE_LIMIT_RPS=0 \
    -p 18085:8080 ghcr.io/nao1215/truss:latest \
    --bind 0.0.0.0:8080 --allow-insecure-url-sources \
    --signed-url-key-id bench --signed-url-secret secret123 \
    --public-base-url "http://127.0.0.1:18085" >/dev/null
sleep 2
run_target_bench "truss (Pure Rust image crate)" "bench-truss" "ghcr.io/nao1215/truss:latest" "w1_12mp_thumb" \
    "$TRUSS_URL_W1" 24 6
run_target_bench "truss (Pure Rust image crate)" "bench-truss" "ghcr.io/nao1215/truss:latest" "w2_1080p_webp" \
    "$TRUSS_URL_W2" 16 6
docker rm -f bench-truss >/dev/null

# truss 128 MB Survival Test
docker run -d --name bench-truss --network "$NET_NAME" --cpus="4" --memory="128m" --memory-swap="128m" \
    -e TRUSS_DISABLE_ACCEPT_NEGOTIATION=true -e TRUSS_RATE_LIMIT_RPS=0 \
    -p 18085:8080 ghcr.io/nao1215/truss:latest \
    --bind 0.0.0.0:8080 --allow-insecure-url-sources \
    --signed-url-key-id bench --signed-url-secret secret123 \
    --public-base-url "http://127.0.0.1:18085" >/dev/null
sleep 2
run_target_bench "truss (Pure Rust image crate)" "bench-truss" "ghcr.io/nao1215/truss:latest" "w4_128mb_survival" \
    "$TRUSS_URL_W1" 24 5
docker rm -f bench-truss >/dev/null 2>&1 || true

# 3. willnorris/imageproxy (100% Pure Go)
docker pull ghcr.io/willnorris/imageproxy:latest >/dev/null
docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="4" --memory="512m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 >/dev/null
sleep 2
run_target_bench "imageproxy (Pure Go)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w1_12mp_thumb" \
    "http://127.0.0.1:18083/300x200,q82/http://bench-origin/12mp.jpg" 24 6
docker rm -f bench-imageproxy >/dev/null

docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="4" --memory="512m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 -cache memory:128:1h >/dev/null
sleep 2
run_target_bench "imageproxy (Warm RAM Cache)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w3_warm_cache" \
    "http://127.0.0.1:18083/300x200,q82/http://bench-origin/12mp.jpg" 128 5
docker rm -f bench-imageproxy >/dev/null

docker run -d --name bench-imageproxy --network "$NET_NAME" --cpus="4" --memory="128m" --memory-swap="128m" \
    -p 18083:8080 ghcr.io/willnorris/imageproxy:latest -addr 0.0.0.0:8080 >/dev/null
sleep 2
run_target_bench "imageproxy (Pure Go)" "bench-imageproxy" "ghcr.io/willnorris/imageproxy:latest" "w4_128mb_survival" \
    "http://127.0.0.1:18083/300x200,q82/http://bench-origin/12mp.jpg" 24 5
docker rm -f bench-imageproxy >/dev/null 2>&1 || true

# 4. h2non/imaginary (Go + C libvips)
docker pull h2non/imaginary:latest >/dev/null
docker run -d --name bench-imaginary --network "$NET_NAME" --cpus="4" --memory="512m" \
    -p 18082:9000 h2non/imaginary:latest -enable-url-source -concurrency 4 >/dev/null
sleep 2
run_target_bench "imaginary (Go + C libvips)" "bench-imaginary" "h2non/imaginary:latest" "w1_12mp_thumb" \
    "http://127.0.0.1:18082/crop?width=300&height=200&quality=82&url=http://bench-origin/12mp.jpg" 24 6
run_target_bench "imaginary (Go + C libvips)" "bench-imaginary" "h2non/imaginary:latest" "w2_1080p_webp" \
    "http://127.0.0.1:18082/fit?width=600&height=338&type=webp&url=http://bench-origin/1080p.png" 16 6
docker rm -f bench-imaginary >/dev/null

docker run -d --name bench-imaginary --network "$NET_NAME" --cpus="4" --memory="128m" --memory-swap="128m" \
    -p 18082:9000 h2non/imaginary:latest -enable-url-source -concurrency 4 >/dev/null
sleep 2
run_target_bench "imaginary (Go + C libvips)" "bench-imaginary" "h2non/imaginary:latest" "w4_128mb_survival" \
    "http://127.0.0.1:18082/crop?width=300&height=200&quality=82&url=http://bench-origin/12mp.jpg" 24 5
docker rm -f bench-imaginary >/dev/null 2>&1 || true

# 5. darthsim/imgproxy (Go + C libvips)
docker pull darthsim/imgproxy:latest >/dev/null
docker run -d --name bench-imgproxy --network "$NET_NAME" --cpus="4" --memory="512m" \
    -e IMGPROXY_CONCURRENCY=4 -e IMGPROXY_AUTO_WEBP=false \
    -p 18084:8080 darthsim/imgproxy:latest >/dev/null
sleep 2
run_target_bench "imgproxy (Go + C libvips)" "bench-imgproxy" "darthsim/imgproxy:latest" "w1_12mp_thumb" \
    "http://127.0.0.1:18084/insecure/rs:fill:300:200/q:82/plain/http://bench-origin/12mp.jpg@jpg" 24 6
run_target_bench "imgproxy (Go + C libvips)" "bench-imgproxy" "darthsim/imgproxy:latest" "w2_1080p_webp" \
    "http://127.0.0.1:18084/insecure/rs:fit:600:338/plain/http://bench-origin/1080p.png@webp" 16 6
docker rm -f bench-imgproxy >/dev/null

docker run -d --name bench-imgproxy --network "$NET_NAME" --cpus="4" --memory="128m" --memory-swap="128m" \
    -e IMGPROXY_CONCURRENCY=4 -e IMGPROXY_AUTO_WEBP=false \
    -p 18084:8080 darthsim/imgproxy:latest >/dev/null
sleep 2
run_target_bench "imgproxy (Go + C libvips)" "bench-imgproxy" "darthsim/imgproxy:latest" "w4_128mb_survival" \
    "http://127.0.0.1:18084/insecure/rs:fill:300:200/q:82/plain/http://bench-origin/12mp.jpg@jpg" 24 5
docker rm -f bench-imgproxy >/dev/null 2>&1 || true

docker rm -f bench-origin >/dev/null 2>&1 || true

echo "==> [5/5] Writing benchmark shootout report to $REPORT_FILE..."
cat > "$REPORT_FILE" <<EOF
# Benchmark Shootout: \`vixel\` vs Rust & Go Image Servers

All containers executed under identical Docker cgroup constraints (\`--cpus=4 --memory=512m\`, plus \`--memory=128m\` in Workload 4) backed by a local zero-latency \`nginx:alpine\` static origin container on an isolated Docker bridge network.

## Workload 1: Cold 12 MP JPEG Thumbnail (\`4000x3000\` -> \`300x200\` JPEG, \`c=24\`, 100% Uncached Compute)
Measures shrink-on-decode speed, SIMD resize throughput, peak container RSS under 24 concurrent 12 MP requests, and post-burst memory reclamation.

| Server | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak Load RSS | Post-Load RSS | Errors | Image Size |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w1_12mp_thumb.md" 2>/dev/null || true)

## Workload 2: Cold 1080p PNG -> WebP (\`1920x1080\` -> \`600x338\` WebP, \`c=16\`, 100% Uncached Compute)
Measures premultiplied SIMD downscaling and WebP encoding throughput.

| Server | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak Load RSS | Post-Load RSS | Errors | Image Size |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w2_1080p_webp.md" 2>/dev/null || true)

## Workload 3: Warm In-Memory Cache Storm (\`c=128\` concurrent connections)
Measures zero-copy \`Bytes\` HTTP proxy throughput and \`p99\` tail latency when serving hot CDN assets from RAM.

| Server | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak Load RSS | Post-Load RSS | Errors | Image Size |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w3_warm_cache.md" 2>/dev/null || true)

## Workload 4: Tight-Memory Survival Test (\`--cpus=4 --memory=128m --memory-swap=128m\`, \`c=24\` concurrent 12 MP JPEGs)
Tests cgroup OOM resilience when 24 concurrent 12 MP JPEG requests hit a strict **128 MiB** container ceiling.

| Server | Req/s | p50 (ms) | p95 (ms) | p99 (ms) | Idle RSS | Peak Load RSS | Post-Load RSS | Errors | Image Size |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
$(cat "$RESULTS_DIR/rows_w4_128mb_survival.md" 2>/dev/null || true)
EOF

echo "Done! Results written to $REPORT_FILE"
