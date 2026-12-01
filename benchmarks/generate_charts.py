#!/usr/bin/env python3
"""Generates clean, self-contained SVG benchmark charts for README.md and benchmarks/RESULTS.md."""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "docs" / "assets"
ASSETS.mkdir(parents=True, exist_ok=True)


def write_memory_chart(out_path: Path) -> None:
    # Panel 1: Peak RSS on 24x Concurrent 12MP JPEG -> 300x200 (512MB container limit)
    # Panel 2: 128MB Strict Container Survival Test (c=24, 12MP JPEG) + Image Size
    svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 920 560" width="920" height="560" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif">
  <defs>
    <linearGradient id="bgGrad" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#0f172a"/>
      <stop offset="100%" stop-color="#1e293b"/>
    </linearGradient>
    <linearGradient id="vixelGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#10b981"/>
      <stop offset="100%" stop-color="#34d399"/>
    </linearGradient>
    <linearGradient id="peerGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#475569"/>
      <stop offset="100%" stop-color="#64748b"/>
    </linearGradient>
    <linearGradient id="oomGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#dc2626"/>
      <stop offset="100%" stop-color="#ef4444"/>
    </linearGradient>
  </defs>

  <!-- Card Background -->
  <rect width="920" height="560" rx="16" fill="url(#bgGrad)" stroke="#334155" stroke-width="1.5"/>

  <!-- Header -->
  <text x="36" y="44" fill="#f8fafc" font-size="20" font-weight="700">Memory Usage &amp; Container Survival Comparison</text>
  <text x="36" y="68" fill="#94a3b8" font-size="13">Identical Docker limits (--cpus=4) · 24 concurrent 12 MP (4000x3000) JPEG thumbnail requests · Lower is better</text>

  <!-- ==================== SECTION 1: 512 MB Peak RSS ==================== -->
  <rect x="28" y="88" width="864" height="226" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="48" y="116" fill="#e2e8f0" font-size="15" font-weight="600">1. Peak Container Memory (RSS) under Load (512 MB Limit)</text>
  <text x="872" y="116" fill="#34d399" font-size="12" font-weight="600" text-anchor="end">LOWER IS BETTER ↓</text>

  <!-- 512MB Limit Line -->
  <line x1="658" y1="130" x2="658" y2="298" stroke="#f59e0b" stroke-width="1.5" stroke-dasharray="5,4"/>
  <text x="658" y="308" fill="#fbbf24" font-size="11" font-weight="600" text-anchor="middle">512 MB Container Limit</text>

  <!-- Row 1: vixel (71.8 MB -> width 61) -->
  <text x="210" y="152" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel (Pure Rust)</text>
  <rect x="224" y="137" width="61" height="22" rx="5" fill="url(#vixelGrad)"/>
  <text x="295" y="153" fill="#34d399" font-size="13" font-weight="700">71.8 MB  (0 errors — Lowest RAM)</text>

  <!-- Row 2: imgproxy (136.8 MB -> width 116) -->
  <text x="210" y="186" fill="#cbd5e1" font-size="13" font-weight="500" text-anchor="end">imgproxy (Go + libvips)</text>
  <rect x="224" y="171" width="116" height="22" rx="5" fill="url(#peerGrad)"/>
  <text x="350" y="187" fill="#cbd5e1" font-size="13">136.8 MB  (1.9x more RAM)</text>

  <!-- Row 3: truss (278.6 MB -> width 236) -->
  <text x="210" y="220" fill="#cbd5e1" font-size="13" font-weight="500" text-anchor="end">truss (Pure Rust)</text>
  <rect x="224" y="205" width="236" height="22" rx="5" fill="url(#peerGrad)"/>
  <text x="470" y="221" fill="#cbd5e1" font-size="13">278.6 MB  (3.9x more RAM, HTTP 503s)</text>

  <!-- Row 4: imaginary (512.0 MB -> width 434) -->
  <text x="210" y="254" fill="#cbd5e1" font-size="13" font-weight="500" text-anchor="end">imaginary (Go + libvips)</text>
  <rect x="224" y="239" width="434" height="22" rx="5" fill="url(#peerGrad)"/>
  <text x="668" y="255" fill="#fbbf24" font-size="13">512.0 MB  (Hit ceiling, errors)</text>

  <!-- Row 5: imageproxy (698.2 MB -> width 560, OOM) -->
  <text x="210" y="288" fill="#fca5a5" font-size="13" font-weight="500" text-anchor="end">imageproxy (Pure Go)</text>
  <rect x="224" y="273" width="520" height="22" rx="5" fill="url(#oomGrad)"/>
  <text x="754" y="289" fill="#f87171" font-size="13" font-weight="700">698.2 MB  (OOMKilled!)</text>

  <!-- ==================== SECTION 2: 128 MB Survival + Docker Image Size ==================== -->
  <!-- Left Box: 128 MB Strict Cgroup Survival -->
  <rect x="28" y="330" width="438" height="202" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="46" y="358" fill="#e2e8f0" font-size="15" font-weight="600">2. Tight 128 MB Container Stress Test</text>
  <text x="46" y="376" fill="#94a3b8" font-size="12">--memory=128m --memory-swap=128m · c=24 × 12 MP JPEGs</text>

  <text x="155" y="406" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel</text>
  <rect x="168" y="392" width="276" height="22" rx="5" fill="#064e3b" stroke="#10b981" stroke-width="1"/>
  <text x="306" y="407" fill="#34d399" font-size="12" font-weight="700" text-anchor="middle">SURVIVED · 65.3 MB RSS · 0 Errors</text>

  <text x="155" y="435" fill="#cbd5e1" font-size="12" text-anchor="end">imgproxy</text>
  <rect x="168" y="421" width="276" height="20" rx="5" fill="#450a0a" stroke="#dc2626" stroke-width="1"/>
  <text x="306" y="435" fill="#fca5a5" font-size="11" font-weight="600" text-anchor="middle">CRASHED · OOMKilled (Exit 137)</text>

  <text x="155" y="462" fill="#cbd5e1" font-size="12" text-anchor="end">truss</text>
  <rect x="168" y="448" width="276" height="20" rx="5" fill="#450a0a" stroke="#dc2626" stroke-width="1"/>
  <text x="306" y="462" fill="#fca5a5" font-size="11" font-weight="600" text-anchor="middle">CRASHED · OOMKilled (Exit 137)</text>

  <text x="155" y="489" fill="#cbd5e1" font-size="12" text-anchor="end">imageproxy</text>
  <rect x="168" y="475" width="276" height="20" rx="5" fill="#450a0a" stroke="#dc2626" stroke-width="1"/>
  <text x="306" y="489" fill="#fca5a5" font-size="11" font-weight="600" text-anchor="middle">CRASHED · OOMKilled (Exit 137)</text>

  <text x="155" y="516" fill="#cbd5e1" font-size="12" text-anchor="end">imaginary</text>
  <rect x="168" y="502" width="276" height="20" rx="5" fill="#450a0a" stroke="#dc2626" stroke-width="1"/>
  <text x="306" y="516" fill="#fca5a5" font-size="11" font-weight="600" text-anchor="middle">CRASHED · OOMKilled (Exit 137)</text>

  <!-- Right Box: Docker Image Size -->
  <rect x="482" y="330" width="410" height="202" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="500" y="358" fill="#e2e8f0" font-size="15" font-weight="600">3. Docker Container Image Size</text>
  <text x="500" y="376" fill="#94a3b8" font-size="12">Smaller images pull faster &amp; shrink CVE surface</text>

  <!-- Scale max 82 MB -> 200px -->
  <text x="595" y="406" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel</text>
  <rect x="606" y="392" width="36" height="20" rx="4" fill="url(#vixelGrad)"/>
  <text x="650" y="407" fill="#34d399" font-size="12" font-weight="700">14.9 MB (Distroless)</text>

  <text x="595" y="434" fill="#cbd5e1" font-size="12" text-anchor="end">imageproxy</text>
  <rect x="606" y="420" width="53" height="20" rx="4" fill="url(#peerGrad)"/>
  <text x="667" y="435" fill="#cbd5e1" font-size="12">21.8 MB</text>

  <text x="595" y="462" fill="#cbd5e1" font-size="12" text-anchor="end">truss</text>
  <rect x="606" y="448" width="121" height="20" rx="4" fill="url(#peerGrad)"/>
  <text x="735" y="463" fill="#cbd5e1" font-size="12">49.6 MB</text>

  <text x="595" y="490" fill="#cbd5e1" font-size="12" text-anchor="end">imaginary</text>
  <rect x="606" y="476" width="192" height="20" rx="4" fill="url(#peerGrad)"/>
  <text x="806" y="491" fill="#cbd5e1" font-size="12">78.8 MB</text>

  <text x="595" y="518" fill="#cbd5e1" font-size="12" text-anchor="end">imgproxy</text>
  <rect x="606" y="504" width="200" height="20" rx="4" fill="url(#peerGrad)"/>
  <text x="814" y="519" fill="#cbd5e1" font-size="12">82.0 MB</text>
</svg>
"""
    out_path.write_text(svg, encoding="utf-8")


def write_performance_chart(out_path: Path) -> None:
    svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 920 490" width="920" height="490" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif">
  <defs>
    <linearGradient id="bgGrad2" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#0f172a"/>
      <stop offset="100%" stop-color="#1e293b"/>
    </linearGradient>
    <linearGradient id="blueGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#0ea5e9"/>
      <stop offset="100%" stop-color="#38bdf8"/>
    </linearGradient>
    <linearGradient id="greenGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#10b981"/>
      <stop offset="100%" stop-color="#34d399"/>
    </linearGradient>
    <linearGradient id="slateGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#475569"/>
      <stop offset="100%" stop-color="#64748b"/>
    </linearGradient>
  </defs>

  <!-- Card Background -->
  <rect width="920" height="490" rx="16" fill="url(#bgGrad2)" stroke="#334155" stroke-width="1.5"/>

  <!-- Header -->
  <text x="36" y="44" fill="#f8fafc" font-size="20" font-weight="700">Throughput &amp; Latency Benchmarks</text>
  <text x="36" y="68" fill="#94a3b8" font-size="13">Containerized shootout (--cpus=4 --memory=512m) + Criterion single-core engine microbenchmarks</text>

  <!-- ==================== SECTION 1: PNG -> WebP Throughput ==================== -->
  <rect x="28" y="88" width="864" height="184" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="48" y="116" fill="#e2e8f0" font-size="15" font-weight="600">1. Cold 1080p PNG → WebP Throughput (1920x1080 → 600x338, c=16, uncached)</text>
  <text x="872" y="116" fill="#38bdf8" font-size="12" font-weight="600" text-anchor="end">HIGHER IS BETTER ↑</text>

  <!-- Max 79.6 rps -> 500px -->
  <text x="210" y="152" fill="#38bdf8" font-size="13" font-weight="700" text-anchor="end">vixel (Pure Rust)</text>
  <rect x="224" y="137" width="500" height="22" rx="5" fill="url(#blueGrad)"/>
  <text x="734" y="153" fill="#38bdf8" font-size="13" font-weight="700">79.6 req/s  (2.0x faster)</text>

  <text x="210" y="186" fill="#cbd5e1" font-size="13" font-weight="500" text-anchor="end">imgproxy (Go + libvips)</text>
  <rect x="224" y="171" width="252" height="22" rx="5" fill="url(#slateGrad)"/>
  <text x="486" y="187" fill="#cbd5e1" font-size="13">40.2 req/s</text>

  <text x="210" y="220" fill="#cbd5e1" font-size="13" font-weight="500" text-anchor="end">truss (Pure Rust)</text>
  <rect x="224" y="205" width="19" height="22" rx="4" fill="url(#slateGrad)"/>
  <text x="253" y="221" fill="#cbd5e1" font-size="13">3.0 req/s</text>

  <text x="210" y="254" fill="#cbd5e1" font-size="13" font-weight="500" text-anchor="end">imaginary (Go + libvips)</text>
  <rect x="224" y="239" width="17" height="22" rx="4" fill="url(#slateGrad)"/>
  <text x="251" y="255" fill="#cbd5e1" font-size="13">2.7 req/s</text>

  <!-- ==================== SECTION 2: Warm Cache Storm & Pure-Rust Engine ==================== -->
  <!-- Left Box: Warm RAM Cache p99 Latency & RPS -->
  <rect x="28" y="288" width="424" height="174" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="46" y="316" fill="#e2e8f0" font-size="15" font-weight="600">2. Warm RAM Cache Tail Latency (c=128)</text>
  <text x="46" y="334" fill="#94a3b8" font-size="12">p99 latency under 128 concurrent connections (Lower ↓)</text>

  <text x="132" y="376" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel</text>
  <rect x="144" y="361" width="12" height="24" rx="4" fill="url(#greenGrad)"/>
  <text x="164" y="378" fill="#34d399" font-size="13" font-weight="700">2.58 ms p99  (1,143 req/s)</text>

  <text x="132" y="422" fill="#cbd5e1" font-size="13" text-anchor="end">imageproxy</text>
  <rect x="144" y="407" width="215" height="24" rx="4" fill="url(#slateGrad)"/>
  <text x="367" y="424" fill="#cbd5e1" font-size="12">96.2 ms</text>
  <text x="144" y="447" fill="#94a3b8" font-size="11">37x lower p99 latency &amp; 2.2x higher cached RPS via zero-copy Bytes</text>

  <!-- Right Box: Pure-Rust Engine Microbenchmark (12 MP JPEG -> 300x200) -->
  <rect x="468" y="288" width="424" height="174" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="486" y="316" fill="#e2e8f0" font-size="15" font-weight="600">3. Pure-Rust Engine: IDCT + SIMD vs Standard</text>
  <text x="486" y="334" fill="#94a3b8" font-size="12">12 MP JPEG → 300x200 single-core latency &amp; dhat heap</text>

  <text x="582" y="376" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel Engine</text>
  <rect x="594" y="361" width="52" height="24" rx="4" fill="url(#greenGrad)"/>
  <text x="654" y="378" fill="#34d399" font-size="13" font-weight="700">24.1 ms · 1.82 MiB heap</text>

  <text x="582" y="422" fill="#cbd5e1" font-size="12" text-anchor="end">Standard image</text>
  <rect x="594" y="407" width="210" height="24" rx="4" fill="url(#slateGrad)"/>
  <text x="812" y="424" fill="#cbd5e1" font-size="12">109.4 ms</text>
  <text x="594" y="447" fill="#94a3b8" font-size="11">4.54x faster &amp; 25.7x less heap (vs 46.88 MiB naive RGBA8)</text>
</svg>
"""
    out_path.write_text(svg, encoding="utf-8")


if __name__ == "__main__":
    mem_svg = ASSETS / "bench-memory.svg"
    perf_svg = ASSETS / "bench-performance.svg"
    write_memory_chart(mem_svg)
    write_performance_chart(perf_svg)
    print(f"Generated {mem_svg} and {perf_svg}")
