export PATH := $(HOME)/.cargo/bin:$(PATH)

.PHONY: all clean build test clippy fmt

# Default target: full clean build + all tests
all: clean build test clippy fmt

# Remove all build artifacts
clean:
	cargo clean

# Build release binary
build:
	cargo build --release

# Run all tests (unit + integration)
test:
	cargo test --all-targets

# Run clippy lints
clippy:
	cargo clippy --all-targets

# Check formatting
fmt:
	cargo fmt --check
