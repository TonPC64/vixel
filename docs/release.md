# Vixel Publish & Release Guide

Standard checklist for publishing a new **Vixel** release across GitHub Releases, **crates.io**, **npm**, **GHCR**, and **GitHub Pages**.

## Prerequisites & Secrets

| Target | Mechanism | Notes |
| --- | --- | --- |
| **GitHub Releases & GHCR** | `GITHUB_TOKEN` (automatic) | Configured in [`.github/workflows/release.yml`](../.github/workflows/release.yml) |
| **crates.io (`vixel`)** | `CARGO_REGISTRY_TOKEN` secret | Repository Actions secret |
| **npm (`@tonpc64/vixel-wasm`)** | npm Trusted Publishing (OIDC) | Configured on npmjs.com for `TonPC64/vixel` (`release.yml`) |
| **GitHub Pages** | `pages: write`, `id-token: write` | Triggered on `main` pushes via [`.github/workflows/wasm-demo.yml`](../.github/workflows/wasm-demo.yml) |

## 1. Pre-Release Preparation PR

Create a release prep branch from `main` (for example `chore/v0.8.0-release`):

1. **Bump crate version** in `Cargo.toml` (`[package] version = "X.Y.Z"`).
   - `Cargo.lock` and the `@tonpc64/vixel-wasm` package version (`Makefile` / `release.yml`) derive from `Cargo.toml`.
2. **Sync the code-derived OpenAPI 3.1 spec** (`docs/openapi.json`) so `info.version` and any new routes/params match:
   ```sh
   UPDATE_OPENAPI=1 cargo test --lib openapi
   ```
3. **Update user documentation**:
   - [`docs/cli.md`](cli.md) — new CLI flags and examples
   - [`docs/server.md`](server.md) — new HTTP/proxy options and config fields
   - [`docs/wasm.md`](wasm.md) — new JS/WASM exports and types
   - [`docs/releases.md`](releases.md) — new `vX.Y.Z` changelog section (keep heading IDs unique)
   - [`README.md`](../README.md) — release summary and usage guide updates
4. **Update WASM demo** (`examples/wasm-web/`) if new interactive features should be exposed, and verify the static docs build:
   ```sh
   node examples/wasm-web/build-docs.js
   ```
5. **Run local verification** before pushing:
   ```sh
   cargo fmt --all -- --check
   cargo clippy --all-targets -- -D warnings
   cargo test --lib
   cargo check --lib --target wasm32-unknown-unknown --no-default-features --features jxl
   ```
6. Open the prep PR against `main`, confirm all CI checks pass, and merge.

## 2. Tag & Automated Release Pipeline

From an up-to-date `main` branch:

```sh
git checkout main
git pull --ff-only
git tag -a vX.Y.Z -m "Release vX.Y.Z"
git push origin vX.Y.Z
```

Pushing `vX.Y.Z` triggers [`.github/workflows/release.yml`](../.github/workflows/release.yml), which automatically runs:

- `build-app` — native binaries (`linux/x86_64`, `linux/aarch64`, `macos/aarch64`, `windows/x86_64`)
- `build-web` — `@tonpc64/vixel-wasm` tarball
- `build-docker-debian` + `build-docker-alpine` -> `publish-docker` — multi-arch (`linux/amd64`, `linux/arm64`) manifests to `ghcr.io/tonpc64/vixel`
- `github-release` — creates the GitHub Release with binary tarballs, WASM tarball, and `SHA256SUMS.txt`
- `publish-npm` — publishes `@tonpc64/vixel-wasm` to npm
- `publish-crates` — publishes `vixel` to crates.io (`cargo publish --locked`)

## 3. Post-Release Verification

Confirm every registry and endpoint updated to `X.Y.Z`:

```sh
gh release view vX.Y.Z
cargo search vixel --limit 1
npm view @tonpc64/vixel-wasm version
docker buildx imagetools inspect ghcr.io/tonpc64/vixel:X.Y.Z
```

Verify GitHub Pages deployed cleanly:
- Playground: <https://tonpc64.github.io/vixel/>
- Interactive API Reference: <https://tonpc64.github.io/vixel/docs/api.html>
- Release Notes: <https://tonpc64.github.io/vixel/docs/releases.html>

## 4. Container Shootout Benchmarks & Charts

After `ghcr.io/tonpc64/vixel:X.Y.Z` is live:

1. Trigger [`.github/workflows/benchmark.yml`](../.github/workflows/benchmark.yml) (`workflow_dispatch`) with `image: ghcr.io/tonpc64/vixel:X.Y.Z`:
   ```sh
   gh workflow run benchmark.yml -f image=ghcr.io/tonpc64/vixel:X.Y.Z
   ```
2. Download the workflow artifact (`RESULTS.md`) and update:
   - [`benchmarks/RESULTS.md`](../benchmarks/RESULTS.md)
   - [`benchmarks/generate_charts.py`](../benchmarks/generate_charts.py)
   - [`README.md`](../README.md) (`## Benchmark Overview`)
3. Regenerate the SVG charts:
   ```sh
   python3 benchmarks/generate_charts.py
   ```
4. Open and merge a benchmark-update PR against `main`.
