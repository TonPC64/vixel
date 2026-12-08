#!/usr/bin/env python3
"""Generate SVG charts for the v0.7.0 Linux x86_64 shootout in RESULTS.md."""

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

  <text x="36" y="42" fill="#f8fafc" font-size="20" font-weight="700">Real-Photo Throughput Comparison · v0.7.0 (Linux x86_64, 4 vCPU, 512 MiB)</text>
  <text x="36" y="65" fill="#94a3b8" font-size="13">Camera JPEGs from picsum.photos · JPEG q=82 requested · c=8 uncached · Successful responses per second</text>

  <!-- ==================== PANEL 1: 1080p Camera JPEG -> 600x400 ==================== -->
  <rect x="28" y="84" width="864" height="206" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="48" y="112" fill="#e2e8f0" font-size="15" font-weight="600">1. Cold 1080p Photo Resize (1920x1080 → 600x400 JPEG q=82, uncached)</text>
  <text x="872" y="112" fill="#94a3b8" font-size="12" font-weight="600" text-anchor="end">HIGHER IS BETTER ↑</text>

  <text x="216" y="146" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel v0.7.0 (Pure Rust)</text>
  <rect x="230" y="131" width="460.00" height="22" rx="5" fill="url(#vixelBlue)"/>
  <text x="698.00" y="147" fill="#34d399" font-size="13" font-weight="700">130.3 req/s (p50 60.45 ms)</text>

  <text x="216" y="180" fill="#93c5fd" font-size="13" font-weight="600" text-anchor="end">imgproxy (Go + C libvips)</text>
  <rect x="230" y="165" width="445.17" height="22" rx="5" fill="url(#cLibGrad)"/>
  <text x="683.17" y="181" fill="#93c5fd" font-size="13" font-weight="600">126.1 req/s (p50 62.81 ms)</text>

  <text x="216" y="214" fill="#cbd5e1" font-size="13" text-anchor="end">truss (100% Pure Rust)</text>
  <rect x="230" y="199" width="155.69" height="22" rx="5" fill="url(#peerSlate)"/>
  <text x="393.69" y="215" fill="#cbd5e1" font-size="13">44.1 req/s (p50 182.90 ms)</text>

  <text x="216" y="248" fill="#cbd5e1" font-size="13" text-anchor="end">imaginary (Go + C libvips)</text>
  <rect x="230" y="233" width="113.68" height="22" rx="5" fill="url(#peerSlate)"/>
  <text x="351.68" y="249" fill="#cbd5e1" font-size="13">32.2 req/s (p50 177.70 ms)</text>

  <text x="216" y="278" fill="#cbd5e1" font-size="13" text-anchor="end">imageproxy (100% Pure Go)</text>
  <rect x="230" y="263" width="90.73" height="20" rx="5" fill="url(#peerSlate)"/>
  <text x="328.73" y="278" fill="#cbd5e1" font-size="13">25.7 req/s (p50 308.05 ms)</text>

  <!-- ==================== PANEL 2: 12 MP Camera JPEG + Warm Cache ==================== -->
  <!-- Left Box: 12 MP Camera JPEG -->
  <rect x="28" y="306" width="466" height="208" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="46" y="334" fill="#e2e8f0" font-size="15" font-weight="600">2. Cold 12 MP Photo (4000x3000 → 300x200)</text>
  <text x="46" y="352" fill="#94a3b8" font-size="12">Uncached decode and downscale (c=8, 512 MiB limit)</text>

  <text x="152" y="384" fill="#34d399" font-size="12" font-weight="700" text-anchor="end">vixel v0.7.0</text>
  <rect x="162" y="370" width="190.00" height="20" rx="4" fill="url(#vixelBlue)"/>
  <text x="360.00" y="385" fill="#34d399" font-size="12" font-weight="700">35.9 req/s (0 OOMs)</text>

  <text x="152" y="413" fill="#93c5fd" font-size="12" font-weight="600" text-anchor="end">imgproxy (C vips)</text>
  <rect x="162" y="399" width="172.53" height="20" rx="4" fill="url(#cLibGrad)"/>
  <text x="342.53" y="414" fill="#93c5fd" font-size="11" font-weight="600">32.6 req/s (509.6 MB)</text>

  <text x="152" y="442" fill="#cbd5e1" font-size="12" text-anchor="end">truss (Pure Rust)</text>
  <rect x="162" y="428" width="41.81" height="20" rx="4" fill="url(#peerSlate)"/>
  <text x="211.81" y="443" fill="#cbd5e1" font-size="11">7.9 req/s (512.0 MB)</text>

  <text x="152" y="471" fill="#fca5a5" font-size="12" text-anchor="end">imaginary (C vips)</text>
  <rect x="162" y="457" width="12.70" height="19" rx="2" fill="url(#oomRed)"/>
  <text x="182.70" y="471" fill="#fca5a5" font-size="11" font-weight="600">2.4 req/s (OOM-killed)</text>

  <text x="152" y="498" fill="#fca5a5" font-size="12" text-anchor="end">imageproxy (Go)</text>
  <rect x="162" y="484" width="2.00" height="19" rx="2" fill="url(#oomRed)"/>
  <text x="172.00" y="498" fill="#fca5a5" font-size="11" font-weight="600">0.3 req/s (OOM-killed)</text>

  <!-- Right Box: Warm In-Memory Cache -->
  <rect x="510" y="306" width="382" height="208" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="528" y="334" fill="#e2e8f0" font-size="15" font-weight="600">3. Built-in RAM Cache (c=64)</text>
  <text x="528" y="352" fill="#94a3b8" font-size="12">Servers with integrated in-memory caching</text>

  <text x="615" y="396" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel v0.7.0</text>
  <rect x="625" y="381" width="168.00" height="24" rx="5" fill="url(#vixelBlue)"/>
  <text x="801.00" y="398" fill="#34d399" font-size="12" font-weight="700">40,414.7 req/s</text>
  <text x="625" y="419" fill="#94a3b8" font-size="11">p50 1.52 ms · p99 3.35 ms</text>

  <text x="615" y="458" fill="#cbd5e1" font-size="13" text-anchor="end">imageproxy</text>
  <rect x="625" y="443" width="16.84" height="24" rx="4" fill="url(#peerSlate)"/>
  <text x="649.84" y="460" fill="#cbd5e1" font-size="12">4,050.6 req/s</text>
  <text x="625" y="481" fill="#94a3b8" font-size="11">p50 11.11 ms · p99 101.85 ms</text>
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

  <text x="36" y="42" fill="#f8fafc" font-size="20" font-weight="700">Memory Footprint &amp; Container Size · v0.7.0 (Linux x86_64 cgroup v2)</text>
  <text x="36" y="65" fill="#94a3b8" font-size="13">Peak cgroup memory and post-load Docker memory · c=8 · 512 MiB limit</text>

  <!-- ==================== PANEL 1: 12 MP Peak & Settled RAM ==================== -->
  <rect x="28" y="84" width="864" height="212" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="48" y="112" fill="#e2e8f0" font-size="15" font-weight="600">1. Peak and Post-Load Memory (12 MP Workload)</text>
  <text x="872" y="112" fill="#34d399" font-size="12" font-weight="600" text-anchor="end">LOWER IS BETTER ↓</text>

  <!-- 512 MiB limit at 430px from the bar origin -->
  <line x1="660" y1="124" x2="660" y2="284" stroke="#f59e0b" stroke-width="1.5" stroke-dasharray="5,4"/>
  <text x="660" y="292" fill="#fbbf24" font-size="10.5" font-weight="600" text-anchor="middle">512 MB Limit</text>

  <text x="216" y="146" fill="#34d399" font-size="13" font-weight="700" text-anchor="end">vixel v0.7.0 (Pure Rust)</text>
  <rect x="230" y="131" width="245.74" height="22" rx="5" fill="url(#vixelGreen)"/>
  <text x="668.00" y="147" fill="#34d399" font-size="12.5" font-weight="700">292.6 MB peak · 139.9 MB post-load</text>

  <text x="216" y="180" fill="#93c5fd" font-size="13" font-weight="600" text-anchor="end">imgproxy (Go + libvips)</text>
  <rect x="230" y="165" width="427.98" height="22" rx="5" fill="url(#cBlue)"/>
  <text x="668.00" y="181" fill="#93c5fd" font-size="12.5" font-weight="600">509.6 MB peak · 489.5 MB post-load</text>

  <text x="216" y="214" fill="#cbd5e1" font-size="13" text-anchor="end">truss (Pure Rust)</text>
  <rect x="230" y="199" width="430.00" height="22" rx="5" fill="url(#peerGray)"/>
  <text x="668.00" y="215" fill="#cbd5e1" font-size="12.5">512.0 MB peak · 99.2 MB post-load</text>

  <text x="216" y="248" fill="#fca5a5" font-size="13" text-anchor="end">imaginary (Go + libvips)</text>
  <rect x="230" y="233" width="429.92" height="22" rx="5" fill="url(#oomBar)"/>
  <text x="668.00" y="249" fill="#f87171" font-size="12.5" font-weight="600">511.9 MB peak · OOM-killed</text>

  <text x="216" y="278" fill="#fca5a5" font-size="13" text-anchor="end">imageproxy (Pure Go)</text>
  <rect x="230" y="263" width="430.00" height="20" rx="5" fill="url(#oomBar)"/>
  <text x="668.00" y="278" fill="#f87171" font-size="12.5" font-weight="600">512.0 MB limit hit · OOM-killed</text>

  <!-- ==================== PANEL 2: 1080p Peak Memory and Docker Image Size ==================== -->
  <rect x="28" y="310" width="424" height="148" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="46" y="336" fill="#e2e8f0" font-size="14.5" font-weight="600">2. 1080p Workload Peak RAM (c=8)</text>

  <text x="132" y="365" fill="#93c5fd" font-size="12" font-weight="600" text-anchor="end">imgproxy</text>
  <rect x="142" y="352" width="61.49" height="16" rx="4" fill="url(#cBlue)"/>
  <text x="211.49" y="365" fill="#cbd5e1" font-size="11.5">157.6 MB</text>

  <text x="132" y="388" fill="#34d399" font-size="12" font-weight="700" text-anchor="end">vixel v0.7.0</text>
  <rect x="142" y="375" width="62.19" height="16" rx="4" fill="url(#vixelGreen)"/>
  <text x="212.19" y="388" fill="#34d399" font-size="11.5" font-weight="700">159.4 MB</text>

  <text x="132" y="411" fill="#cbd5e1" font-size="12" text-anchor="end">truss</text>
  <rect x="142" y="398" width="88.30" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="238.30" y="411" fill="#cbd5e1" font-size="11.5">226.3 MB</text>

  <text x="132" y="434" fill="#cbd5e1" font-size="12" text-anchor="end">imageproxy</text>
  <rect x="142" y="421" width="98.40" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="248.40" y="434" fill="#cbd5e1" font-size="11.5">252.2 MB</text>

  <text x="132" y="453" fill="#fca5a5" font-size="11.5" text-anchor="end">imaginary</text>
  <rect x="142" y="441" width="200.00" height="13" rx="3" fill="url(#oomBar)"/>
  <text x="350.00" y="452" fill="#fca5a5" font-size="11">512.6 MB</text>

  <!-- Right Box: Container Image Size -->
  <rect x="468" y="310" width="424" height="148" rx="12" fill="#0f172a" fill-opacity="0.55" stroke="#334155" stroke-width="1"/>
  <text x="486" y="336" fill="#e2e8f0" font-size="14.5" font-weight="600">3. Container Image Size (linux/amd64)</text>

  <text x="575" y="365" fill="#34d399" font-size="12" font-weight="700" text-anchor="end">vixel v0.7.0</text>
  <rect x="585" y="352" width="47.44" height="16" rx="4" fill="url(#vixelGreen)"/>
  <text x="640.44" y="365" fill="#34d399" font-size="11.5" font-weight="700">19.2 MB</text>

  <text x="575" y="388" fill="#cbd5e1" font-size="12" text-anchor="end">imageproxy</text>
  <rect x="585" y="375" width="57.32" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="650.32" y="388" fill="#cbd5e1" font-size="11.5">23.2 MB</text>

  <text x="575" y="411" fill="#cbd5e1" font-size="12" text-anchor="end">truss</text>
  <rect x="585" y="398" width="125.01" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="718.01" y="411" fill="#cbd5e1" font-size="11.5">50.6 MB</text>

  <text x="575" y="434" fill="#cbd5e1" font-size="12" text-anchor="end">imaginary</text>
  <rect x="585" y="421" width="194.68" height="16" rx="4" fill="url(#peerGray)"/>
  <text x="787.68" y="434" fill="#cbd5e1" font-size="11.5">78.8 MB</text>

  <text x="575" y="453" fill="#cbd5e1" font-size="11.5" text-anchor="end">imgproxy</text>
  <rect x="585" y="441" width="210.00" height="13" rx="3" fill="url(#cBlue)"/>
  <text x="803.00" y="452" fill="#cbd5e1" font-size="11">85.0 MB</text>
</svg>
"""
    out_path.write_text(svg, encoding="utf-8")


if __name__ == "__main__":
    mem_svg = ASSETS / "bench-memory.svg"
    perf_svg = ASSETS / "bench-performance.svg"
    write_memory_chart(mem_svg)
    write_performance_chart(perf_svg)
    print(f"Generated {mem_svg} and {perf_svg}")
