# List the available recipes
default:
    @just --list

# Build every crate (pass --release for an optimized build)
build *args:
    cargo build --workspace --locked {{args}}

# Run every test
test *args:
    cargo test --workspace --locked {{args}}

# Measure how much of the code the tests run (needs cargo-llvm-cov)
coverage *args:
    cargo llvm-cov --workspace --locked {{args}}

# Fail if the tests run less than 90% of the lines, functions or regions
coverage-check: (coverage "--summary-only" "--fail-under-lines=90" "--fail-under-functions=90" "--fail-under-regions=90")

# Format the code
format:
    cargo fmt --all

# Check formatting without changing anything
format-check:
    cargo fmt --all --check

# Run Clippy, treating warnings as errors
lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Generate the API documentation
docs $RUSTDOCFLAGS="-D warnings":
    cargo doc --workspace --no-deps --locked

# Everything CI checks
ci: format-check lint test docs

# Remove build artifacts
clean:
    cargo clean
