.PHONY: build release test clippy fmt bench docker-build shootout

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
	docker build -t ghcr.io/tonpc64/vixel:local .

shootout:
	./benchmarks/run_shootout.sh
