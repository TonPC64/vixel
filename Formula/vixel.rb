class Vixel < Formula
  desc "High-velocity, minimal-memory Pure-Rust HTTP image processor, signed proxy, and CLI"
  homepage "https://tonpc64.github.io/vixel/"
  version "0.9.1"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-macos-aarch64.tar.gz"
      sha256 "e530f48a19810418c7c3d21709a6441d458588da602986565af01e4b6d0b0069"
    end
    on_intel do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-macos-x86_64.tar.gz"
      sha256 "c3b200f93b55349fd25a32d09cdce4eb56e19bc7fde5240068498343c7c5e4ca"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-linux-aarch64.tar.gz"
      sha256 "a49131e9a8b75bc2a17823df0d6fc2f8573944535078474e508dd7cdf338de68"
    end
    on_intel do
      url "https://github.com/TonPC64/vixel/releases/download/v#{version}/vixel-linux-x86_64-musl.tar.gz"
      sha256 "cdc9755f89a263c338c55abd26821597cd4e655a30be57c20c4f2cfe7e6ac20a"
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
