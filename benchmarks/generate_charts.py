#!/usr/bin/env python3
"""Generates honest, apples-to-apples SVG benchmark charts from dedicated Linux x86_64 runs."""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "docs" / "assets"
ASSETS.mkdir(parents=True, exist_ok=True)


def write_performance_chart(out_path: Path) -> None:
    svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 920 540" width="920" height="540" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif">
  <defs>
    <linearGradient id="bgPerf" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#0f172a"/>
      <stop offset="100%" stop-color="#1e293b"/>
    </linearGradient>
    <linearGradient id="vixelBlue" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#10b981"/>
      <stop offset="100%" stop-color="#34d399"/>
    </linearGradient>
    <linearGradient id="cLibGrad" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#3b82f6"/>
      <stop offset="100%" stop-color="#60a5fa"/>
    </linearGradient>
    <linearGradient id="peerSlate" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#475569"/>
      <stop offset="100%" stop-color="#64748b"/>
    </linearGradient>
    <linearGradient id="oomRed" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#991b1b"/>
      <stop offset="100%" stop-color="#dc2626"/>
    </linearGradient>
  </defs>

  <rect width="920" height="540" rx="16" fill="url(#bgPerf)" stroke="#334155" stroke-width="1.5"/>

  <text x="36" y="42" fill="#f8fafc" font-size="20" font-weight="700">Real-Photo Throughput Comparison (Linux x86_64, 4 vCPU, 512 MB)</text>
  <text x="36" y="65" fill="#94a3b8" font-size="13">Real camera JPEGs from picsum.photos · Identical JPEG q=82 output · c=8 uncached · Higher req/s is better</text>

  <!-- ==================== PANEL 1: 1080p Camera JPEG -> 600x400 ==================== -->
  <rect x="28" y="84" width="864" height="206" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="48" y="112" fill="#e2e8f0" font-size="15" font-weight="600">1. Cold 1080p Photo Resize (1920x1080 → 600x400 JPEG q=82, uncached)</text>
  <text x="872" y="112" fill="#94a3b8" font-size="12" font-weight="600" text-anchor="end">HIGHER IS BETTER ↑</text>

  <!-- Scale: 100.3 req/s = 460px -->
  <text x="216" y="146" fill="#93c5fd" font-size="13" font-weight="600" text-anchor="end">imgproxy (Go + C libvips)</text>
  <rect x="230" y="131" width="460" height="22" rx="5" fill="url(#cLibGrad)"/>
  <text x="700" y="147" fill="#93c5fd" font-size="13" font-weight="600">100.3 req/s  (p50: 78ms)</text>

  <text x="216" y="180" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel (100% Pure Rust)</text>
  <rect x="230" y="165" width="363" height="22" rx="5" fill="url(#vixelBlue)"/>
  <text x="603" y="181" fill="#34d399" font-size="13" font-weight="700">79.2 req/s  (p50: 100ms — Fastest Pure-Rust/Go)</text>

  <text x="216" y="214" fill="#cbd5e1" font-size="13" text-anchor="end">imaginary (Go + C libvips)</text>
  <rect x="230" y="199" width="187" height="22" rx="5" fill="url(#peerSlate)"/>
  <text x="427" y="215" fill="#cbd5e1" font-size="13">40.7 req/s  (p50: 151ms)</text>

  <text x="216" y="248" fill="#cbd5e1" font-size="13" text-anchor="end">truss (100% Pure Rust)</text>
  <rect x="230" y="233" width="164" height="22" rx="5" fill="url(#peerSlate)"/>
  <text x="404" y="249" fill="#cbd5e1" font-size="13">35.8 req/s  (p50: 227ms)</text>

  <text x="216" y="278" fill="#cbd5e1" font-size="13" text-anchor="end">imageproxy (100% Pure Go)</text>
  <rect x="230" y="263" width="95" height="20" rx="5" fill="url(#peerSlate)"/>
  <text x="335" y="278" fill="#cbd5e1" font-size="13">20.7 req/s  (p50: 382ms)</text>

  <!-- ==================== PANEL 2: 12 MP Camera JPEG + Warm Cache ==================== -->
  <!-- Left Box: 12 MP Camera JPEG -->
  <rect x="28" y="306" width="466" height="208" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="46" y="334" fill="#e2e8f0" font-size="15" font-weight="600">2. Cold 12 MP Photo (4000x3000 → 300x200)</text>
  <text x="46" y="352" fill="#94a3b8" font-size="12">Uncached heavy decode + downscale (c=8, 512 MB limit)</text>

  <!-- Scale: 23.3 req/s = 190px -->
  <text x="152" y="384" fill="#93c5fd" font-size="12" font-weight="600" text-anchor="end">imgproxy (C vips)</text>
  <rect x="162" y="370" width="190" height="20" rx="4" fill="url(#cLibGrad)"/>
  <text x="360" y="385" fill="#93c5fd" font-size="12" font-weight="600">23.3 req/s</text>

  <text x="152" y="413" fill="#34d399" font-size="12" font-weight="700" text-anchor="end">vixel (Pure Rust)</text>
  <rect x="162" y="399" width="152" height="20" rx="4" fill="url(#vixelBlue)"/>
  <text x="322" y="414" fill="#34d399" font-size="12" font-weight="700">18.6 req/s (3.3x truss)</text>

  <text x="152" y="442" fill="#cbd5e1" font-size="12" text-anchor="end">truss (Pure Rust)</text>
  <rect x="162" y="428" width="46" height="20" rx="4" fill="url(#peerSlate)"/>
  <text x="216" y="443" fill="#cbd5e1" font-size="12">5.7 req/s</text>

  <text x="152" y="471" fill="#fca5a5" font-size="12" text-anchor="end">imaginary (C vips)</text>
  <rect x="162" y="457" width="120" height="19" rx="4" fill="url(#oomRed)"/>
  <text x="290" y="471" fill="#fca5a5" font-size="11" font-weight="600">2.7 req/s (OOM @ 512MB)</text>

  <text x="152" y="498" fill="#fca5a5" font-size="12" text-anchor="end">imageproxy (Go)</text>
  <rect x="162" y="484" width="120" height="19" rx="4" fill="url(#oomRed)"/>
  <text x="290" y="498" fill="#fca5a5" font-size="11" font-weight="600">0.1 req/s (OOM @ 512MB)</text>

  <!-- Right Box: Warm In-Memory Cache -->
  <rect x="510" y="306" width="382" height="208" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="528" y="334" fill="#e2e8f0" font-size="15" font-weight="600">3. Built-in RAM Cache (c=64)</text>
  <text x="528" y="352" fill="#94a3b8" font-size="12">Servers with integrated in-memory caching</text>

  <text x="615" y="396" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel</text>
  <rect x="625" y="381" width="190" height="24" rx="5" fill="url(#vixelBlue)"/>
  <text x="822" y="398" fill="#34d399" font-size="12" font-weight="700">25.5k rps</text>
  <text x="625" y="419" fill="#94a3b8" font-size="11">p50: 2.40 ms · p99: 5.51 ms (zero-copy Bytes)</text>

  <text x="615" y="458" fill="#cbd5e1" font-size="13" text-anchor="end">imageproxy</text>
  <rect x="625" y="443" width="26" height="24" rx="4" fill="url(#peerSlate)"/>
  <text x="659" y="460" fill="#cbd5e1" font-size="12">3.4k rps</text>
  <text x="625" y="481" fill="#94a3b8" font-size="11">p50: 15.62 ms · p99: 60.24 ms</text>
  <text x="528" y="504" fill="#64748b" font-size="10.5">*imgproxy &amp; imaginary omit built-in response caches by design</text>
</svg>
"""
    out_path.write_text(svg, encoding="utf-8")


def write_memory_chart(out_path: Path) -> None:
    svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 920 480" width="920" height="480" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif">
  <defs>
    <linearGradient id="bgMem" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#0f172a"/>
      <stop offset="100%" stop-color="#1e293b"/>
    </linearGradient>
    <linearGradient id="vixelGreen" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#10b981"/>
      <stop offset="100%" stop-color="#34d399"/>
    </linearGradient>
    <linearGradient id="cBlue" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#3b82f6"/>
      <stop offset="100%" stop-color="#60a5fa"/>
    </linearGradient>
    <linearGradient id="peerGray" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#475569"/>
      <stop offset="100%" stop-color="#64748b"/>
    </linearGradient>
    <linearGradient id="oomBar" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#dc2626"/>
      <stop offset="100%" stop-color="#ef4444"/>
    </linearGradient>
  </defs>

  <rect width="920" height="480" rx="16" fill="url(#bgMem)" stroke="#334155" stroke-width="1.5"/>

  <text x="36" y="42" fill="#f8fafc" font-size="20" font-weight="700">Memory Footprint &amp; Container Size (Linux x86_64 cgroup v2)</text>
  <text x="36" y="65" fill="#94a3b8" font-size="13">Kernel cgroup memory.peak &amp; settled post-load RSS during 12 MP camera JPEG workload (c=8, 512 MB limit) · Lower is better</text>

  <!-- ==================== PANEL 1: 12 MP Peak & Settled RAM ==================== -->
  <rect x="28" y="84" width="864" height="212" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="48" y="112" fill="#e2e8f0" font-size="15" font-weight="600">1. Peak Kernel Cgroup Memory &amp; Post-Burst Settled RSS (12 MP Workload)</text>
  <text x="872" y="112" fill="#34d399" font-size="12" font-weight="600" text-anchor="end">LOWER IS BETTER ↓</text>

  <!-- 512 MB Limit Line (scale: 512 MB = 430px -> x = 230 + 430 = 660) -->
  <line x1="660" y1="124" x2="660" y2="284" stroke="#f59e0b" stroke-width="1.5" stroke-dasharray="5,4"/>
  <text x="660" y="292" fill="#fbbf24" font-size="10.5" font-weight="600" text-anchor="middle">512 MB Limit</text>

  <!-- vixel: peak 270.7 MB (227px), settled 117.4 MB -->
  <text x="216" y="146" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel (Pure Rust)</text>
  <rect x="230" y="131" width="227" height="22" rx="5" fill="url(#vixelGreen)"/>
  <text x="467" y="147" fill="#34d399" font-size="12.5" font-weight="700">270.7 MB peak  ·  117.4 MB settled (Lowest)</text>

  <!-- imgproxy: peak 432.7 MB (363px), settled 342.0 MB -->
  <text x="216" y="180" fill="#93c5fd" font-size="13" font-weight="600" text-anchor="end">imgproxy (Go + libvips)</text>
  <rect x="230" y="165" width="363" height="22" rx="5" fill="url(#cBlue)"/>
  <text x="601" y="181" fill="#cbd5e1" font-size="12.5">432.7 MB peak  ·  342.0 MB settled</text>

  <!-- truss: peak 512.0 MB (430px), settled 205.8 MB -->
  <text x="216" y="214" fill="#cbd5e1" font-size="13" text-anchor="end">truss (Pure Rust)</text>
  <rect x="230" y="199" width="430" height="22" rx="5" fill="url(#peerGray)"/>
  <text x="670" y="215" fill="#cbd5e1" font-size="12.5">512.0 MB peak  ·  205.8 MB settled</text>

  <!-- imaginary: 512.0 MB OOMKilled -->
  <text x="216" y="248" fill="#fca5a5" font-size="13" text-anchor="end">imaginary (Go + libvips)</text>
  <rect x="230" y="233" width="430" height="22" rx="5" fill="url(#oomBar)"/>
  <text x="670" y="249" fill="#f87171" font-size="12.5" font-weight="600">512.0 MB — OOMKilled</text>

  <!-- imageproxy: 512.0 MB OOMKilled -->
  <text x="216" y="278" fill="#fca5a5" font-size="13" text-anchor="end">imageproxy (Pure Go)</text>
  <rect x="230" y="263" width="430" height="20" rx="5" fill="url(#oomBar)"/>
  <text x="670" y="278" fill="#f87171" font-size="12.5" font-weight="600">512.0 MB — OOMKilled</text>

  <!-- ==================== PANEL 2: 1080p Settled RSS & Docker Image Size ==================== -->
  <rect x="28" y="310" width="424" height="148" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="46" y="336" fill="#e2e8f0" font-size="14.5" font-weight="600">2. 1080p Workload Peak RAM (c=8)</text>

  <!-- Max 512.5 MB -> 200px -->
  <text x="132" y="365" fill="#34d399" font-size="12" font-weight="700" text-anchor="end">vixel</text>
  <rect x="142" y="352" width="59" height="16" rx="4" fill="url(#vixelGreen)"/>
  <text x="208" y="365" fill="#34d399" font-size="11.5" font-weight="700">150.9 MB (100.7 MB settled)</text>

  <text x="132" y="388" fill="#93c5fd" font-size="12" text-anchor="end">imgproxy</text>
  <rect x="142" y="375" width="62" height="16" rx="4" fill="url(#cBlue)"/>
  <text x="211" y="388" fill="#cbd5e1" font-size="11.5">159.1 MB (118.8 MB settled)</text>

  <text x="132" y="411" fill="#cbd5e1" font-size="12" text-anchor="end">truss</text>
  <rect x="142" y="398" width="88" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="237" y="411" fill="#cbd5e1" font-size="11.5">226.2 MB</text>

  <text x="132" y="434" fill="#cbd5e1" font-size="12" text-anchor="end">imageproxy</text>
  <rect x="142" y="421" width="98" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="247" y="434" fill="#cbd5e1" font-size="11.5">250.9 MB</text>

  <text x="132" y="453" fill="#cbd5e1" font-size="11.5" text-anchor="end">imaginary</text>
  <rect x="142" y="441" width="200" height="13" rx="3" fill="url(#peerGray)"/>
  <text x="349" y="452" fill="#cbd5e1" font-size="11">512.5 MB</text>

  <!-- Right Box: Container Image Size -->
  <rect x="468" y="310" width="424" height="148" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="486" y="336" fill="#e2e8f0" font-size="14.5" font-weight="600">3. Container Image Size (linux/amd64)</text>

  <!-- Max 85 MB -> 210px -->
  <text x="575" y="365" fill="#34d399" font-size="12" font-weight="700" text-anchor="end">vixel</text>
  <rect x="585" y="352" width="39" height="16" rx="4" fill="url(#vixelGreen)"/>
  <text x="631" y="365" fill="#34d399" font-size="11.5" font-weight="700">15.9 MB (Debian / Alpine)</text>

  <text x="575" y="388" fill="#cbd5e1" font-size="12" text-anchor="end">imageproxy</text>
  <rect x="585" y="375" width="57" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="649" y="388" fill="#cbd5e1" font-size="11.5">23.2 MB</text>

  <text x="575" y="411" fill="#cbd5e1" font-size="12" text-anchor="end">truss</text>
  <rect x="585" y="398" width="125" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="717" y="411" fill="#cbd5e1" font-size="11.5">50.6 MB</text>

  <text x="575" y="434" fill="#cbd5e1" font-size="12" text-anchor="end">imaginary</text>
  <rect x="585" y="421" width="195" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="787" y="434" fill="#cbd5e1" font-size="11.5">78.8 MB</text>

  <text x="575" y="453" fill="#cbd5e1" font-size="11.5" text-anchor="end">imgproxy</text>
  <rect x="585" y="441" width="210" height="13" rx="3" fill="url(#cBlue)"/>
  <text x="802" y="452" fill="#cbd5e1" font-size="11">85.0 MB</text>
</svg>
"""
    out_path.write_text(svg, encoding="utf-8")


if __name__ == "__main__":
    mem_svg = ASSETS / "bench-memory.svg"
    perf_svg = ASSETS / "bench-performance.svg"
    write_memory_chart(mem_svg)
    write_performance_chart(perf_svg)
    print(f"Generated {mem_svg} and {perf_svg}")
