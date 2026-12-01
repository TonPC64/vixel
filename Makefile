.PHONY: build release test clippy fmt bench docker-build docker-build-alpine shootout

build:
	cargo build

release:
	cargo build --release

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
