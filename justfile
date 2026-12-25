# Format all code
fmt:
	cargo fmt --all && fama "**/*.yml" "**/*.yaml" "**/*.toml" "**/*.md" "**/*.json"

# Check formatting (for CI)
fmt-check:
	cargo fmt --all -- --check
	fama "**/*.yml" "**/*.yaml" "**/*.toml" "**/*.md" "**/*.json"
	git diff --exit-code

# Run all checks (format, clippy, tests)
check: fmt-check
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	cargo test --workspace --all-features

# Build release version
build:
	cargo build --release

# List the documents a change may affect; `just docs master` compares with a branch
docs base="HEAD":
	scripts/docs-affected.sh {{base}}
