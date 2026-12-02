.PHONY: build release wasm wasm-npm test clippy fmt bench docker-build docker-build-alpine shootout

NPM_VERSION ?= $(shell cargo pkgid --locked | sed 's/.*\#//')

build:
	cargo build

release:
	cargo build --release

wasm:
	CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_STRIP=none cargo rustc --locked --release --lib \
		--target wasm32-unknown-unknown --crate-type cdylib \
		--config 'target.wasm32-unknown-unknown.rustflags=["-C", "target-feature=+simd128"]'
	wasm-bindgen --target web --remove-name-section --out-dir target/vixel-web \
		target/wasm32-unknown-unknown/release/vixel.wasm

wasm-npm: wasm
	mkdir -p target/vixel-npm
	cp npm/package.json LICENSE target/vixel-web/vixel* target/vixel-npm/
	cp docs/wasm.md target/vixel-npm/README.md
	npm --prefix target/vixel-npm version "$(NPM_VERSION)" --no-git-tag-version --allow-same-version
	npm pack ./target/vixel-npm --pack-destination target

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
