export PATH := $(HOME)/.cargo/bin:$(PATH)

.PHONY: all clean build test clippy fmt

# Default target: full clean build + all tests
all: clean build test clippy fmt

# Remove all build artifacts
clean:
	cargo clean
	rm -rf release

# Build release binary and copy to release/ folder
build:
	cargo build --release
	mkdir -p release
	cp target/release/why-slow release/why-slow

# Run all tests (unit + integration)
test:
	cargo test --all-targets

# Run clippy lints
clippy:
	cargo clippy --all-targets

# Check formatting
fmt:
	cargo fmt --check
