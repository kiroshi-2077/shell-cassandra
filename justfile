# Optional shortcuts. The equivalent Cargo commands are in CONTRIBUTING.md.
verify: format-check lint test no-inline doc

format-check:
    cargo fmt --all --check

format:
    cargo fmt --all

lint:
    cargo lint

test:
    cargo test --workspace --all-features --locked

no-inline:
    cargo test -p shell-cassandra-shell --no-default-features --locked

doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --locked

timing:
    cargo test --release --locked --all-features -p shell-cassandra-code --test timing --test memory --test stack -- --show-output

coverage:
    cargo llvm-cov --workspace --all-features --locked --fail-under-lines 90

deny:
    cargo deny check bans licenses sources
