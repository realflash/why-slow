export PATH := $(HOME)/.cargo/bin:$(PATH)

.PHONY: all clean build test clippy fmt ui-test

# Default target: full clean build + all tests
all: clean build test clippy fmt ui-test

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

# Headless GTK UI/E2E tests (Xvfb + AT-SPI/pyatspi + ImageMagick import).
# Requires: xvfb, python3-dogtail (pyatspi), imagemagick, libxtst, a window manager.
ui-test: build
	python3 tests/ui/test_epic2_ui.py
	python3 tests/ui/test_epic3_ui.py
	python3 tests/ui/test_epic4_ui.py
