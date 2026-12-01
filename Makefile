.PHONY: build release wasm test clippy fmt bench docker-build docker-build-alpine shootout

build:
	cargo build

release:
	cargo build --release

wasm:
	CARGO_PROFILE_RELEASE_STRIP=none cargo rustc --locked --release --lib --target wasm32-unknown-unknown --crate-type cdylib
	wasm-bindgen --target web --out-dir target/vixel-web target/wasm32-unknown-unknown/release/vixel.wasm

test:
	cargo test --all-targets

clippy:
	cargo clippy --all-targets -- -D warnings

fmt:
	cargo fmt --all -- --check

bench:
	cargo bench --bench engine_bench

docker-build:
	docker build -f Dockerfile -t ghcr.io/tonpc64/vixel:bookworm .

docker-build-alpine:
	docker build -f Dockerfile.alpine -t ghcr.io/tonpc64/vixel:alpine .

shootout:
	./benchmarks/run_shootout.sh
