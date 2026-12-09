#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "Usage: $0 <version> <sha256sums_file>" >&2
  exit 1
fi

VERSION="${1#v}"
SUMS_FILE="$2"

lookup_sha() {
  local asset="$1"
  awk -v target="$asset" '$2 == target { print $1; exit }' "$SUMS_FILE"
}

MACOS_ARM_SHA="$(lookup_sha "vixel-macos-aarch64.tar.gz")"
MACOS_X86_SHA="$(lookup_sha "vixel-macos-x86_64.tar.gz")"
LINUX_ARM_SHA="$(lookup_sha "vixel-linux-aarch64.tar.gz")"
LINUX_X86_SHA="$(lookup_sha "vixel-linux-x86_64-musl.tar.gz")"

cat <<EOF
class Vixel < Formula
  desc "High-velocity, minimal-memory Pure-Rust HTTP image processor, signed proxy, and CLI"
  homepage "https://tonpc64.github.io/vixel/"
  version "${VERSION}"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-macos-aarch64.tar.gz"
      sha256 "${MACOS_ARM_SHA}"
    end
    on_intel do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-macos-x86_64.tar.gz"
      sha256 "${MACOS_X86_SHA}"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-linux-aarch64.tar.gz"
      sha256 "${LINUX_ARM_SHA}"
    end
    on_intel do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-linux-x86_64-musl.tar.gz"
      sha256 "${LINUX_X86_SHA}"
    end
  end

  def install
    bin.install "vixel"
    bin.install "vixel-server"
    etc.install "config.example.toml" => "vixel.toml.example"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/vixel --version")
    assert_match version.to_s, shell_output("#{bin}/vixel-server --version")
  end
end
EOF
