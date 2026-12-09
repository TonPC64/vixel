# Process local images with the Vixel CLI

Use `vixel img` to inspect a local image or write a transformed copy. Each invocation takes one local file.

## Install the CLI

The native release archive contains `vixel` and `vixel-server`. You can download it with its checksums or use the installer for your platform. [GitHub Releases](https://github.com/TonPC64/vixel/releases)

On Linux, macOS, or WSL, run the shell installer. It supports Linux x86_64 and arm64, and both Intel and Apple Silicon Macs.

```sh
curl -fsSL https://raw.githubusercontent.com/TonPC64/vixel/main/install.sh | sh
```

Set `VIXEL_VERSION` to install a specific release, `VIXEL_INSTALL_DIR` to change the install directory, or `VIXEL_LIBC=gnu` to select the glibc archive on Linux x86_64. The default Linux x86_64 archive uses static musl.

On Windows x86_64, run the PowerShell installer.

```powershell
irm https://raw.githubusercontent.com/TonPC64/vixel/main/install.ps1 | iex
```

To build from source, use the stable Rust toolchain and install NASM on x86_64. Run the following command from your Vixel checkout.

```sh
cargo install --path . --locked --bin vixel
```

## Inspect an image

Run `img info` in v0.3.0 or newer to print the source image metadata as JSON. This command reads image headers without decoding pixels (pass `--blurhash` in v0.6.0+ to also include a compact `"blurhash"` placeholder string).

```sh
vixel img info photo.jpg
vixel img info photo.jpg --blurhash
```

An 800×600 RGB JPEG can produce the following result. The dimensions are those stored in the image header, and `orientation` is the EXIF orientation value. A missing EXIF orientation defaults to `1`.

```json
{"width":800,"height":600,"type":"jpeg","space":"srgb","hasAlpha":false,"channels":3,"orientation":1}
```

The fields match the server's `/info` response (supporting JPEG, PNG, WebP, GIF, TIFF, HEIC/HEIF, AVIF, JXL, and SVG inputs, plus streaming PNG/animation resizing in `img process`). For WebP, GIF, and TIFF, `space`, `hasAlpha`, and `channels` use format defaults. [Server guide](server.md#inspect-image-metadata)

For HEIC and HEIF, `img info` reports the displayed dimensions after applying the container's rotation and crop to the header dimensions, with `orientation` set to `1`.

## Resize or convert an image

Specify the output filename with `-o`. Vixel infers the format from its extension. The following command fits `photo.jpg` inside an 800×600 box and writes a WebP file.

```sh
vixel img process photo.jpg -o thumbnail.webp --width 800 --height 600 --fit contain
```

Use v0.3.0 or newer to inspect and convert the primary still image in an iPhone HEIC or HEIF file. Choose an output format such as JPEG or WebP. The decoder produces 8-bit sRGB pixels. Files that use PQ or HLG HDR transfer curves require conversion to SDR first.

```sh
vixel img info IMG_1234.HEIC
vixel img process IMG_1234.HEIC -o thumbnail.webp --width 800 --height 600 --fit contain
```

Use `--fit cover` for a crop (defaulting to `--gravity center`, or pass a compass direction or focal point such as `--gravity fp:0.8:0.2`), `--fit contain` to fit inside bounds, `--fit pad` to letterbox with `--bg <RRGGBB|RRGGBBAA>`, `--fit smart` for a content-aware crop (Sobel edges + Shannon entropy + skin/chroma energy), or `--fit exact` to set width and height independently. Pass `--trim <0..255>` to strip uniform borders before resizing and `--enlarge` to upscale smaller images (or rasterize `.svg` / `.svgz` vectors crisply at larger target dimensions).

Use `-f` to choose an output format explicitly. The CLI reads JPEG, PNG, WebP, GIF, TIFF, BMP, ICO, HEIC/HEIF, AVIF, JPEG XL (`.jxl`), and sandboxed `.svg`/`.svgz` vectors, and writes JPEG, PNG (pass `--png-quantize` for 8-bit indexed `PLTE` + `tRNS` compression), WebP (lossy VP8 by default, or lossless VP8L with `--lossless`), AVIF, GIF, TIFF, `blurhash` (customizable via `--blurhash-components 4x3`), or `thumbhash`. Use `-q` to set JPEG, WebP, or AVIF quality, `--max-bytes <N>` for strict output byte-size convergence, or `--auto-quality <0.75..0.99>` for perceptual SSIM quality selection. The following command rotates an image 90 degrees, converts it to grayscale, and writes a JPEG at quality 90.

```sh
vixel img process photo.jpg -o grayscale.jpg --rotate 90 --grayscale -q 90
```

Use `--blur <sigma>`, `--sharpen <sigma>`, `--watermark <text>`, and `--watermark-image <path>` (with `--watermark-scale`, `--watermark-x`, `--watermark-y`) to add filters and overlays. When you combine transform flags, Vixel applies resize, rotation, blur, sharpen, grayscale, and watermarks in that order.

The CLI applies EXIF orientation and converts wide-gamut ICC profiles (Display P3, AdobeRGB) to sRGB automatically. By default it strips metadata; pass `--keep-metadata` to preserve EXIF (with orientation reset to `1`) and embed the sRGB ICC profile. After it writes the output file, it prints the dimensions, format, size, and processing time.

For all flags, run `vixel img process --help`. To load a TOML configuration file, use `vixel --config config.toml img process ...`. The short form is `-c`. To validate a server configuration file before deploying, run `vixel-server --config config.toml config validate`. [Example configuration](../config.example.toml)
